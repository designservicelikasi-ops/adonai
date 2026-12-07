# AEGIS V1 — Phase 1 : audit du projet existant (2026-12-07)

Audit fait **avant toute modification**, sur `main` = 4.1.0 (`a2b56de`, arbre de travail propre).
Seuls des faits constatés dans le code ou par exécution sont écrits ici.

## 1. Ce qui existe

| Élément | Constat |
|---|---|
| Langages | Moteur Rust (19 crates + `aegisd`, ≈ 45 000 lignes), SQLite (sqlx), bureau Tauri 2 + React/TypeScript, connecteur MQL5 1.32 (`mt5/`) |
| Tests | `./scripts/test.sh` exécuté le 2026-12-07 : **397 réussis, 0 échec** (50 s, Mac arm64) |
| Liaison MT5 | EA `AegisConnector` → TCP local, JSON par ligne, HMAC par session, battement 2 s, coupure après 10 s de silence, reconnexion automatique de l'EA, refus d'un 2ᵉ EA. **Vérifiée en réel** sur ce Mac (MT5 sous Wine, compte démo, 4.1.0) |
| Ticks | Chaque tick lu par `CopyTicks`, numéroté ; trous détectés par le séquenceur et relus par `CopyTicksRange` ; doublons écartés ; archive compressée vérifiée (`aegis-ticklab`). 0 tick manquant mesuré en réel |
| Historique | Bougies M1/M5/M15/M30/H1 demandées à la connexion (`HistoryReq`, incrémental). Ticks historiques : **commande manuelle** seulement (`cmd_collect_ticks`, 1 à 168 h) |
| Bougies | M1 en formation construite tick par tick (Bid) ; M2 reconstruite à partir des M1 (`color.rs`) ; un trou dans la tranche ⇒ pas de couleur (rien d'inventé) |
| Stratégie M1/M2 | `m1m2_color` (4.1.0) : M1+M2 vertes → BUY, rouges → SELL, sinon WAIT expliqué |
| Exécution | Ordres idempotents (`cid` unique en base avant envoi, commentaire de l'ordre = `cid`), états `sent/filled/rejected/unknown`, resynchronisation des positions par instantanés du terminal |
| Protections | Risk Guardian : perte du jour, drawdown, nombre de positions, volume, spread, données périmées, déconnexion, arrêt d'urgence |
| Modes | MONITOR / DEMO / LIVE ; LIVE désactivé par configuration + autorisation explicite |
| Backtest | Bougies (walk-forward) et ticks archivés (spread variable, commission, glissement, latence) |
| Bureau | ≈ 35 pages en 10 sections (Dashboard, Strategy Studio, Tick Lab, Risk Guardian…) |

## 2. Écarts avec le cahier des charges V1 (bloquants)

1. **Fenêtre d'observation 5 / 10 s absente.** `m1m2_color` évalue à chaque tick (paramètre
   « part écoulée », pas une fenêtre en secondes) : il peut émettre un signal à la 40ᵉ seconde.
   La V1 exige une évaluation unique à l'expiration de la fenêtre.
2. **Règle « nouvelle entrée après 10 minutes » absente.** Le Studio n'a qu'un délai générique
   entre entrées.
3. **Ordres sans stop-loss impossibles dans le circuit actuel.** Le moteur de risque refuse une
   proposition dont le stop n'est pas > 0 (`aegis-risk/src/engine.rs` l. 602), calcule le volume
   à partir de la distance du stop, et la garde de protection **réinstalle ou ferme** toute
   position AEGIS sans stop chez le broker (`protection.rs`). Le lancement « sans stop
   individuel » 4.x pose en réalité un stop d'urgence chez le broker. La V1 demande : volume
   fixe, take-profit seul, aucun stop individuel.
4. **Limite de 5 positions sur le même symbole impossible** avec la configuration actuelle
   (`max_positions_per_symbol = 1`, `max_open_positions = 3`).
5. **Contrôle des coûts bloquant.** En réel (4.1.0, FORWARD), les 44 signaux M1/M2 ont tous été
   refusés par la règle « cible ≥ 2 × coûts », qui ne fait pas partie de la stratégie V1.
6. **Pas de collecte automatique des ticks historiques** à la première connexion ni de rapport
   des périodes disponibles / manquantes.
7. **Backtest ticks à une position à la fois**, passant par la fusion et l'« exit intelligence » :
   ne reproduit ni la fenêtre, ni la règle des 10 minutes, ni 5 positions TP seul.
8. **M2 non demandé à MT5** (`ParseTimeframe` du connecteur : M1, M5, M15, M30, H1) : la M2
   reconstruite ne peut pas être recoupée avec celle du broker.
9. **Interface trop chargée pour la V1** : aucune page ne montre couleur M1/M2, compte à rebours
   de la fenêtre et délai avant la prochaine entrée ; pas de paramètres V1 dédiés.

Non bloquant mais à signaler : le compte démo du dernier essai a 50 USD ; sans stop individuel,
5 × 0,01 lot n'est pas couvert par une limite par position (seule la perte du jour protège).

## 3. Décision d'architecture

Ne rien supprimer : la V1 est un **circuit dédié et simple** posé sur ce qui fonctionne déjà
(liaison, ticks, archive, bougies, exécution idempotente, instantanés de positions).

- **Nouveau crate `aegis-v1`** (logique pure, testable sans I/O) : paramètres V1 validés et
  enregistrés localement ; évaluation à l'expiration de la fenêtre (horodatages réels de M1 et
  M2, chaque bougie doit avoir atteint sa fenêtre, égalité = neutre) ; règles d'entrée (première
  entrée, nouvelle entrée ≥ 10 min après la dernière si concordance, 5 positions comptées sur
  le compte, clé anti-doublon par tranche de minute) ; protections globales ; moteur de
  backtest multi-positions TP seul sur ticks archivés ; rapport de couverture des données.
