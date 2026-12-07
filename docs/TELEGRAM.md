# Bot Telegram AEGIS (lecture seule)

Le moteur `aegisd` peut répondre sur Telegram pour que vous consultiez vos résultats depuis
votre téléphone. Le bot est **en lecture seule** : il n'a **aucune** commande pour passer un
ordre, modifier une limite de risque, changer le mode ou activer le trading réel.

## Ce que fait le bot

| Commande | Réponse (données réelles du moteur) |
|---|---|
| `/status` | version, mode (MONITOR / DEMO / LIVE), terminal, solde et fonds propres, positions, net du jour, arrêt d'urgence, modules dégradés |
| `/connection` | MT5 connecté ou non, dernière réception, trames, **aller-retour AEGIS↔MT5 mesuré** (local, hors broker), latence des ordres |
| `/results` | jour comptable : transactions, brut, commissions, swaps, frais, **net**, spread estimé, glissement, flottant |
| `/positions` | positions ouvertes (sens, volume, prix, TP, flottant), ordres en attente |
| `/history` | 10 dernières transactions clôturées (brut et net) |
| `/performance` | jour, 7 j, 30 j, total : net, brut, coûts, taux de réussite, net moyen, drawdown |
| `/risk` | Risk Guardian : limites en vigueur, arrêt d'urgence, blocage du jour |
| `/help` | aide |

Règles d'affichage : la devise du compte est indiquée ; brut et net sont séparés ; une valeur
inconnue s'écrit « inconnu » ; si le terminal est le **simulateur**, chaque réponse commence par
« ⚠ SIMULATEUR — données fictives ». Le numéro de compte est masqué (`***536`).

Notifications (réglables, limitées à `max_notifications_per_minute`, un même texte une seule
fois par 10 minutes) : connexion / déconnexion MT5, ouverture / clôture de position, ordre
refusé ou en erreur, arrêt d'urgence et blocage des entrées, fin d'un backtest, rapport
périodique (`report`, toutes les `report_interval_min` minutes).

## Sécurité

- Seuls les **identifiants Telegram numériques** de `telegram.allowed_user_ids` reçoivent une
  réponse, et **seulement en conversation privée** (dans un groupe, tous les membres verraient
  le compte). Toute autre tentative reçoit « Accès refusé » et est journalisée (identifiant
  seulement) ; elle est comptée dans *Notifications → Bot Telegram* du bureau.
- Le **jeton** du bot n'est **jamais** dans un fichier du dépôt ni dans la configuration : il est
  lu dans la variable d'environnement nommée par `ops.telegram_token_env`
  (`AEGIS_TELEGRAM_TOKEN` par défaut). Les erreurs HTTP sont réduites à leur code : l'URL (qui
  contient le jeton) n'est jamais écrite dans un journal.
- Le bot lit l'état du moteur ; il ne peut pas contourner le Risk Guardian.

## Mise en place (environ 10 minutes)

1. **Créer le bot.** Dans Telegram, ouvrez **@BotFather** → `/newbot` → un nom (ex. « AEGIS de
   Daniel ») → un identifiant se terminant par `bot` (ex. `aegis_daniel_bot`). BotFather donne
   un **jeton** `123456:ABC…`. Ne le partagez pas, ne le collez dans aucun fichier du dépôt.
   Facultatif : `/setcommands` puis collez :
   ```
   status - état général
   connection - connexion MT5 et latence
   results - résultats du jour
   positions - positions ouvertes
   history - dernières transactions
   performance - performance
   risk - Risk Guardian
   help - aide
   ```
2. **Trouver votre identifiant.** Écrivez à **@userinfobot** : il répond `Id: 123456789`.
3. **Écrire dans la configuration du moteur** (`config/aegis.toml`, jamais le jeton) :
   ```toml
   [telegram]
   bot_enabled = true
   allowed_user_ids = [123456789]
   notify = ["connection", "positions", "orders", "protections", "backtests", "report"]
   report_interval_min = 240
   ```
4. **Donner le jeton au moteur par l'environnement**, au moment du démarrage :
   - macOS / Linux : `export AEGIS_TELEGRAM_TOKEN='123456:ABC…'` puis `./scripts/run-daemon.sh`
     (ou, pour un service systemd, `Environment=` dans un fichier lisible par root seulement,
     ou `EnvironmentFile=/etc/aegis/telegram.env` en mode 600).
   - Windows (PowerShell, utilisateur courant) :
     `[Environment]::SetEnvironmentVariable('AEGIS_TELEGRAM_TOKEN','123456:ABC…','User')`,
     puis redémarrer le moteur ou le service.
5. **Démarrer le moteur.** Le journal doit indiquer `telegram: bot @votre_bot prêt, 1
   utilisateur(s) autorisé(s)`. Sans la variable : `bot activé mais la variable … est absente`
   (le moteur démarre quand même, sans bot).
6. **Tester.** Dans Telegram, ouvrez la conversation avec votre bot → **Démarrer** → `/status`.
   Puis `/connection` (MT5 doit être connecté pour voir la latence). Débranchez MT5 : vous
   devez recevoir « ❌ MT5 déconnecté … nouvelles entrées bloquées ». Depuis un autre compte
   Telegram, `/status` doit répondre « Accès refusé ».

## Ce qui a été vérifié

- Tests automatiques (`crates/aegisd/tests/telegram.rs`) : analyse des commandes, refus des
  utilisateurs non listés et des groupes, limite de fréquence, configuration refusée sans
  utilisateur autorisé, et **toutes les réponses construites à partir d'un vrai moteur** relié
  au simulateur (marquées SIMULATEUR, numéro de compte masqué, < 4 000 caractères),
  notifications de connexion et de déconnexion.
- **Non vérifié** : l'échange réel avec les serveurs de Telegram (aucun jeton de bot n'était
  disponible pendant le développement). Suivez l'étape 6 ci-dessus pour le valider.
