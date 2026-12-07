# AEGIS NEXUS — Sprint 1 : audit, travaux et preuves (2026-12-07)

Ce rapport ne contient que des résultats **réellement obtenus** le 2026-12-07. Ce qui n'a pas pu
être exécuté est écrit **NON VÉRIFIÉ** avec la raison.

## 1. Audit initial (avant modification)

| Élément | État constaté |
|---|---|
| Dépôt | `designservicelikasi-ops/adonai` (public), branche `main`, version **4.0.0**, pré-version GitHub `v4.0.0` publiée **à la main** le 2026-12-06 |
| Stack | moteur Rust (19 crates + `aegisd`), SQLite (sqlx, migrations), bureau Tauri 2 + React/TypeScript/Tailwind, connecteur MQL5 1.31, Python limité à `research/` |
| Transport MT5 | TCP local, une ligne JSON par trame, HMAC-SHA256 par session, numéros de séquence anti-rejeu, battement toutes les 2 s, coupure après 10 s de silence (`crates/aegis-core/src/bridge.rs`, `mt5/AegisConnector.mq5`) |
| Tests | `./scripts/test.sh` exécuté : **382 réussis, 0 échec** (42 s, Mac arm64) |
| Présent et fonctionnel | ticks numérotés + récupération des trous (`CopyTicksRange`), resynchronisation des positions/ordres par instantanés, exécution idempotente (`cid`), états d'ordre (`sent` / `filled` / `rejected` / `unknown` / `not_executed`), Risk Guardian (perte du jour, drawdown, volume, positions, spread, données périmées, arrêt d'urgence), modes MONITOR / DEMO / LIVE (LIVE désactivé par configuration), Strategy Studio (V1–V6, versions, lancements FORWARD/DÉMO/RÉEL), Fast Learning champion/challengers, backtests bougies (walk-forward) et ticks, alertes Telegram **sortantes** seulement |
| Absent ou incomplet | 1) bot Telegram **interactif** (commandes, liste d'utilisateurs) ; 2) **MCP** ; 3) stratégie **M1/M2 couleur** ; 4) bougies **en formation** inaccessibles aux stratégies ; 5) **aller-retour AEGIS↔MT5** non mesuré (seule la latence des ordres l'était) ; 6) la CI **ne créait pas** de GitHub Release et un runner macOS annulé par GitHub bloquait la publication ; 7) thème graphite/cyan absent |
| Sécurité | aucun secret dans les fichiers suivis (recherche `git grep` de jetons Telegram/GitHub/clés privées et des fichiers `.key`, `api.token`, `.env`, `.set` : rien) ; clé partagée et jeton d'API en variables d'environnement ou fichiers 600 ; API en TLS épinglé |

Priorités retenues : (1) mesure et robustesse de la liaison MT5, (2) stratégie M1/M2 explicable,
(3) Telegram, (4) MCP, (5) publication automatique des installateurs, (6) interface.

## 2. Travaux réalisés

| # | Changement | Où |
|---|---|---|
| 1 | Sonde **ping/pong** (protocole 1.4) : le pont envoie une sonde toutes les 5 s et mesure l'aller-retour sur son horloge monotone ; moyenne, médiane, p95, max, pertes ; « non mesuré » avec un connecteur < 1.32 (compatible : l'ancien connecteur ignore la sonde) | `aegis-protocol`, `aegis-core/src/bridge.rs`, `latency.rs`, `view.rs` |
| 2 | Connecteur **1.32** : répond aux sondes ; **ne transmet plus une fiche d'instrument incomplète** juste après le démarrage de MT5 (défaut trouvé pendant l'essai réel, §3) et la renvoie chaque seconde | `mt5/AegisConnector.mq5` |
| 3 | Stratégie **BASE M1/M2 COULEUR** (`m1m2_color`) : M1 et M2 rouges → SELL, vertes → BUY ; bougies **en formation** (par défaut) ou clôturées ; corps minimal, part écoulée, sens autorisés, unités 1..60 min, sorties ; **pas de stop individuel** par défaut ; raison de chaque signal **et de chaque WAIT** | `aegis-tick/src/color.rs` |
| 4 | Bougie M1 en formation fournie aux stratégies en direct, dans le Studio, dans Quick Lab et dans le rejeu des backtests ticks | `aegis-market`, `tickflow.rs`, `studio.rs`, `aegis-tick/src/backtest.rs` |
| 5 | **Bot Telegram** en lecture seule : `/status /connection /results /positions /history /performance /risk /help`, utilisateurs autorisés en conversation privée, notifications limitées en fréquence, état visible dans l'API et le bureau | `aegisd/src/telegram.rs`, `docs/TELEGRAM.md` |
| 6 | **Serveur MCP** `aegisd mcp` : 15 outils, permissions `read / analysis / candidates / backtest / demo` (`real` refusée), journal `mcp-audit.jsonl` | `aegisd/src/mcp.rs`, `docs/MCP.md` |
| 7 | **CI** : la publication d'une étiquette `v*` crée la **GitHub pre-release** avec les fichiers réellement produits ; macOS (tests + `.dmg`) dans des jobs **facultatifs** qui ne bloquent plus la publication | `.github/workflows/build.yml` |
| 8 | Bureau : panneau « Liaison AEGIS ↔ MT5 » (page Terminal MT5), panneau « Bot Telegram » (Notifications), thème **AEGIS NEXUS** (graphite, cyan, ambre) | `desktop/src` |

