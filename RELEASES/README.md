# AEGIS — livrables

**4.1.0 (2026-12-07)** : les installateurs sont construits et publiés **par la CI** dans la
pré-version GitHub `v4.1.0` (https://github.com/designservicelikasi-ops/adonai/releases), avec
`SHA256SUMS.txt`. Ce dossier local décrit ci-dessous les livrables **4.0.0** vérifiés à la main ;
il n'a pas été recopié pour la 4.1.0. Nouveautés : `CHANGELOG.md` § 4.1.0, preuves :
`docs/SPRINT1_REPORT.md`.

**AEGIS V1, Windows x64 (2026-12-08)** : `v1-windows/AEGIS-V1-windows-x64.zip`, dossier
portable compilé sur le Mac (branche `aegis-v1`, commit 07a1c0e) : `AEGIS.exe`, `aegisd.exe`,
`WebView2Loader.dll`, connecteur 1.34, `LISEZMOI.txt`. Moteur testé sous Wine ; interface jamais
ouverte sur un vrai Windows. Installateurs `.exe` NSIS et `.msi` de la même branche (commit
f23755d) construits et testés par la CI 48144950854 : `v1-windows/installateurs-ci/` (voir
`TEST_REPORT.md`).

## 4.0.0

Ce dossier ne contient **que des fichiers réellement produits et vérifiés**. Les mêmes
fichiers sont publiés dans la version GitHub `v4.0.0` (pré-version, DÉMO uniquement : le
connecteur a tourné dans un vrai terminal MT5 sur Mac sous Wine, compte démo, mais aucun ordre
n'a encore été passé chez un broker). Empreintes : `SHA256SUMS.txt`.

4.0.0 est la version finale de la directive « AEGIS VERSION FINALE » : Strategy Studio (V1 BASE
à V6 ADAPTIVE, stratégies personnelles, Quick Lab, lancements manuels FORWARD / DÉMO / RÉEL,
états de signal), objectifs journalier / hebdomadaire / mensuel, profils et historique des
réglages, AI Assistant, thèmes AEGIS AURORA et OBSIDIAN (voir
`release-notes/RELEASE_NOTES_4.0.0.md`, `release-notes/CHANGELOG.md` et
`documentation/STRATEGY_STUDIO.md`). Les livrables 3.0.2 sont conservés dans `archive-3.0.2/`.

| Dossier | Contenu | Produit par | Vérification |
|---|---|---|---|
| `windows/` | installateurs AEGIS Desktop 4.0.0 (`.exe` NSIS, `.msi` en-US et fr-FR) | CI GitHub 47696398136 (étiquette `v4.0.0`), runner Windows | installation silencieuse de chacun, moteur installé lancé, désinstallation avec fichiers retirés (CI) ; sommes SHA-256 de la CI revérifiées après téléchargement |
| `linux/` | AppImage, `.deb`, `.rpm` | CI GitHub 47696398136, runner Ubuntu 22.04 | `.deb` installé puis retiré ; `.rpm` installé, moteur lancé et retiré dans un conteneur Fedora 40 ; AppImage extraite, moteur lancé (CI) ; sommes revérifiées |
| `macos/` | `AEGIS-4.0.0-macos-arm64.zip` (`AEGIS.app`), `AEGIS_4.0.0_aarch64.dmg` | machine de développement (Apple Silicon) | dmg vérifié (`hdiutil verify` : VALID) ; moteur embarqué démarré avec le simulateur : version 4.0.0, `/health` → ok, V1 à V6 présentes ; non signé (clic droit → Ouvrir) |
| `server/windows/`, `server/linux/` | moteur `aegisd` seul (service) + configuration d'exemple | CI GitHub 47696398136 | démarré avec le simulateur : `/health` → ok, version 4.0.0 (CI) |
| `server/macos/` | moteur `aegisd` 4.0.0 + configuration d'exemple | machine de développement | identique octet par octet au moteur embarqué de `AEGIS.app` |
| `connector/` | connecteur MQL5 **1.31** (`.mq5`, `.mqh`) et `.ex5` compilés — inchangé depuis 3.0.2 | `.ex5` par MetaEditor 6368 (MT5 sous Wine, Mac) | sources identiques à `mt5/` ; compilés aussi par la CI 47696398136 (job `mql5` réussi) ; `AegisSelfTest` ALL PASSED et connecteur connecté au moteur dans un **vrai terminal, compte démo** (3.0.2) ; jamais essayé sous Windows |
| `documentation/` | README, architecture, décisions, limites, rapport de tests, état du projet, guides (dont `STRATEGY_STUDIO.md`) ; rapport PDF de l'essai DÉMO sur Mac (3.0.2) | — | — |
| `release-notes/` | `RELEASE_NOTES_4.0.0.md`, `CHANGELOG.md` | — | — |
| `archive-3.0.2/`, `archive-3.0.1/`, `archive-3.0.0/`, `archive-0.3.0/`, `archive-0.2.0/` | livrables des versions précédentes, conservés tels quels | — | — |

Tests de la CI 47696398136 : 382 réussis, 0 échec sous Linux et sous Windows (le test macOS est
refusé par GitHub pour ce compte : « cancelled »).

AEGIS ne promet aucune rentabilité ; aucune stratégie ni aucun modèle n'a été validé sur des
données de marché réelles. Le trading réel est désactivé par défaut.
