# Audit de sécurité et de compatibilité

Audit et corrections V0.2 réalisés le 10 décembre 2026 sur `develop`. Le code fonctionnel de l’interface n’a pas été refondu ; le moteur de fichiers a été sécurisé.

## Synthèse

| Domaine | État | Priorité |
|---|---|---:|
| Réseau du cœur de l’application | Aucun flux runtime identifié | Faible |
| Permissions Tauri | Permissions FS/opener retirées, dialogue réduit | Traité |
| Validation des chemins | Workspace canonique, noms contrôlés, liens refusés | Traité |
| Suppression à l’export | Manifest, staging, sauvegarde et restauration | Traité avec limite |
| `playlist.bin` | Validation frontend/backend et tests ajoutés | Traité |
| Dépendances npm | Avis encore présents, migration majeure à planifier | Non résolu |
| Dépendances Rust | `cargo` absent, audit de lockfile non exécuté | Bloqué |

## Constats détaillés

### A1 — accès disque hors périmètre (critique)

`read_playlist_file`, `read_asset_file`, `write_playlist_file` et `write_asset_file` utilisent directement les chemins fournis par le frontend ([lib.rs](./src-tauri/src/lib.rs):928, [lib.rs](./src-tauri/src/lib.rs):1202, [lib.rs](./src-tauri/src/lib.rs):1225). Le frontend de confiance réduit le risque, mais une commande Tauri exposée ne devrait pas pouvoir lire ou écraser un chemin arbitraire.

Correction proposée : supprimer ces commandes génériques ou les remplacer par des handles de workspace et des chemins relatifs validés. Utiliser `canonicalize`, vérifier l’ancêtre attendu, refuser les liens symboliques et imposer les extensions/taille maximales.

### A2 — traversal via `file_name` (critique)

`copy_file_to_workspace` et `write_image_to_workspace` font `root.join(file_name)` sans refuser `..`, séparateurs ou chemins absolus ([lib.rs](./src-tauri/src/lib.rs):1073 et :1097). Une entrée malveillante peut sortir du workspace.

Correction proposée : accepter seulement un basename généré depuis l’UUID, ou valider un chemin relatif sans composant parent après canonicalisation.

### A3 — effacement de fichiers existants (élevé)

L’export supprime à la racine de la destination tout fichier nommé `playlist.bin` ou portant les extensions MP3/image/CFG ([lib.rs](./src-tauri/src/lib.rs):517, :564). Une carte SD sélectionnée directement peut donc perdre des fichiers légitimes. La confirmation existe côté UI mais la sauvegarde et l’atomicité ne sont pas garanties.

Correction proposée : exporter dans un dossier temporaire, créer une sauvegarde horodatée ou demander une confirmation par fichier, puis remplacer uniquement un manifeste précédemment créé par Merlin.

### A4 — sortie partielle et TOCTOU (élevé)

`playlist.bin` est écrit avant les assets ([lib.rs](./src-tauri/src/lib.rs):777), et les contrôles d’espace, métadonnées puis copies peuvent changer entre deux opérations. Une erreur laisse une carte SD partiellement mise à jour.

Correction proposée : staging sur le même volume, flush/fsync, validation finale, puis renommage ; revalider les tailles et les liens juste avant chaque copie.

### A5 — validation insuffisante du binaire (élevé)

Le parseur vérifie la taille, les longueurs et les parents, mais pas une limite globale de nombre d’items, les cycles, les types inconnus, les UUID valides ou les champs réservés. Les doublons et parents manquants deviennent seulement des avertissements ([playlist.service.ts](./src/app/services/playlist.service.ts):168). Les valeurs numériques exportées peuvent aussi être tronquées par les setters `Uint16/Uint32` ([playlist.service.ts](./src/app/services/playlist.service.ts):265).

Correction proposée : parser avec limites de taille/nombre, UTF-8 strict, validation des invariants, rejet des cycles/IDs hors plage et contrôle explicite avant sérialisation.

### A6 — CSP désactivée et permissions larges (moyen à élevé)

`"csp": null` est configuré dans [tauri.conf.json](./src-tauri/tauri.conf.json), et la capability autorise `core:default`, `opener:default`, `dialog:default`, `fs:default` ainsi que lecture/écriture texte ([default.json](./src-tauri/capabilities/default.json)). Cela élargit l’impact d’une injection frontend ou d’une dépendance compromise.

Correction proposée : définir une CSP stricte sans `unsafe-eval`, retirer les permissions inutilisées et remplacer les defaults par des permissions minimales et explicitement listées.

### A7 — ressources non bornées (moyen)

Les fichiers image, ID3 et réponses binaires sont chargés en mémoire sans limite explicite ([lib.rs](./src-tauri/src/lib.rs):112, :232). Un fichier local hostile peut provoquer une consommation mémoire excessive.

