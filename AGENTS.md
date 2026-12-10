# Merlin — consignes pour les agents

## Périmètre

Merlin est une application de bureau Tauri 2, avec une interface Angular 17 et un backend Rust. Elle manipule des dossiers de carte SD contenant `playlist.bin`, des images JPEG et des fichiers MP3. Le fonctionnement cible est local et hors ligne.

## Règles de travail

- Travailler exclusivement sur la branche `develop`. Ne jamais publier ni fusionner vers `main` sans validation explicite.
- Ne pas modifier le format Merlin ou le code fonctionnel sans test de compatibilité sur une carte SD de référence.
- Préserver les mentions de Bayard / Radio France, d’IArchi, de Djokeur et des autres auteurs. Le dépôt est sous Apache-2.0 : conserver [LICENSE](./LICENSE) et les notices d’attribution.
- Ne pas ajouter de service réseau, de télémétrie ou de mise à jour automatique. Toute fonctionnalité en ligne doit rester séparée et explicitement opt-in.
- Pour toute opération sur un chemin fourni par l’interface, vérifier le chemin canonique, le type de fichier, la destination autorisée et les liens symboliques avant lecture, copie, écriture ou suppression.
- Les exports doivent être atomiques, réversibles autant que possible, et ne doivent jamais effacer un fichier qui n’a pas été produit par Merlin sans confirmation explicite et sauvegarde.

## Validation minimale

Après une modification :

1. `npm ci` puis `npm run build` pour l’interface.
2. `cargo test --manifest-path src-tauri/Cargo.toml` et `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`.
3. Vérifier une importation et un export avec `playlist.bin` réel, puis comparer taille, enregistrements et fichiers avec la source.
4. Vérifier les artefacts Windows portables et macOS Intel/Apple Silicon dans un environnement propre.

## Zones sensibles

- [src-tauri/src/lib.rs](./src-tauri/src/lib.rs) : accès disque, import/export, commandes Tauri.
- [src/app/services/playlist.service.ts](./src/app/services/playlist.service.ts) : format binaire et réorganisation des IDs.
- [src-tauri/capabilities/default.json](./src-tauri/capabilities/default.json) : permissions de la fenêtre.
- [radio-france-downloader.js](./radio-france-downloader.js) : script externe et réseau, hors du cœur hors ligne.

Voir [AUDIT.md](./AUDIT.md), [ARCHITECTURE.md](./ARCHITECTURE.md) et [ROADMAP.md](./ROADMAP.md) avant toute évolution.
