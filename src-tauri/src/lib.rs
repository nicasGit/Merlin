use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{ColorType, ImageReader};
use id3::{Tag, TagLike};
#[cfg(unix)]
use libc::statvfs;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

fn should_skip_dir(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(|name| {
            matches!(
                name,
                ".Spotlight-V100" | ".Trashes" | ".fseventsd" | ".TemporaryItems"
            )
        })
        .unwrap_or(false)
}

fn is_supported_import_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "mp3" | "jpg" | "jpeg" | "png" | "bmp" | "webp" | "bin" | "cfg"
            )
        })
        .unwrap_or(false)
}

fn lowercase_extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
}

fn is_supported_image_extension(ext: &str) -> bool {
    matches!(ext, "jpg" | "jpeg" | "png" | "bmp" | "webp")
}

fn normalize_image_relative_path(path: &Path) -> PathBuf {
    match lowercase_extension(path).as_deref() {
        Some("jpg") => path.to_path_buf(),
        Some("jpeg" | "png" | "bmp" | "webp") => path.with_extension("jpg"),
        _ => path.to_path_buf(),
    }
}

fn should_convert_image_to_jpg(source: &Path, destination: &Path) -> bool {
    matches!(lowercase_extension(destination).as_deref(), Some("jpg" | "jpeg"))
        && !matches!(lowercase_extension(source).as_deref(), Some("jpg"))
}

fn validate_workspace_copy(source: &Path, destination: &Path) -> Result<(), String> {
    let source_ext = lowercase_extension(source);

    match lowercase_extension(destination).as_deref() {
        Some("mp3") => {
            if source_ext.as_deref() != Some("mp3") {
                return Err(format!(
                    "Le fichier audio \"{}\" doit être au format mp3.",
                    source.display()
                ));
            }
        }
        Some("jpg" | "jpeg") => {
            let is_supported = source_ext
                .as_deref()
                .map(is_supported_image_extension)
                .unwrap_or(false);

            if !is_supported {
                return Err(format!(
                    "L'image \"{}\" doit être au format jpg, jpeg, png, bmp ou webp.",
                    source.display()
                ));
            }
        }
        _ => {}
    }

    Ok(())
}

fn should_encode_image_as_jpg(source: &Path, destination: &Path) -> bool {
    matches!(lowercase_extension(destination).as_deref(), Some("jpg" | "jpeg"))
        && lowercase_extension(source)
            .as_deref()
            .map(is_supported_image_extension)
            .unwrap_or(false)
}

fn is_mp3_file(path: &Path) -> bool {
    matches!(lowercase_extension(path).as_deref(), Some("mp3"))
}

fn is_supported_image_file(path: &Path) -> bool {
    lowercase_extension(path)
        .as_deref()
        .map(is_supported_image_extension)
        .unwrap_or(false)
}

fn read_audio_metadata(path: &Path) -> (Option<String>, Option<Vec<u8>>) {
    let Ok(tag) = Tag::read_from_path(path) else {
        return (None, None);
    };

    let title = tag
        .title()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let image_data = tag.pictures().next().map(|picture| picture.data.clone());

    (title, image_data)
}

fn sorted_dir_paths(path: &Path) -> Result<Vec<PathBuf>, String> {
    let mut entries = fs::read_dir(path)
        .map_err(|e| format!("Failed to read directory {}: {}", path.display(), e))?
        .map(|entry| {
            let value = entry.map_err(|e| format!("Failed to read directory entry in {}: {}", path.display(), e))?;
            if value.file_type().map_err(|e| e.to_string())?.is_symlink() {
                return Err(format!("Les liens symboliques et jonctions sont interdits: {}", value.path().display()));
            }
            Ok(value.path())
        })
        .collect::<Result<Vec<_>, _>>()?;

    entries.sort_by(|left, right| {
        let left_name = left
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| name.to_ascii_lowercase())
            .unwrap_or_default();
        let right_name = right
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| name.to_ascii_lowercase())
            .unwrap_or_default();

        left_name.cmp(&right_name)
    });

    Ok(entries)
}

fn collect_audio_album_imports(path: &Path, imports: &mut Vec<AudioImportCandidate>) -> Result<(), String> {
    for entry in sorted_dir_paths(path)? {
        if !entry.is_dir() || should_skip_dir(&entry) {
            continue;
        }

        let mut mp3_files = Vec::new();
        let mut image_files = Vec::new();

        for child in sorted_dir_paths(&entry)? {
            if !child.is_file() {
                continue;
            }

            if is_mp3_file(&child) {
                mp3_files.push(child);
            } else if is_supported_image_file(&child) {
                image_files.push(child);
            }
        }

        if let (Some(mp3_path), Some(image_path)) = (mp3_files.first(), image_files.first()) {
            let (tag_title, image_data) = read_audio_metadata(mp3_path);
            let folder_title = entry
                .file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty());
            let title = tag_title.unwrap_or_else(|| folder_title.unwrap_or_else(|| {
                    mp3_path
                        .file_stem()
                        .and_then(|name| name.to_str())
                        .map(|name| name.to_string())
                        .unwrap_or_else(|| "Piste audio".to_string())
                }));

            imports.push(AudioImportCandidate {
                source_path: mp3_path.to_string_lossy().to_string(),
                title,
                image_source_path: Some(image_path.to_string_lossy().to_string()),
                image_data,
            });
        }

        collect_audio_album_imports(&entry, imports)?;
    }

    Ok(())
}

fn encode_image_as_jpg(source: &Path, destination: &Path, resize_to_thumbnail: bool) -> Result<u64, String> {
    let reader = ImageReader::open(source)
        .map_err(|e| format!("Failed to open image {}: {}", source.display(), e))?;
    let reader = reader
        .with_guessed_format()
        .map_err(|e| format!("Failed to detect image format for {}: {}", source.display(), e))?;
    let (width, height) = reader
        .into_dimensions()
        .map_err(|e| format!("Failed to inspect image dimensions {}: {}", source.display(), e))?;
    validate_image_dimensions(width, height)?;

    let mut decoded = ImageReader::open(source)
        .map_err(|e| format!("Failed to open image {}: {}", source.display(), e))?
        .with_guessed_format()
        .map_err(|e| format!("Failed to detect image format for {}: {}", source.display(), e))?
        .decode()
        .map_err(|e| format!("Failed to decode image {}: {}", source.display(), e))?;

    if resize_to_thumbnail {
        decoded = decoded.resize_to_fill(128, 128, FilterType::Lanczos3);
    }

    let rgb = decoded.to_rgb8();

    let mut encoded = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut encoded, 90);
    encoder
        .encode(&rgb, rgb.width(), rgb.height(), ColorType::Rgb8.into())
        .map_err(|e| format!("Failed to encode image {} as jpg: {}", source.display(), e))?;

    fs::write(destination, &encoded)
        .map_err(|e| format!("Failed to write destination file {}: {}", destination.display(), e))?;

    Ok(encoded.len() as u64)
}

