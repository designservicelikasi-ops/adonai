# Guide MetaTrader 5 (AEGIS V1, connecteur 1.33, protocole 1.5)

## Ce que fait le connecteur

`mt5/AegisConnector.mq5` est un Expert Advisor qui ne décide jamais rien : il transmet les
données du terminal au moteur AEGIS et exécute **seulement** les instructions authentifiées,
non expirées et non dupliquées.

Nouveau en 1.33 (AEGIS V1, phase 2 — collecte des données dès la connexion) :

- **Collecte automatique de l'historique** : dès que la fiche d'un instrument arrive, le moteur
  demande au terminal ses bougies **M1 et M2** (la M2 est servie à partir de la 1.33) puis
  cherche dans son archive les périodes des dernières `collect.history_hours` heures (24 par
  défaut) qu'il ne possède pas, et les demande au terminal **une plage à la fois**
  (`collect.chunk_minutes`, 60 par défaut) avec `CopyTicksRange`.
- Chaque demande porte un identifiant (`rid`) ; le connecteur le recopie dans chaque tick et
  termine sa réponse par `tick_range_end` (nombre de ticks envoyés, ou l'erreur de
  `CopyTicksRange`). Le moteur compare le nombre annoncé au nombre reçu : une réponse
  incomplète, en erreur ou sans fin (délai `collect.request_timeout_s`) est redemandée, puis
  signalée en échec après `collect.max_attempts` essais.
- Une plage **sans tick** est enregistrée comme confirmée vide (week-end, profondeur
  d'historique du broker) : ce n'est pas un trou à combler, rien n'est inventé.
- Les ticks d'historique vont **seulement dans l'archive** (sans doublon : ceux déjà archivés
  sont sautés) ; ils ne passent jamais par l'analyse en direct, les bougies en formation ou
  les stratégies.
- La collecte fonctionne en mode MONITOR, sans stratégie lancée, et reprend à chaque
  reconnexion en relisant l'archive (seules les périodes encore absentes sont redemandées).
- Avec un connecteur **antérieur à 1.33**, la collecte automatique n'est **pas** lancée (ses
  réponses ne se distinguent pas d'une récupération de trou) ; la raison est affichée dans
  *Tick Data Lab → Collecte de l'historique* ; la collecte en direct continue.
- Suivi : *Tick Data Lab → Collecte de l'historique (AEGIS V1)* (plages demandées, ticks
  reçus / archivés / déjà présents, plages vides, échecs, périodes disponibles et
  manquantes, bougies M1/M2 et leurs trous), API `GET /api/v1/view/collect`, commande
  `collect_history {symbol, hours}`.
- Mise à jour : copier `AegisConnector.mq5` et `AegisProtocol.mqh` dans
  `MQL5/Experts/AEGIS/`, compiler, retirer l'EA du graphique puis le remettre ; le journal
  doit afficher `AEGIS connector 1.33 started`.

Nouveau en 1.32 (AEGIS 4.1) :

- **Sonde de liaison** : le moteur envoie `ping` toutes les 5 s, le connecteur répond `pong`.
  *Terminal MT5 → Liaison AEGIS ↔ MT5* affiche l'aller-retour (dernier, moyenne, médiane, p95,
  max) et les sondes perdues. Mesure locale : ni broker ni marché. Avec un connecteur 1.31 :
  « non mesuré ».