Correction proposée : plafonner taille MP3/image/playlist, dimensions image et nombre d’entrées ; refuser les dépassements avant décodage.

### A8 — dépendances (élevé)

`npm audit --omit=dev --audit-level=moderate --json` a signalé 8 vulnérabilités transitives/directes dans Angular 17.3.x : 4 high et 4 moderate, avec corrections proposées par npm nécessitant des versions majeures plus récentes. Ne pas appliquer automatiquement une migration majeure : définir d’abord une fenêtre Angular/Tauri compatible, puis régénérer et tester le lockfile.

`cargo` n’est pas installé dans l’environnement d’audit ; `cargo test` et `cargo audit` n’ont donc pas pu être exécutés. L’analyse Rust des versions du lockfile est à compléter avec `cargo audit` et `cargo deny` dans CI.

## Compatibilité et compilation

- Windows portable : Tauri sait produire un `.exe` et un bundle ; il faut ajouter une cible dédiée, tester les chemins Unicode et amovibles, puis signer l’exécutable. Le mode portable doit éviter tout installateur et documenter le répertoire de données local.
- macOS Intel/ARM64 : produire séparément `x86_64-apple-darwin` et `aarch64-apple-darwin`, puis un bundle universel si souhaité. La signature Developer ID et la notarisation sont indispensables pour une distribution fiable ; le dépôt ne les configure pas encore.
- Les ressources et l’icône existent déjà (`icon.ico`, `icon.icns`), mais les métadonnées produit sont encore `merlinjailbreak` et les versions frontend/Tauri divergent.

## Complément V0.2 — corrections et risques résiduels

- Les accès fichiers sont bornés au workspace ; les basenames, liens symboliques/jonctions et tailles sont vérifiés.
- L’export passe par staging, sauvegarde complète, manifeste des fichiers gérés et restauration sur erreur. Les fichiers inconnus ne sont pas supprimés.
- La CSP est explicite et les plugins FS/opener ainsi que leurs permissions ont été retirés.
- Les validations binaires et tests de round-trip/corruption ont été ajoutés côté frontend et Rust.
- `npm audit fix --force` n’a pas été utilisé. L’arbre complet conserve des avis, dont certains nécessitent Angular/CLI 22.
- Les dimensions d’image, les tests Rust/CI et les tests de packaging Windows/macOS restent à réaliser.

## Verdict

La base est exploitable pour un prototype hors ligne, mais la distribution ne doit pas être publiée avant de traiter A1–A5, de réduire A6, et de compléter l’audit Rust. L’intégrité de `playlist.bin` et la non-destruction des cartes SD sont les critères de sortie prioritaires.
## Complément V0.3 — validation technique

La première plateforme de validation est macOS Sequoia 15. Les artefacts macOS
ne sont pas considérés distribuables tant qu’ils n’ont pas été testés sur Sequoia
Intel et Apple Silicon et qu’ils ne sont pas signés Developer ID puis notarizés.
Le workflow ne désactive pas Gatekeeper et ne supprime pas l’attribut de quarantaine.

- Les dimensions sont contrôlées avant décodage (`8192 × 8192` par axe et `16 777 216` pixels maximum). La taille binaire reste plafonnée à 512 MiB ; les données ID3 incorporant une image passent par le même contrôle.
- L’espace requis inclut les fichiers à exporter et la copie complète de la destination nécessaire à la restauration. Les liens symboliques/jonctions font échouer le calcul plutôt que d’être suivis.
- Un journal de reprise est écrit avant la première modification de la destination. Au prochain démarrage, la destination est restaurée depuis la sauvegarde si le journal est encore présent. Les sauvegardes ne sont pas supprimées automatiquement.
- Le staging est créé comme voisin de la destination : le renommage reste sur le même volume et convient aux cartes FAT32/exFAT. Les tailles d’assets et les noms sont bornés ; les limites FAT32 de fichier sont donc respectées par conception.
- La configuration Windows choisit WebView2 `skip` pour éviter tout téléchargement au premier lancement. Le runtime WebView2 est un prérequis Windows 10/11 ; un runtime fixe embarqué n’est pas inclus dans V0.3.
- Les actions GitHub sont épinglées sur des SHA complets et les workflows n’ont que `contents: read`. Les artefacts sont conservés temporairement dans Actions, sans création de release.

## Risques résiduels V0.3

Les tests Rust et les compilations Tauri n’ont pas été exécutés localement car Rust/Cargo n’est pas installé dans l’environnement courant. La CI doit donc être exécutée et examinée avant de considérer la matrice multiplateforme validée. La sauvegarde complète consomme temporairement un espace supplémentaire égal à la taille de la destination. La signature Authenticode, la signature Developer ID et la notarisation macOS restent à fournir par une chaîne de publication contrôlée.
