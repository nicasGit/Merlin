# Architecture actuelle

État analysé le 10 décembre 2026, sur la branche `develop`, à partir du dépôt forké de `IArchi/Merlin-jailbreak`.

## Vue d’ensemble

```text
Angular 17 / TypeScript
  composants UI + PlaylistService + FileService
              │ invoke / events
Tauri 2
  dialog plugin + minimal capability
              │ commandes Rust
Rust
  import/export, images, ID3, espace de travail local
              │
Carte SD ou dossier utilisateur
  playlist.bin + *.mp3 + *.jpg + *.cfg
```

Le frontend est embarqué dans le bundle Tauri (`dist/merlinjailbreak/browser`). Le backend conserve un espace de travail dans le répertoire local de données de l’application, sous `import` et `import.tmp`.

## Frontend

- [src/app/services/playlist.service.ts](./src/app/services/playlist.service.ts) représente les enregistrements à plat, construit l’arbre, gère l’édition et sérialise le binaire.
- [src/app/services/file.service.ts](./src/app/services/file.service.ts) orchestre les sélecteurs de fichiers, les commandes Tauri, les avertissements d’espace et la reprise après interruption.
- Les composants `sidebar`, `tree-node`, `editor-panel`, `thumbnail-editor` et `audio-player` présentent et éditent l’état réactif Angular.
- Les métadonnées ID3 et les images incorporées sont lues côté Rust lors de l’import MP3.

## Backend Rust

[src-tauri/src/lib.rs](./src-tauri/src/lib.rs) expose notamment :

- `read_playlist_file`, `write_workspace_playlist` ;
- `import_workspace`, `export_workspace`, `get_export_capacity` ;
- `read_asset_file`, `copy_file_to_workspace`, `write_image_to_workspace` ;
- scan MP3/dossiers, recherche de chemins absents et reprise du workspace.

L’import copie les extensions acceptées vers `import.tmp`, puis remplace l’ancien workspace par renommage. L’export écrit d’abord `playlist.bin`, supprime à la racine de destination les anciens fichiers portant certaines extensions, puis copie les assets. Cette séquence n’est pas encore atomique pour la carte SD.

## Format `playlist.bin`

Chaque enregistrement fait 152 octets : 20 octets d’entête little-endian, puis un champ UUID de 1 octet de longueur + 64 octets réservés, puis un titre de 1 octet de longueur + 66 octets réservés.

Les champs d’entête sont `id`, `parent_id`, `order`, `nb_children`, `fav_order`, `type`, `limit_time` et `add_time`. Le frontend exige une taille multiple de 152, vérifie les longueurs UUID/titre, reconstruit les parents et réordonne les enfants. À l’export, les IDs sont remappés et les titres sont limités en UTF-8.

## V0.2 — sécurité du moteur

Les chemins de workspace sont maintenant normalisés et bornés à la racine applicative. Les traversals, chemins absolus non autorisés, liens symboliques et jonctions sont refusés. Les commandes génériques d’écriture de chemin ne sont plus enregistrées par Tauri.

L’export valide la destination et `playlist.bin`, prépare un staging sur le même volume, crée une sauvegarde complète dans un dossier frère et installe uniquement les fichiers listés par `.merlin-manifest.json`. Les fichiers inconnus sont conservés et une restauration est tentée après échec.

Le frontend et le backend vérifient maintenant l’UTF-8, les UUID, les types connus, la racine, les IDs, les parents et les cycles sans modifier le format propriétaire Merlin.

## Réseau et distribution

Le cœur Angular/Rust n’utilise pas HTTP, WebSocket, DNS, processus externes ou shell. `devUrl` (`http://localhost:1420`) sert uniquement au développement. En revanche [radio-france-downloader.js](./radio-france-downloader.js) charge JSZip depuis cdnjs et récupère des données depuis Radio France ; il doit rester documenté comme outil séparé, non inclus dans l’application hors ligne.

Tauri fournit des bundles Windows et macOS. Le fichier de configuration vise toutes les cibles, mais ne définit pas encore de pipeline reproductible, de signature Windows, de notarisation macOS, ni de matrice explicite `x86_64` / `aarch64`.
## V0.3 — validation technique et distribution

La priorité de test V0.3 est macOS Sequoia 15. Les builds natifs macOS Intel et
Apple Silicon produisent chacun une archive contenant `Merlin.app`; le workflow
vérifie le bundle, l’architecture native, `LSMinimumSystemVersion` et un démarrage
réel de l’application sur le runner macOS. Windows reste une cible secondaire.

Les images sont inspectées pour leurs dimensions et leur nombre de pixels avant tout décodage. Les noms de fichiers sont limités à 255 octets et les écritures temporaires sont synchronisées avant renommage, ce qui reste compatible avec les contraintes usuelles FAT32/exFAT. L’export refuse une capacité insuffisante en comptant la sortie et la sauvegarde.

Les workflows [validate.yml](./.github/workflows/validate.yml) et [build.yml](./.github/workflows/build.yml) sont déclenchables sur `develop` et n’ouvrent aucune release publique. Ils utilisent `npm ci`, un toolchain Rust 1.82.0, des actions GitHub référencées par SHA, et publient uniquement des artefacts temporaires : exécutable Windows portable, archives macOS et `SHA256SUMS.txt`.

Le portable Windows est construit sans installateur et utilise le mode WebView2 `skip` : Windows 10/11 doit donc déjà fournir le runtime WebView2. Un runtime fixe embarqué reste une option future, avec un surcoût d’environ 180 Mo. Les applications macOS sont produites non signées dans cette phase ; une signature Developer ID et une notarisation sont nécessaires avant distribution publique.
