# Historique des versions

## AEGIS V1 — version Windows x64 portable — 2026-12-08

- `scripts/build-windows-from-mac.sh` : compilation croisée Windows (zig, cible
  `windows-gnu`) depuis le Mac ; dossier portable `AEGIS-V1-windows-x64` (moteur testé sous
  Wine, interface non ouverte sur Windows).

## AEGIS V1 — phase 6 (en cours, non publiée) — 2026-12-08 : interface V1

- **AEGIS Desktop : section « AEGIS V1 »**, première et ouverte au démarrage (les sections
  4.1 restent sous « Avancé ») : Tableau de bord, Stratégie (bougies M1/M2 en cours, fin de
  fenêtre, prochaine entrée, décisions expliquées), Positions, Historique (ordres et clôtures
  V1 enregistrés, dernier rapport de backtest), Paramètres (formulaire validé par le moteur),
  Centre de contrôle (Connecter MT5, Démarrer la collecte, Lancer le backtest, Démarrer le
  mode démo, Arrêter la stratégie, Arrêt d'urgence). Décision D55.
- **Moteur** : commandes `v1_demo_start` et `v1_stop` (atomiques, tracées dans l'audit).
- Mode RÉEL affiché verrouillé ; « Connecter MT5 » prépare le fichier `.set` de l'EA et montre
  l'état réel de la liaison (aucune connexion simulée, aucun mot de passe).

## AEGIS V1 — phase 5 (en cours, non publiée) — 2026-12-08 : exécution DÉMO

- **Ordres V1 sur compte DÉMO** : mode V1 `demo` accepté sur un compte démo (ou le
  simulateur) ; les entrées partent seulement si le moteur est en DEMO AUTO. Ordre au marché,
  volume fixe, TP, **sans stop-loss individuel**, décision et ordre enregistrés avant l'envoi,
  identifiant `v1-<symbole>-<minute>` (jamais deux ordres pour une minute). Décision D54.
- `aegis-execution` : `submit_v1_entry`, `unsettled_entries` ; protocole : entrée sans stop
  valide pour un identifiant `v1-` seulement.
- **Connecteur MQL5 1.34** : entrée V1 sans stop acceptée sur compte DÉMO uniquement.
- Garde « stop manquant » et gestion des positions : exemption tracée des positions V1.
- Ordres en vol comptés comme positions ; rejet / non-exécution → horloge de nouvelle entrée
  restaurée ; nouveau paramètre `max_slippage_points` (20).
- Vue `v1` : `orders` (ordres envoyés et leur sort), `execution_block`, `in_flight`, compteurs
  `sent`, `not_sent`, `filled`, `rejected`, `closed`, `closed_tp`.

## AEGIS V1 — phase 4 (en cours, non publiée) — 2026-12-08 : backtest V1 sur ticks archivés

- **Backtest V1** (`aegis-v1/src/backtest.rs`) : même code que le direct, TP seul, 5 positions,
  10 min, spread réel, commission et swap, positions ouvertes jamais fermées artificiellement,
  segments continus aux trous de l'archive, « données insuffisantes » si besoin. Décision D53.
- **Moteur** : commande `v1_backtest` (en tâche de fond), rapport dans la vue `v1` et dans
  `<data_dir>/v1-backtest-last.json`, journal d'audit.
- **Archive** : les ticks en direct déjà archivés (renvoyés par MT5 après une reconnexion
  pendant la collecte) ne sont plus réécrits (`TickLab::write_new`).

## AEGIS V1 — phase 3 (en cours, non publiée) — 2026-12-08 : stratégie M1/M2 V1 en observation

- **Nouveau crate `aegis-v1`** : paramètres validés et enregistrés (`v1-settings.json`),
  signal M1/M2 à la fin d'une fenêtre de 5 ou 10 s (une fois par minute), règle des 10 minutes,
  5 positions comptées sur le compte, protections globales expliquées, identifiant d'ordre
  anti-doublon, état relu après redémarrage (`v1-state.json`). Décision D52.
- **Moteur** (`aegis-core/src/v1.rs`) : la V1 tourne sur chaque tick en direct de son symbole ;
  coupures et ticks manquants signalés comme trous ; vue `GET /api/v1/view/v1` ; commande
  `v1_set_settings`. **Aucun ordre envoyé** (mode BACKTEST ; DÉMO refusé jusqu'à la phase 5).
- Corrections trouvées pendant l'essai réel : prudence excessive après une coupure ; ticks
  rejoués par MT5 à la reconnexion pris pour des données fraîches.

## AEGIS V1 — phase 2 (en cours, non publiée) — 2026-12-07 : collecte des données dès la connexion

Audit de départ : `docs/AUDIT_V1.md`.

- **Collecte automatique de l'historique de ticks** à chaque connexion (`[collect]`, nouveau
  module `aegis-core/src/collect.rs`) : périodes manquantes de l'archive sur les dernières
  `history_hours` heures, demandées une plage à la fois, réponse complète vérifiée (nombre
  annoncé = nombre reçu), relance puis échec signalé, plages vides confirmées, aucun doublon,
  jamais d'injection dans l'analyse en direct. Reprise à chaque reconnexion.
- **Couverture de l'archive** (`aegis-ticklab`) : périodes disponibles / manquantes / sans tick
  chez le broker, plages confirmées enregistrées dans `<SYMBOLE>/coverage.json`, oubliées
  avec les données par la rétention.
- **Unité M2** (`Timeframe::M2`) : bougies M2 construites en direct, demandées au terminal,
  enregistrées ; M1 et M2 toujours présentes même si la configuration ne les liste pas.
- **Protocole 1.5 / connecteur 1.33** : `rid` sur `tick_req` et les ticks d'historique,
  trame `tick_range_end`, M2 servie par `history_req`.
- `collect_tick_history` (bouton « Récupérer » du Tick Data Lab) passe par le collecteur V1
  avec un connecteur 1.33 ; comportement 3.0 conservé avec un connecteur plus ancien.
- Bureau : panneau « Collecte de l'historique (AEGIS V1) » dans *Tick Data Lab*.

## 4.1.0 — 2026-12-07 (AEGIS NEXUS, Sprint 1 : liaison MT5 mesurée, M1/M2, Telegram, MCP, publication)

Rapport complet : `docs/SPRINT1_REPORT.md`. Décisions : D48 à D51.

- **Liaison AEGIS ↔ MT5 mesurée** (protocole 1.4) : sonde `ping` / `pong` toutes les 5 s,
  aller-retour mesuré sur l'horloge monotone du pont ; moyenne, médiane, p95, max, sondes
  perdues ; « non mesuré » avec un connecteur < 1.32 (qui ignore la sonde sans erreur).
  Panneau « Liaison AEGIS ↔ MT5 » dans *Terminal MT5*, champ `connection.link` de l'API.
- **Connecteur MQL5 1.32** : répond aux sondes ; ne transmet plus une fiche d'instrument
  incomplète juste après le démarrage de MT5 (défaut constaté en réel : le moteur fermait la
  session) et la renvoie chaque seconde jusqu'à ce qu'elle soit complète.
- **Stratégie BASE M1/M2 COULEUR** (`m1m2_color`) : M1 et M2 rouges en même temps → SELL,
  vertes → BUY ; bougies en formation (par défaut) ou clôturées ; corps minimal, part écoulée,
  sens autorisés, unités de 1 à 60 min ; **sans stop individuel** par défaut (protections
  globales et stop d'urgence du Risk Guardian conservés) ; raison chiffrée de chaque signal et
  de chaque WAIT. La bougie M1 en formation est fournie aux stratégies en direct, dans le
  Strategy Studio, dans Quick Lab et dans le rejeu des backtests ticks.
- **Bot Telegram en lecture seule** (`[telegram]`) : `/status /connection /results /positions
  /history /performance /risk /help`, utilisateurs autorisés en conversation privée,
  notifications (connexion, positions, ordres, protections, backtests, rapport périodique)
  limitées en fréquence et dédoublonnées ; aucune commande de trading, de limite ou de mode
  réel ; jeton dans une variable d'environnement. Guide : `docs/TELEGRAM.md`.
- **Serveur MCP** `aegisd mcp` (JSON-RPC 2.0 sur stdio) : 15 outils, permissions `read`,
  `analysis`, `candidates`, `backtest`, `demo` (`real` refusée), journal
  `logs/mcp-audit.jsonl`. Guide : `docs/MCP.md`.
- **CI / publication** : une étiquette `v*` crée la **GitHub pre-release** avec les fichiers
  réellement produits (installateurs Windows / Linux, macOS si le runner est disponible,
  moteurs, connecteur, `SHA256SUMS.txt`) ; les jobs macOS sont facultatifs et ne bloquent plus.
- **Desktop** : thème **AEGIS NEXUS** (graphite profond, cyan électrique, ambre pour les
  avertissements) ; panneau « Bot Telegram » dans *Notifications*.
- Tests : **397 réussis, 0 échec** (`./scripts/test.sh`, Mac arm64).

## 4.0.0 — 2026-12-06 (version finale : Strategy Studio, objectifs, profils, assistant, thèmes)

Guide : `docs/STRATEGY_STUDIO.md`. Décisions : D43 à D47.

- **Six stratégies nommées** (`aegis-tick/named.rs`) : V1 BASE, V2 TICK MOMENTUM (ticks
  seulement, confirmation sur N observations), V3 PULLBACK, V4 RANGE, V5 TREND, V6 ADAPTIVE
  (choisit une stratégie selon le régime des bougies, la qualité des ticks, le spread et les
  résultats récents réels ; explique choix et rejets ; changements journalisés et audités).
  Indicateurs des bougies M1 clôturées dans `indic.rs`.
- **Stratégies personnelles** (`rules.rs`) : conditions sur un catalogue de mesures (ticks,
  bougies, contexte), persistance, ET / OU, miroir achat / vente, sorties, option « sans stop
  individuel » (RISQUE ÉLEVÉ, stop d'urgence du Risk Guardian conservé) ; validation et contrôle
  de logique. **Phrase française → règles proposées** (`nl.rs`), hypothèses et parties non
  comprises signalées.
- **Strategy Studio** (`aegis-core/studio.rs`) : définitions versionnées, variantes,
  duplication, archivage, retour à une version, export / import JSON ; **Quick Lab**
  (validation, logique, signaux sur les ticks actuels, test rapide sur les ticks archivés) ;
  **lancements manuels** FORWARD (positions simulées) / DÉMO / RÉEL (phrase + durée), pause,
  arrêt ; un lancement manuel n'est plus bloqué au stade Recherche (D43), seuil de probabilité
  informatif sauf demande ; états de signal BUY / SELL / WAIT / NO TRADE / DATA INVALID /
  RISK BLOCKED expliqués.
- **Objectifs** (`profiles.rs`) : jour / semaine / mois, montant ou %, base solde / fonds
  propres, heure de reset et fuseau (`DayStats`), coûts inclus ou non, politiques notification /
  arrêt des entrées / fermeture proposée à confirmer, perte journalière maximale en montant,
  pause (temporisée ou manuelle) après N erreurs d'exécution ; réalisé, flottant et coûts
  séparés ; remplace l'objectif de la configuration de risque quand il est actif (D44).
- **Profils** Prudent / Équilibré (DÉMO et RÉEL) / Expérimental (DÉMO), personnels ; séparation
  démo / réel ; sauvegarde avant application ; historique qui / quoi / quand / avant → après et
  restauration ; comparaison, export / import.
- **AI Assistant** (`assistant.rs`) : intentions en français sur l'état réel (positions,
  pourquoi une stratégie attend, comparaison, dernier signal, marché, risque, objectifs,
  erreurs MT5, statistiques) ; propositions (créer / modifier / tester une stratégie, objectif,
  lancer, suspendre, arrêter) appliquées seulement après confirmation ; jamais de lancement
  RÉEL ni d'autorisation (D45).
- **Desktop** : thèmes **AEGIS AURORA** (principal) et **OBSIDIAN**, conservés par le moteur
  (`set_ui_prefs`) ; **bandeau de mode** permanent (compte, activité, exécution, objectif du
  jour) ; navigation selon les 20 pages de la directive (anciennes pages en onglets, anciens
  liens redirigés) ; nouvelles pages Strategies, Strategy Builder, Quick Lab, Signal IA,
  Adaptive Engine, AI Assistant, Daily Objectives, Profils & historique, Apparence ; Dashboard :
  broker, marge utilisée, réalisé net, objectif du jour, perte maximale, stratégies lancées,
  dernier signal.
- **API** : 27 commandes nouvelles (`docs/STRATEGY_STUDIO.md` § 10) ; vues `studio`,
  `assistant`, `objectives`, `profiles` ; `objectives` et `ui_prefs` dans `/api/v1/summary`.
- Défauts trouvés par les nouveaux tests de bout en bout et corrigés : décision d'une stratégie
  personnelle refusée par la clé étrangère `decisions → strategies` ; historique des WAIT figé
  après le premier ; page AI Assistant vide dans Chrome récent (un effet React renvoyait la
  promesse de `scrollIntoView`).

## 3.0.2 — 2026-12-03 (corrections de l'essai MT5 DÉMO sur Mac)

Issues du premier essai sur un vrai terminal MetaTrader 5 (compte démo, Mac, MT5 sous Wine ;
rapport : TEST_REPORT.md § E et F).

- **Connecteur MQL5 1.31** : plus de fausse coupure « engine silent for more than 10 s »
  toutes les ~5 s (soustraction non signée d'horloges : une lecture postérieure à `now`
  donnait une durée immense, constaté sous Wine). Toutes les durées passent par `Elapsed()`
  (déplacée dans `AegisProtocol.mqh`) ; 4 cas ajoutés à `AegisSelfTest` ; envoi partiel repris ;
  fermeture par le moteur détectée pendant l'attente du `welcome`. Protocole inchangé (1.3).
- **Fichier de réglages MT5 (`.set`) produit par AEGIS** : la clé partagée ne se colle pas dans
  MT5 sous Wine. Commande `aegisd connector-preset --out FICHIER.set [--host ADRESSE]`, route
  `GET /api/v1/connector-preset[/<hôte>]` (jeton requis) et bouton « Exporter les réglages MT5
  (.set) » dans *Terminal MT5* (fichier dans Téléchargements, lisible par l'utilisateur seul).
  Format MetaTrader (UTF-16LE + BOM) ; `InpAllowRealAccount=false` toujours.
- **Reconnexion du même compte** : une nouvelle connexion authentifiée du même compte et du même
  serveur remplace la session précédente (`bye` envoyé à l'ancienne) au lieu d'être refusée
  (« un terminal est déjà connecté »). Un autre compte reste refusé. Deux connecteurs du même
  compte : après 3 remplacements en 60 s, le nouveau venu est refusé (« retirez l'EA
  AegisConnector en double »). Au plus 4 connexions en cours d'identification.
- **Historique incrémental** : l'historique complet (`history_bars`) n'est demandé qu'une fois
  par instrument, unité de temps et compte pendant l'exécution du moteur ; ensuite seulement
  les bougies postérieures à la dernière connue (+ 2). Avant : 5 000 bougies par unité de temps
  à chaque reconnexion.
- **Alerte « solde trop petit »** : à la connexion du compte et à chaque changement de solde,
  quand le volume minimum avec un stop de 2 × ATR14 (plus grande unité de signal) risque plus
  que le budget par transaction, avec le solde minimal conseillé ; et au premier vrai refus
  `taille_position`, chiffrée avec le stop du signal.
- **GDELT** : premier appel 60 s après le démarrage, attente doublée à chaque HTTP 429
  (plafond 6 h), un seul message au niveau info.
- Documentation : `docs/MT5_GUIDE.md` (MT5 sur Mac/Wine, fichier `.set`, solde minimal).

## 3.0.1 — 2026-12-03 (correctif)

- **Gardien de protection** : une seule réinstallation de stop en cours par position. Avant, chaque
  instantané du broker reçu avant la réponse renvoyait le même stop ; un vrai broker MT5 refuse
  une modification identique (10025, « no changes ») et le gardien l'aurait comptée comme un
  échec (jusqu'à la clôture de protection après 2 refus). Renvoi seulement après un refus ou
  après 5 s sans réponse. Test unitaire ajouté.
- **Tests de bout en bout** indépendants de la vitesse de la machine : simulateur démarré en
  pause jusqu'à ce que le test ait armé le moteur ; tolérance de prix des tests élargie ; tests
  du cycle complet, de l'accusé perdu et du gardien adaptés à ce que le moteur fait réellement
  (un ordre refusé par le broker est suivi, jamais supposé exécuté) ; diagnostic des délais
  dépassés (ordres et positions affichés).
- **CI** : tests d'`aegis-core` exécutés un à la fois ; installation réelle de **tous** les
  installateurs (MSI fr/en, `.exe`, `.deb`, `.rpm` dans Fedora, AppImage extraite), moteur
  installé lancé, désinstallation vérifiée (fichiers retirés).
- Aucun changement du connecteur MQL5 (1.30) ni du protocole (1.3).

## 3.0.0 — 2026-12-02 (directive « AEGIS 3.0 »)

Point de restauration avant ces travaux : étiquette `restore-before-aegis-3.0` (commit `1fcd197`).

### Cœur tick-first (`crates/aegis-tick`, nouveau)

- **Séquenceur** par instrument : validation (prix, cotation croisée, volume), doublons,
  ticks hors ordre (archivés s'ils sont dans la tolérance, refusés sinon), trous de numérotation
  → demande de récupération, silences (statistiques repartant de zéro), sauts de prix et spreads
  anormaux marqués « suspects » (jamais déclencheurs), délai de réception, reprise après
  reconnexion.
- **Caractéristiques** sur 8 fenêtres glissantes (100 ms → 10 s), adaptatives : vitesse,
  accélération, momentum normalisé, fréquence, pression directionnelle, micro-volatilité,
  oscillation, persistance, amplitude, position dans la zone, spread, cassures, fausses
  cassures, retournements, temps entre ticks ; rafales, écart du spread, activité.
- **10 stratégies tick** (Tick Momentum, Tick Acceleration, Micro Reversal, Micro Breakout,
  Oscillation Capture, Spread-Aware, Volatility Adaptive, Directional Imbalance,
  Multi-Timeframe, News-Aware), chacune avec raison, preuves et condition d'invalidation.
- **Fusion** : votes pondérés par les poids appris, contradictions (sens opposés, contexte des
  bougies, actualités, spread, données dégradées, cible insuffisante face aux coûts) → WAIT
  expliqué ; confiance = concordance, jamais présentée comme une probabilité.
- **Exit Intelligence** : HOLD, SECURE PROFIT (stop au point mort + coûts), CLOSE (retournement,
  gain rendu, spread, durée), CLOSE PARTIAL, ADJUST TP, EMERGENCY CLOSE (stop virtuel, flux figé,
  spread extrême) ; mode « stop virtuel » avec stop d'urgence toujours placé chez le broker.
- **Backtest tick** : rejeu des ticks dans l'ordre par le code réel, bid/ask, spread variable,
  commission, glissement, latence, limites de risque ; dans/hors échantillon, walk-forward,
  coûts aggravés, verdict.
- **Fast Learning** : mémoire d'expériences, situations comparables, trois modèles incrémentaux
  évalués hors échantillon en continu, réentraînement par lot, champion/challengers avec
  promotion sur deux moitiés, dérive (Page-Hinkley), retour arrière, poids de vote appris ;
  origines broker et synthétique séparées.

### Moteur

- Le pipeline tick tourne à chaque tick ; une décision BUY/SELL passe par **le même pipeline**
  que les décisions bougies (autonomie, stade, qualité, actualités, probabilité validée, Risk
  Guardian, persistance avant envoi, ordre idempotent) ; la Position Intelligence bougies laisse
  les positions tick à l'Exit Intelligence.
- Marge sur la distance minimale du broker pour les cibles tick (défaut trouvé par le test de
  bout en bout : le broker refusait des stops à la limite).
- **Protocole 1.3** : ticks numérotés enrichis (`last`, `vol`, `flags`, `tseq`, `rec`),
  `tick_req` (récupération) ; compatible avec les connecteurs 1.0–1.2.
- **Tick Data Lab** (`crates/aegis-ticklab`, nouveau) : lots compressés (gzip, delta + varint,
  sans perte), relus et comparés avant oubli, empreintes SHA-256, vérification, lecture par
  période, statistiques, rétention qui ne supprime qu'une archive vérifiée ; écriture dans un fil
  dédié.
- **News Intelligence** (`aegis-news::intel`, `aegis-core::newsintel`) : 14 flux vérifiés
  (banques centrales, BEA, Trésor/OFAC, FXStreet, ForexLive, CNBC, MarketWatch), GDELT,
  Trading Economics et FMP (clés), validation, regroupement, classement, devises, importance,
  tonalité et nature des énoncés, limitation de fréquence et recul, données périmées, détecteur
  de choc (suspend les entrées), réaction du marché mesurée sur les ticks archivés.
- Migration 0009 (`experiences`, `news_items`) avec retour arrière.
- Commandes : `set_tick_strategy`, `run_tick_backtest`, `tick_model_rollback`, `tick_lab`,
  `collect_tick_history`, `news_refresh` ; vues `tick` et `news_intel` ; résumé `tick_brief`,
  `news_brief`.

### Connecteur MQL5 1.30

- `CopyTicks` depuis le dernier tick envoyé (sur `OnTick` et sur le minuteur) : plus aucun tick
  perdu entre deux lectures ; ticks numérotés ; `tick_req` → `CopyTicksRange`.

### AEGIS Desktop 3.0

- Navigation en **13 sections** : Command Center, Live Market, AI Intelligence, Fast Learning,
  Strategy Lab, News Intelligence, Execution Center, Risk Control, Tick Data Lab, Trade History,
  Backtesting, System Monitor, Settings ; les 25 pages de 0.3 sont conservées en onglets.
- Barre supérieure : moteur, MT5, mode, autonomie, instrument, chocs, recherche globale,
  notifications, paramètres ; arrêt d'urgence séparé.
- Nouvelles vues : flux de ticks et microstructure par fenêtre, décision expliquée
  (raisons, contradictions, coûts, cible nette, pipeline, situations comparables), Exit
  Intelligence, Fast Learning, Strategy Lab, News Intelligence, Tick Data Lab, backtest tick.
- Tableaux triables et filtrables, raccourcis Alt+1…0 et « ? », palette sur toutes les vues.

### Corrections trouvées pendant les essais

- Mots-clés des actualités sur limite de mot (« Warren » n'est plus classé WAR_CONFLICT).
- Entités HTML échappées dans les flux, « unexpectedly » n'est plus une prévision.
- Délai de réception mesuré seulement pour un vrai terminal.
- Statistiques de l'archive rafraîchies toutes les 2 s quel que soit le rythme des ticks.


## 0.3.0 — 2026-11-26 (directive « Master Upgrade »)

### Phase 9 — Validation et livraison

- **Notification Telegram** facultative (`[ops] telegram_chat_id`, jeton du bot dans la
  variable d'environnement `AEGIS_TELEGRAM_TOKEN`, jamais dans un fichier ni dans les
  journaux — D42) ; commande `test_notification` et bouton « Envoyer une notification de
  test » (page Notifications).
- Niveaux d'alerte harmonisés (`critical` / `warning`).
- Documentation finale 0.3 : README, ARCHITECTURE, KNOWN_LIMITATIONS, TEST_REPORT,
  PROJECT_STATUS (rapport final), SECURITY, CONFIGURATION, VPS_DEPLOYMENT ; chemin des scripts
  de retour arrière corrigé (`migrations_down/`).
- `AEGIS.app` et moteur macOS 0.3.0 dans `RELEASES/`.

### Phase 8 — AEGIS Desktop blanc et or

- Thème PURE WHITE & GOLD (jetons Tailwind, graphiques, composants) ; kit commun
  (`components/kit.tsx` : en-tête, chargement / vide / erreur, confirmations, onglets,
  sélecteur d'historique stocké).
- **25 pages** reliées aux sections réelles du moteur, en 5 groupes (Pilotage, Intelligence,
  Recherche, Contrôle, Système). Nouvelles : Command Center, Market Intelligence,
  Opportunity Scanner, Micro-Profit, Position Intelligence, Autonomy Commander (octroi,
  révocation, profil par défaut, journal des permissions), Risk Guardian, Recovery & Hedge,
  Backtesting, Fast Learning (recherche de paramètres, audit des données, dérive),
  Portefeuille (suspension d'un instrument, corrélations, exposition par devise),
  Terminal MT5 (session, pont, qualité d'exécution), Sécurité, Notifications, Audit
  (journal, ordres, commandes).
- Palette Ctrl/Cmd+K pour aller à une page ; profil d'autonomie dans l'en-tête ; Command
  Center par défaut.
- Desktop en version 0.3.0 ; `src-tauri/Cargo.lock` remis en phase avec `aegis-client` 0.3.0.

### Phase 7 — Multi-actifs

- Global Exposure Manager : corrélations des rendements (H1, 15 min), contrôle
  `exposition_correlee` (direction effective, corrélations négatives comprises).
- Catalogue des instruments (spécifications, catégorie, marge du lot minimum, exposition,
  actualités), activation par instrument (`set_symbol_enabled`, conservée), contrôle
  `instrument_actif`. Section `portfolio` de l'état. `docs/MULTI_ASSET.md`.

### Phase 6 — Fast Learning

- Recherche de paramètres parallèle bornée (`run_parameter_sweep`) : classement en
  apprentissage par walk-forward, contrôle hors échantillon seulement rapporté, drapeaux
  sur-apprentissage / instabilité ; propose sans jamais modifier une stratégie.
- Audit des données (`audit_data`) : trous hors week-end, doublons, aberrations, verdict.
- Dérive des modèles de probabilité jugée sur les transactions réelles ; retour automatique à
  la version précédente ou retrait. Section `[models]`, section `learning` de l'état.

### Phase 5 — Micro-Profit 2.0, Recovery & Hedge

- Faisabilité de chaque objectif net (`[micro] targets`) après tous les coûts, avec la
  probabilité calibrée de la cible et la raison d'un refus.
- Règles de récupération (`[risk.recovery]`) : anti-moyenne, anti-martingale (risque ET
  volume), re-entry sur nouvelle bougie et nouvelle structure, plafond quotidien, couverture
  unique et jamais plus grosse que la position. Type d'entrée et position liée au journal.
- Analyses Recovery & Hedge (section `recovery`). `docs/RECOVERY_HEDGE.md`.

### Phase 4 — Régimes, multi-unités, structure, scanner

- Régimes détaillés (tendance, transition, consolidation, latéral, désordonné ; niveau et
  dynamique de volatilité ; conditions anormales ; annonce proche), historique des changements
  (table `regime_history`), régime détaillé de chaque transaction.
- Unité M30 ajoutée ; H4 et D1 reconstruits depuis H1 (UTC). Lecture multi-unités par rôle,
  sans vote majoritaire, unités indisponibles signalées.
- Détecteurs de structure définis et testés : swings, HH/HL/LH/LL, BOS, CHoCH, cassure,
  fausse cassure, retest, repli, rejet, divergence, compression/expansion, liquidité,
  déplacement, déséquilibre.
- Scanner d'opportunités dans le moteur : score expliqué (≠ probabilité), probabilité
  calibrée séparée, espérance nette, admissibilité motivée. Section `scanner` de l'état.
- Contrôles `regime_detaille`, `multi_unites`, `transition`, `score_configuration` ;
  section `[intelligence]`. Migration 0008 réversible (colonnes du journal + historique).

### Phase 3 — AEGIS AUTONOMY COMMANDER

- Crate `aegis-autonomy` : 18 capacités, 4 profils (OBSERVER, RESEARCH, DEMO FULL, LIVE
  AUTHORIZED), autorisations liées au compte, datées, révocables ; LIVE lié à l'empreinte de
  la configuration de risque, 7 jours au plus, jamais restauré.
- Commandes `grant_autonomy`, `revoke_autonomy`, `set_default_profile` ; `set_mode` passe par
  le Commander (compatibilité conservée). Contrôle `autonomie` dans les décisions ; permissions
  vérifiées pour la gestion des positions, les sorties de stratégie et le réentraînement
  automatique ; actions de protection jamais bloquées mais enregistrées.
- Migration 0007 (`permission_grants`, `permission_events`) avec script de retour arrière
  testé. Section `[autonomy]`. Section `autonomy` de l'état publié. `docs/AUTONOMY.md`.
- Test d'architecture : seul le canal utilisateur peut confirmer une autorisation.

### Phase 2 — Risk Guardian 2.0 et exécution

- **Mode du compte** (hedging / netting / exchange) transmis par le connecteur (protocole 1.2,
  connecteur 1.20) ; un connecteur 1.1 reste accepté (mode inconnu = traité comme netting).
  Contrôles `mode_marge` (netting : jamais d'empilement ni de compensation) et `couverture`
  (hedging : position opposée seulement si `allow_hedging`). Simulateur : mode netting
  (fusion, réduction, inversion).
- **Risque du portefeuille** (`risque_portefeuille`) mesuré aux stops actuels ; une position
  sans stop bloque les entrées. **Budget de risque journalier**, **jours autorisés**,
  **réduction après une série de pertes** (multiplicateurs ≤ 1 uniquement), **slippage
  observé**.
- **Stop initial adaptatif** (`[risk.stops]`, `mode = "adaptive"`) : structurel, volatilité ou
  stratégie, dans des bornes ; volume recalculé ; la preuve de backtest n'est pas réutilisée
  pour un stop différent.
- **Garde de protection** : SL manquant détecté et réinstallé (ou position clôturée selon la
  politique), modifications vérifiées dans l'instantané suivant, incidents et audit.
- **CLOSE PARTIAL** (Position Intelligence) avec respect du volume minimum et du pas.
- **Qualité d'exécution** : temps interne, broker (`result.broker_us`), réseau ; slippage par
  instrument. Section `guardian` de l'état publié.

## Non publiée — branche `cerveau-micro-profits` (2026-11-21)

### Ajouté

- **Cerveau micro-profits** (`aegis-brain`, section `[brain]`, désactivé par défaut) : pour
  chaque signal sur EURUSD, choisit la cible (et si besoin un volume plus petit) dont le gain
  NET si gagné est entre 0,08 et 2,00, avec la meilleure espérance nette parmi celles que le
  Risk Engine accepterait. Contrôle `cerveau` dans chaque décision, avec son explication.
- **Apprentissage continu** depuis le journal : frais réels par lot, correction des
  probabilités trop optimistes, contextes (stratégie x sens x session) perdants bloqués ;
  alerte quand le cerveau devient nettement plus prudent.
- **Réentraînement automatique** (toutes les 24 h par défaut) avec période de contrôle ; une
  meilleure version est **proposée** (alerte) et n'est utilisée qu'après « Activer ».
  Commandes `brain_retrain`, `brain_accept_candidate`, `brain_dismiss_candidate`.
- Page **Cerveau IA** dans AEGIS Desktop ; section `brain` de l'état publié.
- Journal : colonnes `probability_raw` et `brain` (migration 0006).
- `aegis_risk::size_volume` : le calcul de taille du Risk Engine, partagé avec le cerveau.
- `aegis_probability::holdout_score` : note d'un modèle sur des bougies qu'il n'a pas vues.
- **Objectif mensuel** : `daily_goal.period = "day" | "month"` (mois civil UTC, cumulé d'un
  jour à l'autre) ; mêmes politiques (arrêter, protéger le gain, suivre).
- **SL / TP en pips** pour le cerveau (`sl_pips`, `tp_pips` fixe, `max_tp_pips`) ; réglages du
  cerveau modifiables dans l'application (`set_brain_config`), conservés en base.
- Unités de temps par défaut : **M1 et M5** ; historique demandé : 5000 bougies.
- Moteur local d'AEGIS Desktop créé avec : cerveau actif sur EURUSD, M1/M5, espérance
  minimale 0,01, objectif « protéger le gain ».

## 0.2.0 — 2026-11-18

Réalisée d'après la spécification v2 (`docs/SPECIFICATION.md`). Développée et testée sur macOS
(Apple Silicon) ; ce qui n'a pas pu être vérifié est listé dans `PROJECT_STATUS.md`.

### Ajouté

- **Daily Profit Goal Manager** : objectif en devise du compte, brut ou net, restant,
  progression, politiques (arrêter, protéger le gain, suivre). Comptabilité du jour séparant
  profit brut, perte brute, net, commissions, spread estimé, slippage mesuré, swap, frais.
- **Moteur de risque étendu** : seuils BUY/SELL de P(TP avant SL), transactions max par jour
  (jusqu'à 10 000), pertes consécutives et pause, débit d'ordres, horaires UTC, exposition par
  devise, coûts du jour vs gains bruts, plafond de lots par transaction.
- **6 stratégies** : RSI momentum, suivi de tendance, pullback, retour à la moyenne Bollinger,
  rejet support/résistance, expansion de volatilité (9 au total) ; unité M1 permise.
- **Position Intelligence** : HOLD, SECURE (point mort + coûts), ADJUST SL (stop suiveur),
  ADJUST TP, CLOSE (temps, net réalisable) ; jamais d'élargissement ; distances et gel broker.
- **Probability Engine** (`aegis-probability`) : P(TP avant SL) par triple barrière,
  régression logistique, walk-forward purgé, calibration croisée, Brier/log loss/ECE/fiabilité,
  sélection contre un modèle de référence ; versions, jeux de données, retour arrière ;
  calibration réelle des transactions exécutées.
- **Entry Intelligence** : BUY / SELL / WAIT par instrument avec probabilités affichées.
- **Journal des transactions** et **performance** (heure, jour, semaine, mois, stratégie,
  instrument, heure, régime ; profit factor, espérance, coûts, efficacité des sorties,
  drawdown, Sharpe, dégradation).
- **News Intelligence** (`aegis-news`) : calendrier économique, autorisé / prudent / suspendu.
- **Shadow Intelligence** (`aegis-shadow`) : champion / challenger papier, opportunités
  manquées, entrées et sorties prématurées, évaluation historique, promotion explicite vers la
  démo.
- **aegisd** : API complète (résumé, sections, commandes génériques), HTTPS avec certificat
  épinglé (`aegis-client`), jeton automatique, limitation des échecs, appairage, surveillance
  CPU/RAM, service Windows, unité systemd, heartbeat, sauvegardes automatiques, alertes
  (webhook).
- **AEGIS Desktop** (Tauri 2, React, TypeScript, Tailwind) remplaçant l'application egui :
  10 pages, moteur local détaché ou VPS, simulateur de test, identité visuelle (logo, icônes).
- **Pipeline CI** (Windows, Linux, macOS) : tests, serveur, installateurs, installation
  automatique, compilation MQL5, dossier `RELEASES/`.
- **Connecteur 1.10** (protocole 1.1, compatible) : frais, devise de base, niveau de gel.
- Test de capacité : 2 000 allers-retours.
- Documentation : modes, sécurité, configuration, API, VPS, installations Windows/Linux,
  compilation, connecteur, validation des modèles, tests, dépannage.

### Modifié

- L'API est activée par défaut (boucle locale, TLS).
- L'objectif journalier en % d'équité (`daily_profit_target_pct`) est remplacé par
  `daily_goal` (une configuration 0.1 contenant l'ancienne clé doit être mise à jour).
- Les paramètres de stratégie enregistrés survivent aux redémarrages.
- Les tests embarquent leurs fichiers du dépôt à la compilation (défaut d'environnement macOS).

### Retiré

- Application de bureau egui (`aegis-control`), remplacée par AEGIS Desktop.

## 0.1.0 — 2026-11-15

Première version complète. Tout a été développé et testé sur macOS (Apple Silicon).
Ce qui n'a pas pu être vérifié est listé dans `KNOWN_LIMITATIONS.md` et `PROJECT_STATUS.md`.

### Ajouté, par phase

- **Phases 0 à 2 — fondations, données, risque.** Workspace Rust de 13 crates. Types
  partagés. Stockage SQLite (migrations, clés étrangères, refus des doublons, journal d'audit
  en ajout seul chaîné par SHA-256, sauvegarde et restauration vérifiées, rétention). Moteur
  de risque : taille de position d'après les spécifications du broker, coûts (spread,
  commission, swap, slippage, conversion), espérance nette, limites journalières, drawdown,
  exposition, autorisations signées à usage unique, arrêt d'urgence persistant.
- **Phases 3 et 5 — protocole, marché.** Protocole v1 : trames JSON plates sur TCP,
  HMAC-SHA256, poignée de main, clé de session, séquence stricte, fenêtre d'horodatage.
  Moteur de marché : bougies depuis les ticks, EMA/RSI/ATR, régimes, sessions, contrôle de
  qualité (prix obsolètes, spreads anormaux, horloge, données manquantes).
- **Phase 6 — stratégies, backtesting.** Trois stratégies (`ema_trend`, `rsi_reversion`,
  `donchian_breakout`), cycle de vie Recherche → Démo → Approuvée réel avec preuves exigées.
  Backtester à hypothèses pessimistes, métriques, segments chronologiques, walk-forward,
  import CSV (dont exports MT5), générateur synthétique déterministe.
- **Phase 7 — IA.** Variables explicatives calculées en Rust, export du jeu de données,
  entraînement Python (régression logistique calibrée, walk-forward avec embargo), artefact
  JSON, inférence Rust à parité vérifiée, portail de validation réévalué par le moteur, suivi
  de dérive (PSI). Le modèle ne peut que filtrer un signal, jamais en créer un.
- **Phases 8 et 10 — exécution, intégration.** Cycle de vie des ordres idempotent, état
  `unknown` et réconciliation, gestion des positions, moteur central (boucle unique, pont
  réseau, chaîne de décision, supervision), simulateur de terminal (adaptateur de test),
  14 tests de bout en bout.
- **Phase 9 — application.** Application de bureau `aegis` (egui, 18 pages) avec le moteur
  dans le même processus ; moteur sans interface `aegisd` avec API HTTP à jeton et outils en
  ligne de commande.
- **Phase 4 — connecteur MT5.** Expert Advisor `AegisConnector.mq5`, bibliothèque
  `AegisProtocol.mqh`, script `AegisSelfTest.mq5`. **Jamais compilé** (pas de MetaEditor) ;
  des tests Rust figent les formats que le code MQL5 produit et lit.
- **Phase 11 — livraison.** Configuration d'exemple, scripts d'installation, de lancement, de
  test, de sauvegarde et de recherche, flux de compilation GitHub Actions (non exécuté),
  documentation complète (`README.md`, `ARCHITECTURE.md`, `DECISIONS.md`, `docs/`), rapport
  de tests, archives ZIP.

### Corrigé pendant le développement

Défauts trouvés par les tests, tous corrigés :

- **Réconciliation** : une position ouverte puis clôturée avant toute confirmation était
  déclarée « non exécutée ». Les clôtures portent maintenant l'identifiant de l'ordre
  d'origine (migration `0003_deal_origin`).
- **Réseau** : une lecture de trame interrompue pouvait perdre des octets et couper la
  session. Le lecteur conserve la trame partielle.
- **Publication** : la réponse à une commande pouvait précéder l'état publié qui en reflète
  l'effet.
- **Base verrouillée** : une base indisponible figeait le moteur. La sonde (qui écrit, pour
  détecter une base lisible mais non inscriptible) tourne désormais à part, les écritures non
  essentielles sont suspendues, les entrées sont bloquées et le moteur reprend seul.
- **Arrêt d'`aegisd` avec l'API activée** : le moteur n'était pas arrêté proprement (base non
  refermée). L'arrêt passe maintenant par une référence partagée (`EngineHandle::stop`).
- **Fermeture de la base** : le journal d'écriture (WAL) est replié dans `aegis.db` à l'arrêt ;
  après un arrêt propre, ce fichier seul contient toutes les données.

### Non vérifié dans cette version

- Compilation du connecteur MQL5 et connexion à un vrai terminal MT5.
- DEMO AUTO sur un compte de démonstration réel (vérifié avec le simulateur uniquement).
- Compilation et exécution sous Windows et sous Linux.
- Aspect visuel de l'application.