fn encode_image_data_as_jpg(data: &[u8], destination: &Path, resize_to_thumbnail: bool) -> Result<u64, String> {
    let reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|e| format!("Failed to detect embedded image format: {}", e))?;
    let (width, height) = reader
        .into_dimensions()
        .map_err(|e| format!("Failed to inspect embedded image dimensions: {}", e))?;
    validate_image_dimensions(width, height)?;

    let mut decoded = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|e| format!("Failed to detect embedded image format: {}", e))?
        .decode()
        .map_err(|e| format!("Failed to decode embedded image: {}", e))?;

    if resize_to_thumbnail {
        decoded = decoded.resize_to_fill(128, 128, FilterType::Lanczos3);
    }

    let rgb = decoded.to_rgb8();
    let mut encoded = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut encoded, 90);
    encoder
        .encode(&rgb, rgb.width(), rgb.height(), ColorType::Rgb8.into())
        .map_err(|e| format!("Failed to encode embedded image as jpg: {}", e))?;

    fs::write(destination, &encoded)
        .map_err(|e| format!("Failed to write destination file {}: {}", destination.display(), e))?;

    Ok(encoded.len() as u64)
}

fn copy_asset_to_path_with_options(source: &Path, destination: &Path, resize_to_thumbnail: bool) -> Result<u64, String> {
    validate_workspace_copy(source, destination)?;

    if should_encode_image_as_jpg(source, destination) {
        return encode_image_as_jpg(source, destination, resize_to_thumbnail);
    }

    fs::copy(source, destination)
        .map_err(|e| format!("Failed to copy {} to {}: {}", source.display(), destination.display(), e))
}

#[derive(Serialize)]
pub struct PlaylistFileResult {
    data: Vec<u8>,
    base_path: String,
}

#[derive(Serialize)]
struct WorkspaceStatus {
    root: String,
    exists: bool,
    non_empty: bool,
    playlist_path: Option<String>,
    temp_exists: bool,
    temp_non_empty: bool,
    can_reopen: bool,
}

#[derive(Serialize)]
struct WorkspaceOpenResult {
    root: String,
    playlist_path: String,
    base_path: String,
}

#[derive(Serialize, Clone)]
struct WorkspaceProgress {
    phase: String,
    total_files: u64,
    done_files: u64,
    total_bytes: u64,
    done_bytes: u64,
    current_rel_path: Option<String>,
}

#[derive(Serialize)]
struct WorkspaceTransferResult {
    root: String,
    playlist_path: String,
    base_path: String,
    total_files: u64,
    total_bytes: u64,
}

#[derive(Serialize)]
struct AudioImportCandidate {
    source_path: String,
    title: String,
    image_source_path: Option<String>,
    image_data: Option<Vec<u8>>,
}

#[derive(serde::Deserialize)]
struct ExportWorkspaceRequest {
    destination_dir: String,
    playlist_data: Vec<u8>,
    asset_paths: Vec<String>,
}

#[derive(serde::Deserialize)]
struct ExportCapacityRequest {
    destination_dir: String,
    playlist_size: u64,
    asset_paths: Vec<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ExportRecoveryJournal {
    destination: String,
    backup: String,
    staging: String,
}

#[derive(Serialize)]
struct ExportCapacity {
    required_bytes: u64,
    available_bytes: u64,
}

#[derive(Clone)]
struct CopyPlanEntry {
    source: PathBuf,
    relative: PathBuf,
    size: u64,
}

const WORKSPACE_DIR_NAME: &str = "import";
const TEMP_WORKSPACE_DIR_NAME: &str = "import.tmp";
const WORKSPACE_PROGRESS_EVENT: &str = "workspace-progress";
const MANIFEST_FILE_NAME: &str = ".merlin-manifest.json";
const EXPORT_RECOVERY_JOURNAL_NAME: &str = ".merlin-export-recovery.json";
const MAX_PLAYLIST_BYTES: usize = 152 * 65_535;
const MAX_ASSET_BYTES: u64 = 512 * 1024 * 1024;
const MAX_IMAGE_DIMENSION: u32 = 8_192;
const MAX_IMAGE_PIXELS: u64 = 16 * 1024 * 1024;

fn safe_file_name(file_name: &str) -> Result<(), String> {
    let path = Path::new(file_name);
    if file_name.trim().is_empty()
        || file_name.len() > 255
        || path.components().count() != 1
        || path.file_name().and_then(|name| name.to_str()) != Some(file_name)
        || file_name == "."
        || file_name == ".."
        || file_name.ends_with('.')
        || file_name.ends_with(' ')
        || file_name.chars().any(|character| {
            character.is_control() || "<>:\"/\\|?*".contains(character)
        })
    {
        return Err(format!("Nom de fichier interdit: {}", file_name));
    }

    let stem = file_name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "COM4" | "LPT1" | "LPT2" | "LPT3") {
        return Err(format!("Nom de fichier réservé: {}", file_name));
    }

    Ok(())
}

fn validate_image_dimensions(width: u32, height: u32) -> Result<(), String> {
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or_else(|| "Dimensions d'image impossibles.".to_string())?;
    if width == 0 || height == 0 || width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return Err(format!(
            "Dimensions d'image excessives ({}x{}, maximum {}x{}).",
            width, height, MAX_IMAGE_DIMENSION, MAX_IMAGE_DIMENSION
        ));
    }
    if pixels > MAX_IMAGE_PIXELS {
        return Err(format!(
            "Image trop grande à décoder ({} pixels, maximum {}).",
            pixels, MAX_IMAGE_PIXELS
        ));
    }
    Ok(())
}

fn reject_system_path(path: &Path) -> Result<(), String> {
    let canonical = fs::canonicalize(path)
        .map_err(|e| format!("Impossible de normaliser le chemin {}: {}", path.display(), e))?;

    #[cfg(windows)]
    {
        if canonical.parent().is_none() {
            let system_root = std::env::var_os("SystemDrive")
                .map(PathBuf::from)
                .and_then(|drive| fs::canonicalize(drive.join("\\")).ok());
            if system_root.as_ref() == Some(&canonical) {
                return Err("La racine du disque système ne peut pas être utilisée comme destination.".to_string());
            }
        }
        let normalized = canonical.to_string_lossy().to_ascii_lowercase();
        for variable in ["WINDIR", "ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(value) = std::env::var_os(variable) {
                let protected = fs::canonicalize(PathBuf::from(value))
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_ascii_lowercase();
                if !protected.is_empty() && (normalized == protected || normalized.starts_with(&(protected + "\\"))) {
                    return Err("Un répertoire système ne peut pas être modifié.".to_string());
                }
            }
        }
    }

    #[cfg(unix)]
    {
        if canonical == Path::new("/")
            || ["/System", "/private", "/usr", "/bin", "/sbin", "/etc", "/var"]
                .iter()
                .any(|protected| canonical == Path::new(protected) || canonical.starts_with(protected))
        {
            return Err("Un répertoire système ne peut pas être modifié.".to_string());
        }
    }

    Ok(())
}

fn canonical_directory(path: &Path, label: &str) -> Result<PathBuf, String> {
    let canonical = fs::canonicalize(path)
        .map_err(|e| format!("{} invalide ({}): {}", label, path.display(), e))?;
    if !canonical.is_dir() {
        return Err(format!("{} n'est pas un répertoire: {}", label, canonical.display()));
    }
    reject_system_path(&canonical)?;
    Ok(canonical)
}

