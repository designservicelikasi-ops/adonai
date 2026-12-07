# Publication, installation, mise à jour et budget (AEGIS 4.1)

## 1. Où trouver les installateurs

Page des versions : **https://github.com/designservicelikasi-ops/adonai/releases**

Chaque étiquette `vX.Y.Z` poussée sur GitHub lance `.github/workflows/build.yml`. Quand les
jobs `test`, `server`, `desktop` et `mql5` réussissent, le job `release` crée (ou complète) la
**pré-version** `vX.Y.Z` avec les fichiers **réellement produits** par la CI :

| Fichier | Système | Produit par |
|---|---|---|
| `AEGIS_X.Y.Z_x64-setup.exe` (NSIS) | Windows 10/11 x64 | runner Windows, installé puis désinstallé automatiquement |
| `AEGIS_X.Y.Z_x64_en-US.msi`, `…_fr-FR.msi` | Windows 10/11 x64 | idem |
| `AEGIS_X.Y.Z_amd64.deb` | Ubuntu / Debian x64 | runner Ubuntu 22.04, installé puis retiré |
| `AEGIS_X.Y.Z_amd64.AppImage` | Linux x64 | runner Ubuntu 22.04, extrait, moteur lancé |
| `AEGIS-X.Y.Z-x86_64.rpm` | Fedora / RHEL x64 | runner Ubuntu (installé dans un conteneur Fedora) |
| `AEGIS_X.Y.Z_aarch64.dmg` | macOS Apple Silicon | runner macOS **facultatif** : absent si GitHub annule ce runner pour le compte |
| `aegisd-linux-x64`, `aegisd-windows-x64.exe` | serveur / VPS | job `server` (test de fumée simulateur + API TLS) |
| `AegisConnector.mq5`, `AegisProtocol.mqh`, `.ex5` | MetaTrader 5 | sources du dépôt ; `.ex5` compilé par MetaEditor dans la CI |
| `CHANGELOG.md`, `aegis.example.toml`, `SHA256SUMS.txt` | — | — |

Vérifier un fichier téléchargé : `shasum -a 256 <fichier>` (macOS / Linux) ou
`Get-FileHash <fichier>` (PowerShell) et comparer avec `SHA256SUMS.txt`.

Les journaux et artefacts de chaque exécution restent dans l'onglet *Actions* du dépôt
(rétention GitHub par défaut).

## 2. Installer