- **Fiche d'instrument complète seulement** : juste après le démarrage de MT5, une valeur de la
  fiche (point, valeur du tick, volumes…) peut être nulle ; la 1.31 l'envoyait et le moteur
  fermait la session. La 1.32 la retient (« specification of … not loaded by the terminal yet … retry in 1 s »
  dans le journal de l'EA) et la renvoie chaque seconde.
- Mise à jour : copier `AegisConnector.mq5` (et `AegisProtocol.mqh`) dans
  `MQL5/Experts/AEGIS/`, compiler, **retirer l'EA du graphique puis le remettre** ; le journal
  doit afficher `AegisConnector 1.32`.

Nouveau en 1.31 (AEGIS 3.0.2) :

- **Plus de fausse coupure « engine silent »** : la 1.30 calculait les durées par une
  soustraction non signée ; une lecture d'horloge prise *après* `now` donnait une durée
  immense et le connecteur se déconnectait toutes les ~5 s (constaté sous Wine le
  2026-12-03). Toutes les durées passent désormais par `Elapsed()` (dans
  `AegisProtocol.mqh`, vérifiée par `AegisSelfTest`).
- Envoi partiel repris jusqu'au bout ; une fermeture par le moteur pendant l'attente du
  `welcome` est détectée immédiatement (au lieu d'attendre 5 s).

Côté moteur (3.0.2), pour la même connexion :

- **Reconnexion du même compte acceptée** : une nouvelle connexion authentifiée du même
  compte et du même serveur remplace la session précédente (qui reçoit `bye`) au lieu d'être
  refusée par « un terminal est déjà connecté ». Un autre compte reste refusé. Si **deux EA du
  même compte** tournent en même temps, ils se remplaceraient sans fin : après 3
  remplacements en 60 s, le nouveau venu est refusé avec « retirez l'EA AegisConnector en
  double » et la session en place est gardée.
- **Historique demandé une seule fois** par instrument et unité de temps (et par compte) à
  chaque démarrage du moteur ; aux reconnexions suivantes, seulement les bougies postérieures
  à la dernière connue (+ 2).
- **Alerte « solde trop petit »** à la connexion du compte et à chaque changement de solde
  (voir plus bas), et au premier vrai refus `taille_position`.

Nouveau en 1.30 (AEGIS 3.0, tick-first) :

- **Aucun tick perdu** : à chaque événement `OnTick` *et* à chaque passage du minuteur, le
  connecteur lit avec `CopyTicks` tous les ticks arrivés depuis le dernier envoyé. MQL5 peut
  regrouper plusieurs `NewTick` en un seul événement : relire l'historique des ticks du
  terminal est la seule façon de ne rien manquer. Les ticks de la même milliseconde déjà
  envoyés sont comptés et sautés.
- Chaque tick porte `bid`, `ask`, `last`, `vol` (volume réel), `flags` (MqlTick), l'heure du
  broker convertie en UTC et un **numéro de séquence** par instrument (`tseq`, repart à 1 à
  chaque connexion).
- **Récupération** : si le moteur voit un trou dans la numérotation (trames perdues), il
  envoie `tick_req {symbol, from, to}` ; le connecteur relit la plage avec
  `CopyTicksRange` et renvoie les ticks marqués `rec = true`. Le moteur les archive (Tick
  Data Lab) mais ne les réinjecte jamais dans l'analyse en direct (ils sont dans le passé).
- Page *Tick Data Lab* → « Récupérer (CopyTicksRange) » : demande jusqu'à 168 h d'historique
  de ticks au terminal, par tranches d'une heure, pour la recherche et les backtests.

Un connecteur 1.20 reste accepté par le moteur 3.0 (les nouveaux champs valent 0), mais il
perd des ticks : mettez-le à jour.

## Installation (compte DÉMO d'abord)

1. Copier `mt5/AegisConnector.mq5`, `mt5/AegisProtocol.mqh` et `mt5/AegisSelfTest.mq5` dans
   `MQL5/Experts/AEGIS/` du terminal (Fichier → Ouvrir le dossier des données). Ou prendre le
   `.ex5` compilé dans l'artifact `aegis-connector-mt5` de la CI GitHub.
2. Compiler dans MetaEditor (F7) : 0 erreur attendu (la CI le vérifie à chaque version).
3. Lancer le script `AegisSelfTest` : il doit afficher `ALL PASSED` (HMAC, dérivation de clé,
   analyse des trames).
4. Outils → Options → Expert Advisors : autoriser le trading algorithmique et ajouter l'adresse
   du moteur (ex. `127.0.0.1`) aux URL autorisées pour les sockets.
5. Démarrer le moteur (`aegisd run`).
6. **Produire le fichier de réglages de l'EA** (`.set`) : dans AEGIS Desktop, *Terminal MT5* →
   « Exporter les réglages MT5 (.set) » (le fichier va dans Téléchargements), ou en ligne de
   commande :
   `aegisd --config config/aegis.toml connector-preset --out AEGIS-connector.set [--host ADRESSE]`.
   Il contient l'hôte, le port, la clé partagée, les instruments et le magic du moteur
   (`InpAllowRealAccount=false`, toujours). Copiez-le dans `MQL5/Presets` du terminal.
   Le fichier contient la clé : ne le partagez pas.
7. Glisser `AegisConnector` sur un graphique ; onglet **Paramètres** → **Charger** → choisir
   `AEGIS-connector.set` → **OK** (« Enregistrer » n'applique rien : c'est **OK** qui lance
   l'EA). On peut aussi saisir les paramètres à la main (hôte, port, clé, symboles séparés par
   des virgules, magic identique à la configuration du moteur), sauf sous Wine : voir
   ci-dessous. `InpAllowRealAccount` reste à `false` : sur un compte réel, aucune nouvelle
   entrée n'est exécutée.
8. **Un seul EA AegisConnector par compte.** Un EA laissé sur un autre graphique (il est
   rechargé avec le profil au démarrage de MT5) ferait un doublon : le moteur le refuse.

## MetaTrader 5 sur Mac (Wine)

MetaQuotes fournit MT5 pour macOS dans une couche Wine : le connecteur reste un EA Windows,
le moteur et AEGIS Desktop sont les versions macOS. Constaté le 2026-12-03 (MT5 build
6275 puis 6368, Wine 11.7) :

- **Dossier de données** : `~/Library/Application Support/net.metaquotes.wine.metatrader5/drive_c/Program Files/MetaTrader 5`
  (pas `AppData` : MT5 y tourne en mode portable). Fichiers de l'EA dans
  `MQL5/Experts/AEGIS/`, réglages dans `MQL5/Presets/`.
- **La clé partagée ne se colle pas** dans la boîte de dialogue de l'EA (champ vide puis
  `INIT_PARAMETERS_INCORRECT`, 3 fois sur 3) : utiliser le fichier `.set` (étape 6), qui se
  charge (« 7 inputs read from expert … set file » dans le journal).
- **Compilation en ligne de commande**, depuis le dossier de données (un chemin absolu avec
  espaces ne produit rien) :
  `wine metaeditor64.exe /portable /compile:"MQL5\Experts\AEGIS\AegisConnector.mq5" /log`
  (`wine` = `/Applications/MetaTrader 5.app/Contents/SharedSupport/wine/bin/wine`,
  `WINEPREFIX` = `~/Library/Application Support/net.metaquotes.wine.metatrader5`). Le
  résultat est dans `MQL5/Experts/AEGIS/AegisConnector.log` (UTF-16).
- Une compilation en ligne de commande **ne recharge pas** l'EA déjà attaché : le retirer
  du graphique puis le remettre.
- **Connecteur 1.34 (AEGIS V1, phase 5)** : accepte une entrée sans stop-loss **seulement** si
  son identifiant commence par `v1-` **et** que le compte est un compte DÉMO ; toute autre
  entrée exige toujours SL et TP. Compilé le 2026-12-08 par MetaEditor sous Wine : 0 erreur,
  0 avertissement.
- **Changer de compte (ouvrir un nouveau compte démo) change le profil** : MT5 retire l'EA du
  graphique et coupe le trading algorithmique (« automated trading is disabled because profile
  has been changed », constaté le 2026-12-08). Remettre l'EA sur le graphique EURUSD, charger
  `AEGIS-demo-mac.set` (onglet Paramètres → Charger), cocher « Autoriser le trading
  algorithmique » et rallumer le bouton « Algo Trading ».
- **Self-test sans clic** : copier `AegisSelfTest.ex5` dans `MQL5/Scripts/AEGIS/`, écrire un
  fichier `aegis-selftest.ini` (`[StartUp]`, `Script=AEGIS\AegisSelfTest`,
  `ShutdownTerminal=1`) et lancer `wine terminal64.exe /portable /config:aegis-selftest.ini` :
  le résultat est dans `MQL5/Logs/AAAAMMJJ.log` (« closes terminal with code 1 » est l'arrêt
  demandé, pas une erreur).
- La liaison MT5 ↔ serveur MetaQuotes a été perdue 8 fois dans la journée (ping ~200 ms) ;
  AEGIS bloque les entrées pendant la resynchronisation (~2,5 s).

## Solde minimal

Le moteur dimensionne chaque position sur un budget de risque (`risk_per_trade_pct` de
l'équité, 0,5 % par défaut). Si le **volume minimum** du broker (souvent 0,01 lot) avec le stop
d'une stratégie risque plus que ce budget, l'entrée est refusée (`taille_position`). Le
moteur le dit une fois, par une alerte :

- à la connexion du compte et à chaque changement de solde : estimation avec le stop le plus
  serré des stratégies intégrées (1,2 × ATR14 sur la plus petite unité de signal) et le stop
  courant (2 × ATR14 sur la plus grande), frais compris, avec le solde minimal conseillé ;
- au premier vrai refus `taille_position` d'un signal, chiffré avec son stop réel.

Exemple réel (2026-12-03) : compte démo de 50 USD → budget 0,25 USD ; stops des stratégies
de 2 à 8,5 pips ; 0,01 lot EURUSD avec 3,5 pips de stop + 7 USD/lot de commission ≈ 0,44 USD :
toutes les entrées refusées. Pour un essai DÉMO, prévoir **au moins 1 000 USD** (ou décider
explicitement d'un autre risque par transaction).

## Scénario de validation DÉMO (à réaliser et à consigner dans TEST_REPORT.md)

| # | Étape | Où le voir |
|---|---|---|
| 1 | EA compilé, `AegisSelfTest` = ALL PASSED | journal Experts |
| 2 | Moteur démarré en MONITOR | barre supérieure |
| 3 | Terminal connecté, compte et instruments reçus | barre supérieure, *Execution Center → Terminal MT5* |
| 4 | Ticks reçus, numérotés, sans manque | *Live Market* → qualité du flux (`manquants` = 0, délai de réception médian) |
| 5 | Archive : lot écrit puis vérifié | *Tick Data Lab* → « Vérifier toute l'archive » |
| 6 | DEMO AUTO accordé (*Risk Control → Autonomy Commander*) | barre supérieure |
| 7 | Backtest tick sur ticks réels ; stratégie promue en Démo seulement si validée | *Backtesting → Backtest tick*, *Strategy Lab* |
| 8 | Opportunité → contrôles → Risk Guardian → ordre DÉMO | *AI Intelligence* (verdict du pipeline) |
| 9 | Exécution réelle visible dans MT5 (ticket, prix, glissement, latence broker) | *Execution Center* |
| 10 | Exit Intelligence : SECURE / CLOSE justifiés | *Execution Center → Exit Intelligence* |
| 11 | Clôture : résultat net réel, frais | *Trade History* |
| 12 | Expérience apprise | *Fast Learning* (journal) |
| 13 | Débrancher le réseau 30 s : déconnexion détectée, entrées bloquées | alertes |
| 14 | Reconnexion : numérotation repartie à 1, réconciliation des positions | *Execution Center*, journal |

**Ne jamais utiliser un compte réel pour ces essais.** LIVE AUTO est désactivé par défaut
(`[safety] live_trading_enabled = false`) et n'est jamais restauré après un redémarrage.

## Ce qui a été vérifié et ce qui ne l'a pas été

- **1.32 (2026-12-07)** : 0 erreur, 0 avertissement (MetaEditor build 6368 sous Wine) ;
  connecté en réel (compte démo, MONITOR) : session en 151 ms, aller-retour médian 16,4 ms
  (p95 17,7 ms) puis 61,4 ms après un redémarrage du moteur, 0 sonde perdue, 0 tick manquant ;
  fermeture de MT5 et redémarrage du moteur rattrapés. Détails : `docs/SPRINT1_REPORT.md`.
  **Non vérifié** : renvoi de la fiche incomplète en réel (non reproduit), Windows natif.

- Compilation MQL5 1.31 : 0 erreur, 0 avertissement par MetaEditor (build 6368) sous Wine
  sur le Mac le 2026-12-03 ; vérifiée aussi par la CI à chaque version (voir TEST_REPORT.md).
- `AegisSelfTest` 1.31 : ALL PASSED dans le vrai terminal (build 6368), y compris les 4 cas
  `Elapsed`.
- Format exact des trames 1.3 : vérifié par `crates/aegis-protocol/tests/mql5_compat.rs`.
- Flux numéroté, trous, récupération, archive : vérifiés de bout en bout contre le
  simulateur (même protocole) — `tick_first_pipeline_recovers_lost_ticks_archives_backtests_and_learns`.
- **Vérifié en réel sur compte DÉMO** (Mac, Wine, 2026-12-03, voir TEST_REPORT.md § E) :
  étapes 1 à 4 du scénario, 43,6 min sans reconnexion avec la 1.31, 13 295 ticks sans manque,
  30 min en DEMO AUTO sans ordre (stratégies au stade Recherche, solde 50 USD) ; puis avec la
  3.0.2 : fichier `.set` produit par AEGIS chargé par MT5, refus du doublon de connecteur,
  historique incrémental aux reconnexions.
- **Non vérifié** : étapes 5 à 14 (ordres DÉMO réels, sortie, clôture, débranchement réseau),
  PC Windows.