## 3. Essai réel MT5 (2026-12-07, 10:06–10:20 UTC)

**Environnement** : Mac arm64, macOS 27.2.1 ; MetaTrader 5 build 6368 sous Wine (application
MetaQuotes) ; compte **démo** MetaQuotes-Demo (solde 50 USD) ; EURUSD (graphique H1) ; moteur
`aegisd` 4.1.0 (compilation de développement) avec `config/aegis-demo-mac.toml`, mode
**MONITOR** pendant tout l'essai : **aucun ordre envoyé**. Connecteur 1.32 compilé par MetaEditor
(`0 errors, 0 warnings`).

### Mesures observées

| Mesure | Résultat | Source |
|---|---|---|
| Démarrage de l'EA → session établie | 151 ms (12:09:24.863 → 12:09:25.014, heure du terminal) | journal MT5 |
| Démarrage du moteur → MT5 reconnecté | 1,34 s (10:14:47.171 → 10:14:48.511 UTC) | journal du moteur |
| Aller-retour AEGIS↔MT5, session 1.32 n° 1 | médiane **16,4 ms**, p95 17,7 ms, max 17,9 ms, 28 sondes, 0 perdue | `connection.link` |
| Aller-retour, session après redémarrage du moteur | médiane **61,4 ms**, p95 63,1 ms, max 861 ms (pendant le chargement de l'historique), 17 sondes, 0 perdue | `connection.link` |
| Aller-retour, première session (EA lancé avant la recompilation) | médiane 46,6 ms, max 2 146 ms, 8 sondes, 0 perdue | `connection.link` |
| Ticks EURUSD (session n° 1) | 636 acceptés, **0 manquant** (numérotation), 2 doublons écartés, 90 récupérés après reconnexion, délai médian de réception **52 ms** | `tick.symbols[].stats` |
| Ticks EURUSD (après redémarrage) | 440 acceptés, 0 manquant, 0 doublon ; délai médian 1 579 ms juste après la reconnexion (rattrapage), puis **35 ms** | idem |
| Ressources du moteur sous flux réel | CPU **3,3 %** du processus ; mémoire **24 à 71 Mo** | `system` (moniteur intégré) |

Lecture : l'aller-retour inclut la période de lecture du connecteur (`InpTimerMs = 100` ms), le
réseau local, les deux contrôles HMAC et l'ordonnanceur de Wine. Il **ne** comprend **ni** le
broker **ni** le marché. Il varie selon la session (16 à 61 ms en médiane ici). La latence d'un
ordre jusqu'au broker n'a pas été mesurée : aucun ordre n'a été envoyé.

### Événements réels

- **Défaut trouvé** : à la première connexion, juste après le lancement de MT5, la fiche EURUSD
  contenait une valeur nulle ; le moteur a refusé la trame (`spec must be > 0`) et fermé la
  session ; l'EA s'est reconnecté 3 s plus tard sans erreur. **Corrigé** dans le connecteur
  1.32 (fiche retenue puis renvoyée chaque seconde). **NON VÉRIFIÉ en réel** : le cas ne s'est pas
  reproduit pendant le démarrage suivant de MT5.
- **Fermeture de MT5** : détectée par le moteur (« connexion fermée par le terminal ») ; après
  relance de MT5, reconnexion automatique.
- **Redémarrage du moteur** : le connecteur s'est reconnecté seul ; le lancement FORWARD a été
  restauré ; le mode est resté MONITOR.
- **M1/M2 couleur en FORWARD** (signaux et transactions simulées, aucun ordre), environ 4 min :
  52 évaluations, **44 signaux SELL** expliqués (ex. « M1 rouge (ouverture 1.08527, actuel
  1.08521, corps −6,0 pts) ; M2 rouge (… corps −13,0 pts) — bougies en formation rouges »),
  tous refusés en **NO_TRADE** par le contrôle des coûts (« cible 8–12 pts < 2,0 × coûts
  11–13 pts ») ; **8 WAIT** expliqués (« M1 verte, M2 rouge — couleurs différentes »).
  **0 transaction simulée**. Avec les réglages par défaut, la cible est trop courte pour couvrir
  les coûts : c'est un paramètre à ajuster (`exits.tp_min_points`), pas une erreur.
- Un premier lancement FORWARD n'a produit que des WAIT : le Strategy Studio n'avait pas la
  bougie M1 en formation. **Corrigé** et vérifié ci-dessus.

## 4. Tests automatiques

- `./scripts/test.sh` final : **397 réussis, 0 échec** (Mac arm64, exécuté deux fois) ; détail dans `TEST_REPORT.md` § 4.1.0. `cargo clippy` : aucun avertissement dans le code ajouté.
- Nouveaux tests : sonde de liaison (unitaire + bout en bout contre le simulateur), compatibilité
  MQL5 du ping/pong, stratégie M1/M2 (5 cas), Telegram (5), MCP (2), configuration.
- Les tests marqués « simulateur » prouvent la logique, **pas** une connexion réelle ; la
  connexion réelle est celle du § 3.

## 5. Critères d'acceptation du Sprint 1

| Critère | Statut |
|---|---|
| L'application démarre sur les plateformes annoncées | **Partiel** : moteur et API démarrés sur macOS arm64 (ce Mac) ; Windows et Linux : vérifiés par la CI pour la 4.0.0 (installation/désinstallation automatiques), à revérifier par la CI de la 4.1.0 ; fenêtre native 4.1 non ouverte |
| Connexion MT5 réelle, pas simulée | **OUI** (macOS + Wine, compte démo). **Windows natif : NON VÉRIFIÉ** |
| Ticks et bougies reçus et horodatés | **OUI** (ticks numérotés, 0 manquant ; environ 25 000 trames reçues par session, historique des bougies compris) |
| Positions et ordres synchronisés | **Partiel** : instantanés reçus (0 position sur le compte) ; aucune position ouverte pendant l'essai |
| Signaux explicables | **OUI** (M1/M2 : raison chiffrée de chaque signal et de chaque WAIT) |
| Aucun ordre dupliqué | **OUI pour ce qui a été testé** : 0 ordre envoyé en réel ; non-duplication couverte par les tests de bout en bout (simulateur) |
| Perte de connexion détectée et gérée | **OUI** (fermeture de MT5 et redémarrage du moteur, en réel) ; blocage des entrées : test de bout en bout (simulateur) |
| Latence mesurée | **OUI** (aller-retour local, réception des ticks, ressources) ; latence d'ordre réelle : **NON VÉRIFIÉE** (aucun ordre) |
| Bot Telegram avec données réelles | **NON VÉRIFIÉ** avec Telegram (aucun jeton de bot disponible) ; réponses vérifiées sur un vrai moteur relié au simulateur |
| Builds et tests documentés | **OUI** (ce rapport, `TEST_REPORT.md`) ; installateurs 4.1.0 : produits par la CI après l'étiquette `v4.1.0` |
| Limites listées | **OUI** (§ 6, `KNOWN_LIMITATIONS.md`) |

**Sprint 1 : non terminé au sens strict** (Telegram réel, exécution DÉMO, Windows natif).

## 6. Ce qui reste à faire (dans l'ordre)

1. **Telegram** : créer le bot (`docs/TELEGRAM.md`), mettre `AEGIS_TELEGRAM_TOKEN` et votre
   identifiant, tester `/status`, `/connection`, la notification de déconnexion.
2. **Exécution DÉMO** : compte démo d'au moins 1 000 USD (50 USD est trop petit pour 0,01 lot avec
   les protections), cible M1/M2 relevée (`exits.tp_min_points`), lancement DÉMO, puis vérifier
   accusé de réception, refus, clôture, glissement et latence d'ordre ; tester un ordre refusé.
3. **Windows natif** : installer le bureau 4.1.0 et le connecteur 1.32 sur un PC ou un VPS Windows
   et refaire le § 3.
4. **Fenêtre native** 4.1 : ouvrir les pages (Terminal MT5, Notifications, thème NEXUS).
5. **GIST** : le laboratoire existe sous les noms Fast Learning / Quick Lab / Shadow (champion,
   challengers, walk-forward) ; il n'apprend pas encore sur la stratégie M1/M2 et n'a aucune
   donnée réelle suffisante. À brancher après plusieurs jours de ticks réels archivés.

## 7. Passage en réel

**Non autorisé.** Aucune stratégie n'a d'historique réel validé, aucune exécution DÉMO n'a eu
lieu, la latence d'ordre et le comportement du broker ne sont pas mesurés. Le mode réel reste
désactivé par défaut (`safety.live_trading_enabled = false`) et exige, en plus, une autorisation
explicite, une durée et une phrase de confirmation liée au compte.
