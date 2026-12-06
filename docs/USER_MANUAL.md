# Manuel utilisateur — AEGIS Desktop

## 1. Ce qu'il faut savoir avant de commencer

- Le moteur **démarre toujours en MONITOR** : il observe, calcule et explique, il n'envoie
  aucun ordre.
- Rien n'est exécuté sans le moteur de risque, et chaque décision s'explique (page *Décisions*).
- AEGIS ne promet aucun gain. Un objectif (jour, semaine, mois) est une cible : il peut
  arrêter les entrées, jamais en créer ni agrandir une position.
- Commencez **toujours** par le simulateur, puis un compte de démonstration.

## 2. Installer et lancer

Installateurs : `INSTALLATION_WINDOWS.md`, `INSTALLATION_LINUX.md`. Depuis les sources :
`./scripts/setup.sh` puis `./scripts/run.sh`.

Au premier lancement, la page **Connexion** propose :

- **Moteur local** — « Démarrer le moteur local » : le moteur installé avec l'application
  démarre en arrière-plan, avec sa propre configuration, et AEGIS s'y connecte. Il continue de
  tourner quand vous fermez la fenêtre (vos positions restent gérées).
- **… avec le simulateur de test** — pour découvrir le logiciel sans MetaTrader : prix
  fictifs sur `EURUSD.sim`, compte fictif. La barre d'état affiche « SIMULATEUR (test) ».
- **Moteur distant (VPS)** — adresse, jeton et empreinte donnés par `aegisd pairing` sur le
  serveur. « Lire l'empreinte » affiche celle du serveur : comparez-la caractère par caractère
  avant de l'accepter.

## 3. Connecter MetaTrader 5

Voir `MT5_CONNECTOR.md` (installation, `AegisSelfTest`, paramètres). La clé partagée est dans
`<dossier de données du moteur>/shared.key`. Quand le connecteur est attaché, la barre d'état
passe à « MT5 connecté » avec le serveur, le compte, son type (DEMO/REAL) et la latence.

**Commission** : MT5 ne la communique pas. Saisissez-la (*Risque & configuration → Coûts*),
sinon les coûts estimés seront faux.

## 4. Les pages (4.0)