fn ensure_path_within(root: &Path, candidate: &Path, label: &str) -> Result<PathBuf, String> {
    let root = canonical_directory(root, "Racine autorisée")?;
    if fs::symlink_metadata(candidate)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err(format!("Lien symbolique interdit: {}", candidate.display()));
    }
    let candidate = fs::canonicalize(candidate)
        .map_err(|e| format!("{} invalide ({}): {}", label, candidate.display(), e))?;
    if !candidate.starts_with(&root) {
        return Err(format!("{} sort du répertoire autorisé: {}", label, candidate.display()));
    }
    Ok(candidate)
}

fn ensure_workspace_file(app: &AppHandle, path: &str, expected_name: Option<&str>) -> Result<PathBuf, String> {
    let root = workspace_root(app)?;
    let candidate = ensure_path_within(&root, Path::new(path), "Chemin de workspace")?;
    if !candidate.is_file() {
        return Err(format!("Le chemin n'est pas un fichier: {}", candidate.display()));
    }
    if let Some(expected_name) = expected_name {
        if candidate.file_name().and_then(|name| name.to_str()) != Some(expected_name) {
            return Err(format!("Le fichier attendu est {}.", expected_name));
        }
    }
    Ok(candidate)
}

fn validate_playlist_bytes(data: &[u8]) -> Result<(), String> {
    const RECORD_SIZE: usize = 152;
    if data.is_empty() || data.len() > MAX_PLAYLIST_BYTES || data.len() % RECORD_SIZE != 0 {
        return Err("playlist.bin a une taille invalide.".to_string());
    }

    let mut ids = std::collections::HashSet::new();
    let mut parents = Vec::new();
    for (index, record) in data.chunks_exact(RECORD_SIZE).enumerate() {
        let read_u16 = |offset: usize| u16::from_le_bytes([record[offset], record[offset + 1]]);
        let id = read_u16(0);
        let parent_id = read_u16(2);
        let item_type = read_u16(10);
        if id == 0 || !ids.insert(id) {
            return Err(format!("ID dupliqué ou nul dans playlist.bin à l'enregistrement {}.", index));
        }
        if !matches!(item_type, 1 | 2 | 4 | 10 | 36) {
            return Err(format!("Type Merlin inconnu dans playlist.bin: {}.", item_type));
        }

        let uuid_length = record[20] as usize;
        if uuid_length > 64 || std::str::from_utf8(&record[21..21 + uuid_length]).is_err() {
            return Err(format!("UUID invalide dans playlist.bin à l'enregistrement {}.", index));
        }
        let title_length = record[85] as usize;
        if title_length > 66 || std::str::from_utf8(&record[86..86 + title_length]).is_err() {
            return Err(format!("Titre invalide dans playlist.bin à l'enregistrement {}.", index));
        }

        if item_type == 1 {
            if parent_id != 0 || uuid_length != 0 {
                return Err("L'enregistrement racine de playlist.bin est invalide.".to_string());
            }
        } else if uuid_length != 36 || !is_uuid(&record[21..21 + uuid_length]) {
            return Err(format!("UUID Merlin invalide à l'enregistrement {}.", index));
        }
        parents.push((id, parent_id));
    }

    if !parents.iter().any(|(id, parent)| *id == 1 && *parent == 0) {
        return Err("playlist.bin ne contient pas de racine Merlin valide.".to_string());
    }
    for (_, parent) in &parents {
        if *parent != 0 && !ids.contains(parent) {
            return Err("playlist.bin référence un parent absent.".to_string());
        }
    }
    for (id, _) in &parents {
        let mut current = *id;
        let mut visited = std::collections::HashSet::new();
        while current != 0 {
            if !visited.insert(current) {
                return Err("playlist.bin contient un cycle de parents.".to_string());
            }
            current = parents.iter().find(|(candidate, _)| candidate == &current).map(|(_, parent)| *parent).unwrap_or(0);
        }
    }
    Ok(())
}

fn is_uuid(bytes: &[u8]) -> bool {
    bytes.iter().enumerate().all(|(index, byte)| {
        let is_hex = byte.is_ascii_digit() || (b'a'..=b'f').contains(byte) || (b'A'..=b'F').contains(byte);
        matches!(index, 8 | 13 | 18 | 23) && *byte == b'-' || !matches!(index, 8 | 13 | 18 | 23) && is_hex
    })
}

fn workspace_root(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map_err(|e| format!("Failed to get app local data dir: {}", e))
        .map(|path| path.join(WORKSPACE_DIR_NAME))
}

fn workspace_temp_root(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map_err(|e| format!("Failed to get app local data dir: {}", e))
        .map(|path| path.join(TEMP_WORKSPACE_DIR_NAME))
}

fn ensure_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path)
        .map_err(|e| format!("Failed to create directory {}: {}", path.display(), e))
}

fn available_bytes(path: &Path) -> Result<u64, String> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        let path_bytes = path.as_os_str().as_bytes();
        let c_path = CString::new(path_bytes)
            .map_err(|_| format!("Invalid path for free-space check: {}", path.display()))?;
        let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();

        let result = unsafe { statvfs(c_path.as_ptr(), stats.as_mut_ptr()) };
        if result != 0 {
            return Err(format!(
                "Failed to read free space for {}: {}",
                path.display(),
                std::io::Error::last_os_error()
            ));
        }

        let stats = unsafe { stats.assume_init() };
        let fragment_size = if stats.f_frsize > 0 {
            stats.f_frsize as u64
        } else {
            stats.f_bsize as u64
        };

        return Ok(fragment_size.saturating_mul(stats.f_bavail as u64));
    }

    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;

        let wide_path = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>();
        let mut free_bytes_available = 0_u64;

        let result = unsafe {
            GetDiskFreeSpaceExW(
                wide_path.as_ptr(),
                &mut free_bytes_available,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };

        if result == 0 {
            return Err(format!(
                "Failed to read free space for {}: {}",
                path.display(),
                std::io::Error::last_os_error()
            ));
        }

        return Ok(free_bytes_available);
    }

    #[allow(unreachable_code)]
    Err(format!(
        "Free-space check is not supported on this platform for {}",
        path.display()
    ))
}

