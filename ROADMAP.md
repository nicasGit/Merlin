# Feuille de route proposée

## Phase 0 — sécurisation avant évolution

- [ ] Rester sur `develop` et ajouter une CI sans publication automatique vers `main`.
- [ ] Remplacer les commandes Tauri génériques par une API de workspace à chemins relatifs validés.
- [ ] Ajouter limites de taille, de dimensions, de profondeur, de nombre d’items et de mémoire.
- [ ] Rejeter cycles, doublons, parents absents, types inconnus et UTF-8 invalide dans `playlist.bin`.
- [ ] Rendre export et nettoyage atomiques, avec manifeste Merlin et sauvegarde explicite.
- [ ] Réduire les capabilities et définir une CSP stricte.

## Phase 1 — compatibilité Merlin

- [ ] Constituer des fixtures réelles : playlist vide, playlist officielle, favoris, accents, titres proches des limites, carte SD pleine.
- [ ] Tester import/export sans perte : enregistrements, ordre, UUID, timestamps, images, MP3 et `.cfg`.
- [ ] Documenter les limites exactes du format et ajouter des tests TypeScript/Rust reproductibles.
- [ ] Tester macOS Intel/ARM64 et Windows sur volumes amovibles, chemins Unicode et erreurs de retrait.

## Phase 2 — dépendances et packaging

- [ ] Installer une toolchain Rust et automatiser `cargo test`, `cargo clippy`, `cargo audit` et `cargo deny`.
- [ ] Planifier la mise à niveau Angular depuis 17.3.x en évaluant les avis `npm audit` et la compatibilité Tauri 2.
- [ ] Figer les builds (`npm ci`, lockfiles, versions de toolchain), produire des artefacts reproductibles et générer une SBOM.
- [ ] Windows : bundle portable signé Authenticode, vérification sur Windows propre.
- [ ] macOS : bundles Intel/ARM64 ou universel, signature Developer ID, notarisation et vérification Gatekeeper.

## Phase 3 — produit français hors ligne

- [ ] Renommer produit, identifiant et textes de distribution en Merlin, tout en conservant les attributions originales.
- [ ] Finaliser l’interface française, les messages d’erreur et les confirmations de sauvegarde.
- [ ] Séparer clairement le script Radio France optionnel du produit ; ne jamais le charger depuis l’application.
- [ ] Ajouter sauvegarde/restauration de projet et aperçu des changements avant export.

## État après V0.2

Réalisé : bornage des chemins, rejet des liens et jonctions, export staging/sauvegarde/manifeste, validation renforcée de `playlist.bin`, CSP restrictive, permissions minimales et tests automatisés ajoutés.

À faire avant distribution : bornage des dimensions d’image, exécution Rust dans CI, fixtures sur répertoires temporaires, migration contrôlée des dépendances npm et packaging signé Windows/macOS.

## Critères de mise à disposition

Une version candidate doit être sans réseau au runtime, passer les tests de fixtures, ne disposer que des permissions nécessaires, ne jamais supprimer silencieusement un fichier utilisateur, et être signée/validée sur Windows et macOS Intel/ARM64. Toute publication vers `main` nécessite une validation explicite.
## État après V0.3

Priorité révisée : valider d’abord `Merlin.app` sur macOS Sequoia 15, en versions
Intel et Apple Silicon, avec accès contrôlé à des volumes amovibles. Windows reste
secondaire jusqu’à la validation complète de la chaîne macOS.

Réalisé dans le code : bornage des dimensions d’image avant décodage, calcul de capacité incluant la sauvegarde, écriture temporaire synchronisée, journal de reprise après interruption, et limites de noms compatibles avec FAT32/exFAT.

Réalisé dans la chaîne : workflow de validation Angular/Rust/Tauri et workflow de compilation Windows x64, macOS Intel et macOS ARM64. Les artefacts attendus sont `Merlin-Windows-x64-portable.zip`, `Merlin-macOS-Intel.zip`, `Merlin-macOS-ARM64.zip` et `SHA256SUMS.txt`, déposés dans GitHub Actions sans release publique.

À valider : exécuter la CI, vérifier les artefacts sur des environnements propres, tester l’interruption réelle d’un export, tester des cartes FAT32/exFAT, puis signer/notariser les distributions avant toute publication. WebView2 doit être présent sur Windows ; le mode `skip` n’installe ni ne télécharge le runtime.
