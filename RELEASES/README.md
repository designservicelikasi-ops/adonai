# AEGIS 3.0.1 — livrables

Ce dossier ne contient **que des fichiers réellement produits et vérifiés**. Les mêmes
fichiers sont publiés dans la version GitHub `v3.0.1` (pré-version : le connecteur n'a pas
encore été essayé dans un vrai terminal MT5). Empreintes : `SHA256SUMS.txt`.

3.0.1 corrige le gardien de protection (une seule réinstallation de stop en cours par position,
voir `release-notes/CHANGELOG.md`). Les livrables 3.0.0 sont conservés dans `archive-3.0.0/`.

| Dossier | Contenu | Produit par | Vérification |
|---|---|---|---|
| `windows/` | installateurs AEGIS Desktop 3.0.1 (`.exe` NSIS, `.msi` en-US et fr-FR) | CI GitHub 47086498732, runner Windows | installation silencieuse de chacun, moteur installé lancé, désinstallation avec fichiers retirés (CI) |
| `linux/` | AppImage, `.deb`, `.rpm` | CI GitHub 47086498732, runner Ubuntu 22.04 | `.deb` installé puis retiré ; `.rpm` installé, moteur lancé et retiré dans un conteneur Fedora 40 ; AppImage extraite, moteur lancé (CI) |
| `macos/` | `AEGIS-3.0.1-macos-arm64.zip` (`AEGIS.app`), `AEGIS_3.0.1_aarch64.dmg` | machine de développement (Apple Silicon) | dmg vérifié (`hdiutil verify`) ; moteur embarqué démarré avec le simulateur : `/health` → ok, version 3.0.1 ; non signé |
| `server/windows/`, `server/linux/` | moteur `aegisd` seul (service) + configuration d'exemple | CI GitHub | démarré avec le simulateur : `/health` → ok, version 3.0.1 (CI) |
| `server/macos/` | moteur `aegisd` 3.0.1 + configuration d'exemple | machine de développement | identique au moteur embarqué de `AEGIS.app` |
| `connector/` | connecteur MQL5 1.30 (`.mq5`, `.mqh`) et `.ex5` compilés | sources ; `.ex5` par MetaEditor dans la CI | 0 erreur, 0 avertissement ; **jamais exécuté dans un terminal** |
| `documentation/` | README, architecture, limites, rapport de tests, état du projet, guides | — | — |
| `release-notes/` | `CHANGELOG.md` | — | — |
| `archive-3.0.0/`, `archive-0.3.0/`, `archive-0.2.0/` | livrables des versions précédentes, conservés tels quels | — | — |

AEGIS ne promet aucune rentabilité ; aucune stratégie ni aucun modèle n'a été validé sur des
données de marché réelles. LIVE AUTO est désactivé par défaut.
