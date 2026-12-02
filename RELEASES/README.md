# AEGIS 3.0.0 — livrables

Ce dossier ne contient **que des fichiers réellement produits et vérifiés**. Les mêmes
fichiers sont publiés dans la version GitHub `v3.0.0` (pré-version : le connecteur n'a pas
encore été essayé dans un vrai terminal MT5). Empreintes : `SHA256SUMS.txt`.

| Dossier | Contenu | Produit par | Vérification |
|---|---|---|---|
| `windows/` | installateurs AEGIS Desktop 3.0.0 (`.exe` NSIS, `.msi`) | CI GitHub, runner Windows | installation silencieuse, présence du moteur, désinstallation (CI) |
| `linux/` | AppImage, `.deb`, `.rpm` | CI GitHub, runner Ubuntu 22.04 | installation et désinstallation du `.deb` (CI) |
| `macos/` | `AEGIS-3.0.0-macos-arm64.zip` (`AEGIS.app`), `AEGIS_3.0.0_aarch64.dmg` | machine de développement (Apple Silicon) | zip et dmg contrôlés ; moteur embarqué démarré : version 3.0.0, ticks traités, 13 sources d'actualités ; non signé |
| `server/windows/`, `server/linux/` | moteur `aegisd` seul (service) | CI GitHub | test de fumée de la CI |
| `server/macos/` | moteur `aegisd` 3.0.0 + configuration d'exemple | machine de développement | lancé avec le simulateur |
| `connector/` | connecteur MQL5 1.30 (`.mq5`, `.mqh`) et `.ex5` compilés | sources ; `.ex5` par MetaEditor dans la CI | 0 erreur de compilation ; **jamais exécuté dans un terminal** |
| `documentation/` | README, architecture, limites, rapport de tests, état du projet, guides | — | — |
| `release-notes/` | `CHANGELOG.md` | — | — |
| `archive-0.3.0/`, `archive-0.2.0/` | livrables des versions précédentes, conservés tels quels | — | — |

AEGIS ne promet aucune rentabilité ; aucune stratégie ni aucun modèle n'a été validé sur des
données de marché réelles. LIVE AUTO est désactivé par défaut.
