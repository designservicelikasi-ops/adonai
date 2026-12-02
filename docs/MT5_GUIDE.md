# Guide MetaTrader 5 (AEGIS 3.0, connecteur 1.30, protocole 1.3)

## Ce que fait le connecteur

`mt5/AegisConnector.mq5` est un Expert Advisor qui ne décide jamais rien : il transmet les
données du terminal au moteur AEGIS et exécute **seulement** les instructions authentifiées,
non expirées et non dupliquées.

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
5. Démarrer le moteur (`aegisd run`) puis, dans AEGIS Desktop, *Settings* → connexion ; la clé
   partagée est affichée par le moteur (variable `AEGIS_SHARED_KEY` ou fichier de clé).
6. Glisser `AegisConnector` sur un graphique ; paramètres : hôte, port (7878), clé partagée,
   symboles (séparés par des virgules), magic (identique à la configuration du moteur).
   `InpAllowRealAccount` reste à `false` : sur un compte réel, aucune nouvelle entrée n'est
   exécutée.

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

- Compilation MQL5 1.30 : vérifiée par MetaEditor dans la CI (voir TEST_REPORT.md).
- Format exact des trames 1.3 : vérifié par `crates/aegis-protocol/tests/mql5_compat.rs`.
- Flux numéroté, trous, récupération, archive : vérifiés de bout en bout contre le
  simulateur (même protocole) — `tick_first_pipeline_recovers_lost_ticks_archives_backtests_and_learns`.
- **Non vérifié** : exécution dans un vrai terminal MT5 et sur un compte démo (aucun terminal
  sur la machine de développement). Le scénario ci-dessus reste à réaliser.
