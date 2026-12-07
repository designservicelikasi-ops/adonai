# AEGIS — État du projet et rapport de livraison

## PROCHAINE SÉANCE — AEGIS V1, PHASE 3 : stratégie M1/M2 (note du 2026-12-07, 22 h 30 UTC)

### Démarrage (dans cet ordre)

1. `cd /Volumes/HIKSEMI/adonai3/adonai/aegis && git checkout aegis-v1` (branche locale, **non
   poussée**, dernier commit de la phase 2 : `c5ee404` ; `main` = 4.1.0 inchangé).
2. `./scripts/test.sh` → attendu **414 réussis, 0 échec**.
3. Relire `docs/AUDIT_V1.md` (écarts 1 à 5 : c'est le cœur de la phase 3) et la directive
   « AEGIS V1 » (§ 5 stratégie, § 6 entrées, § 7 protections, § 8 paramètres).

### Périmètre de la phase 3 (logique + paramètres + moteur en observation, SANS ordre)

L'envoi réel des ordres est la **phase 5** : en phase 3 le coureur V1 décide et explique
(« entrerait BUY », « bloqué : 5 positions »), rien n'est envoyé.

**A. Nouveau crate `crates/aegis-v1`** (logique pure, sans I/O, entièrement testée) :

- `settings.rs` — `V1Settings` : `window_s` (5 ou 10, défaut **10**), `reentry_min` (défaut
  **10**), `max_positions` (défaut **5**, 1..5), `tp_points`, `volume`, `symbol`,
  `max_spread_points`, `max_daily_loss` (montant du compte), `max_total_volume`,
  `stale_ms`, `mode` (`backtest` par défaut / `demo` / `real` verrouillé). `validate()` avec
  messages en français ; `#[serde(default)]` partout pour ajouter des paramètres plus tard sans
  casser l'ancien fichier ; enregistrement atomique (`.tmp` + rename) dans
  `<data_dir>/v1-settings.json`, relu au démarrage.
- `signal.rs` — évaluation **une seule fois par bougie M1**, au premier tick dont l'heure
  (horloge du broker) ≥ ouverture M1 + `window_s` :
  - M1 : bougie en formation (ouverture = Bid du premier tick réellement reçu dans la minute) ;
    M2 : tranche paire de 2 min = M1 clôturée de la tranche + M1 en formation (réutiliser
    `aegis_tick::color::forming_candle`, corps minimal 0) ; une minute absente → pas de signal
    (« trou de données »), jamais d'invention.
  - Vérifier que **chacune** a atteint sa fenêtre : M2 ouverte depuis ≥ `window_s` (vrai dès
    que M1 l'est, puisque M2 s'ouvre avant ou en même temps : l'écrire et le tester quand même).
  - Couleur : actuel > ouverture = verte, < = rouge, **= neutre** (pas de signal).
  - Vertes/vertes → BUY ; rouges/rouges → SELL ; opposées ou neutre → rien, avec la raison.
  - Pas de tick avant la fin de la minute → « fenêtre manquée », journalisé.
  - Clé anti-doublon `(symbole, ouverture M1)` : un tick répété, une reconnexion ou un
    redémarrage ne produit jamais une 2ᵉ évaluation/entrée pour la même minute (dernière clé
    enregistrée sur disque).
- `entry.rs` — décision d'entrée, à partir des positions **réellement ouvertes sur le compte**
  (instantanés MT5 : commentaire = `cid` préfixé `v1-`) + ordres V1 envoyés non encore
  confirmés :
  - aucune position V1 ouverte → entrée sur signal ;
  - positions ouvertes → nouvelle entrée seulement si ≥ `reentry_min` depuis la **dernière
    entrée** et signal M1/M2 concordant ; règle répétable ; ne ferme **jamais** une position ;
  - plafond `max_positions` strict (positions + en vol) ;
  - protections globales : arrêt d'urgence, perte du jour, volume total, spread, données
    périmées (âge du dernier tick à l'heure de réception), terminal déconnecté, trading non
    autorisé par le compte ; chaque refus a sa raison.
  - **Point d'interprétation à consigner dans DECISIONS.md** : « si les deux bougies sont
    toujours dans le même sens » = M1 et M2 concordent entre elles (BUY ou SELL), lecture
    littérale de la directive ; ne pas exiger le même sens que la position précédente sans
    demande de l'utilisateur.
- `state.rs` — dernière entrée, clé de la dernière minute évaluée, compteurs ; sérialisable.

**B. Moteur (`crates/aegis-core/src/v1.rs`)** : coureur V1 appelé à chaque tick **en direct**
accepté (jamais sur les ticks d'historique de la collecte) ; utilise les bougies du marché
(`market.forming(symbol, M1)`, M1 clôturées) ; vue `v1` dans l'API (couleur M1/M2, compte à
rebours de la fenêtre, signal, sens du prochain trade, délai avant la prochaine entrée
autorisée, positions V1 comptées, dernières décisions expliquées) ; commandes
`v1_settings_get` / `v1_settings_set` (validation, enregistrement, historique). Mode MONITOR :
décisions seulement.

**C. À préparer pour la phase 5 (noter, ne pas brancher)** : le moteur de risque refuse
`sl = 0` (`aegis-risk/src/engine.rs` l. 602) et la garde « stop manquant » réinstalle ou ferme
toute position sans stop (`aegis-risk/src/protection.rs`, `aegis-core/src/guardian.rs`
`guard_positions`) → il faudra un chemin d'ordre V1 dédié dans `aegis-execution` (enregistrer
l'ordre `v1-…` en base **avant** l'envoi, comme `submit_entry` l. 167) et une **exemption
explicite et journalisée** de la garde pour les seules positions `v1-`. Ne pas toucher à
`m1m2_color` (4.1, évalue à chaque tick) : la V1 est un circuit séparé.

### Tests à écrire (directive § 11, cas 5 à 12)

BUY ; SELL ; opposées → rien ; neutre → rien ; fenêtre 5 s et 10 s respectées (aucune
évaluation avant, une seule après ; M1 et M2 ouvertes à des instants différents : minute
impaire) ; trou de données → rien ; nouvelle entrée à 10 min si concordance, rien si
discordance, rien avant 10 min, règle répétée ; 6ᵉ position bloquée (positions comptées
depuis l'instantané du compte, pas la mémoire) ; aucun doublon (tick répété, reconnexion,
redémarrage du moteur) ; paramètres enregistrés, relus après redémarrage, valeurs invalides
refusées ; arrêt d'urgence, spread, données périmées, déconnexion → entrée bloquée avec
raison. Un e2e moteur + simulateur (`aegis-core/tests/v1.rs`) avec un script de prix qui
produit vertes/vertes puis rouges/rouges.

### Ensuite

Phase 4 : backtest V1 sur les ticks archivés (186 967 ticks EURUSD dans
`data-demo-mac/ticks/`, 24 h du 2026-12-06 19:30 au 2026-12-07 19:53 UTC, dont 306 doublons
éliminés à la lecture) — même code `aegis-v1` rejoué tick par tick, spread réel, commission,
5 positions, TP seul, rapport « données insuffisantes » si besoin.

### Rappels pratiques

- Essai réel : `./target/debug/aegisd --config config/aegis-demo-mac.toml run` (MONITOR, port
  7880, API 7881, jeton `data-demo-mac/api.token`) puis `open -a "MetaTrader 5"` (compte démo
  enregistré, EA 1.33 déjà sur le graphique EURUSD). **Arrêt : `pkill -INT -x aegisd`** (pas
  `-f`, qui tue aussi le shell). `aegisd` n'a pas d'option `--version` (elle démarre un moteur).
- Connecteur 1.33 compilé : `wine metaeditor64.exe /portable /compile:"MQL5\Experts\AEGIS\AegisConnector.mq5" /log`
  depuis le dossier de données MT5 (voir `docs/MT5_GUIDE.md`).
- À surveiller : échecs e2e parallèles non expliqués le 2026-12-07 (21:58–22:05, puis 11/11
  réussis) — si cela revient, garder la sortie complète (`cargo test -p aegis-core --test e2e`).
- Jamais de compte réel. Rapport final en français avec TESTÉ ET FONCTIONNEL / PARTIELLEMENT
  TESTÉ / NON VÉRIFIÉ / BLOQUÉ PAR UNE DÉPENDANCE EXTERNE.

## AEGIS V1 — directive « première version fonctionnelle » (2026-12-07, soir)

Plan en 6 phases : `docs/AUDIT_V1.md` (audit fait avant toute modification).

**Phase 1 (audit) : faite.** **Phase 2 (connexion et collecte) : faite et vérifiée en réel**
(Mac / Wine, compte démo, MONITOR, 0 ordre) — détail : `TEST_REPORT.md` § « AEGIS V1 — phase 2 ».
Collecte automatique de l'historique de ticks à chaque connexion (`crates/aegis-core/src/collect.rs`),
couverture de l'archive (périodes disponibles / manquantes / vides, doublons), unité M2,
protocole 1.5, connecteur **1.33** (compilé 0 erreur ; installé dans le préfixe MT5 du Mac, la
1.32 sauvegardée dans le dossier temporaire de la séance et dans git), panneau « Collecte de
l'historique » du *Tick Data Lab*. Limites : `KNOWN_LIMITATIONS.md` § « AEGIS V1 — phase 2 ».
Pas de publication (version toujours 4.1.0 ; phase interne).

**Prochaine étape : phase 3 — stratégie M1/M2 V1** (nouveau crate `aegis-v1` : fenêtre 5/10 s,
règle des 10 minutes, 5 positions comptées sur le compte, anti-doublon, paramètres persistés),
puis phase 4 (backtest V1 sur les ticks archivés : 186 967 ticks EURUSD disponibles le 2026-12-07).

## 4.1.0 « NEXUS » — Sprint 1 (2026-12-07)

**Fait et testé** : liaison AEGIS ↔ MT5 mesurée (protocole 1.4, connecteur 1.32), stratégie
BASE M1/M2 COULEUR avec bougies en formation, bot Telegram en lecture seule, serveur MCP à
permissions, publication automatique des installateurs (étiquette `v*` → GitHub pre-release),
thème AEGIS NEXUS. `./scripts/test.sh` : **397 réussis, 0 échec** ; `npm run build` et
`cargo check` du bureau réussis. Rapport et mesures : `docs/SPRINT1_REPORT.md`.

**Essai réel** (Mac / Wine, compte démo 50 USD, MONITOR, aucun ordre) : session en 151 ms,
aller-retour médian 16,4 ms (p95 17,7) puis 61,4 ms après redémarrage du moteur, 0 sonde perdue,
0 tick manquant, CPU 3,3 %, 24–71 Mo ; coupure MT5 et redémarrage du moteur rattrapés ; M1/M2 en
FORWARD : 44 SELL expliqués, tous refusés par le contrôle des coûts, 0 transaction.

**Publié** : pré-version https://github.com/designservicelikasi-ops/adonai/releases/tag/v4.1.0
créée par la CI 47801209113 (397 tests réussis sous Linux et Windows) : `.exe`, 2 `.msi`, `.deb`,
`.AppImage`, `.rpm`, moteurs Linux / Windows, connecteur 1.32 (`.mq5`, `.ex5`), `SHA256SUMS.txt`.
**Pas de `.dmg`** : runner macOS annulé par GitHub.

**Non vérifié** : Telegram réel (pas de jeton), client MCP réel, exécution DÉMO et latence
d'ordre, Windows natif, fenêtre native 4.1. **Trading réel : non autorisé.**

**Prochaine séance (proposée)** : créer le bot Telegram et tester `/status` ; compte démo
≥ 1 000 USD, cible M1/M2 relevée, lancement DÉMO, mesurer accusé, latence d'ordre et
glissement ; installer la 4.1.0 sur un PC ou VPS Windows avec le connecteur 1.32.


## 4.0.0 PUBLIÉE (pré-version GitHub, 2026-12-06 22 h 18)

- Pré-version GitHub **`v4.0.0`** publiée (étiquette sur `296c1ed`), 20 fichiers, mêmes noms
  que la 3.0.2 : installateurs Windows / Linux = artefacts de la CI **47696398136** (sommes de
  la CI revérifiées), paquets macOS construits sur le Mac (dmg VALID, moteur embarqué 4.0.0
  démarré), moteurs `aegisd-*`, connecteur 1.31 (inchangé), `CHANGELOG.md`,
  `aegis.example.toml`, `SHA256SUMS.txt`, `SHA256SUMS-serveurs-renommes.txt`.
- Les 20 fichiers ont été **retéléchargés depuis GitHub** et sont identiques octet par octet aux
  livrables de `RELEASES/` (empreintes et `cmp`).
- Envoi : débit montant vers GitHub ≈ 0,17 Mo/s (AppImage 90 Mo en 12 min) ; coupures
  pendant la première tentative, d'où l'envoi fichier par fichier.

**Prochaine séance (proposée)** : installer 4.0.0 sur le Mac (`AEGIS_4.0.0_aarch64.dmg`, clic
droit → Ouvrir) ; ouvrir la fenêtre native et vérifier au clic les nouvelles pages (lancement
FORWARD puis DÉMO d'une stratégie, Confirmer de l'assistant, objectifs, profils, thème) ;
reprendre l'essai MT5 DÉMO (compte démo ≥ 1 000 USD, étapes 5 à 14) avec un lancement manuel
DÉMO ; puis le PC Windows. Jamais de compte réel.

## 4.0.0 — directive « AEGIS VERSION FINALE » (2026-12-06)

**Terminé et testé sur le Mac** : moteur (V1–V6, stratégies personnelles, Strategy Studio,
Quick Lab, lancements manuels FORWARD / DÉMO / RÉEL, états de signal, objectifs, profils,
historique, assistant, préférences d'interface) et desktop (thèmes AURORA / OBSIDIAN, bandeau
de mode, 20 pages, nouvelles pages v4). Guide : `docs/STRATEGY_STUDIO.md` ; décisions D43–D47 ;
limites : `KNOWN_LIMITATIONS.md` § 4.0 ; résultats : `TEST_REPORT.md` § 4.0.0.

- `./scripts/test.sh` : **382 réussis, 0 échec** (version 4.0.0).
- `npm run build` (typage strict + vite) réussi ; `cargo check` de `desktop/src-tauri` réussi.
- Rendu des nouvelles pages vérifié dans Chrome sans fenêtre avec les vraies réponses d'un
  moteur isolé (simulateur), dans les deux thèmes ; un défaut trouvé (page AI Assistant vide)
  et corrigé.
- Commits : `2b4aa4c` (moteur), `58e2693` (thème, pause temporisée, assistant), `e04de38`
  (desktop), puis docs et version 4.0.0.

**Publication** : `main` (`296c1ed`) et l'étiquette `v4.0.0` poussés ; CI 47694793572 et
47696398136 vertes sous Linux et Windows (382 tests chacune, installateurs installés et
désinstallés, moteurs démarrés ; macOS refusé par GitHub : « cancelled »). Paquets macOS
construits sur le Mac (dmg VALID, moteur embarqué 4.0.0 démarré). `RELEASES/` rempli
(3.0.2 → `archive-3.0.2/`) ; pré-version GitHub `v4.0.0` publiée (section ci-dessus).

**NON VÉRIFIÉ** : fenêtre native 4.0 et clics dans l'interface ; V1–V6 sur un vrai terminal ;
aucun lancement RÉEL (consigne : jamais de compte réel).

## 3.0.2 PUBLIÉE (pré-version GitHub, 2026-12-04)

- Pré-version GitHub **`v3.0.2`** créée (étiquette sur `9c6c53d`) avec les mêmes noms de fichiers
  que la 3.0.1 : installateurs Windows/Linux = artefacts de la CI **47193869100** (sommes de la CI
  revérifiées après téléchargement), paquets macOS construits sur le Mac (dmg `VALID`,
  `AEGIS.app` 3.0.2), moteurs `aegisd-*`, connecteur 1.31, `SHA256SUMS.txt`,
  `SHA256SUMS-serveurs-renommes.txt` ; fichiers retéléchargés depuis GitHub et sommes
  vérifiées (détail : `TEST_REPORT.md` § D).
- `.ex5` publiés = ceux du Mac (MetaEditor 6368), exactement ceux exécutés dans le terminal ;
  ceux de la CI (mêmes sources) diffèrent octet par octet (autre compilateur).
- CI : 47189838325 (`main`) et 47193869100 (étiquette, tests Linux relancés après une course de
  timing d'un test existant) : 358 + 358 tests ; macOS annulé par GitHub (runner refusé).
- `RELEASES/` : `README.md` 3.0.2, `SHA256SUMS.txt`, `windows/`, `linux/`, `server/*`,
  `documentation/` (docs du dépôt + rapport PDF de l'essai) ; 3.0.1 dans `archive-3.0.1/`.

Prochaine étape : la liste « PROCHAINE SÉANCE » ci-dessous (installer la 3.0.2 sur le Mac,
compte démo ≥ 1 000 USD, étapes 5 à 14, PC Windows).

## PROCHAINE SÉANCE — reprendre le scénario DÉMO (note du 2026-12-03 22:00)

**Fait le 2026-12-03 au soir (3.0.2)** — détail : `TEST_REPORT.md` § F, `CHANGELOG.md` :
points 1, 2, 3, 4, 5, 7 et 9 de la liste ci-dessous (séance précédente) réalisés et vérifiés
sur le Mac avec le vrai MT5 (compte démo, MONITOR, aucun ordre) : connecteur 1.31 publié dans
`RELEASES/connector/` (self-test ALL PASSED dans le terminal), fichier `.set` produit par AEGIS
et chargé par MT5, reprise de session du même compte + refus d'un EA en double, historique
incrémental (3 bougies par unité de temps aux reconnexions), alerte « solde trop petit »
(conseille 93 USD minimum pour 0,01 lot au stop 2 × ATR M5), GDELT sans bruit. Publication
GitHub : `main` poussé, étiquette `v3.0.2` poussée, pré-version publiée le 2026-12-04 (note ci-dessus).

**Reste, dans l'ordre :**

1. **Installer la 3.0.2 sur le Mac** (`/Applications/AEGIS.app` est la 3.0.0) : par
   l'utilisateur (`AEGIS_3.0.2_aarch64.dmg`, clic droit → Ouvrir) ; puis vérifier le bouton
   *Terminal MT5* → « Exporter les réglages MT5 (.set) » dans la fenêtre de l'application.
2. **Compte démo plus grand** (au moins 1 000 USD) ou décision explicite de l'utilisateur sur
   le risque par transaction.
3. **Scénario DÉMO étapes 5 à 14 + remise du stop 3.0.1** : collecter plusieurs heures de
   ticks, backtest tick (étape 7) pour sortir une stratégie du stade Recherche, puis ordre,
   exécution, sorties, clôture, débranchement réseau.
4. **PC Windows** : même essai (connecteur 1.31 jamais exécuté sous Windows).
5. Dans MT5 : un seul EA AegisConnector (celui du profil, EURUSD H1). Le moteur d'essai
   (port 7880) est lancé depuis les sources : `./target/debug/aegisd --config
   config/aegis-demo-mac.toml run` ; réglages de l'EA : `MQL5/Presets/AEGIS-connector.set`
   (produit par `aegisd connector-preset`).

## Séance du 2026-12-03 15:50 — corrections à faire (historique, réalisées en 3.0.2 sauf 6 et 8)

**Ce qui a eu lieu** (détail : `TEST_REPORT.md` § E ; rapport PDF
`RELEASES/documentation/AEGIS_essai_MT5_demo_Mac_2026-12-03.pdf`) : MT5 build 6275 puis 6368 sous
Wine sur le Mac ; compte démo MetaQuotes-Demo 5059844536, hedging, **solde 50 USD** (choix de
l'utilisateur) ; AegisSelfTest ALL PASSED ; connecteur 1.30 coupé toutes les ~5 s → corrigé en
**1.31** ; avec la 1.31 : 43,6 min sans reconnexion, 13 295 ticks, 0 manquant ; 30 min en DEMO AUTO :
13 signaux, **0 ordre** (stratégies au stade Recherche ; 0,25 USD de budget de risque < 0,01 lot).
Tout est arrêté : autorisation révoquée (MONITOR), moteur d'essai 3.0.1 (port 7880) arrêté.
**Restent en marche** (arrêt refusé par le contrôle des permissions, à faire par l'utilisateur) :
le moteur de l'application installée 3.0.0 (port 7878) et un ancien simulateur de développement
(`desktop/src-tauri/target/release/bundle/macos/AEGIS.app`, ports 17978/17979). Commits locaux
**non poussés** : `f85d641` → dernier commit de la séance.

**À faire, dans l'ordre :**

1. **Publier le connecteur 1.31** (correctif déjà dans `mt5/AegisConnector.mq5`, commit `23dad11`,
   vérifié en réel) : déplacer `Elapsed()` dans `AegisProtocol.mqh` et l'ajouter à
   `AegisSelfTest` (cas « lecture postérieure à `now` » → 0, pas un débordement) ; passer en revue
   **toutes** les soustractions de `ulong`/`GetTickCount64()` du connecteur ; recompiler (CI +
   MetaEditor local sous Wine) ; mettre à jour `RELEASES/connector/` (`.mq5`, `.mqh`, `.ex5`),
   `docs/MT5_GUIDE.md` (« Compilation MQL5 1.31 »), `CHANGELOG.md` ; version **3.0.2**
   (pré-version GitHub, après accord pour pousser).
2. **Clé partagée impossible à coller dans MT5 sous Wine** (constaté 3 fois : clé vide,
   `INIT_PARAMETERS_INCORRECT`). Contournement utilisé : fichier `MQL5/Presets/AEGIS-demo-mac.set`
   écrit à la main (UTF-16LE + BOM). À produire par AEGIS : commande `aegisd connector-preset
   --out <fichier.set>` (hôte, port, clé, magic, symboles) + bouton « Exporter les réglages MT5
   (.set) » dans *Connexion MT5* du desktop ; documenter « Charger » dans l'onglet Paramètres.
3. **Solde trop petit non signalé clairement** : aujourd'hui le refus `taille_position` n'apparaît
   que signal par signal. Ajouter une **alerte de santé** à la connexion du compte (et à chaque
   changement de solde) quand le budget de risque par transaction < risque du volume minimum avec
   le stop typique de la stratégie, avec le solde minimal conseillé.
4. **Historique redemandé à chaque reconnexion** (2 205 messages « bougies reçues » en 75 s lors
   des coupures 1.30) : dans `crates/aegis-core/src/engine.rs` (~l. 702, `Body::HistoryReq`), ne
   demander que les bougies postérieures à la dernière connue par symbole/unité de temps.
5. **Reconnexion refusée « un terminal est déjà connecté »** (`crates/aegis-core/src/bridge.rs`
   l. 56) quand l'ancienne session n'est pas encore libérée : accepter la nouvelle connexion
   authentifiée du même compte en fermant l'ancienne (test d'intégration à ajouter). Le connecteur
   1.31 détecte déjà la fermeture au lieu d'attendre 5 s.
6. **Mettre à jour l'application installée** (`/Applications/AEGIS.app` est encore la 3.0.0) :
   demander à l'utilisateur de l'installer lui-même ou d'autoriser l'opération.
7. **Documentation Mac/Wine** (`docs/MT5_GUIDE.md`) : dossier de données =
   `~/Library/Application Support/net.metaquotes.wine.metatrader5/drive_c/Program Files/MetaTrader 5`
   (pas `AppData`) ; compilation en ligne de commande : `metaeditor64.exe /portable
   /compile:"MQL5\Experts\AEGIS\X.mq5" /log` depuis ce dossier (un chemin absolu avec espaces
   ne produit rien) ; une compilation en ligne de commande **ne recharge pas** l'EA attaché
   (le retirer puis le remettre) ; « Enregistrer » dans l'onglet Paramètres n'est pas « OK ».
8. **Reprendre le scénario DÉMO** (étapes 5 à 14 + essai du stop 3.0.1) : laisser tourner
   plusieurs heures pour collecter des ticks, backtest tick (étape 7) pour sortir une stratégie
   du stade Recherche, compte démo d'au moins 1 000 USD (ou décision explicite de l'utilisateur
   sur le risque par transaction), puis 8–14.
9. Bruit de journal : GDELT HTTP 429 dès le démarrage (limiter la fréquence / message unique).

Hors AEGIS : la liaison MT5 ↔ serveur MetaQuotes a été perdue 8 fois dans la journée (ping
~200 ms) ; AEGIS a correctement bloqué les entrées pendant les ~2,5 s de resynchronisation.

## Séance précédente — préparation de l'essai MT5 (note du 2026-12-03, historique)

L'utilisateur va télécharger MT5. **Reprendre ici** : premier essai réel du connecteur, sur un
compte **DÉMO uniquement** (jamais un compte réel ; `InpAllowRealAccount` reste à `false`).

**État au 2026-12-03 14:22 (constaté)** : MT5 build 6275 installé (Wine 11.7) ; compte démo
MetaQuotes-Demo **hedging** ouvert ; fichiers copiés dans
`…/drive_c/Program Files/MetaTrader 5/MQL5/Experts/AEGIS/` et **compilés 0 erreur** par MetaEditor ;
moteur **3.0.1** lancé depuis les sources sur **127.0.0.1:7880** (config locale
`config/aegis-demo-mac.toml`, données `data-demo-mac/`, clé `data-demo-mac/shared.key`) parce que
l'AEGIS de `/Applications` est encore la 3.0.0 (port 7878). Étape 2b **OK** (`AegisSelfTest` : ALL PASSED dans le terminal, 14:33).
Connecteur 1.30 : coupures toutes les ~5 s sous Wine → corrigé en **1.31** (commit `23dad11`,
non publié : `RELEASES/connector/` contient encore la 1.30). Étapes 3 et 4 du scénario **OK** avec
la 1.31 (connexion stable, ticks sans manque). **Reprendre à l'étape 5** du scénario
(`docs/MT5_GUIDE.md`) ; réglages de l'EA : `MQL5/Presets/AEGIS-demo-mac.set` (la clé ne se colle pas
sous Wine). Solde démo : **50 USD** seulement.

**Premier essai : sur le Mac de l'utilisateur** (décidé le 2026-12-03), le PC Windows ensuite.
Sur macOS, MT5 tourne dans une couche Wine fournie par MetaQuotes : le connecteur reste un EA
Windows, le moteur et AEGIS Desktop sont les versions macOS.
- AEGIS : `AEGIS_3.0.1_aarch64.dmg` (ou le `.zip`) de la pré-version `v3.0.1`. Application **non
  signée** : premier lancement par clic droit → Ouvrir (ou Réglages → Confidentialité et sécurité
  → « Ouvrir quand même »). Ou lancer le moteur depuis les sources :
  `./scripts/run-daemon.sh` (le dossier `data/` local existe déjà).
- Fichiers du connecteur : dans MT5, Fichier → Ouvrir le dossier des données, puis
  `MQL5/Experts/AEGIS/`. Ce dossier est **dans le préfixe Wine** (vraisemblablement sous
  `~/Library/Application Support/net.metaquotes.wine.metatrader5/drive_c/…` — à constater, pas
  supposer).
- **Point à vérifier en premier** : que l'EA sous Wine joint bien le moteur macOS sur
  `127.0.0.1:7878` (étape 3 du scénario : terminal connecté). Si la connexion échoue, relever le
  message exact du journal *Experts* avant toute modification : ce cas n'a jamais été testé.
- Tout ce qui est observé sur Mac est consigné comme tel dans `TEST_REPORT.md` § E (« MT5 macOS /
  Wine ») : un succès sur Mac ne vaut pas validation sous Windows.

**À récupérer** (pré-version `v3.0.1`,
https://github.com/designservicelikasi-ops/adonai/releases/tag/v3.0.1) :
`AEGIS_3.0.1_x64-setup.exe` (ou un `.msi`) sous Windows, le `.dmg` sur Mac ; `AegisConnector.ex5`, `AegisSelfTest.ex5` (ou les
sources `.mq5`/`.mqh` à compiler dans MetaEditor).

**Déroulé** (détail : `docs/MT5_GUIDE.md`) :
1. Ouvrir un compte démo dans MT5 ; noter le broker et le type de compte (hedging ou netting).
2. Copier les fichiers dans `MQL5/Experts/AEGIS/` ; lancer `AegisSelfTest` → `ALL PASSED` attendu.
3. Outils → Options → Expert Advisors : trading algorithmique autorisé, `127.0.0.1` dans les URL
   autorisées.
4. Installer AEGIS 3.0.1, démarrer le moteur (MONITOR), récupérer la clé partagée.
5. Glisser `AegisConnector` sur un graphique (hôte, port 7878, clé, symboles, magic).
6. Dérouler les **14 étapes** du scénario DÉMO de `docs/MT5_GUIDE.md` et consigner chaque
   observation dans `TEST_REPORT.md` § E (OK / échec + capture ou extrait de journal).
7. **Essai propre à la 3.0.1** : sur une position DÉMO ouverte par AEGIS, supprimer le stop à la
   main dans MT5 → le gardien doit le remettre **une seule fois** (pas de refus 10025 « no
   changes » dans le journal), incident `stop_retabli` visible dans *Risk Control*.

**Ce qu'il faut me rapporter** si quelque chose coince : journal *Experts* et *Journal* de MT5,
journal du moteur (`data/logs/`), message d'erreur exact, captures d'écran.

**Ensuite** : mettre à jour les classements « Connecteur 1.30 » et « Ordres DÉMO réels »
(§ I) selon ce qui a été réellement observé ; si tout passe, envisager une version non
« pré-version ». Rien de tout cela n'est fait tant que l'essai réel n'a pas eu lieu.

## POINT DE REPRISE (2026-12-03, AEGIS 3.0.1)

**Où en est le projet.** Directive « AEGIS 3.0 » réalisée sur la branche `aegis-3.0`
(github.com/designservicelikasi-ops/adonai) ; point de restauration avant les travaux :
étiquette `restore-before-aegis-3.0` (= ancien `main`, commit `1fcd197`). 349 tests réussis.
**Version 3.0.1 publiée le 2026-12-03** (pré-version GitHub `v3.0.1`) : correctif du gardien de
protection (une seule réinstallation de stop en cours par position ; avant, un stop pouvait être
renvoyé en double, ce qu'un vrai broker MT5 refuse). CI **47086498732** entièrement verte sous
Windows et Linux : 349 + 349 tests, **tous** les installateurs réellement installés, moteur
installé lancé, désinstallation vérifiée ; connecteur MQL5 1.30 : 0 erreur. macOS construit et
vérifié en local (GitHub refuse le runner macOS). `v3.0.0` reste publiée ; ses livrables sont
dans `RELEASES/archive-3.0.0/`. **`aegis-3.0` fusionnée dans `main` le 2026-12-03** à la demande
de l'utilisateur (avance rapide 1fcd197 → f3e6f72, aucun conflit) ; retour arrière possible :
étiquette `restore-before-aegis-3.0` (poussée sur GitHub). CI de `main` après fusion : **47096962824 entièrement verte** (Windows, Linux, installateurs, connecteur).

CI stabilisée (3 exécutions complètes vertes d'affilée) ; causes des échecs et preuves :
`TEST_REPORT.md` § D.

**Emplacement** : `/Volumes/HIKSEMI/adonai3/adonai/aegis` (les autres copies sont anciennes).

**Reprendre :**
```sh
cd /Volumes/HIKSEMI/adonai3/adonai/aegis && . "$HOME/.cargo/env"
git config core.filemode false && git checkout main && git pull
./scripts/test.sh                       # 349 réussis attendus
cd desktop && npm run build
```

**Prochaines tâches, dans cet ordre :**
1. **Compte démo MT5** (PC Windows) : connecteur 1.30 (`.ex5` dans la version GitHub ou
   l'artifact CI `aegis-connector-mt5`), puis le scénario en 14 étapes de
   `docs/MT5_GUIDE.md` ; reporter les observations dans `TEST_REPORT.md` § E.
2. **Données réelles** : laisser l'archive se remplir (ou *Tick Data Lab* → Récupérer 168 h),
   backtest tick sur ticks du broker, promotion en Démo seulement des stratégies validées.
3. Clés d'actualités facultatives (`AEGIS_TRADINGECONOMICS_KEY`, `AEGIS_FMP_KEY`).
4. Job macOS de la CI toujours refusé par GitHub pour ce compte (décision de l'utilisateur).

## RAPPORT FINAL 3.0.0 (2026-12-02) — directive « AEGIS 3.0 »

### A. Architecture livrée

Trois composants, inchangés dans leur rôle : moteur Rust autonome `aegisd` (service, VPS),
connecteur MQL5 1.30, AEGIS Desktop (client seulement). Ajouts : crates `aegis-tick` (cœur
tick-first pur, sans E/S) et `aegis-ticklab` (archive), modules `aegis-news::intel`,
`aegis-core::tickflow` et `aegis-core::newsintel`. Détail : `ARCHITECTURE.md`.

### B. Fonctionnalités

| Module | Implémenté | Intégré | Testé | Limites |
|---|---|---|---|---|
| Collecte des ticks (CopyTicks, numérotés, récupération) | oui | oui | protocole + e2e simulateur | jamais exécuté dans un vrai terminal |
| Validation / séquencement / reconnexion | oui | oui | 5 tests + e2e (25 trames perdues récupérées) | — |
| Tick Intelligence (8 fenêtres adaptatives) | oui | oui | 4 tests + e2e | — |
| Décision temps réel BUY/SELL/WAIT expliquée | oui | oui | fusion 3 tests + 2 e2e | confiance = concordance, pas probabilité |
| Contexte multi-unités M1-H1 (sans fuite) | oui | oui (fusion, backtest) | via e2e et backtest | H4/D1 reconstruites |
| 10 stratégies tick | oui | oui | 5 tests | toutes en recherche (aucune donnée réelle) |
| Exit Intelligence, stop virtuel + stop d'urgence | oui | oui | 4 tests + e2e (SECURE PROFIT réel sur simulateur) | — |
| Risk Guardian | 0.3 conservé, partagé par le pipeline tick | oui | e2e (refus d'exposition observé) | — |
| Exécution idempotente, réconciliation | 0.3 | oui | e2e | — |
| Fast Learning (mémoire, incrémental, champion/challenger, dérive, retour) | oui | oui | 4 tests + 2 e2e | rien d'appris sur données réelles |
| Tick Data Lab | oui | oui | 3 tests + e2e + capacité | — |
| Backtest tick (IS/OOS, walk-forward, coûts aggravés) | oui | oui | 3 tests + e2e | une position, volume fixe |
| News Intelligence | oui | oui (filtre de risque) | 7 tests + essais réseau réels | voir F |
| Desktop 13 sections | oui | oui | build + contrôle visuel (Chrome) | fenêtre native non photographiée |

### C. MT5

Compilation MQL5 1.30 : **réussie dans la CI** (MetaEditor, runner Windows). Connexion,
ticks, ordres DÉMO, exécutions, clôtures, réconciliation avec un vrai terminal : **NON
VÉRIFIÉS** (aucun terminal ni compte démo disponibles) ; tout le cycle est vérifié contre le
simulateur parlant le même protocole.

### D. Backtesting

Aucun backtest sur données réelles : aucune donnée tick réelle n'a pu être collectée. Le moteur
de backtest tick est vérifié (déterminisme, coûts, latence, validation) sur des ticks
synthétiques et sur l'archive du simulateur (e2e). Aucun résultat n'est présenté comme une
performance.

### E. Fast Learning — mesures réelles du traitement

Mise à jour incrémentale 13,8 µs ; réentraînement par lot 0,7 ms ; analyse d'un tick 5,0 µs
(médiane, release) ; expérience apprise en 56-64 µs dans le moteur de développement (debug).
Validation : une relation réelle est validée après le seuil d'échantillons, du bruit jamais.

### F. News Intelligence

Connectées et vérifiées en réel : Fed, BCE, BoE, BoJ, BNS, BoC, RBNZ, BEA, Trésor/OFAC,
FXStreet, ForexLive, CNBC, MarketWatch. GDELT : intégré, limité (HTTP 429) pendant les essais.
Trading Economics, FMP : intégrés, **clé requise** (CONFIGURATION REQUIRED). RBA, BLS, DailyFX :
refus HTTP 403, non contournés. Reuters, Bloomberg, Financial Times : aucun flux autorisé.
Détails : `docs/NEWS_SETUP.md`, `TEST_REPORT.md` § C.

### G. Interface

13 sections (Command Center, Live Market, AI Intelligence, Fast Learning, Strategy Lab, News
Intelligence, Execution Center, Risk Control, Tick Data Lab, Trade History, Backtesting, System
Monitor, Settings), 9 vues nouvelles et les 25 pages 0.3 en onglets ; recherche globale,
raccourcis, notifications, instrument global, tableaux triables. Chaque bouton envoie une
commande réelle du moteur.

### H. Livraison

Version courante **3.0.1** dans `RELEASES/` (fichiers non versionnés dans git, publiés dans la
pré-version GitHub `v3.0.1`) : `windows/` (`.exe`, `.msi` en-US et fr-FR), `linux/` (AppImage,
`.deb`, `.rpm`), `server/windows`, `server/linux`, `server/macos` (`aegisd` +
`aegis.example.toml`), `macos/` (`.dmg`, `.zip`), `connector/` (`.ex5` compilés par la CI +
sources). Windows/Linux et `.ex5` : CI 47086498732 (commit `2e51d19`) ; macOS : construit en
local depuis le même commit. Sommes : `RELEASES/SHA256SUMS.txt`. 3.0.0 : `RELEASES/archive-3.0.0/`
et pré-version `v3.0.0`.

### I. Vérification

| Élément | Classement |
|---|---|
| Moteur, pipeline tick, apprentissage, archive, backtest tick, risque, exécution (simulateur) | TESTÉ ET FONCTIONNEL |
| Tests Windows et Linux, installateurs (CI) | TESTÉ ET FONCTIONNEL (CI 47086498732 : 349 + 349 tests ; .exe, 2 .msi, .deb, .rpm, AppImage installés, moteur lancé, désinstallation vérifiée) |
| News Intelligence (13 sources réelles) | TESTÉ ET FONCTIONNEL |
| Desktop 3.0 | PARTIELLEMENT TESTÉ (build, rendu réel en Chrome, application macOS lancée ; fenêtre native non contrôlée) |
| Gardien de protection 3.0.1 (réinstallation unique) | TESTÉ ET FONCTIONNEL sur le simulateur (test unitaire + bout en bout) ; réaction d'un vrai broker NON VÉRIFIÉE |
| Connecteur 1.30 | PARTIELLEMENT TESTÉ (compilé, protocole vérifié ; jamais exécuté) |
| Ordres DÉMO réels, latence broker | BLOQUÉ PAR UNE DÉPENDANCE EXTERNE (terminal + compte démo) |
| GDELT, Trading Economics, FMP en réel | BLOQUÉ PAR UNE DÉPENDANCE EXTERNE (limite de fréquence, clés) |
| Stratégies et modèles sur marché réel | NON VÉRIFIÉ |

---

## Historique 0.3.0

## POINT DE REPRISE (2026-11-26, après la livraison 0.3.0)

**Où en est le projet.** Les 9 phases de la directive « Master Upgrade » sont faites. Version
0.3.0 livrée, dernier commit `343b866`, `main` identique à `origin/main`
(github.com/designservicelikasi-ops/adonai, dépôt public). 306 tests réussis ; CI 0.3 réussie
sous Windows et Linux, connecteur MQL5 1.20 compilé sans erreur (`TEST_REPORT.md` § 6).
Rien n'est en cours, aucune modification non commitée.

**Attention à l'emplacement.** Le projet vivant est `/Volumes/HIKSEMI/adonai3/adonai/aegis`.
`/Volumes/HIKSEMI/adonai/aegis` est une vieille copie 0.1.0 : ne pas y travailler.

**Avant de reprendre :**
```sh
cd /Volumes/HIKSEMI/adonai3/adonai/aegis && . "$HOME/.cargo/env"
git config core.filemode false   # disque exFAT : sinon tous les fichiers paraissent modifiés
git pull                         # au cas où des commits auraient été faits ailleurs
./scripts/test.sh                # 306 réussis attendus
cd desktop && npm run build      # tsc + Vite sans erreur attendus
```
Si le dossier a été copié ou déplacé avec son `target/`, faire d'abord `cargo clean` : sinon
des binaires de test pointent vers l'ancien chemin (« No such file or directory »).

**Prochaines tâches, dans cet ordre :**
1. **Décider du job macOS de la CI** (`.github/workflows/build.yml`, matrice `test`,
   `macos-14`) : GitHub le refuse pour ce compte (« configuration not supported »), si bien que
   chaque exécution s'affiche « cancelled ». Choix de l'utilisateur : le retirer, essayer
   `macos-latest`, ou le laisser. (Une modification automatique a été bloquée : à faire
   seulement sur demande explicite.)
2. **Essai sur un compte démo MT5** (PC Windows avec MetaTrader 5) : récupérer le `.ex5` dans
   l'artifact `aegis-connector-mt5` de la CI (ou compiler `mt5/` dans MetaEditor), puis suivre
   `docs/MT5_CONNECTOR.md` : `AegisSelfTest` doit afficher « ALL PASSED », puis moteur en
   MONITOR, puis DEMO FULL AUTONOMY (page *Autonomy Commander*). Reporter dans
   `TEST_REPORT.md` ce qui est réellement observé (latence broker, mode de marge, stops).
3. **Données réelles** : collecter l'historique broker par le connecteur, entraîner les
   modèles de probabilité, backtester, lancer la recherche de paramètres (page *Fast
   Learning*). Aucune stratégie n'a encore de preuve sur un marché réel.
4. **Telegram (facultatif)** : créer un bot, `[ops] telegram_chat_id = "…"` dans la
   configuration du serveur, jeton dans la variable `AEGIS_TELEGRAM_TOKEN` (jamais dans un
   fichier), puis page *Notifications* → « Envoyer une notification de test ».
5. Plus tard : regarder les pages Positions / Position Intelligence / Recovery / Terminal MT5
   avec de vraies positions (vues vides seulement) ; essayer Ctrl/Cmd+K au clavier ; remesurer
   la capacité en 0.3 (`cargo test --release -p aegis-core --test capacity -- --ignored
   --nocapture`) ; avertissements de style de clippy (non bloquants).

**Recettes utiles :**
- *État de la CI sans `gh`* :
  `curl -s https://api.github.com/repos/designservicelikasi-ops/adonai/actions/runs?per_page=3`
  puis `…/actions/runs/<id>/jobs` (lecture publique ; les journaux et artifacts demandent un
  compte connecté sur github.com).
- *Contrôle visuel des pages sans fenêtre* : moteur isolé avec une copie de
  `config/aegis.example.toml` (autre `data_dir`, ports 17878/17879, `tls = false`),
  `aegisd --config <copie> run --simulator` ; capturer `/api/v1/summary` et
  `/api/v1/view/<section>` dans `preview-fixtures.json` ; `VITE_AEGIS_PREVIEW=1 npx vite build
  --outDir <dossier hors du dépôt>` ; y copier les captures ; servir le dossier et ouvrir
  `#page=<id>` dans Chrome sans fenêtre (`--force-prefers-reduced-motion`, sinon les panneaux
  animés apparaissent vides sur la capture).
- `aegisd` n'a **pas** d'option `--help` : une option inconnue est ignorée et, sans commande,
  `aegisd` démarre le moteur (en MONITOR) avec `data/` dans le dossier courant. La liste des
  commandes est dans l'en-tête de `crates/aegisd/src/main.rs`.
- Livrables locaux : `RELEASES/` (hors Git sauf son README) ; installateurs Windows/Linux :
  artifacts de la CI.

## RAPPORT FINAL 0.3.0 (2026-11-26) — directive « Master Upgrade »

Audit et plan : `docs/AUDIT_V3.md`. Détail des ajouts : `CHANGELOG.md` (section 0.3.0).
Tests : `TEST_REPORT.md`. Limites : `KNOWN_LIMITATIONS.md` (31 points).

### En une phrase

Les neuf phases de la directive sont réalisées et testées **sur macOS avec le simulateur**
(306 tests, application 0.3.0 compilée) et **par la CI sous Windows et Linux** (connecteur
MQL5 1.20 compilé sans erreur) ; AEGIS **n'est pas encore prêt pour un compte réel** :
le connecteur 1.20 n'a jamais tourné dans un vrai terminal MT5, et aucune stratégie ni aucun
modèle n'a été évalué sur des données de marché réelles.

| Phase | État | Commit |
|---|---|---|
| 1 Audit | fait | `ca159c6` |
| 2 Risk Guardian 2.0 et exécution | fait (testé contre le simulateur) | `5fc84e6` |
| 3 Autonomy Commander | fait | `1129c62` |
| 4 Régimes, multi-unités, structure, scanner | fait | `1729d4a` |
| 5 Micro-Profit 2.0, Recovery & Hedge | fait | `ef768ac` |
| 6 Fast Learning | fait | `81c599a` |
| 7 Multi-actifs, exposition corrélée | fait | `9c80b6d` |
| 8 Desktop blanc et or (25 pages) | fait (contrôle visuel en mode aperçu) | `e09c50b` |
| 9 Validation, Telegram, documentation, livraison | fait ; CI 0.3 réussie (hors macOS refusé) | `152609a` |

### Ce qui est livré

- **Moteur** (`aegisd` 0.3.0) : Risk Guardian 2.0 (risque de portefeuille aux stops, budget
  journalier, réduction après pertes, jours autorisés, garde de protection des stops chez le
  broker, stops structure / volatilité), Autonomy Commander (4 profils, autorisations liées au
  compte, datées, révocables, journal des permissions), régimes détaillés, lecture
  multi-unités, structure de marché, scanner d'opportunités, Micro-Profit 2.0, Recovery &
  Hedge anti-martingale, Fast Learning (recherche de paramètres parallèle, audit de données,
  retour arrière sur dérive), multi-actifs et corrélations, qualité d'exécution, alertes
  webhook et **Telegram** (jeton hors configuration, D42).
- **Connecteur** MQL5 1.20 (protocole 1.2 : mode de marge, latence broker).
- **AEGIS Desktop** 0.3.0 : thème blanc et or, 25 pages en 5 groupes, palette Ctrl/Cmd+K.
- **Documentation** : README, ARCHITECTURE, KNOWN_LIMITATIONS, TEST_REPORT, CHANGELOG,
  DECISIONS (D42), `docs/` (dont AUTONOMY, MARKET_INTELLIGENCE, RECOVERY_HEDGE,
  FAST_LEARNING, MULTI_ASSET).
- **`RELEASES/`** (hors Git, sauf son README) : application et moteur macOS 0.3.0, sources du
  connecteur, documentation, notes de version, empreintes ; la 0.2.0 est rangée dans
  `RELEASES/archive-0.2.0/`.

### Vérifié

- 306 tests automatisés réussis (dont 29 de bout en bout avec le vrai protocole et le
  simulateur), `cargo check --locked` du desktop, `npm run build`.
- Moteur et `AEGIS.app` 0.3.0 compilés sur macOS arm64 ; moteur lancé avec le simulateur :
  backtest, recherche de paramètres, audit de données, modèle de probabilité, autorisation
  DEMO, refus motivés des signaux.
- Les 25 pages rendues avec les vraies réponses du moteur, sans erreur.
- **CI GitHub de la 0.3** (2026-11-26, commit `152609a`) : tests Windows et Linux, moteurs,
  installateurs Windows (NSIS, MSI) et Linux (AppImage, .deb, .rpm) avec installation et
  désinstallation, et **compilation MQL5 du connecteur 1.20 : 0 erreur** — tout réussi
  (`TEST_REPORT.md` § 6). Seul le test macOS est refusé par GitHub pour ce compte.

### NON VÉRIFIÉ

- Connecteur dans un vrai terminal MT5 et sur un compte démo (procédure :
  `docs/MT5_CONNECTOR.md`) ; latence broker réelle.
- Stratégies et modèles sur données réelles.
- Service Windows et VPS ; envoi réel vers Telegram ou un webhook.
- Pages de positions et d'ordres avec de vraies positions ; fenêtre native et Ctrl/Cmd+K au
  clavier.
- Test macOS dans la CI : GitHub refuse le runner `macos-14` pour ce compte (les tests macOS
  sont faits localement). Retirer ou remplacer ce runner dans le workflow est une décision à
  prendre par l'utilisateur.

### Prochaines étapes (dans cet ordre)

1. Décider du job macOS de la CI (refusé par GitHub pour ce compte) : le retirer, essayer
   `macos-latest`, ou le laisser (l'exécution apparaît alors « cancelled »).
2. Compte démo : `AegisSelfTest`, puis MONITOR, puis DEMO FULL AUTONOMY ; reporter les
   mesures dans `TEST_REPORT.md`.
3. Collecter l'historique broker, entraîner, backtester, lancer la recherche de paramètres.
4. Configurer Telegram (`[ops] telegram_chat_id` + variable `AEGIS_TELEGRAM_TOKEN`) et
   envoyer une notification de test.

### Reprendre
```sh
cd aegis && . "$HOME/.cargo/env"
git config core.filemode false     # disque exFAT : ignorer les droits
./scripts/test.sh                  # 306 tests attendus
cd desktop && npm run build
```

---

## Historique 0.2.0

Dernière mise à jour : 2026-11-18. Référence : spécification v2 (`docs/SPECIFICATION.md`),
audit et plan (`docs/AUDIT_V2.md`). Ce fichier permet de reprendre le travail sans perdre le
contexte et répond à la partie XVIII de la spécification. **Tout résultat ci-dessous a été
observé ; ce qui ne l'a pas été est marqué NON VÉRIFIÉ, avec la raison et la procédure.**

## Mise à jour du 2026-11-21 — cerveau micro-profits (branche `cerveau-micro-profits`)

Ajout du **cerveau micro-profits** (`crates/aegis-brain`, `crates/aegis-core/src/brain.rs`,
page *Cerveau IA*) : il choisit la cible de chaque signal sur EURUSD pour un gain **net** de
0,08 à 2,00, apprend des transactions clôturées (frais réels, correction des probabilités,
contextes perdants) et réentraîne le modèle de probabilité toutes les 24 h ; une meilleure
version est **proposée**, jamais activée sans l'utilisateur (choix de l'utilisateur, D33).
Désactivé par défaut : `[brain] enabled = true`, et baisser `min_net_expected_profit`
(≈ 0,01) sinon les micro-gains sont refusés.

Vérifié : 237 tests (dont 2 de bout en bout : transaction du cerveau exécutée, clôturée et
apprise ; version proposée puis activée par l'utilisateur seulement) ; essai du moteur avec
le simulateur : réentraînement, proposition, activation, refus motivés des signaux sans
probabilité calibrée ; page *Cerveau IA* affichée avec ces données réelles.
**NON VÉRIFIÉ** : comportement sur un vrai compte démo MT5 (même raison que § 7-8) ; aucune
transaction du cerveau basée sur le modèle de scénario n'a été observée en direct (les
signaux de l'essai étaient refusés à juste titre : côté vente non calibré, espérance négative
côté achat).

## En une phrase

Le logiciel est complet et testé **sur macOS avec le simulateur** (223 tests, application
compilée et lancée, capacité mesurée) ; il **n'est pas encore livrable au sens de la
spécification** car trois vérifications exigent des environnements absents de la machine de
développement : builds/installateurs Windows et Linux (pipeline CI prêt, jamais exécuté faute
de dépôt distant), compilation du connecteur MQL5 et essai sur un vrai compte démo MT5.

## 1. Architecture réellement réalisée

Trois composants (détail : `ARCHITECTURE.md`) :

- **AEGIS ENGINE** — `aegisd`, workspace Rust de 16 crates : marché, 9 stratégies, Probability
  Engine, risque (objectif quotidien, gestion des positions), exécution, journal, performance,
  actualités, Shadow, données (SQLite), API Axum + TLS, service Windows/systemd, surveillance.
- **AEGIS CONNECTOR** — `mt5/AegisConnector.mq5` 1.10 (protocole 1.1).
- **AEGIS DESKTOP** — `desktop/` : Tauri 2 + React 18 + TypeScript + Tailwind, client épinglé de
  l'API, moteur local embarqué lancé en processus détaché.

## 2. Modules opérationnels (vérifiés par des tests exécutés)

| Module | Preuve |
|---|---|
| Market Intelligence (ticks, bougies M1–H1, ATR, volatilité, momentum, tendance, Bollinger, supports/résistances, régimes, qualité) | `aegis-market` 18 tests ; e2e |
| Strategy Engine — 9 stratégies (EMA crossover, RSI momentum, suivi de tendance, breakout, pullback, retour à la moyenne RSI et Bollinger, rejet S/R, volatilité) | `aegis-strategy` 20 tests (un scénario par stratégie, pas de regard vers le futur) |
| Probability Engine — P(TP avant SL), Brier, log loss, fiabilité, walk-forward, calibration, versions, retour arrière | `aegis-probability` 10 tests ; e2e `probability_models_…` ; essai en release (§ 12) |
| Entry Intelligence — BUY / SELL / WAIT | e2e ; observé dans l'interface |
| Position Intelligence — HOLD / SECURE / ADJUST SL / ADJUST TP / CLOSE | `aegis-risk` 7 tests ; e2e (stop sécurisé constaté sur le simulateur) |
| Risk Engine (toutes les limites de la partie VIII) | `aegis-risk` 47 tests |
| Execution Engine (idempotence, partiels, rejets, inconnu, réconciliation) | `aegis-execution` 10 tests ; e2e |
| Micro Profit Engine (coûts, espérance nette) | `aegis-risk` costs ; capacité (§ 12) |
| Daily Goal Manager (brut/net, restant, politiques) | `aegis-risk` goal ; e2e |
| News Intelligence | `aegis-news` 5 tests + lecture réelle (125 événements) ; e2e suspension |
| Shadow Intelligence (champion/challenger, opportunités manquées, analyses) | `aegis-shadow` 5 tests ; e2e indépendance et refus de promotion |
| Learning (versions de jeux de données et de modèles, calibration, dérive, retour arrière) | `aegis-data` journal ; `aegis-learning` 12 tests |
| Base de données et historique (journal, performance) | `aegis-data` 14 tests ; `performance` 4 tests ; e2e |
| API sécurisée (TLS épinglé, jeton, limitation, chemins confinés) | `aegisd` tests `api`, `tls_api` ; essai réel avec `openssl` |
| Fonctionnement continu (heartbeat, sauvegardes, alertes, CPU/RAM, unité systemd) | e2e `unattended_operation_…` ; tests `monitor`, `service` |
| Desktop | compilé (`AEGIS.app`), lancé ; 10 pages rendues avec des données réelles du moteur |

## 3. Modules partiels

| Module | Ce qui manque |
|---|---|
| Connecteur MT5 | écrit et aligné sur le protocole 1.1, **jamais compilé** (pas de MetaEditor) |
| Service Windows | écrit, **jamais compilé** (code Windows uniquement) |
| News | pas d'interprétation par modèle de langage (option, voir `DECISIONS.md` D30) ; la source ne publie pas les valeurs réelles |
| Shadow | forward papier sans slippage, positions papier non persistées entre deux redémarrages |

## 4. Modules non réalisés

Aucun module de la spécification n'est absent. Non réalisés : l'interprétation des actualités
par modèle de langage (facultative) ; un modèle ONNX (la régression logistique suffit, D10/D24).

## 5. Résultats des tests

**223 réussis, 0 échoué** (`./scripts/test.sh`) + 2 tests lancés à part (réseau, capacité),
réussis. TypeScript : `tsc --noEmit` sans erreur. Détail par module : `TEST_REPORT.md`.

## 6. Résultats de compilation

| Cible | État |
|---|---|
| Moteur macOS arm64 (release) | **Vérifié** — 13,5 Mo |
| AEGIS Desktop macOS arm64 (`.app`) | **Vérifié** — 21,5 Mo, moteur embarqué |
| Moteur et installateurs Windows x64 (.exe NSIS, .msi) | **NON VÉRIFIÉ** — job CI `server`/`desktop` |
| Moteur et paquets Linux x64 (AppImage, .deb, .rpm) | **NON VÉRIFIÉ** — job CI `server`/`desktop` |
| Connecteur MQL5 (.ex5) | **NON VÉRIFIÉ** — job CI `mql5` |

## 7. Tests MT5

**NON VÉRIFIÉ.** Aucun terminal MT5 disponible. Couverture actuelle : tests de compatibilité
qui rejouent exactement les trames produites par le code MQL5 (protocoles 1.0 et 1.1) et
toute la chaîne contre le simulateur. Procédure : `docs/MT5_CONNECTOR.md`.

## 8. Tests DEMO

**NON VÉRIFIÉ** sur un compte de démonstration réel. DEMO AUTO a fonctionné contre le
simulateur (e2e et 10 minutes d'exécution observées).

## 9. Builds Windows

**NON VÉRIFIÉS.** `.github/workflows/build.yml` construit sur `windows-latest` : moteur,
installateurs NSIS et MSI, installation silencieuse, présence d'`aegisd.exe`, désinstallation,
compilation MQL5. Il faut pousser le dépôt sur GitHub pour l'exécuter.

## 10. Builds Linux

**NON VÉRIFIÉS.** Même pipeline sur `ubuntu-22.04` : AppImage, .deb, .rpm ; installation et
désinstallation du .deb.

## 11. Fichiers livrables

`RELEASES/` (ne contient que des fichiers réellement produits, voir `RELEASES/README.md`) :
application macOS (zip), moteur macOS, sources du connecteur, documentation, notes de version.
Aucun fichier Windows ni Linux : ils n'existent pas encore.

## 12. Performances mesurées (macOS arm64, release)

| Mesure | Valeur |
|---|---|
| 2 000 allers-retours (entrée + sortie) par la chaîne complète, broker simulé | 1,66 s ; médiane 0,76 ms, p99 2,47 ms, max 4,76 ms |
| Décision de risque | médiane 7 µs |
| Entraînement P(TP avant SL), 8 000 bougies, 40 scénarios, 5 plis | 1,4 s |
| Moteur au repos avec simulateur | ≈ 23 Mo de mémoire |
| Latence MT5 / broker | **non mesurée** (compte démo requis) |

## 13. Limites connues

`KNOWN_LIMITATIONS.md` (25 points). Les plus importantes : rien n'est validé sur données de
marché réelles ; liaison MT5 non chiffrée (boucle locale ou tunnel) ; commission à saisir.

## 14. Problèmes restants

1. Exécuter le pipeline CI (Windows, Linux, MQL5) et corriger ce qu'il révélera — en
   particulier la compilation MQL5, écrite sans compilateur.
2. Essai complet sur compte démo (procédure : `MT5_CONNECTOR.md`).
3. Collecte d'historique broker, entraînement, backtests réels, Shadow sur bougies réelles ;
   aucune stratégie n'a de preuve réelle aujourd'hui.
4. Installer le service sur un VPS et éprouver le redémarrage automatique.

## 15. Instructions d'installation

`docs/INSTALLATION_WINDOWS.md`, `docs/INSTALLATION_LINUX.md` ; depuis les sources :
`./scripts/setup.sh` puis `./scripts/run.sh`.

## 16. Instructions de déploiement VPS

`docs/VPS_DEPLOYMENT.md` : `packaging/windows/install-service.ps1` (ou
`packaging/linux/install.sh`), pare-feu limité à votre adresse, `aegisd pairing`, connexion du
desktop.

## Comment reprendre

```sh
. "$HOME/.cargo/env"
./scripts/test.sh                                    # 223 tests
cargo run -p aegisd -- run --simulator               # moteur + simulateur
./scripts/desktop-dev.sh                             # interface en développement
cargo test --release -p aegis-core --test capacity -- --ignored --nocapture
```

Lire d'abord `README.md`, `ARCHITECTURE.md`, `DECISIONS.md` (D21–D30 pour la 0.2), puis
`docs/DEVELOPER_MANUAL.md`.

## Historique des phases (spécification v2)

| Phase | Contenu | Commit |
|---|---|---|
| 0 | audit, spécification v2, correctif d'environnement des tests | `a3c0a5f`, audit |
| A | objectif quotidien, brut/net, limites étendues, protocole 1.1 | `7471155` |
| B | 6 stratégies, Position Intelligence | `c6133bb` |
| C | Probability Engine, Entry Intelligence, journal | `3ceaa23` |
| D | performance | `cea3775` |
| E | News Intelligence | `78b0f43` |
| F | Shadow, paramètres de stratégie | `a3832a2` |
| G | API, TLS, service, ops | `d988c11` |
| H | AEGIS Desktop, CI, packaging, documentation | `24ebcf7` |
| I | capacité, version 0.2.0 | `2f680c4` |
| K | documentation finale, `RELEASES/` | dernier commit |
