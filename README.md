# AEGIS — Adaptive Engine for Intelligent Strategies

Plateforme de trading automatisé et de gestion du risque pour MetaTrader 5, **tick-first**
depuis la version 3.0 (chaque tick est analysé, aucune décision n'attend la clôture d'une
bougie), orientée **micro-gains à espérance nette positive** : beaucoup de petites transactions, chacune validée
indépendamment par sa probabilité calibrée d'atteindre la cible avant le stop, ses coûts réels
et les limites de risque — ou pas de transaction du tout.

> AEGIS ne promet aucune rentabilité. Aucune stratégie (bougies ou tick) ni aucun modèle livré
> n'a encore été validé sur des données de marché réelles, et le connecteur 1.30 n'a pas encore
> tourné dans un vrai terminal. Le trading réel (LIVE AUTO) est désactivé par
> défaut. État détaillé : [`PROJECT_STATUS.md`](PROJECT_STATUS.md).

## Composants

| Composant | Quoi | Où |
|---|---|---|
| **AEGIS ENGINE** | serveur Rust autonome (`aegisd` 3.0) : **pipeline tick-first** (séquencement, 8 fenêtres de 100 ms à 10 s, 10 stratégies tick, fusion avec le contexte M1-H1, les actualités et les coûts, Exit Intelligence), **Fast Learning** incrémental (champion/challengers, dérive), **Tick Data Lab** (archive compressée vérifiée), **News Intelligence** (14 sources réelles, chocs, réactions du marché), backtest tick ; et tout 0.3 : stratégies bougies, Probability Engine, Risk Guardian, Autonomy Commander, exécution idempotente, journal, alertes, API TLS, service Windows/systemd | `crates/` |
| **AEGIS CONNECTOR** | Expert Advisor MQL5 1.30 (protocole 1.3) : tous les ticks par `CopyTicks`, numérotés, récupération par `CopyTicksRange`, exécution authentifiée | `mt5/` |
| **AEGIS DESKTOP** | application Tauri 2 (React/TypeScript), blanc et or, **13 sections**, recherche globale, raccourcis ; locale ou vers un VPS | `desktop/` |

## Démarrage rapide (sans MetaTrader : simulateur de test)

```sh
./scripts/setup.sh          # compile le moteur, puis l'application si Node.js est présent
./scripts/run.sh            # ouvre AEGIS Desktop
```

Section *Settings* → *Connexion au moteur* → « Démarrer le moteur local … avec le simulateur de test ». L'application
s'ouvre ensuite sur le *Command Center*. Tout ce que
produit le simulateur est fictif et signalé comme tel.

Moteur seul : `./scripts/run-daemon.sh [--simulator]`, puis `aegisd pairing` pour connecter
le desktop.

## Documentation

| Pour… | Lire |
|---|---|
| Utiliser l'application | [`docs/USER_MANUAL.md`](docs/USER_MANUAL.md), [`docs/TRADING_MODES.md`](docs/TRADING_MODES.md) |
| AEGIS 3.0 | [`docs/INSTALLATION_GUIDE.md`](docs/INSTALLATION_GUIDE.md), [`docs/MT5_GUIDE.md`](docs/MT5_GUIDE.md), [`docs/NEWS_SETUP.md`](docs/NEWS_SETUP.md), [`docs/LEARNING_GUIDE.md`](docs/LEARNING_GUIDE.md), [`docs/BACKTEST_GUIDE.md`](docs/BACKTEST_GUIDE.md) |
| Installer | [`docs/INSTALLATION_WINDOWS.md`](docs/INSTALLATION_WINDOWS.md), [`docs/INSTALLATION_LINUX.md`](docs/INSTALLATION_LINUX.md), [`docs/VPS_DEPLOYMENT.md`](docs/VPS_DEPLOYMENT.md), [`docs/MT5_CONNECTOR.md`](docs/MT5_CONNECTOR.md) |
| Configurer | [`docs/CONFIGURATION.md`](docs/CONFIGURATION.md), [`docs/RISK.md`](docs/RISK.md), `config/aegis.example.toml` |
| Comprendre | [`ARCHITECTURE.md`](ARCHITECTURE.md), [`DECISIONS.md`](DECISIONS.md), [`docs/MODEL_VALIDATION.md`](docs/MODEL_VALIDATION.md), [`docs/BACKTESTING.md`](docs/BACKTESTING.md), [`docs/AUTONOMY.md`](docs/AUTONOMY.md), [`docs/MARKET_INTELLIGENCE.md`](docs/MARKET_INTELLIGENCE.md), [`docs/RECOVERY_HEDGE.md`](docs/RECOVERY_HEDGE.md), [`docs/FAST_LEARNING.md`](docs/FAST_LEARNING.md), [`docs/MULTI_ASSET.md`](docs/MULTI_ASSET.md) |
| Sécurité | [`docs/SECURITY.md`](docs/SECURITY.md) |
| Intégrer | [`docs/API_PROTOCOL.md`](docs/API_PROTOCOL.md), [`docs/MT5_PROTOCOL_V1.md`](docs/MT5_PROTOCOL_V1.md) |
| Développer, compiler, tester | [`docs/DEVELOPER_MANUAL.md`](docs/DEVELOPER_MANUAL.md), [`docs/BUILD_GUIDE.md`](docs/BUILD_GUIDE.md), [`docs/TESTING.md`](docs/TESTING.md), [`TEST_REPORT.md`](TEST_REPORT.md) |
| Dépanner | [`docs/TROUBLESHOOTING.md`](docs/TROUBLESHOOTING.md), [`docs/BACKUP_RECOVERY.md`](docs/BACKUP_RECOVERY.md) |
| Limites | [`KNOWN_LIMITATIONS.md`](KNOWN_LIMITATIONS.md) |
| Historique | [`CHANGELOG.md`](CHANGELOG.md), spécification : [`docs/SPECIFICATION.md`](docs/SPECIFICATION.md), audit et plan 0.3 : [`docs/AUDIT_V3.md`](docs/AUDIT_V3.md) |

## Principes

- **MONITOR au démarrage, toujours.** Un mode automatique n'existe que sous une autorisation
  de l'Autonomy Commander, liée au compte, datée et révocable. DEMO exige un compte de
  démonstration ; LIVE exige d'être autorisé dans la configuration, un compte réel, une durée
  et une phrase de confirmation avec le numéro du compte, et n'est jamais restauré après un
  redémarrage.
- **Jamais de martingale.** Le Risk Guardian peut refuser ou réduire une entrée, jamais
  l'agrandir ; une seconde position (re-entry, couverture) passe les mêmes contrôles.
- **Une probabilité non validée n'existe pas.** Pas de probabilité calibrée hors échantillon
  ⇒ pas d'entrée. Les seuils de l'utilisateur ne sont jamais abaissés automatiquement.
- **Le net, pas le brut.** Spread, commission, slippage, swap et frais sont estimés avant
  chaque ordre et mesurés après ; brut et net ne sont jamais confondus.
- **Le broker fait foi.** Un état inconnu n'est jamais pris pour une absence d'exécution.
- **Rien d'inventé.** Une valeur indisponible s'affiche comme telle ; le simulateur est
  signalé partout ; ce qui n'a pas été testé est écrit « NON VÉRIFIÉ ».