fn export_entries(workspace: &Path, asset_paths: Vec<String>) -> Result<Vec<CopyPlanEntry>, String> {
    let workspace = canonical_directory(workspace, "Workspace")?;
    let mut entries = Vec::new();

    if workspace.exists() {
        for entry in fs::read_dir(&workspace)
            .map_err(|e| format!("Failed to read workspace {}: {}", workspace.display(), e))?
        {
            let entry = entry.map_err(|e| format!("Failed to inspect workspace entry: {}", e))?;
            let path = entry.path();
            let metadata = entry
                .metadata()
                .map_err(|e| format!("Failed to read metadata for {}: {}", path.display(), e))?;

            if metadata.is_file() {
                let extension = path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .map(|ext| ext.to_ascii_lowercase());

                if extension.as_deref() == Some("cfg") {
                    entries.push(CopyPlanEntry {
                        relative: PathBuf::from(entry.file_name()),
                        source: path,
                        size: metadata.len(),
                    });
                }
            }
        }
    }

    let mut unique_assets = std::collections::BTreeSet::new();
    for asset_path in asset_paths {
        if asset_path.trim().is_empty() {
            continue;
        }

        unique_assets.insert(asset_path);
    }

    for asset_path in unique_assets {
        let source = ensure_path_within(&workspace, Path::new(&asset_path), "Asset")?;
        let metadata = source
            .metadata()
            .map_err(|e| format!("Failed to read metadata for {}: {}", source.display(), e))?;

        if !metadata.is_file() {
            continue;
        }

        let file_name = source
            .file_name()
            .ok_or_else(|| format!("Invalid asset path: {}", source.display()))?
            .to_os_string();
        let file_name = file_name
            .to_str()
            .ok_or_else(|| format!("Nom de fichier non UTF-8: {}", source.display()))?;
        safe_file_name(file_name)?;
        if metadata.len() > MAX_ASSET_BYTES {
            return Err(format!("Asset trop volumineux: {}", source.display()));
        }

        entries.push(CopyPlanEntry {
            relative: PathBuf::from(file_name),
            source,
            size: metadata.len(),
        });
    }

    let mut names = std::collections::HashSet::new();
    for entry in &entries {
        if !names.insert(entry.relative.clone()) {
            return Err(format!("Deux fichiers d'export portent le même nom: {}", entry.relative.display()));
        }
    }

    Ok(entries)
}

fn required_export_bytes(workspace: &Path, playlist_size: u64, asset_paths: Vec<String>) -> Result<u64, String> {
    playlist_size
        .checked_add(
            export_entries(workspace, asset_paths)?
                .iter()
                .try_fold(0_u64, |total, entry| total.checked_add(entry.size))
                .ok_or_else(|| "Taille d'export excessive.".to_string())?,
        )
        .ok_or_else(|| "Taille d'export excessive.".to_string())
}

fn directory_bytes(path: &Path) -> Result<u64, String> {
    let mut total = 0_u64;
    for entry in fs::read_dir(path).map_err(|e| format!("Impossible de lire {}: {}", path.display(), e))? {
        let entry = entry.map_err(|e| format!("Entrée illisible: {}", e))?;
        let entry_path = entry.path();
        let file_type = entry.file_type().map_err(|e| format!("Type illisible: {}", e))?;
        if file_type.is_symlink() {
            return Err(format!("Lien symbolique ou jonction interdit: {}", entry_path.display()));
        }
        let size = if file_type.is_dir() {
            directory_bytes(&entry_path)?
        } else if file_type.is_file() {
            entry.metadata().map_err(|e| format!("Métadonnées illisibles: {}", e))?.len()
        } else {
            0
        };
        total = total.checked_add(size).ok_or_else(|| "Taille de sauvegarde excessive.".to_string())?;
    }
    Ok(total)
}

fn manifest_path(destination: &Path) -> PathBuf {
    destination.join(MANIFEST_FILE_NAME)
}

fn read_manifest(destination: &Path) -> Result<Vec<String>, String> {
    let path = manifest_path(destination);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let data = fs::read(&path).map_err(|e| format!("Impossible de lire le manifeste Merlin: {}", e))?;
    let names: Vec<String> = serde_json::from_slice(&data)
        .map_err(|e| format!("Manifeste Merlin invalide: {}", e))?;
    for name in &names {
        safe_file_name(name)?;
    }
    Ok(names)
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or_else(|| format!("Chemin sans parent: {}", path.display()))?;
    ensure_dir(parent)?;
    let suffix = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let file_name = path.file_name().ok_or_else(|| format!("Chemin sans nom: {}", path.display()))?;
    let temporary = parent.join(format!(".{}.tmp-{}", file_name.to_string_lossy(), suffix));
    fs::write(&temporary, data).map_err(|e| format!("Écriture temporaire impossible: {}", e))?;
    let result = fs::File::open(&temporary)
        .and_then(|file| file.sync_all())
        .and_then(|_| fs::rename(&temporary, path))
        .or_else(|_| {
        if path.exists() {
            fs::remove_file(path)?;
        }
        fs::rename(&temporary, path)
    });
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|e| format!("Remplacement atomique impossible pour {}: {}", path.display(), e))
}

fn copy_directory_recursive(source: &Path, destination: &Path) -> Result<(), String> {
    ensure_dir(destination)?;
    for entry in fs::read_dir(source).map_err(|e| format!("Impossible de lire {}: {}", source.display(), e))? {
        let entry = entry.map_err(|e| format!("Entrée illisible: {}", e))?;
        let source_path = entry.path();
        if entry.file_type().map_err(|e| e.to_string())?.is_symlink() {
            return Err(format!("Lien symbolique ou jonction interdit: {}", source_path.display()));
        }
        let destination_path = destination.join(entry.file_name());
        if source_path.is_dir() {
            copy_directory_recursive(&source_path, &destination_path)?;
        } else if source_path.is_file() {
            fs::copy(&source_path, &destination_path)
                .map_err(|e| format!("Sauvegarde impossible pour {}: {}", source_path.display(), e))?;
        }
    }
    Ok(())
}

fn unique_sibling(destination: &Path, prefix: &str) -> Result<PathBuf, String> {
    let parent = destination.parent().ok_or_else(|| "Destination sans parent.".to_string())?;
    let name = destination.file_name().and_then(|name| name.to_str()).ok_or_else(|| "Destination non UTF-8.".to_string())?;
    let suffix = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    Ok(parent.join(format!(".{}-{}-{}", name, prefix, suffix)))
}

fn backup_directory(destination: &Path) -> Result<PathBuf, String> {
    let backup = unique_sibling(destination, "merlin-backup")?;
    copy_directory_recursive(destination, &backup)?;
    Ok(backup)
}

fn restore_directory(destination: &Path, backup: &Path) -> Result<(), String> {
    clear_path(destination)?;
    copy_directory_recursive(backup, destination)
}

fn export_recovery_journal_path(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map(|directory| directory.join(EXPORT_RECOVERY_JOURNAL_NAME))
        .map_err(|e| format!("Impossible de déterminer le dossier de reprise: {}", e))
}

fn recover_pending_export(app: &AppHandle) -> Result<(), String> {
    let journal_path = export_recovery_journal_path(app)?;
    if !journal_path.exists() {
        return Ok(());
    }

    let data = fs::read(&journal_path)
        .map_err(|e| format!("Journal de reprise illisible: {}", e))?;
    let journal: ExportRecoveryJournal = serde_json::from_slice(&data)
        .map_err(|e| format!("Journal de reprise invalide: {}", e))?;
    let destination = canonical_directory(Path::new(&journal.destination), "Destination de reprise")?;
    let backup = canonical_directory(Path::new(&journal.backup), "Sauvegarde de reprise")?;
    let staging = PathBuf::from(&journal.staging);
    let destination_parent = destination.parent().ok_or_else(|| "Destination sans parent.".to_string())?;
    if backup.parent() != Some(destination_parent) || staging.parent() != Some(destination_parent) {
        return Err("Journal de reprise hors du voisinage de la destination.".to_string());
    }
    if !backup.is_dir() {
        return Err("Sauvegarde de reprise absente.".to_string());
    }

    restore_directory(&destination, &backup)?;
    clear_path(&staging)?;
    fs::remove_file(&journal_path)
        .map_err(|e| format!("Impossible de supprimer le journal de reprise: {}", e))?;
    Ok(())
}

