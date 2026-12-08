# API et protocoles

AEGIS a deux liaisons réseau :

1. **Connecteur MT5 → moteur** : protocole maison sur TCP, une trame JSON par ligne, signée
   HMAC-SHA256. Spécification complète : [`MT5_PROTOCOL_V1.md`](MT5_PROTOCOL_V1.md). Version 1.1
   (compatible) : `deal.fee`, `spec.currency_base`, `spec.freeze_level` facultatifs.
2. **AEGIS Desktop (ou tout client) → moteur** : API HTTP(S) décrite ici.

## Connexion

- Adresse par défaut : `https://127.0.0.1:7879` (section `[api]`).
- Certificat auto-signé créé au premier démarrage (`<data_dir>/tls/`). Le client **doit**
  vérifier son empreinte SHA-256 (`aegisd pairing` l'affiche). La crate `aegis-client` le fait.
- En-tête obligatoire sauf pour `/api/v1/health` : `Authorization: Bearer <jeton>`.
- 10 échecs d'authentification en une minute depuis une adresse ⇒ `429` pendant une minute.

## Lecture

| Méthode et chemin | Réponse |
|---|---|
| `GET /api/v1/health` | `{"status":"ok"\|"stalled","version","view_age_ms","mode"}` (503 si l'état publié a plus de 5 s) |
| `GET /api/v1/summary` | état compact pour un tableau de bord (≈ 1 requête/s) : mode, connexion, compte, marchés, positions, décisions de positions, BUY/SELL/WAIT, objectif, journée, drawdown, arrêt d'urgence, santé, alertes, configuration de risque, 20 dernières décisions, 40 dernières lignes de journal, performance (jour, 7 jours, total), actualités, Shadow (synthèse), stratégies, CPU/RAM |
| `GET /api/v1/state` | état complet (`EngineView`, volumineux) |
| `GET /api/v1/view/<section>` | une section de l'état complet : `decisions`, `orders`, `commands`, `deals`, `journal`, `performance`, `strategies`, `probability_models`, `probability_live`, `shadow`, `news`, `charts`, `logs`, `audit`, `data`, `backtests`, `last_backtest`, `risk_config`, `markets`, `specs`, `positions`… (`404` si inconnue) |
| `GET /api/v1/system` | CPU et mémoire du processus et de la machine |

## Commandes

`POST /api/v1/command` avec `{"type": "<commande>", "args": {...}}` (sans `args` pour les
commandes sans paramètre). Réponse `200 {"ok":true,"message":…}` ou `409 {"ok":false,"error":…}`
(refus du moteur), `400` (JSON invalide), `403` (interdit sur le réseau).

| `type` | `args` | Remarque |
|---|---|---|
| `set_mode` | `{"mode":"monitor"\|"demo_auto"\|"live_auto","confirmation":""}` | LIVE : `"<compte> J'ACCEPTE LE RISQUE REEL"` |
| `grant_autonomy` | `{"profile":"demo_full_autonomy"\|"live_authorized_autonomy","duration_minutes":120,"persist_across_restart":false,"confirmation":"","note":""}` | lié au compte connecté ; LIVE : durée obligatoire (≤ 7 j) et `"<compte> J'ACCEPTE LE RISQUE REEL"` |
| `revoke_autonomy` | `{"reason":""}` | révocation immédiate, retour en MONITOR |
| `set_default_profile` | `{"profile":"observer"\|"research_autonomy"}` | profil sans autorisation |
| `kill` | `{"reason":""}` | arrêt d'urgence |
| `reset_kill` | `{"phrase":"RESET AEGIS"}` | le moteur reste en MONITOR |
| `set_risk_config` | objet `RiskConfig` complet | validé, versionné, audité |
| `set_strategy_enabled` | `{"id","enabled"}` | |
| `set_strategy_stage` | `{"id","stage":"research"\|"demo"\|"live_approved"\|"disabled"}` | soumis aux preuves |
| `set_strategy_config` | `{"id","config":{…}}` | stratégie renvoyée en Recherche |
| `run_backtest` | `{"strategy_id","symbol","timeframe","origin":"broker"\|"synthetic","params"?}` | |
| `train_probability` | `{"symbol","timeframe","origin"}` | nouvelle version, en arrière-plan |
| `activate_probability_model` | `{"model_id"}` | retour arrière |
| `evaluate_shadow_history` | `{"symbol","timeframe","origin"}` | backtest de tous les candidats |
| `promote_challenger` | `{"candidate_id"}` | vers la Démo uniquement, si validé |
| `close_position` | `{"ticket","volume":null}` | refusé en MONITOR |
| `modify_position` | `{"ticket","sl","tp"}` | stop jamais élargi |
| `cancel_order` | `{"ticket"}` | |
| `generate_synthetic` | `{"symbol":"X.sim","timeframe","bars","seed"}` | instruments `.sim` seulement |
| `import_csv` | `{"path","symbol","timeframe","utc_offset_hours"}` | `path` relatif à `<data_dir>/files/` |
| `export_dataset` | `{"symbol","timeframe","origin","horizon","path"}` | idem |
| `load_model` | `{"path"}` | idem |
| `backup`, `verify_audit` | — | |
| `shutdown` | — | **403** : réservé au gestionnaire de service |

Commandes 4.0 (Strategy Studio, Quick Lab, lancements, assistant, objectifs, profils, thème) et
vues `studio`, `assistant`, `objectives`, `profiles` : `docs/STRATEGY_STUDIO.md` § 10.

Routes historiques conservées : `POST /api/v1/mode`, `/api/v1/kill`, `/api/v1/kill/reset`.

## Exemple (curl, en épinglant l'empreinte)

`curl` ne sait pas épingler une empreinte SHA-256 de certificat ; `--pinnedpubkey` épingle la
clé publique. Pour un essai local : `curl -k` suivi d'une vérification manuelle de
l'empreinte avec `openssl s_client -connect 127.0.0.1:7879 | openssl x509 -noout -fingerprint -sha256`.

```sh
TOKEN=$(cat data/api.token)
curl -sk -H "Authorization: Bearer $TOKEN" https://127.0.0.1:7879/api/v1/summary
curl -sk -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
     -d '{"type":"verify_audit"}' https://127.0.0.1:7879/api/v1/command
```

## Protocole 1.5 (connecteur 1.33, AEGIS V1)

Ajouts compatibles (un connecteur plus ancien ignore les nouveaux champs) :

| Trame | Sens | Champs | Rôle |
|---|---|---|---|
| `tick_req` | moteur → connecteur | `symbol`, `from`, `to` (UTC ms), **`rid`** (absent = récupération d'un trou, comme en 1.3) | demande d'historique de ticks (`CopyTicksRange`, 24 h maximum) |
| `tick` | connecteur → moteur | champs 1.3 + **`rid`** quand le tick répond à une demande d'historique | le moteur l'archive sans l'analyser en direct |
| `tick_range_end` | connecteur → moteur | `symbol`, `rid`, `from`, `to`, `count`, `error` | fin de réponse ; `count` = ticks envoyés ; `error` non vide si `CopyTicksRange` a échoué |
| `history_req` / `bar` | — | `tf` peut valoir **`M2`** | bougies de deux minutes (AEGIS V1) |

Lecture : `GET /api/v1/view/collect` (état de la collecte par instrument, couverture de
l'archive, bougies M1/M2). Commande : `POST /api/v1/command`
`{"type":"collect_history","args":{"symbol":"EURUSD","hours":24}}` (1 à 168 h ; seules les
périodes absentes de l'archive sont demandées).

**AEGIS V1 (stratégie M1/M2 simple)** — lecture : `GET /api/v1/view/v1` (paramètres, bougies M1/M2
en cours et leur couleur, fin de la fenêtre, positions V1 comptées sur le compte, dernières
décisions expliquées, compteurs, et `execution` : ce que la version fait réellement des
décisions). Commande : `POST /api/v1/command`
`{"type":"v1_set_settings","args":{"symbol":"EURUSD","window_s":10,"reentry_min":10,"max_positions":5,"volume":0.01,"tp_points":100,"max_spread_points":30,"max_daily_loss":50,"max_total_volume":0.05,"stale_ms":5000,"max_tick_gap_s":60,"max_slippage_points":20,"mode":"backtest"}}`
(champs omis = valeur par défaut ; valeur invalide refusée avec la raison ; `real` verrouillé).
`"mode":"demo"` (phase 5) : refusé sans compte connecté ou si le compte n'est pas un compte de
démonstration ; accepté, les entrées ne partent qu'avec le moteur en DEMO AUTO
(`{"type":"set_mode","args":{"mode":"demo_auto"}}`), sinon « NON envoyée » avec la raison
(`execution_block` dans la vue). Ordre au marché, TP, **sans stop-loss**, identifiant et
commentaire MT5 `v1-<symbole>-<minute>` ; ordres suivis dans `orders` (envoyé, exécuté, rejeté,
inconnu, non exécuté, fermé + résultat). Revenir à `"mode":"backtest"` arrête les envois (les
positions restent ouvertes). Protocole : une instruction `order` `open` sans `sl` n'est valide
que si `cid` commence par `v1-` ; le connecteur 1.34 l'exige en plus d'un compte DÉMO.

Centre de contrôle V1 (phase 6), une commande chacun, sans arguments :
`{"type":"v1_demo_start"}` — refusé si l'arrêt d'urgence est engagé, sans compte connecté ou
si le compte n'est pas un compte de démonstration ; sinon moteur en DEMO AUTO (autorisation
DÉMO liée au compte) puis paramètres V1 enregistrés en mode `demo` ; si l'enregistrement
échoue, le moteur revient à son mode précédent. La réponse dit pourquoi aucun ordre ne
partirait encore, le cas échéant. `{"type":"v1_stop"}` — moteur en MONITOR **d'abord** (plus
aucun ordre), puis V1 en `backtest` ; les positions ouvertes restent avec leur TP, la réponse
donne leur nombre et les ordres encore sans réponse. Audit : `v1_demo_start`, `v1_stop`.

Backtest V1 sur les ticks archivés : `POST /api/v1/command`
`{"type":"v1_backtest","args":{"symbol":"EURUSD","from_ms":1765000000000,"to_ms":0,"commission_per_lot":0,"initial_balance":1000,"rollover_utc_hour":22}}`
(`symbol` vide = celui des paramètres V1 ; `to_ms` 0 = maintenant ; `settings` facultatif =
autres paramètres V1 pour ce backtest seulement). Calcul en tâche de fond ; la réponse arrive à
la fin. Rapport : `GET /api/v1/view/v1` → `backtest` (300 dernières transactions) et fichier
complet `<data_dir>/v1-backtest-last.json` : statut des données (`complete`, `incomplete`,
`insufficient`) et notes, segments continus, comptes (évaluations, signaux, entrées, attentes,
blocages par raison), TP atteints, positions encore ouvertes, réalisé, ouvertes au dernier prix,
commissions, swaps, pire perte latente, baisse maximale, temps jusqu'au TP, résultat par jour,
transactions.

