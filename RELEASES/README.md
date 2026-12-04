# AEGIS 3.0.2 — livrables

Ce dossier ne contient **que des fichiers réellement produits et vérifiés**. Les mêmes
fichiers sont publiés dans la version GitHub `v3.0.2` (pré-version, DÉMO uniquement : le
connecteur a tourné dans un vrai terminal MT5 sur Mac sous Wine, compte démo, mais aucun ordre
réel n'a encore été passé). Empreintes : `SHA256SUMS.txt`.

3.0.2 corrige ce que le premier essai MT5 DÉMO a révélé : connecteur 1.31 (plus de coupure
toutes les ~5 s sous Wine), fichier `.set` produit par AEGIS, reconnexion du même compte,
historique incrémental, alerte « solde trop petit », GDELT sans bruit (voir
`release-notes/RELEASE_NOTES_3.0.2.md` et `release-notes/CHANGELOG.md`). Les livrables 3.0.1
sont conservés dans `archive-3.0.1/`.

| Dossier | Contenu | Produit par | Vérification |
|---|---|---|---|
| `windows/` | installateurs AEGIS Desktop 3.0.2 (`.exe` NSIS, `.msi` en-US et fr-FR) | CI GitHub 47193869100 (étiquette `v3.0.2`), runner Windows | installation silencieuse de chacun, moteur installé lancé, désinstallation avec fichiers retirés (CI) ; sommes SHA-256 de la CI revérifiées après téléchargement |
| `linux/` | AppImage, `.deb`, `.rpm` | CI GitHub 47193869100, runner Ubuntu 22.04 | `.deb` installé puis retiré ; `.rpm` installé, moteur lancé et retiré dans un conteneur Fedora 40 ; AppImage extraite, moteur lancé (CI) ; sommes revérifiées |
| `macos/` | `AEGIS-3.0.2-macos-arm64.zip` (`AEGIS.app`), `AEGIS_3.0.2_aarch64.dmg` | machine de développement (Apple Silicon) | dmg vérifié (`hdiutil verify`) ; moteur embarqué démarré : version 3.0.2, `/health` → ok ; non signé |
| `server/windows/`, `server/linux/` | moteur `aegisd` seul (service) + configuration d'exemple | CI GitHub 47193869100 | démarré avec le simulateur : `/health` → ok, version 3.0.2 (CI) |
| `server/macos/` | moteur `aegisd` 3.0.2 + configuration d'exemple | machine de développement | identique au moteur embarqué de `AEGIS.app` |
| `connector/` | connecteur MQL5 **1.31** (`.mq5`, `.mqh`) et `.ex5` compilés | `.ex5` par MetaEditor 6368 (MT5 sous Wine, Mac) | 0 erreur, 0 avertissement (aussi dans la CI, mêmes sources) ; `AegisSelfTest` ALL PASSED (22 contrôles) et connecteur connecté au moteur dans un **vrai terminal, compte démo** ; jamais essayé sous Windows |
| `documentation/` | README, architecture, limites, rapport de tests, état du projet, guides ; rapport PDF de l'essai DÉMO sur Mac | — | — |
| `release-notes/` | `RELEASE_NOTES_3.0.2.md`, `CHANGELOG.md` | — | — |
| `archive-3.0.1/`, `archive-3.0.0/`, `archive-0.3.0/`, `archive-0.2.0/` | livrables des versions précédentes, conservés tels quels | — | — |

Les `.ex5` de la CI diffèrent octet par octet de ceux publiés ici (autre version du compilateur) ;
ceux d'ici sont exactement ceux qui ont tourné dans le terminal.

AEGIS ne promet aucune rentabilité ; aucune stratégie ni aucun modèle n'a été validé sur des
données de marché réelles. LIVE AUTO est désactivé par défaut.