fn write_export_recovery_journal(app: &AppHandle, journal: &ExportRecoveryJournal) -> Result<PathBuf, String> {
    let path = export_recovery_journal_path(app)?;
    let data = serde_json::to_vec_pretty(journal)
        .map_err(|e| format!("Journal de reprise impossible à créer: {}", e))?;
    write_atomic(&path, &data)?;
    Ok(path)
}

fn destination_is_merlin(destination: &Path) -> Result<(), String> {
    let destination = canonical_directory(destination, "Destination")?;
    let playlist = destination.join("playlist.bin");
    if playlist.exists() {
        if fs::symlink_metadata(&playlist).map_err(|e| e.to_string())?.file_type().is_symlink() {
            return Err("playlist.bin ne doit pas être un lien symbolique ou une jonction.".to_string());
        }
        let data = fs::read(&playlist).map_err(|e| format!("Impossible de lire playlist.bin: {}", e))?;
        validate_playlist_bytes(&data)?;
    } else if dir_has_entries(&destination)? {
        return Err("La destination n'est pas une carte Merlin reconnue: playlist.bin absent.".to_string());
    }
    Ok(())
}

fn clear_path(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }

    if path.is_dir() {
        fs::remove_dir_all(path)
            .map_err(|e| format!("Failed to remove directory {}: {}", path.display(), e))
    } else {
        fs::remove_file(path)
            .map_err(|e| format!("Failed to remove file {}: {}", path.display(), e))
    }
}

fn dir_has_entries(path: &Path) -> Result<bool, String> {
    if !path.exists() || !path.is_dir() {
        return Ok(false);
    }

    let mut entries = fs::read_dir(path)
        .map_err(|e| format!("Failed to read directory {}: {}", path.display(), e))?;

    Ok(entries.next().is_some())
}

fn collect_files(root: &Path) -> Result<Vec<CopyPlanEntry>, String> {
    let mut entries = Vec::new();
    collect_files_recursive(root, root, &mut entries)?;
    Ok(entries)
}

fn collect_files_recursive(root: &Path, current: &Path, entries: &mut Vec<CopyPlanEntry>) -> Result<(), String> {
    let read_dir = match fs::read_dir(current) {
        Ok(read_dir) => read_dir,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            eprintln!("Skipping unreadable directory {}: {}", current.display(), error);
            return Ok(());
        }
        Err(error) => {
            return Err(format!("Failed to read directory {}: {}", current.display(), error));
        }
    };

    for entry in read_dir {
        let entry = entry.map_err(|e| format!("Failed to inspect directory entry: {}", e))?;
        let path = entry.path();
        if entry
            .file_type()
            .map_err(|e| format!("Failed to inspect file type {}: {}", path.display(), e))?
            .is_symlink()
        {
            return Err(format!("Les liens symboliques et jonctions sont interdits: {}", path.display()));
        }
        let metadata = entry
            .metadata()
            .map_err(|e| format!("Failed to read metadata for {}: {}", path.display(), e))?;

        if metadata.is_dir() {
            if should_skip_dir(&path) {
                continue;
            }

            collect_files_recursive(root, &path, entries)?;
            continue;
        }

        if metadata.is_file() {
            if !is_supported_import_file(&path) {
                continue;
            }

            let relative = path
                .strip_prefix(root)
                .map_err(|e| format!("Failed to compute relative path for {}: {}", path.display(), e))?
                .to_path_buf();
            let relative = normalize_image_relative_path(&relative);
            if relative.components().any(|component| !matches!(component, std::path::Component::Normal(_))) {
                return Err(format!("Chemin relatif interdit: {}", relative.display()));
            }
            for component in relative.components() {
                if let std::path::Component::Normal(name) = component {
                    safe_file_name(name.to_str().ok_or_else(|| format!("Nom non UTF-8: {}", path.display()))?)?;
                }
            }
            if metadata.len() > MAX_ASSET_BYTES {
                return Err(format!("Fichier importé trop volumineux: {}", path.display()));
            }

            entries.push(CopyPlanEntry {
                source: path,
                relative,
                size: metadata.len(),
            });
        }
    }

    Ok(())
}

fn emit_progress(app: &AppHandle, progress: &WorkspaceProgress) -> Result<(), String> {
    println!(
        "[progress][backend] emit phase={} files={}/{} bytes={}/{} current={}",
        progress.phase,
        progress.done_files,
        progress.total_files,
        progress.done_bytes,
        progress.total_bytes,
        progress.current_rel_path.as_deref().unwrap_or("(none)")
    );

    app.emit(WORKSPACE_PROGRESS_EVENT, progress.clone())
        .map_err(|e| format!("Failed to emit progress event: {}", e))
}

fn perform_import_workspace(app: AppHandle, source_dir: String) -> Result<WorkspaceTransferResult, String> {
    println!("[progress][backend] import worker started source={}", source_dir);
    let source_root = canonical_directory(Path::new(&source_dir), "Dossier source")?;

    let source_playlist = source_root.join("playlist.bin");
    if !source_playlist.exists() {
        return Err("The selected directory does not contain playlist.bin".to_string());
    }

    let workspace = workspace_root(&app)?;
    let temp_workspace = workspace_temp_root(&app)?;
    let app_local_dir = temp_workspace
        .parent()
        .ok_or_else(|| "Invalid workspace parent directory".to_string())?;

    ensure_dir(app_local_dir)?;
    clear_path(&temp_workspace)?;

    println!(
        "[progress][backend] import collecting files source={} temp={}",
        source_root.display(),
        temp_workspace.display()
    );
    let entries = collect_files(&source_root)?;
    let mut entries = entries;
    let mut relative_names = std::collections::HashSet::new();
    for entry in &entries {
        if !relative_names.insert(entry.relative.clone()) {
            return Err(format!("Deux fichiers importés produisent le même nom: {}", entry.relative.display()));
        }
    }

    if !entries.iter().any(|entry| entry.relative == PathBuf::from("playlist.bin")) {
        let metadata = source_playlist
            .metadata()
            .map_err(|e| format!("Failed to read metadata for {}: {}", source_playlist.display(), e))?;

        entries.push(CopyPlanEntry {
            source: source_playlist.clone(),
            relative: PathBuf::from("playlist.bin"),
            size: metadata.len(),
        });
    }

    println!(
        "[progress][backend] import collected files count={}",
        entries.len()
    );
    let (total_files, total_bytes) = copy_plan_to_dir(&app, "copy", &entries, &temp_workspace)?;

    clear_path(&workspace)?;
    fs::rename(&temp_workspace, &workspace)
        .map_err(|e| format!("Failed to finalize workspace: {}", e))?;

    let playlist_path = workspace.join("playlist.bin");

    if !playlist_path.exists() {
        return Err(format!(
            "Import completed without playlist.bin in workspace {}",
            workspace.display()
        ));
    }

    println!(
        "[progress][backend] import finalized root={} playlist={} total_files={} total_bytes={}",
        workspace.display(),
        playlist_path.display(),
        total_files,
        total_bytes
    );

    Ok(WorkspaceTransferResult {
        root: workspace.to_string_lossy().to_string(),
        playlist_path: playlist_path.to_string_lossy().to_string(),
        base_path: workspace.to_string_lossy().to_string(),
        total_files,
        total_bytes,
    })
}

