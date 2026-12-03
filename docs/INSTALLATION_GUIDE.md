# Installation d'AEGIS 3.0

| Plateforme | Livrable | Guide détaillé |
|---|---|---|
| Windows x64 | `AEGIS_3.0.1_x64-setup.exe` (NSIS) ou `AEGIS_3.0.1_x64_en-US.msi` / `_fr-FR.msi`, moteur `aegisd.exe` | [INSTALLATION_WINDOWS.md](INSTALLATION_WINDOWS.md) |
| Linux x64 | `AEGIS_3.0.1_amd64.AppImage`, `.deb`, `.rpm`, moteur `aegisd`, unité systemd (`packaging/linux/`) | [INSTALLATION_LINUX.md](INSTALLATION_LINUX.md) |
| macOS arm64 | `AEGIS.app` (zip, dmg), moteur `aegisd` | construits localement |
| VPS | moteur seul en service | [VPS_DEPLOYMENT.md](VPS_DEPLOYMENT.md) |
| MetaTrader 5 | `AegisConnector.ex5` (artifact CI) ou sources `mt5/` | [MT5_GUIDE.md](MT5_GUIDE.md) |

Les installateurs Windows et Linux sont produits et installés/désinstallés automatiquement par
la CI GitHub (`.github/workflows/build.yml`) ; ils sont publiés dans la version GitHub
correspondante. Empreintes SHA-256 : `SHA256SUMS.txt` de la version.

## Mise à jour depuis 0.3

1. Arrêter le moteur, **sauvegarder** `data/` (ou commande `backup`).
2. Installer 3.0.1. Au démarrage, la migration 0009 ajoute les tables `experiences` et
   `news_items` (script de retour arrière : `crates/aegis-data/migrations_down/0009_tick_first.down.sql`).
3. Remplacer le connecteur MT5 par la version 1.30 (le 1.20 reste accepté mais perd des ticks).
4. Facultatif : clés d'actualités (`AEGIS_TRADINGECONOMICS_KEY`, `AEGIS_FMP_KEY`), voir
   [NEWS_SETUP.md](NEWS_SETUP.md).
5. Les nouvelles sections `[tick]`, `[ticklab]`, `[news_intel]` ont des valeurs par défaut
   sûres ; elles sont décrites dans `config/aegis.example.toml`.

Espace disque : l'archive des ticks pèse environ 15 octets par tick compressé (mesure sur ticks
synthétiques) ; la page *Tick Data Lab* affiche l'estimation mensuelle au rythme observé.

## Depuis les sources

```sh
./scripts/setup.sh        # Rust (moteur) + Node (desktop)
./scripts/test.sh         # tous les tests
./scripts/run.sh          # application
```