- **Moteur (`aegis-core`)** : coureur V1 branché sur le flux de ticks ; ordres `cid` préfixés
  `v1-` (le commentaire MT5 les identifie), `sl = 0`, TP et volume fixes, persistés avant envoi ;
  **exemption explicite et journalisée** de la garde « stop manquant » pour les seules positions
  `v1-` ; collecte automatique des ticks historiques à la connexion (par tranches, sans doublon).
- **Connecteur 1.33** : M2 servi par `HistoryReq` ; rien d'autre ne change dans le protocole.
- **Modes V1** : BACKTEST (défaut), DÉMO (refusé si le compte n'est pas démo), RÉEL (désactivé,
  activation par phrase de confirmation liée au compte, jamais automatique).
- **Bureau** : section « AEGIS V1 » ouverte au démarrage (Tableau de bord, Stratégie, Positions,
  Historique, Paramètres, Centre de contrôle) ; les pages existantes restent sous « Avancé ».

## 4. Plan d'intervention

| Phase | Contenu | Preuve attendue |
|---|---|---|
| 2 | Collecte auto (bougies M1/M2 + ticks historiques), couverture, connecteur 1.33 | tests + essai réel MT5 démo |
| 3 | `aegis-v1` : fenêtre, M1/M2, 10 min, 5 positions, anti-doublon, paramètres persistés | tests unitaires (cas 5 à 12) |
| 4 | Backtest V1 sur ticks archivés, rapport « données insuffisantes » | tests + backtest sur ticks réels |
| 5 | Exécution DÉMO, exemption de stop, synchronisation, arrêt d'urgence | e2e simulateur + essai démo réel |
| 6 | Interface V1, boutons, compilation complète, documentation | build + clics vérifiés |

**Dépendances externes** : un essai réel exige que l'utilisateur lance MetaTrader 5 et se
connecte à son compte **démo** (le mot de passe n'est jamais saisi par AEGIS ni par l'assistant) ;
la profondeur d'historique de ticks dépend du broker ; Windows natif non disponible sur ce Mac.