fn perform_export_workspace(app: AppHandle, request: ExportWorkspaceRequest) -> Result<WorkspaceTransferResult, String> {
    recover_pending_export(&app)?;
    let workspace = workspace_root(&app)?;
    let destination_input = PathBuf::from(&request.destination_dir);
    ensure_dir(&destination_input)?;
    let destination = canonical_directory(&destination_input, "Destination d'export")?;
    destination_is_merlin(&destination)?;
    validate_playlist_bytes(&request.playlist_data)?;

    let required_bytes = required_export_bytes(&workspace, request.playlist_data.len() as u64, request.asset_paths.clone())?;
    let existing_destination_bytes = directory_bytes(&destination)?;
    let required_with_backup = required_bytes
        .checked_add(existing_destination_bytes)
        .ok_or_else(|| "Taille d'export et de sauvegarde excessive.".to_string())?;
    let available_before_cleanup = available_bytes(&destination)?;
    if available_before_cleanup < required_with_backup {
        return Err(format!(
            "Espace insuffisant pour l'export et la sauvegarde (requis: {} octets, disponible: {} octets).",
            required_with_backup,
            available_before_cleanup
        ));
    }

    let entries = export_entries(&workspace, request.asset_paths)?;
    let old_manifest = read_manifest(&destination)?;
    let staging = unique_sibling(&destination, "merlin-staging")?;
    ensure_dir(&staging)?;
    let staging_result = (|| -> Result<(), String> {
        copy_plan_to_dir(&app, "export", &entries, &staging)?;
        write_atomic(&staging.join("playlist.bin"), &request.playlist_data)?;
        let mut manifest = vec!["playlist.bin".to_string()];
        manifest.extend(entries.iter().map(|entry| entry.relative.to_string_lossy().to_string()));
        manifest.sort();
        manifest.dedup();
        write_atomic(
            &staging.join(MANIFEST_FILE_NAME),
            &serde_json::to_vec_pretty(&manifest).map_err(|e| format!("Manifeste impossible à créer: {}", e))?,
        )?;
        Ok(())
    })();
    if let Err(error) = staging_result {
        let _ = clear_path(&staging);
        return Err(error);
    }

    let backup = backup_directory(&destination)?;
    let journal = ExportRecoveryJournal {
        destination: destination.to_string_lossy().to_string(),
        backup: backup.to_string_lossy().to_string(),
        staging: staging.to_string_lossy().to_string(),
    };
    let journal_path = match write_export_recovery_journal(&app, &journal) {
        Ok(path) => path,
        Err(error) => {
            let _ = clear_path(&staging);
            let _ = clear_path(&backup);
            return Err(error);
        }
    };
    let new_manifest = read_manifest(&staging)?;
    let commit_result = (|| -> Result<(), String> {
        for old_name in &old_manifest {
            if !new_manifest.contains(old_name) && old_name != MANIFEST_FILE_NAME {
                let old_path = destination.join(old_name);
                if old_path.exists() {
                    clear_path(&old_path)?;
                }
            }
        }

        for name in &new_manifest {
            safe_file_name(name)?;
            let source = staging.join(name);
            let target = destination.join(name);
            if target.exists() && !old_manifest.contains(name) && name != "playlist.bin" && name != MANIFEST_FILE_NAME {
                return Err(format!("Le fichier existant n'est pas géré par Merlin: {}", target.display()));
            }
            fs::rename(&source, &target).or_else(|_| {
                if target.exists() {
                    fs::remove_file(&target)?;
                }
                fs::rename(&source, &target)
            }).map_err(|e| format!("Impossible d'installer {}: {}", name, e))?;
        }
        Ok(())
    })();

    if let Err(error) = commit_result {
        let restore_result = restore_directory(&destination, &backup);
        let _ = clear_path(&staging);
        let _ = fs::remove_file(&journal_path);
        return match restore_result {
            Ok(()) => Err(format!("Export annulé et sauvegarde restaurée: {}", error)),
            Err(restore_error) => Err(format!("Échec de l'export et de la restauration: {}; {}", error, restore_error)),
        };
    }

    let _ = clear_path(&staging);
    fs::remove_file(&journal_path)
        .map_err(|e| format!("Export terminé mais journal de reprise impossible à supprimer: {}", e))?;
    let total_files = new_manifest.len() as u64;
    let total_bytes = request.playlist_data.len() as u64 + entries.iter().map(|entry| entry.size).sum::<u64>();
    let playlist_path = destination.join("playlist.bin");

    Ok(WorkspaceTransferResult {
        root: destination.to_string_lossy().to_string(),
        playlist_path: playlist_path.to_string_lossy().to_string(),
        base_path: destination.to_string_lossy().to_string(),
        total_files,
        total_bytes,
    })
}

fn copy_file_with_progress(
    app: &AppHandle,
    phase: &str,
    source: &Path,
    destination: &Path,
    relative: &Path,
    total_files: u64,
    done_files: &mut u64,
    total_bytes: u64,
    done_bytes: &mut u64,
) -> Result<(), String> {
    if let Some(parent) = destination.parent() {
        ensure_dir(parent)?;
    }

    validate_workspace_copy(source, destination)?;

    let current_rel_path = Some(relative.to_string_lossy().to_string());

    if should_convert_image_to_jpg(source, destination) {
        let bytes_written = encode_image_as_jpg(source, destination, false)?;
        *done_bytes += bytes_written;
        *done_files += 1;

        emit_progress(
            app,
            &WorkspaceProgress {
                phase: phase.to_string(),
                total_files,
                done_files: *done_files,
                total_bytes,
                done_bytes: *done_bytes,
                current_rel_path,
            },
        )?;

        return Ok(());
    }

    let mut input = fs::File::open(source)
        .map_err(|e| format!("Failed to open source file {}: {}", source.display(), e))?;
    let mut output = fs::File::create(destination)
        .map_err(|e| format!("Failed to create destination file {}: {}", destination.display(), e))?;
    let mut buffer = vec![0_u8; 1024 * 1024];

    loop {
        let bytes_read = input
            .read(&mut buffer)
            .map_err(|e| format!("Failed while reading {}: {}", source.display(), e))?;

        if bytes_read == 0 {
            break;
        }

        output
            .write_all(&buffer[..bytes_read])
            .map_err(|e| format!("Failed while writing {}: {}", destination.display(), e))?;

        *done_bytes += bytes_read as u64;

        emit_progress(
            app,
            &WorkspaceProgress {
                phase: phase.to_string(),
                total_files,
                done_files: *done_files,
                total_bytes,
                done_bytes: *done_bytes,
                current_rel_path: current_rel_path.clone(),
            },
        )?;
    }

    *done_files += 1;

    emit_progress(
        app,
        &WorkspaceProgress {
            phase: phase.to_string(),
            total_files,
            done_files: *done_files,
            total_bytes,
            done_bytes: *done_bytes,
            current_rel_path,
        },
    )?;

    Ok(())
}