| Système | Étapes | Dépendances |
|---|---|---|
| Windows | lancer le `.exe` (ou le `.msi`) ; SmartScreen : *Informations complémentaires → Exécuter quand même* (paquet non signé) | WebView2 (déjà présent sur Windows 10/11 récents ; l'installateur NSIS le télécharge si besoin) ; MetaTrader 5 de votre broker |
| Ubuntu / Debian | `sudo apt install ./AEGIS_X.Y.Z_amd64.deb` | `libwebkit2gtk-4.1-0`, `libgtk-3-0` (installés par apt) |
| Autre Linux | `chmod +x AEGIS_*.AppImage && ./AEGIS_*.AppImage` | FUSE 2 (`libfuse2`) |
| macOS | ouvrir le `.dmg`, glisser AEGIS dans Applications ; premier lancement : clic droit → *Ouvrir* (non notarié) | MetaTrader 5 pour Mac (Wine fourni par MetaQuotes) |
| VPS | `docs/VPS_DEPLOYMENT.md` (`aegisd` en service systemd ou Windows) | — |

Puis le connecteur : `docs/MT5_CONNECTOR.md` et `docs/MT5_GUIDE.md` (compte **DÉMO** d'abord).

**MetaTrader 5 sur Linux et macOS** : MT5 est un programme Windows. Sur macOS, MetaQuotes le
fournit dans une couche Wine (vérifié sur ce projet, compte démo). Sur Linux il faut Wine, sans
garantie de l'éditeur ni du broker. Pour un fonctionnement continu, un PC ou un VPS **Windows**
est le choix sûr ; le moteur AEGIS peut alors tourner sur le même VPS (latence locale) et le
bureau sur votre poste, relié en TLS.

## 3. Signature des paquets (limite actuelle)

Aucun paquet n'est signé :

- **Windows** : il faudrait un certificat de signature de code (Authenticode, OV ou EV) ;
  sans lui, SmartScreen avertit au premier lancement.
- **macOS** : il faudrait un compte Apple Developer, une identité *Developer ID Application*
  et la notarisation ; sans eux, Gatekeeper exige clic droit → *Ouvrir*.
- **Linux** : `.deb` / `.rpm` non signés (pas de dépôt apt/dnf).

La CI est prête à recevoir ces secrets plus tard (variables de dépôt GitHub, jamais dans le
code) ; rien n'est configuré aujourd'hui.

## 4. Mettre à jour et revenir en arrière

**Mise à jour** : AEGIS ne se met **pas** à jour tout seul (pas de mise à jour automatique dans
cette version, choix volontaire : une mise à jour ne doit jamais changer un réglage de risque ou
de mode sans vous). Procédure :

1. Dans AEGIS : *Emergency* → **arrêter** les lancements ; vérifier qu'aucune position n'est
   ouverte (ou les clôturer vous-même dans MT5).
2. Sauvegarde : `aegisd backup` (ou copier le dossier de données, voir
   `docs/BACKUP_RECOVERY.md`).
3. Installer la nouvelle version par-dessus l'ancienne (les données sont conservées) ; si le
   connecteur change (ex. 1.31 → 1.32), remplacer les fichiers dans `MQL5/Experts/AEGIS/`,
   retirer l'EA du graphique puis le remettre.
4. Au redémarrage, AEGIS est **toujours en MONITOR** ; le mode réel n'est jamais restauré.

**Retour en arrière** : réinstaller l'installateur de la version précédente (toujours
disponible sur la page des versions) et, si le schéma de la base a changé, restaurer la
sauvegarde de l'étape 2. Un connecteur 1.32 fonctionne avec un moteur 4.0 (la sonde est simple
à ignorer) et un connecteur 1.31 avec un moteur 4.1 (aller-retour affiché « non mesuré »).

## 5. Budget de déploiement

Aucun prix n'est inventé : les montants changent selon le fournisseur, le pays et la date.
Toutes les valeurs ci-dessous sont **à vérifier** sur le site du fournisseur au moment de
l'achat.

| Poste | Obligatoire ? | Coût | Remarque |
|---|---|---|---|
| Poste personnel Windows / macOS / Linux | oui (un des trois) | matériel existant | le moteur consomme peu (3,3 % CPU, 24–71 Mo mesurés sur Mac) |
| MetaTrader 5 | oui | gratuit (fourni par le broker) | compte **démo** gratuit pour tous les essais |
| VPS Windows (fonctionnement 24 h/24, près du serveur du broker) | non, recommandé pour l'automatique | **à vérifier** (abonnement mensuel du fournisseur) | 2 vCPU, 4 Go de RAM, Windows Server suffisent pour MT5 + `aegisd` |
| VPS Linux (moteur seul, MT5 ailleurs) | non | **à vérifier** | latence ajoutée entre MT5 et le moteur |
| Bot Telegram | non | gratuit (BotFather) | `docs/TELEGRAM.md` |
| GitHub (dépôt public + Actions) | oui pour les installateurs | gratuit pour un dépôt public, minutes macOS limitées | runner macOS annulé pour ce compte lors de la 4.0.0 |
| Certificat de signature Windows | non | **à vérifier** (autorité de certification, OV / EV) | supprime l'avertissement SmartScreen |
| Apple Developer Program | non | **à vérifier** (abonnement annuel Apple) | signature + notarisation macOS |
| Flux d'actualités payants | non | **à vérifier** | les 14 sources intégrées sont gratuites |
| Capital de trading | — | votre décision | **le mode réel n'est pas autorisé** dans l'état actuel du projet |