La barre latérale regroupe les 20 pages de la version finale ; les pages des versions
précédentes restent disponibles en onglets (aucune fonction n'a disparu). Alt + chiffre ouvre
une section ; ⌘K / Ctrl+K cherche une page. Sous la barre du haut, le **bandeau de mode**
rappelle en permanence le compte (AUCUN COMPTE / SIMULATEUR / COMPTE DÉMO / COMPTE RÉEL),
l'activité (ANALYSE / SIMULATION / EXÉCUTION), l'état de l'exécution et l'objectif du jour.

| Section | Onglets |
|---|---|
| **Dashboard** | vue d'ensemble : prix, spread, net et pertes du jour, positions, signaux tick, Fast Learning, Risk Guardian, état de l'IA, actualités, compte (broker, solde, équité, marge, flottant, réalisé net), **objectif du jour, perte maximale, stratégies lancées, dernier signal** ; synthèse 0.3 |
| **Market Overview** | graphique et compte ; régimes multi-unités ; scanner d'opportunités |
| **Tick Analysis** | ticks et microstructure ; décision tick (fusion) ; Tick Data Lab (archive) |
| **Strategy Studio** | **Strategies** (V1–V6 et stratégies personnelles, versions, lancement) ; **Strategy Builder** ; **Quick Lab** ; **Signal IA** ; **Adaptive Engine** (V6) ; stratégies tick de recherche ; stratégies bougies |
| **AI Assistant** | conversation, propositions à confirmer |
| **Positions & Orders** | positions et ordres ; Exit Intelligence ; Position Intelligence ; Micro-Profit ; **MT5 Connection** |
| **Risk Guardian** | Risk Guardian ; **Daily Objectives** ; **Profils & historique** ; limites et modes ; Autonomy Commander ; exposition ; Recovery & Hedge |
| **Research Center** | Fast Learning ; recherche de paramètres ; cerveau micro-profits ; probabilités et Shadow ; journal des décisions |
| **Backtesting** | backtest tick ; backtest bougies |
| **News Intelligence** | veille financière ; calendrier |
| **Trade History** | performance et journal ; audit |
| **Logs & System** | journaux et santé ; **Notifications** ; sécurité |
| **Settings** | connexion au moteur ; **Apparence** (thèmes AEGIS AURORA / OBSIDIAN) ; raccourcis |

Le détail de Strategy Studio, des objectifs, des profils et de l'assistant est dans
[`STRATEGY_STUDIO.md`](STRATEGY_STUDIO.md).

## 5. Comprendre une décision

Résultats : **AUTORISÉ** (ordre envoyé), **REJETÉ** (au moins un contrôle a échoué),
**OBSERVÉ** (MONITOR). Le premier contrôle en échec s'affiche dans la liste ; un clic ouvre le
détail complet. Une décision BUY/SELL n'apparaît sur le tableau de bord que si un signal de la
dernière bougie a été autorisé ; sinon **WAIT**, avec la raison — c'est le cas le plus fréquent
et c'est normal.

**P(BUY) / P(SELL)** sur le tableau de bord : probabilité calibrée qu'un achat (une vente)
avec une cible de 0,5 ATR et un stop de 1 ATR touche la cible d'abord. Ce n'est pas la
probabilité que le prix monte.

## 6. Lancer une stratégie à la main (4.0)

*Strategy Studio → Strategies* → « Lancer… » : FORWARD (simulation, aucun ordre), DÉMO
(compte de démonstration ; le dialogue crée l'autorisation DÉMO) ou RÉEL (conditions du § 7).
Un lancement manuel **n'exige ni statut Champion ni validation préalable** ; les limites, le
Risk Guardian et l'arrêt d'urgence s'appliquent toujours. Suivi, suspension et arrêt :
*Strategy Studio → Signal IA*. Voir [`STRATEGY_STUDIO.md`](STRATEGY_STUDIO.md) § 4.

## 6 bis. Faire trader le pipeline automatique en démonstration (0.3)

1. Laisser le connecteur collecter l'historique (ou importer un CSV).
2. *Probabilités* : entraîner le modèle sur l'instrument et l'unité de temps (données broker).
3. *Stratégies* : backtest ; le segment hors échantillon doit compter ≥ 30 transactions au net
   positif ; puis « → Démo ».
4. *Risque & configuration* : régler la commission, le plafond de lots, l'objectif, les seuils.
5. « DEMO AUTO » (refusé si le compte est réel).

« Approuvée réel » exige en plus des transactions réellement exécutées en démo, au net positif.

## 7. LIVE AUTO

Désactivé par défaut. Toutes ces conditions sont requises : `safety.live_trading_enabled =
true` dans la configuration du serveur ; un vrai terminal sur un compte **réel** ;
`InpAllowRealAccount = true` dans le connecteur ; une stratégie « Approuvée réel » (pipeline
automatique) ou un lancement manuel RÉEL avec une durée (4.0) ; arrêt
d'urgence inactif ; saisie exacte de `<numéro de compte> J'ACCEPTE LE RISQUE REEL`. Abandonné
à la moindre déconnexion, jamais restauré. **Argent réel : vous pouvez perdre.** Non testé.

## 8. Arrêt d'urgence

Bouton rouge de la barre d'état, toujours visible. Effet immédiat sur les nouvelles entrées ;
ordres en attente d'AEGIS annulés ; positions conservées avec leurs stops ou clôturées, selon
la politique ; persistant après redémarrage ; réinitialisation avec `RESET AEGIS`
(*Risque & configuration*). Déclenché aussi au drawdown maximal. Les positions ouvertes hors
d'AEGIS ne sont jamais touchées.

## 9. En cas de problème

Voir `TROUBLESHOOTING.md`.