fn copy_plan_to_dir(app: &AppHandle, phase: &str, entries: &[CopyPlanEntry], destination_root: &Path) -> Result<(u64, u64), String> {
    let total_files = entries.len() as u64;
    let total_bytes = entries.iter().map(|entry| entry.size).sum::<u64>();
    let mut done_files = 0_u64;
    let mut done_bytes = 0_u64;

    println!(
        "[progress][backend] copy_plan phase={} total_files={} total_bytes={} destination={}",
        phase,
        total_files,
        total_bytes,
        destination_root.display()
    );

    emit_progress(
        app,
        &WorkspaceProgress {
            phase: "scan".to_string(),
            total_files,
            done_files,
            total_bytes,
            done_bytes,
            current_rel_path: None,
        },
    )?;

    for entry in entries {
        let destination = destination_root.join(&entry.relative);
        copy_file_with_progress(
            app,
            phase,
            &entry.source,
            &destination,
            &entry.relative,
            total_files,
            &mut done_files,
            total_bytes,
            &mut done_bytes,
        )?;
    }

    Ok((total_files, total_bytes))
}

/// Read a playlist bin file
#[tauri::command]
fn read_playlist_file(app: AppHandle, path: &str) -> Result<PlaylistFileResult, String> {
    let file_path = ensure_workspace_file(&app, path, Some("playlist.bin"))?;
    let data = fs::read(&file_path)
        .map_err(|e| format!("Failed to read file: {}", e))?;
    validate_playlist_bytes(&data)?;
    
    // Get the directory containing the playlist file as base path
    let base_path = file_path
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    
    Ok(PlaylistFileResult { data, base_path })
}

/// Return the subset of paths that do not exist on disk
#[tauri::command]
fn find_missing_paths(app: AppHandle, paths: Vec<String>) -> Vec<String> {
    let root = workspace_root(&app).ok();
    paths
        .into_iter()
        .filter(|path| root.as_ref().map(|root| ensure_path_within(root, Path::new(path), "Asset").is_err()).unwrap_or(true))
        .collect()
}

#[tauri::command]
fn get_workspace_status(app: AppHandle) -> Result<WorkspaceStatus, String> {
    recover_pending_export(&app)?;
    let root = workspace_root(&app)?;
    let temp_root = workspace_temp_root(&app)?;
    let exists = root.exists();
    let non_empty = dir_has_entries(&root)?;
    let playlist_path = root.join("playlist.bin");
    let temp_exists = temp_root.exists();
    let temp_non_empty = dir_has_entries(&temp_root)?;
    let playlist_path = if playlist_path.exists() {
        Some(playlist_path.to_string_lossy().to_string())
    } else {
        None
    };
    let can_reopen = playlist_path.is_some() && !temp_non_empty;

    Ok(WorkspaceStatus {
        root: root.to_string_lossy().to_string(),
        exists,
        non_empty,
        playlist_path,
        temp_exists,
        temp_non_empty,
        can_reopen,
    })
}

#[tauri::command]
fn reopen_workspace(app: AppHandle) -> Result<WorkspaceOpenResult, String> {
    recover_pending_export(&app)?;
    let root = workspace_root(&app)?;
    let playlist_path = root.join("playlist.bin");

    if !playlist_path.exists() {
        return Err("Workspace does not contain playlist.bin".to_string());
    }

    Ok(WorkspaceOpenResult {
        root: root.to_string_lossy().to_string(),
        playlist_path: playlist_path.to_string_lossy().to_string(),
        base_path: root.to_string_lossy().to_string(),
    })
}

#[tauri::command]
fn clear_workspace(app: AppHandle) -> Result<(), String> {
    let root = workspace_root(&app)?;
    clear_path(&root)
}

#[tauri::command]
fn scan_audio_import_directory(source_dir: String) -> Result<Vec<AudioImportCandidate>, String> {
    let root = PathBuf::from(&source_dir);

    if !root.exists() {
        return Err(format!("Source directory does not exist: {}", root.display()));
    }

    if !root.is_dir() {
        return Err(format!("Source path is not a directory: {}", root.display()));
    }

    let mut imports = Vec::new();

    for entry in sorted_dir_paths(&root)? {
        if !entry.is_file() || !is_mp3_file(&entry) {
            continue;
        }

        let (tag_title, image_data) = read_audio_metadata(&entry);
        let title = tag_title.unwrap_or_else(|| entry
            .file_stem()
            .and_then(|name| name.to_str())
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "Piste audio".to_string()));

        imports.push(AudioImportCandidate {
            source_path: entry.to_string_lossy().to_string(),
            title,
            image_source_path: None,
            image_data,
        });
    }

    collect_audio_album_imports(&root, &mut imports)?;

    Ok(imports)
}

#[tauri::command]
fn scan_audio_import_files(source_paths: Vec<String>) -> Result<Vec<AudioImportCandidate>, String> {
    source_paths
        .into_iter()
        .map(|source_path| {
            let path = PathBuf::from(&source_path);
            let metadata = fs::symlink_metadata(&path).map_err(|e| format!("Fichier audio inaccessible: {}", e))?;
            if metadata.file_type().is_symlink() || !metadata.is_file() || !is_mp3_file(&path) {
                return Err(format!("Le fichier audio n'est pas un MP3 valide: {}", path.display()));
            }
            if metadata.len() > MAX_ASSET_BYTES {
                return Err(format!("Le fichier audio est trop volumineux: {}", path.display()));
            }

            let (tag_title, image_data) = read_audio_metadata(&path);
            let title = tag_title.unwrap_or_else(|| {
                path.file_stem()
                    .and_then(|name| name.to_str())
                    .map(|name| name.trim().to_string())
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| "Piste audio".to_string())
            });

            Ok(AudioImportCandidate {
                source_path,
                title,
                image_source_path: None,
                image_data,
            })
        })
        .collect()
}

#[tauri::command]
fn copy_file_to_workspace(
    app: AppHandle,
    source_path: String,
    file_name: String,
    resize_image: bool,
) -> Result<String, String> {
    let root = workspace_root(&app)?;
    ensure_dir(&root)?;

    let source = PathBuf::from(&source_path);
    let source_metadata = fs::symlink_metadata(&source)
        .map_err(|e| format!("Source file inaccessible: {}", e))?;
    if source_metadata.file_type().is_symlink() || !source_metadata.is_file() {
        return Err(format!("La source doit être un fichier régulier: {}", source.display()));
    }
    if source_metadata.len() > MAX_ASSET_BYTES {
        return Err(format!("Source trop volumineuse: {}", source.display()));
    }
    if !source.exists() {
        return Err(format!("Source file does not exist: {}", source.display()));
    }

    safe_file_name(&file_name)?;
    let destination = root.join(file_name);
    if destination.exists() && fs::symlink_metadata(&destination).map_err(|e| e.to_string())?.file_type().is_symlink() {
        return Err("La destination est un lien symbolique ou une jonction.".to_string());
    }
    if let Some(parent) = destination.parent() {
        ensure_dir(parent)?;
    }

    copy_asset_to_path_with_options(&source, &destination, resize_image)?;

    Ok(destination.to_string_lossy().to_string())
}

