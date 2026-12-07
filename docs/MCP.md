# MCP — assistants IA reliés à AEGIS

`aegisd mcp` est un serveur **MCP** (Model Context Protocol, transport *stdio*, JSON-RPC 2.0).
Il permet à un assistant compatible MCP (Claude Desktop, Claude Code, d'autres clients MCP qui
pilotent des modèles GPT ou autres) d'utiliser AEGIS **à travers des outils contrôlés**.

Le modèle n'a **aucun accès direct** à la base de données, aux ordres ou aux secrets : le
serveur MCP passe par l'API de contrôle authentifiée du moteur (jeton + certificat épinglé),
comme AEGIS Desktop. Le moteur valide chaque demande et le Risk Guardian décide comme pour
toute autre demande.

## Permissions

Choisies au démarrage du serveur (`--permissions`, par défaut `read,analysis`) :

| Permission | Outils | Effet |
|---|---|---|
| `read` | `aegis_status`, `aegis_connection`, `aegis_market`, `aegis_positions`, `aegis_history`, `aegis_risk`, `aegis_performance` | lecture seule |
| `analysis` | `aegis_explain_signals`, `aegis_strategies` | lecture seule (raisons des signaux, paramètres, résultats FORWARD) |
| `candidates` | `aegis_create_candidate` | enregistre une **nouvelle version** de stratégie (Challenger) dérivée d'une stratégie nommée ; **jamais lancée** |
| `backtest` | `aegis_run_backtest`, `aegis_quick_lab`, `aegis_results` | backtests sur bougies stockées, Quick Lab sur ticks archivés |
| `demo` | `aegis_launch_demo`, `aegis_stop_launch` | lancement en DÉMO **uniquement si le compte connecté est un compte de démonstration**, avec `confirm = "DEMO"` |
| `real` | — | **refusée** : aucun outil ne peut trader sur un compte réel, modifier une limite de risque ou changer le mode |

Un outil hors permissions n'est pas listé ; s'il est appelé quand même, il est refusé et
journalisé. Le numéro de compte n'est pas transmis au modèle.

## Journal

Chaque appel est écrit dans `<data_dir>/logs/mcp-audit.jsonl` : heure, outil, arguments,
décision (`allowed` / `refused`), succès, erreur, durée. Le jeton n'y figure jamais.

## Installation

Le moteur doit tourner (`aegisd run` ou l'application de bureau).

**Claude Desktop** (`claude_desktop_config.json`) :
```json
{
  "mcpServers": {
    "aegis": {
      "command": "/chemin/vers/aegisd",
      "args": ["--config", "/chemin/vers/config/aegis.toml", "mcp", "--permissions", "read,analysis"]
    }
  }
}
```

**Claude Code** :
```bash
claude mcp add aegis -- /chemin/vers/aegisd --config /chemin/vers/config/aegis.toml mcp --permissions read,analysis
```

**Moteur distant (VPS)** : ajoutez `--url https://IP:7879 --fingerprint AB:CD:…` (empreinte
affichée par `aegisd pairing` sur le serveur) et fournissez le jeton par la variable
`AEGIS_API_TOKEN` (ou la configuration `api.token_env`).

Autres clients MCP (y compris ceux qui utilisent des modèles GPT) : déclarez la même commande
comme serveur MCP *stdio*. Le serveur accepte les versions de protocole `2025-06-18`,
`2025-03-26` et `2024-11-05`.

## Ce qui a été vérifié

- Test automatique (`crates/aegisd/tests/mcp.rs`) contre un **vrai moteur** (API locale) relié au
  simulateur : poignée de main `initialize`, liste des outils filtrée par permission, chaque
  outil de lecture, refus hors permission, création d'un candidat non lancé, refus d'un
  lancement DÉMO sans confirmation, journal sans jeton.
- Le 2026-12-07, `aegisd mcp --permissions read` a interrogé le moteur relié au **vrai MT5**
  (compte démo) : `aegis_connection` et `aegis_market` ont renvoyé l'état réel (voir
  `docs/SPRINT1_REPORT.md`).
- **Non vérifié** : aucun client MCP piloté par un modèle (Claude Desktop, Claude Code, client
  GPT) n'a été branché pendant le développement. Les échanges testés sont ceux d'un client
  MCP écrit à la main. Le lancement DÉMO réussi par MCP n'a pas été essayé.