#[tauri::command]
fn write_image_to_workspace(
    app: AppHandle,
    file_name: String,
    data: Vec<u8>,
    resize_image: bool,
) -> Result<String, String> {
    let root = workspace_root(&app)?;
    ensure_dir(&root)?;

    safe_file_name(&file_name)?;
    if data.len() as u64 > MAX_ASSET_BYTES {
        return Err("Image trop volumineuse.".to_string());
    }
    let destination = root.join(file_name);
    if destination.exists() && fs::symlink_metadata(&destination).map_err(|e| e.to_string())?.file_type().is_symlink() {
        return Err("La destination est un lien symbolique ou une jonction.".to_string());
    }
    if let Some(parent) = destination.parent() {
        ensure_dir(parent)?;
    }

    encode_image_data_as_jpg(&data, &destination, resize_image)?;
    Ok(destination.to_string_lossy().to_string())
}

#[tauri::command]
async fn import_workspace(app: AppHandle, source_dir: String) -> Result<WorkspaceTransferResult, String> {
    println!("[progress][backend] import requested source={}", source_dir);

    let result = tauri::async_runtime::spawn_blocking(move || perform_import_workspace(app, source_dir))
        .await
        .map_err(|e| format!("Import worker task failed: {}", e))?;

    if let Ok(ref value) = result {
        println!(
            "[progress][backend] import completed root={} playlist={}",
            value.root,
            value.playlist_path
        );
    }

    result
}

#[tauri::command]
fn get_export_capacity(app: AppHandle, request: ExportCapacityRequest) -> Result<ExportCapacity, String> {
    recover_pending_export(&app)?;
    let destination = PathBuf::from(&request.destination_dir);
    ensure_dir(&destination)?;
    let destination = canonical_directory(&destination, "Destination d'export")?;
    destination_is_merlin(&destination)?;

    let workspace = workspace_root(&app)?;
    let required_bytes = required_export_bytes(&workspace, request.playlist_size, request.asset_paths)?
        .checked_add(directory_bytes(&destination)?)
        .ok_or_else(|| "Taille d'export et de sauvegarde excessive.".to_string())?;
    let available_bytes = available_bytes(&destination)?;

    Ok(ExportCapacity {
        required_bytes,
        available_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir() -> PathBuf {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time before unix epoch")
            .as_nanos();
        std::env::temp_dir().join(format!("merlin-export-test-{}-{}", std::process::id(), suffix))
    }

    fn record(id: u16, parent_id: u16, item_type: u16, uuid: &str, title: &str) -> Vec<u8> {
        let mut bytes = vec![0_u8; 152];
        bytes[0..2].copy_from_slice(&id.to_le_bytes());
        bytes[2..4].copy_from_slice(&parent_id.to_le_bytes());
        bytes[10..12].copy_from_slice(&item_type.to_le_bytes());
        bytes[20] = uuid.len() as u8;
        bytes[21..21 + uuid.len()].copy_from_slice(uuid.as_bytes());
        bytes[85] = title.len() as u8;
        bytes[86..86 + title.len()].copy_from_slice(title.as_bytes());
        bytes
    }

    #[test]
    fn safe_file_names_reject_traversal_and_reserved_names() {
        assert!(safe_file_name("track.mp3").is_ok());
        assert!(safe_file_name("../track.mp3").is_err());
        assert!(safe_file_name("C:\\track.mp3").is_err());
        assert!(safe_file_name("CON").is_err());
    }

    #[test]
    fn image_dimensions_are_bounded_before_decode() {
        assert!(validate_image_dimensions(4096, 4096).is_ok());
        assert!(validate_image_dimensions(8193, 1).is_err());
        assert!(validate_image_dimensions(4096, 4097).is_err());
        assert!(validate_image_dimensions(0, 1).is_err());
    }

    #[test]
    fn playlist_validation_accepts_original_shape_and_rejects_cycles() {
        let root = record(1, 0, 1, "", "Root");
        let song = record(2, 1, 4, "123e4567-e89b-12d3-a456-426614174000", "Song");
        let mut valid = root.clone();
        valid.extend(song);
        assert!(validate_playlist_bytes(&valid).is_ok());

        let mut cycle = record(1, 0, 1, "", "Root");
        cycle.extend(record(2, 3, 2, "123e4567-e89b-12d3-a456-426614174001", "Folder"));
        cycle.extend(record(3, 2, 4, "123e4567-e89b-12d3-a456-426614174000", "Song"));
        assert!(validate_playlist_bytes(&cycle).is_err());
    }

    #[test]
    fn backup_restore_preserves_unknown_files() {
        let temp_dir = unique_temp_dir();
        fs::create_dir_all(&temp_dir).expect("create temp dir");

        fs::write(temp_dir.join("notes.txt"), b"keep me").expect("write note");
        let backup = backup_directory(&temp_dir).expect("create backup");
        fs::write(temp_dir.join("notes.txt"), b"changed").expect("change note");
        restore_directory(&temp_dir, &backup).expect("restore backup");
        assert_eq!(fs::read(temp_dir.join("notes.txt")).expect("read note"), b"keep me");

        fs::remove_dir_all(&temp_dir).expect("remove temp dir");
        fs::remove_dir_all(backup).expect("remove backup");
    }
}

#[tauri::command]
async fn export_workspace(app: AppHandle, request: ExportWorkspaceRequest) -> Result<WorkspaceTransferResult, String> {
    tauri::async_runtime::spawn_blocking(move || perform_export_workspace(app, request))
        .await
        .map_err(|e| format!("Export worker task failed: {}", e))?
}

#[tauri::command]
fn write_workspace_playlist(app: AppHandle, data: Vec<u8>) -> Result<String, String> {
    let root = workspace_root(&app)?;
    ensure_dir(&root)?;

    let playlist_path = root.join("playlist.bin");
    validate_playlist_bytes(&data)?;
    write_atomic(&playlist_path, &data)?;

    Ok(playlist_path.to_string_lossy().to_string())
}

/// Read an asset file (image or audio)
#[tauri::command]
fn read_asset_file(app: AppHandle, path: &str) -> Result<Vec<u8>, String> {
    let file_path = ensure_workspace_file(&app, path, None)?;
    let metadata = fs::metadata(&file_path).map_err(|e| format!("Failed to read asset metadata: {}", e))?;
    if metadata.len() > MAX_ASSET_BYTES {
        return Err("Asset trop volumineux.".to_string());
    }
    fs::read(&file_path)
        .map_err(|e| format!("Failed to read asset: {}", e))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())

        .invoke_handler(tauri::generate_handler![
            read_playlist_file,
            find_missing_paths,
            get_workspace_status,
            reopen_workspace,
            clear_workspace,
            scan_audio_import_directory,
            scan_audio_import_files,
            copy_file_to_workspace,
            write_image_to_workspace,
            import_workspace,
            export_workspace,
            get_export_capacity,
            write_workspace_playlist,
            read_asset_file
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
