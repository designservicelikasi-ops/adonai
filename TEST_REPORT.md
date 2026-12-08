# Rapport de tests — AEGIS 4.1.0 + AEGIS V1 (phases 2 à 6)

Date : 2026-12-07 (4.1.0) ; 2026-12-06 (4.0.0) ; 3.0.x : 2026-12-02 et 2026-12-03 (sections A à F ci-dessous).
Machine de développement : macOS 27 (Darwin 27.2), Apple Silicon (arm64), Rust 1.100, Node 22.
Seuls les résultats **observés** figurent ici ; ce qui n'a pas pu être exécuté est marqué
**NON VÉRIFIÉ** avec la raison. Historique : 223 tests (0.2.0), 306 (0.3.0), 348 (3.0.0),
349 (3.0.1), 358 (3.0.2), 382 (4.0.0), 397 (4.1.0), 414 (V1 phase 2), 437 (V1 phase 3), 446 (V1 phase 4), 451 (V1 phase 5), **452** (V1 phase 6).

## AEGIS V1 — installateurs Windows par la CI (2026-12-08, soir)

À la demande de l'utilisateur, `aegis-v1` a été poussée (commit `f23755d`, sans étiquette ni
publication) et la CI lancée à la main : run **48144950854**.

| Job | Résultat | Statut |
|---|---|---|
| `desktop (windows-latest)` | `.exe` NSIS + `.msi` en-US et fr-FR construits (cible MSVC) ; chacun installé en silencieux, `aegisd.exe` installé lancé, désinstallé avec fichiers retirés | **TESTÉ ET FONCTIONNEL** (runner Windows) |
| `test (windows-latest)` | 452 réussis, 0 échec | **TESTÉ ET FONCTIONNEL** |
| `test (ubuntu-22.04)` | 1er passage : `brain_takes_a_micro_profit_inside_the_net_range_and_learns_from_it` (e2e) en délai dépassé (un ordre exécuté, décision du cerveau non vue) ; relance du job : 452 réussis, 0 échec ; le test passe 3/3 sur le Mac | **PARTIELLEMENT TESTÉ** : échec intermittent non expliqué |
| `server` Linux/Windows, `desktop` Linux, `mql5` | réussis | **TESTÉ ET FONCTIONNEL** |
| `test-macos`, `desktop-macos` | « cancelled » (runner macOS refusé pour ce compte, comme d'habitude) | — |

Installateurs téléchargés, empreintes revérifiées (`shasum -c` OK) :

```
18991555e8e7b511c6c3378a638d26a43abd6cf92099176024322c7599842449 *AEGIS_4.1.0_x64-setup.exe
88095f45da73cff8fe92f798372396dfe10bf3ecbd1d7179d0b292a6dffd0dcb *AEGIS_4.1.0_x64_en-US.msi
786ebe56cb48f7d4a5b96004673609da48f0f6c44b3aee062430f5661593a772 *AEGIS_4.1.0_x64_fr-FR.msi
```

Rangés dans `RELEASES/v1-windows/installateurs-ci/` (non versionné). Leur nom porte 4.1.0
(version non changée pour la V1). L'ouverture de l'interface par une personne sur Windows et la
liaison MT5 sous Windows restent **NON VÉRIFIÉES**.

## AEGIS V1 — version Windows x64 portable (2026-12-08, soir)

Compilation croisée sur le Mac (`scripts/build-windows-from-mac.sh` : Rust → cible
`x86_64-pc-windows-gnu`, éditeur de liens zig 0.17.1, ressources avec `zig rc`). La poussée
de `aegis-v1` vers GitHub (pour que la CI Windows fabrique les installateurs) a été refusée par
le garde-fou de permissions : aucun installateur `.exe` NSIS / `.msi` n'a été produit.
Livrable : `RELEASES/v1-windows/AEGIS-V1-windows-x64.zip` (non versionné), SHA-256
`84835b61981a20f7cc77ac5c1250a80268c6f529d6b923e229c1714c2e1ff354`.

| Vérification | Résultat | Statut |
|---|---|---|
| `aegisd.exe` sous Wine 64 bits (préfixe neuf, celui de MT5 non touché), test de fumée de la CI : `run --simulator` | `/health` → `{"status":"ok","version":"4.1.0","mode":"monitor"}` ; `pairing` affiche adresse et empreinte TLS | **TESTÉ ET FONCTIONNEL** (sous Wine) |
| Partie V1 du moteur Windows | vue `v1` : mode BACKTEST, réglages par défaut (5 positions, TP 100 points, fenêtre 10 s) ; `v1_stop` → « V1 déjà arrêtée (mode BACKTEST, moteur en MONITOR) » | **TESTÉ ET FONCTIONNEL** (sous Wine) |
| `AEGIS.exe` analysé (pefile) | PE x64, sous-système graphique, icône + version + manifeste Common-Controls 6 ; DLL importées : DLL système Windows et `WebView2Loader.dll` (fournie dans le dossier) | vérifié par analyse |
| Script `build-windows-from-mac.sh` | exécuté de bout en bout (sortie dans un dossier temporaire), code 0 | **TESTÉ ET FONCTIONNEL** |
| Archive | décompressée puis `shasum -c` : 8 fichiers OK | **TESTÉ ET FONCTIONNEL** |
| Ouverture de `AEGIS.exe` sur un vrai Windows, moteur local démarré par l'app, liaison MT5 Windows | pas de PC Windows ni de WebView2 disponibles | **NON VÉRIFIÉ** |

## AEGIS V1 — phase 6 : interface V1 (2026-12-08)

### Tests automatisés et construction

- `./scripts/test.sh` : **452 réussis, 0 échoué** (451 avant, 1 ajouté). Nouveau test e2e
  `v1_control_centre_start_demo_and_stop_keep_positions` (moteur réel + protocole TCP +
  simulateur) : format `{"type":"v1_demo_start"}` / `{"type":"v1_stop"}` ; démarrage refusé sans
  compte (moteur reste en MONITOR) et avec l'arrêt d'urgence engagé (rien ne change) ; après
  réinitialisation : DEMO AUTO + mode V1 DÉMO enregistré sur disque + audit ; une position
  ouverte ; arrêt : MONITOR + BACKTEST enregistré, réponse « 1 position(s) V1 ouverte(s)
  conservée(s) » ; ensuite seulement des « entrerait », aucun envoi, position gardée avec son
  TP, aucune commande ; second arrêt : « V1 déjà arrêtée ».
- `cargo clippy -p aegis-core --tests` : aucun nouvel avertissement (celui sur la taille de
  `Command` existait avant).
- Bureau : `npm run build` (tsc + vite) **réussi** ; application Tauri construite (debug,
  paquet `.app`) **réussie**. Les fichiers `._*` du disque exFAT cassent la construction
  Tauri dans `desktop/src-tauri/target` : construire avec `CARGO_TARGET_DIR` sur le disque
  interne.

### Interface contre le vrai moteur et le compte démo, via navigateur (2026-12-08, 15:21–15:42 UTC)

Moteur `aegisd` (config `aegis-demo-mac.toml`) relié à MT5 (connecteur 1.34, compte DÉMO
116844509). Les pages React **réelles** ont été pilotées dans un navigateur, la passerelle
Tauri étant remplacée par un relais HTTP local de test (hors produit, supprimé ensuite).
Premier essai, fait avant que l'accès à la fenêtre native soit accordé ; la fenêtre native a
été essayée ensuite (section suivante).

| Clic | Réponse réelle du moteur / effet observé |
|---|---|
| Ouverture | section « AEGIS V1 » ouverte par défaut, sections 4.1 sous « Avancé » ; liaison « Connecté », compte DÉMO 116844509, 1 position V1 sur 5 |
| Connecter MT5 (déjà connecté) | « MT5 déjà connecté : compte DÉMO 116844509 · MetaQuotes-Demo » (écriture du `.set` non essayée : elle passe par la passerelle Tauri) |
| Démarrer la collecte (6 h) | « EURUSD: collecte des 6 dernière(s) heure(s) lancée… » ; état « terminée », rien à demander (archive déjà complète) |
| Lancer le backtest (7 jours) | « backtest V1 terminé (341318 ticks) : 43 h de données en 4 segment(s), 30 entrée(s), 15 take-profit… » ; rapport affiché dans Historique (données incomplètes, 3 trous signalés) |
| Arrêt d'urgence → Engager | « arrêt d'urgence engagé » ; « Démarrer le mode démo » désactivé, champ de réinitialisation affiché |
| Réinitialiser « RESET » puis « RESET AEGIS » | refus « phrase de confirmation incorrecte » puis « arrêt d'urgence réinitialisé — le moteur reste en MONITOR » |
| Démarrer le mode démo → Confirmer | fenêtre de confirmation (compte, volume, TP, sans stop) ; « mode DÉMO V1 démarré sur le compte de démonstration 116844509 : moteur en DEMO AUTO… » |
| (signal suivant) | **ordre démo réel** 15:29:11 UTC `v1-EURUSD-29945729` SELL 0,01 demandé 1,08466, exécuté 1,08467, TP 1,08366, sans SL, ticket 11784325986 ; visible dans Positions (2/5) et Historique (4 ordres V1, 2 clôtures au TP, +2,00) ; Stratégie : bougies en cours, « attente du délai de nouvelle entrée » expliqué |
| Arrêter la stratégie | « stratégie arrêtée : moteur en MONITOR (plus aucun ordre), V1 en BACKTEST… ; 2 position(s) V1 ouverte(s) conservée(s) » ; à 15:42 « entrerait BUY », aucun envoi |
| Paramètres : 7 positions | refus « positions simultanées : 1 à 5 » |
| Paramètres : 4 puis 5 | « paramètres V1 enregistrés (mode BACKTEST) » ; fichier revenu à l'identique (5) |

Audit du moteur : `v1_demo_start`, `v1_order_sent`, `v1_stop_guard_exempt`,
`autonomy_revoke`, `mode_change`, `v1_stop`, `v1_settings`. Défaut trouvé pendant l'essai et
corrigé : colonne de texte écrasée dans le Centre de contrôle (disposition refaite, revérifiée).
Remarque : la barre du haut 4.1 déborde sous ~1180 px de large (existait avant ; fenêtre par
défaut 1480 px).

### Clics dans la fenêtre native AEGIS (2026-12-08, 17:09–17:13 UTC) : **TESTÉ ET FONCTIONNEL**

Accès accordé par l'utilisateur. Application de bureau construite à partir de ce code (debug,
`~/Library/Caches/aegis-desktop-target/debug/bundle/macos/AEGIS.app`), passerelle Tauri réelle,
même moteur et même compte démo. La vue web n'accepte pas de clic en arrière-plan : les clics
ont été faits en contrôle plein écran.

| Clic dans la fenêtre native | Résultat affiché / audit du moteur |
|---|---|
| Ouverture | section AEGIS V1 par défaut, compte DÉMO 116844509, 2 positions sur 5 |
| Centre de contrôle → Vérifier | « MT5 déjà connecté : compte DÉMO 116844509 · MetaQuotes-Demo » |
| Démarrer la collecte (24 h) | « EURUSD: collecte des 24 dernière(s) heure(s) lancée… » ; 2 tranches, rien de neuf à archiver |
| Lancer le backtest (7 jours) | rapport affiché (44,7 h de données, 30 entrées, 15 TP) ; audit `v1_backtest` 17:09:27 |
| Arrêt d'urgence → Engager | « arrêt d'urgence engagé », badge ENGAGÉ, « Démarrer le mode démo » grisé « Impossible : arrêt d'urgence engagé » ; audit 17:10:30 |
| « RESET AEGIS » → Réinitialiser | « arrêt d'urgence réinitialisé — le moteur reste en MONITOR » ; audit 17:11:03 |
| Démarrer le mode démo → Confirmer | « mode DÉMO V1 démarré sur le compte de démonstration 116844509… » ; barre du haut DEMO AUTO / EXÉCUTION ACTIVE ; audit `autonomy_grant`, `v1_demo_start` 17:11:53 |
| Arrêter la stratégie (12 s plus tard, aucun signal entre-temps, aucun ordre) | « stratégie arrêtée : moteur en MONITOR…, V1 en BACKTEST… ; 2 position(s) V1 ouverte(s) conservée(s) » ; audit `autonomy_revoke`, `v1_stop` 17:12:05 |
| Onglets Stratégie, Positions, Historique, Paramètres | données réelles affichées (2 positions sans SL, 4 ordres V1, 2 clôtures TP +2,00) |
| Paramètres : 9 positions + Entrée | « refusé (409): positions simultanées : 1 à 5 » ; champ remis à 5, rien enregistré |
| Avancé → MT5 Connection → Exporter les réglages (.set) | même commande Tauri que « Connecter MT5 » : fichier écrit `~/Downloads/AEGIS-connector.set` (UTF-16, droits 600, `InpAllowRealAccount=false`), puis supprimé après contrôle car il contient la clé |

Défaut trouvé et corrigé pendant cet essai : « Nouvelle entrée au plus tôt » affichait une
heure déjà passée ; affiche maintenant « délai écoulé : dès le prochain signal »
(revérifié dans la fenêtre native).

Toujours **NON VÉRIFIÉ** : le bouton « Connecter MT5 » de la section V1 dans l'état
« déconnecté » (MT5 restait connecté ; la commande qu'il appelle est vérifiée ci-dessus).

**État laissé (après les deux essais)** : 2 positions V1 ouvertes sur le compte démo (tickets 11783389687 SELL
1,08536 TP 1,08433 et 11784325986 SELL 1,08467 TP 1,08366, sans stop), V1 en BACKTEST,
moteur arrêté (MONITOR, autorisation DÉMO révoquée), MT5 ouvert.

## AEGIS V1 — phase 5 : exécution DÉMO (2026-12-08)

### Tests automatisés

`./scripts/test.sh` : **451 réussis, 0 échoué** (446 avant, 5 ajoutés ; 1 test e2e de la
phase 3 mis à jour : le mode DÉMO n'est plus refusé « phase 5 »). `cargo clippy` : aucun
avertissement dans le code ajouté ou modifié. Les 3 tests e2e DÉMO ont réussi 3 fois de suite.

| Où | Ce qui est vérifié |
|---|---|
| `aegis-execution/tests/execution.rs` (2) | ordre V1 : TP, **sl = 0**, identifiant = commentaire, enregistré « authorized » avant l'envoi, compté non réglé ; **même minute = refusé** (clé unique) ; confirmation du broker → exécuté ; entrée sans stop **refusée** si l'identifiant n'est pas `v1-`, sans TP ou TP du mauvais côté (rien enregistré) ; protocole : `open` sans `sl` valide seulement pour `v1-` |
| `aegis-core/tests/v1_demo.rs` (3, moteur réel + protocole TCP + simulateur) | DÉMO refusé sans compte connecté ; en DEMO AUTO : 3 positions BUY sans SL avec TP, 0,01 lot, une par minute distincte, **≥ 2 min d'écart** (délai réglé à 2), puis entrée **bloquée par le maximum de 3** ; un identifiant par ordre ; après 7 s (délai de grâce 5 s) **aucun stop réinstallé, aucune clôture, aucune commande**, exemption écrite dans le journal et l'audit (`v1_stop_guard_exempt`) ; **arrêt d'urgence** : entrées bloquées « arrêt d'urgence engagé », 3 positions conservées ; **TP** de 60 points : ≥ 2 positions fermées au TP avec gain, nouvelles entrées ensuite, ≤ 5 positions, aucune commande d'AEGIS ; **rejet broker** (10019) : signalé, horloge de nouvelle entrée inchangée ; **réponse perdue** : l'ordre compte comme position jusqu'à ce que le compte le montre (réconciliation), **un seul** ordre au maximum de 1 pendant 3 minutes ; **redémarrage** : mode DÉMO relu, aucune minute réévaluée, moteur en MONITOR → « NON envoyée … MONITOR », base : un ordre par minute (rejeté + exécuté) |
| `aegis-core/tests/v1.rs` (mis à jour) | DÉMO accepté sur le simulateur mais rien n'est envoyé en MONITOR (réponse et décisions le disent) |

### Connecteur MQL5 1.34

Compilé le 2026-12-08 par MetaEditor (MT5 build 6380) sous Wine sur le Mac : **0 erreur,
0 avertissement**. Chargé dans le terminal (« AEGIS connector 1.34 started … account type:
demo ») : entrées V1 sans stop **acceptées sur le compte démo** (essai ci-dessous). Le refus
hors compte démo n'a pas été essayé en réel (aucun compte réel utilisé, volontairement).

### Compte démo de l'essai

Nouveau compte créé par l'utilisateur : lu par le moteur le 2026-12-08 à 14:28 UTC —
**116844509, MetaQuotes-Demo, `trade_mode` demo, 1 000,00 USD, levier 1:100, hedging, trading
autorisé**, connecteur **1.34** (MT5 build 6380). L'ouverture du compte avait changé le profil MT5
(EA retiré, trading algorithmique coupé) ; l'utilisateur a remis l'EA avec `AEGIS-demo-mac.set`.
Un premier rattachement sans ce fichier a été refusé par le connecteur (clé vide, « incorrect
parameters ») : comportement voulu.

### Essai réel DÉMO (Mac / Wine, 2026-12-08, 14:29–15:02 UTC) : **TESTÉ ET FONCTIONNEL**

Paramètres par défaut (EURUSD, fenêtre 10 s, 10 min, 5 positions, 0,01 lot, TP 100 points,
glissement 20 points). Moteur en DEMO AUTO ; les stratégies 4.1 étaient toutes au stade
« recherche » et le seul lancement Studio était un test « forward » simulé (refusé en DEMO
AUTO) : seule la V1 pouvait envoyer.

| Heure (UTC) | Constaté |
|---|---|
| 14:28–14:29 | minute manquée puis M2 à ouverture inconnue (démarrage) → pas d'entrée, expliqué |
| 14:30 | M1 rouge + M2 rouge → **SELL 0,01 envoyé** `v1-EURUSD-29945670`, tick 1,08649, TP 1,08549 ; exécuté à 1,08649 (ticket 11782571591). Sur le compte : **sl 0, tp 1,08549**, commentaire = identifiant, magic AEGIS. Garde du stop : exemption écrite (journal + audit `v1_stop_guard_exempt`), **aucune commande, aucun incident** |
| 14:31–14:39 | 7 signaux en attente du délai (« nouvelle entrée possible à 14:40 »), 2 sans signal (sens opposés) |
| 14:40 | **2e SELL** `…680` à 1,0863 (TP 1,0853), exécuté au même prix — exactement 10 min après |
| 14:40:44 | **arrêt d'urgence** engagé : 2 positions **conservées** avec leur TP (politique « keep »), aucune commande |
| 14:50 | SELL **bloqué** : « arrêt d'urgence engagé : essai V1 phase 5 » ; arrêt levé à 14:50:31 (le moteur repasse en MONITOR, comme prévu par 4.1), DEMO AUTO réactivé |
| ≈14:50 | 1re position **fermée au TP par le broker** : deal `[tp 1.08549]`, **+1,00 USD**, reconnue « fermée au take-profit » |
| 14:51 | **3e SELL** `…691`, tick 1,08533, rempli 1,08536 (3 points d'écart < 20), TP 1,08433 |
| ≈14:52–15:00 | 2e position fermée au TP : **+1,00 USD** |
| 14:51:21 | « Arrêter la stratégie » (V1 → BACKTEST) ; à 15:01, signal SELL : « entrerait … **aucun ordre envoyé** » |
| 15:01 | moteur remis en MONITOR (autorisation révoquée), moteur arrêté |

Bilan : 3 ordres envoyés, 3 exécutés, 0 rejeté, 0 doublon, 2 fermés au TP (+2,00 USD), 1 encore
ouvert (ticket 11783389687, SELL 0,01 à 1,08536, TP 1,08433, **sans stop**, +0,32 USD à l'arrêt)
— il reste sur le compte démo jusqu'à son TP ou une fermeture manuelle. Solde 1 002,00 USD.
**Non observés en réel** (couverts par les tests simulateur) : rejet du broker, réponse perdue,
plafond de 5 positions, coupure pendant un envoi, perte du jour atteinte.

## AEGIS V1 — phase 4 : backtest V1 sur ticks archivés (2026-12-08)

### Tests automatisés

`./scripts/test.sh` : **446 réussis, 0 échoué** (437 avant, 9 ajoutés). `cargo clippy` : aucun
avertissement dans le code ajouté ou modifié.

| Où | Ce qui est vérifié |
|---|---|
| `aegis-v1/src/backtest.rs` (7) | marché montant : une entrée par minute, chaque TP paie exactement 100 points (1,00 USD à 0,01 lot) ; marché contraire, TP jamais atteint : 5 positions gardées, jamais fermées, entrées espacées de ≥ 10 min, puis bloquées par le maximum, perte latente et baisse maximale mesurées ; commission par lot, swap au changement de jour (triple le mercredi, rien le week-end), spread trop large bloqué, perte du jour bloquante ; données vides ou < 60 minutes lisibles → « données insuffisantes » ; trou de 15 s dans l'archive → segment séparé, aucune entrée sur la minute du trou (sans la liste des trous elle aurait été lue) ; **rien n'est porté à travers un trou** (une position ouverte avant un trou de 3 jours n'est pas fermée par les prix d'après, sort inconnu signalé, segment suivant sur un compte neuf) ; mêmes données = même rapport ; paramètres invalides refusés |
| `aegis-ticklab` (1) | ticks en direct déjà présents dans l'archive (renvoyés après une reconnexion pendant la collecte) : non réécrits, 0 doublon, lot non écrit s'ils sont tous déjà là |
| `aegis-core/tests/v1.rs` (1, moteur réel + simulateur) | refus clair sans données ; ≈ 2 h de marché simulé archivées puis rejouées par `v1_backtest` : rapport dans la vue et dans `v1-backtest-last.json`, marqué « données SIMULÉES », BUY seulement sur un script montant, TP + ouvertes = entrées, ≤ 5 positions, aucune position réelle, MONITOR ; deux exécutions = mêmes comptes |

### Backtest réel (archive `data-demo-mac`, EURUSD, MetaQuotes-Demo)

Lancé par l'API du moteur (`v1_backtest`, toute l'archive), MT5 pas nécessaire (fiche de
l'instrument en base : 1 USD par point et par lot à 0,01 lot = 0,01 USD/point, swap −0,70 / −1,00
par lot). 307 719 ticks, rejoués en moins d'une seconde. **Résultats sur données passées : ils
ne prédisent rien.**

| Données | Constat |
|---|---|
| Archive | 2026-12-03 12:49 → 2026-12-08 12:53 UTC ; **3 trous** (6 h, 2 min, 3 jours : essais du 3 décembre) → **4 segments**, statut « incomplet » ; segment principal continu : **dimanche 06 22:00 → mardi 08 12:53 (≈ 39 h, 290 027 ticks, 2 322 minutes lisibles)** ; 929 doublons dans l'archive, éliminés à la lecture |

| Réglage (TP 100 points, 0,01 lot, 5 positions, 10 min) | Entrées | TP atteints | Encore ouvertes | Réalisé | Ouvertes (dernier prix) | Pire perte latente | Baisse maximale |
|---|---|---|---|---|---|---|---|
| Fenêtre 10 s, sans commission — **segment principal** | 19 | 14 | 5 | **+13,99** | −5,51 | −23,76 | 16,65 (1,7 % de 1 000) |
| Fenêtre 10 s, sans commission — 4 segments | 30 | 15 | 15 (dont 10 au début d'un trou : sort inconnu) | +14,99 | −9,46 | −23,76 | 16,65 |
| Fenêtre 5 s — 4 segments | 21 | 6 | 15 | +6,00 | −10,65 | −28,32 | 26,10 |
| Fenêtre 10 s, commission 7 USD/lot — 4 segments | 30 | 15 | 15 | +13,94 | −10,51 | −23,76 | 17,07 |

Ce que montrent ces chiffres (fenêtre 10 s) : 2 431 évaluations, 787 signaux BUY, 773 SELL,
857 sans signal, 10 fenêtres manquées ; mais **1 368 entrées bloquées parce que 5 positions
étaient déjà ouvertes** : sans stop, des positions à contre-sens restent ouvertes (jusqu'à 38 h)
et la stratégie n'entre plus. Temps moyen jusqu'au TP : 224 min (maximum 1 199 min). Une
journée et demie de données ne permet aucune conclusion statistique.

### Défauts trouvés pendant cette phase (corrigés)

1. **Positions portées à travers un trou de l'archive** (premier passage réel) : des BUY ouverts
   le jeudi 3 étaient fermés par les prix du lundi 7. Corrigé : segments continus, sort inconnu
   signalé, test ajouté.
2. **Doublons à la reconnexion** (phase 2) : à 12:44, la collecte a archivé 594 ticks que MT5 a
   ensuite renvoyés en direct, archivés une seconde fois (335 → 929 doublons). Corrigé :
   `write_new` écarte les ticks déjà archivés ; test ajouté. Vérification réelle (MT5 ouvert,
   moteur arrêté 90 s puis 13 min) : 204 puis 2 084 ticks renvoyés par MT5, **aucun nouveau
   doublon** (929 avant et après) — mais dans les deux cas MT5 a tout renvoyé avant la réponse
   de la collecte : la course elle-même ne s'est pas reproduite. Correction **PARTIELLEMENT
   TESTÉE** (prouvée par le test automatique seulement).
3. Réponse de la commande avant la publication du rapport dans la vue : publié avant de répondre.

## AEGIS V1 — phase 3 : stratégie M1/M2 V1, en observation (2026-12-08)

### Tests automatisés

`./scripts/test.sh` : **437 réussis, 0 échoué** (macOS arm64 ; 414 avant la phase 3, 23 ajoutés ;
relancé après les deux corrections trouvées pendant l'essai réel, voir plus bas). Tests ajoutés :

| Où | Ce qui est vérifié (cas de la directive) |
|---|---|
| `aegis-v1/src/signal.rs` (11) | M1+M2 vertes → BUY (5) ; rouges → SELL (6) ; opposées → rien (7) ; neutre (prix = ouverture) → rien ; fenêtre 5 s et 10 s : aucune évaluation avant ni à l'instant exact, une seule au premier tick après, couleurs lues au prix de la fin de la fenêtre (8) ; minute impaire : M1 et M2 ouvertes à des instants différents, chacune a atteint sa fenêtre ; démarrage en cours de minute, coupure, écart > 60 s entre ticks : ouverture inconnue → pas de signal, une bougie ouverte AVANT une coupure garde son ouverture ; fenêtre sans tick à temps → « manquée » ; tick répété, plus ancien, redémarrage → jamais deux évaluations de la même minute (11) ; prix invalides ignorés |
| `aegis-v1/src/entry.rs` (5) | première entrée sur signal, rien sans ; nouvelle entrée seulement 10 min après la dernière ET avec concordance, rien avant, rien sans concordance, règle répétée, délai compté depuis la dernière entrée quand une position atteint son TP (9) ; 6ᵉ position refusée, comptée sur le compte + ordres en vol, maximum configurable (10) ; chaque protection bloque avec sa raison : arrêt d'urgence, déconnexion, trading interdit, spread trop élevé ou inconnu, perte du jour atteinte ou inconnue, données périmées (retard après la fenêtre, tick rejoué), volume total ; même minute = même identifiant d'ordre (≤ 31 caractères) |
| `aegis-v1/src/settings.rs` (3) + `state.rs` (1) | valeurs par défaut de la directive ; valeurs invalides refusées avec la raison (fenêtre ≠ 5/10, 0 ou 6 positions, volume, TP, perte du jour nulle, RÉEL verrouillé…) ; enregistrement, relecture, ancien fichier sans les nouveaux champs, champ inconnu ou fichier corrompu signalés, jamais devinés (12) ; état relu après redémarrage, par symbole |
| `aegis-v1/tests/scenario.rs` (1) | une heure de ticks montants : entrées aux minutes 0, 10, 20, 30, 40, puis **bloquées** par le maximum de 5 ; redémarrage à 25 min 30 s avec rejeu de 2 min de ticks : **aucun ordre en double, aucune minute évaluée deux fois** (compte fictif de test, pas MT5) |
| `aegis-core/tests/v1.rs` (2, moteur réel + simulateur à horloge accélérée) | paramètres lus au démarrage ; chaque minute évaluée une fois à 5 s ; premières minutes « ouverture inconnue » ; BUY enregistrés « entrerait … aucun ordre envoyé », **0 position, mode MONITOR** ; commande `v1_set_settings` : fenêtre 7 s refusée, DÉMO refusé (phase 5), RÉEL refusé, changement valide enregistré et appliqué ; redémarrage : paramètres et dernière minute relus ; fichier de paramètres invalide : V1 arrêtée, raison affichée, fichier non écrasé |

`cargo check` de `desktop/src-tauri` : réussi. `cargo clippy --workspace --all-targets` : aucun
avertissement dans le code ajouté (les avertissements restants existaient avant, signalés par
la version 1.100 de clippy dans d'autres crates).

### Essai réel MT5 (Mac / Wine, compte DÉMO MetaQuotes-Demo, mode MONITOR, aucun ordre)

Mardi 2026-12-08, 11:48 → 12:11 UTC, EURUSD, paramètres par défaut (fenêtre 10 s), connecteur
1.33, moteur construit depuis les sources (`config/aegis-demo-mac.toml`). Trois démarrages du
moteur.

| Étape | Résultat observé |
|---|---|
| 1ᵉʳ démarrage (11:49:20) | 11:49 : **fenêtre manquée** (premier tick reçu à 11:49:22) ; MT5 donne 1.08389 pour l'ouverture de cette M1, que la V1 n'avait pas vue : elle n'a rien deviné |
| 11:50 → 11:57 | 9 évaluations : 6 signaux (5 BUY, 1 SELL) enregistrés « entrerait … aucun ordre envoyé », 1 sens opposés (M1 rouge / M2 verte), 1 manquée ; décision 14 ms à 2,7 s après la fin de la fenêtre |
| Coupure réelle MT5 à 11:52:30, reconnexion 11:52:45 | trou signalé à la V1 ; 11:53 : la M2 de 11:52 déclarée « ouverture inconnue » → **défaut trouvé : trop prudent** (la M2 avait ouvert avant la coupure). Corrigé : seule une bougie qui OUVRE pendant un trou a une ouverture inconnue ; test ajouté |
| 2ᵉ démarrage (11:59:31, code corrigé) | dernière minute évaluée relue (11:58), aucune minute réévaluée ; 11:59 évaluée avec des ticks **renvoyés par MT5 à la reconnexion** alors que le moteur ne tournait pas encore → **défaut trouvé** : ces ticks passaient pour frais. Corrigé : âge réel du tick déclencheur (horloge du moteur − heure du tick, UTC des deux côtés) ; écart mesuré en direct : **69 à 75 ms** (15 mesures) |
| 12:00 → 12:04 | 3 signaux (SELL, SELL, BUY), 2 sens opposés |
| 3ᵉ démarrage après 80 s d'arrêt (code corrigé) | 12:08 : BUY lu sur des ticks rejoués → **bloqué** : « tick traité 73 265 ms après son heure (rejeu après reconnexion…) » ; 12:09 sens opposés ; 12:10 SELL « entrerait » sur données fraîches |
| Recoupement des ouvertures | 24 ouvertures M1/M2 lues par la V1 = **24 identiques** aux bougies M1/M2 enregistrées par le moteur (construites tick par tick ou reçues de MT5 à la reconnexion ; ce n'est pas une source indépendante pour toutes) ; 12:10 encore en cours, absente de la base |
| Fin | table `orders` : **0 ordre** créé ; moteur arrêté proprement |

**NON VÉRIFIÉ** : envoi d'ordres (phase 5) ; comportement sur plusieurs heures ; Windows natif ;
autres instruments ; marché très calme (fenêtres manquées plus fréquentes, non mesurées).

## AEGIS V1 — phase 2 : collecte des données dès la connexion (2026-12-07, soir)

### Tests automatisés

`./scripts/test.sh` : **414 réussis, 0 échoué** (macOS arm64 ; 397 avant la phase 2, 17 ajoutés). Tests ajoutés :

| Où | Ce qui est vérifié |
|---|---|
| `aegis-ticklab` (3) | fusion des périodes et trous (les silences entre ticks ne sont pas des trous) ; historique enregistré une seule fois, déjà archivé sauté, lots ≤ taille maximale, plages confirmées (y compris vides) relues après redémarrage, doublons comptés et jamais renvoyés à la lecture ; la rétention oublie les plages confirmées avec leurs données |
| `aegis-core/src/collect.rs` (8) | version du connecteur (≥ 1.33) ; plan des périodes manquantes, plus récentes d'abord, une demande à la fois, ticks hors demande ignorés ; rien de manquant = terminé ; réponse incomplète (nombre différent), erreur du terminal, absence de fin → relance puis échec signalé, fin tardive ignorée ; plage vide confirmée ; déconnexion = réponse partielle abandonnée ; trous du flux en direct confiés au collecteur (et gardés pendant la planification) ; trous et doublons des bougies comptés, pas comblés ; validation de `[collect]` |
| `aegis-core/tests/collect.rs` (4, moteur réel + simulateur) | trou du flux en direct (25 trames perdues) confié au collecteur, rempli sans passer par l'ancienne récupération ni par l'analyse en direct ; première connexion : 2 h demandées en 4 plages, 1 500 ticks archivés, plage vide reconnue, **aucun tick d'historique dans l'analyse en direct**, couverture sans trou ni doublon ; reconnexion : 0 plage redemandée, 0 doublon ; demande manuelle de 3 h : seule l'heure absente est demandée ; connecteur ancien : pas de collecte, raison affichée, commande refusée ; collecte désactivable |
| `aegis-core/src/config.rs` (1 + 1 assertion) | M1 et M2 ajoutées à une ancienne configuration qui ne les liste pas ; `[collect]` validée ; fichier d'exemple |
| `aegis-protocol/tests/mql5_compat.rs` (1) | trames 1.5 exactement comme le code MQL5 les écrit : `rid` sur `tick_req` et `tick`, `tick_range_end` (succès et erreur), barre M2 ; récupération de trou sans `rid` inchangée |

Le test 3.0 `tick_first_pipeline_recovers_lost_ticks…` est désormais lancé avec un simulateur
qui se comporte comme le connecteur 1.32 (voie de récupération 3.0 conservée et toujours testée).

**Instabilité observée, cause non établie** : entre 21:58 et 22:05 UTC, les tests e2e de
`aegis-core` lancés en parallèle ont échoué 3 fois sur 4 (délais de 60 s dépassés, tests
différents : `a_position_that_loses_its_stop…`, `drawdown_triggers…`) ; le code 4.1.0 d'origine,
rejoué juste après dans une copie séparée, a réussi 3 fois sur 3. Ensuite, le code de la phase 2
a réussi **11 fois sur 11** (12 s chacune) et la suite complète 414/414. Le diagnostic des
échecs n'a pas été conservé ; ils ont suivi de près la fermeture de MT5 sous Wine. À surveiller :
la M2 ajoute une bougie à construire et à enregistrer toutes les deux minutes.

`npm run build` (bureau, typage strict + vite) : réussi. `cargo check` de `desktop/src-tauri` :
réussi. `cargo clippy` : aucun avertissement restant dans le code ajouté. Connecteur **1.33** compilé par
MetaEditor (MT5 build 6368, sous Wine) : **0 erreur, 0 avertissement**.

### Essai réel MT5 (Mac / Wine, compte DÉMO MetaQuotes-Demo, mode MONITOR, aucun ordre)

Moteur `aegisd` construit depuis les sources, `config/aegis-demo-mac.toml` (port 7880),
connecteur 1.33 chargé par MT5 au démarrage (EA déjà attaché au graphique EURUSD).
Le lundi 2026-12-07 entre 19:30 et 19:53 UTC, marché ouvert.

| Étape | Résultat observé |
|---|---|
| Connexion MT5 → début de la collecte | session établie, collecte planifiée **25 ms** après la fiche EURUSD |
| Périodes manquantes sur 24 h | 2 périodes, 1 422 min → 25 demandes d'une heure (l'archive avait déjà la matinée du 2026-12-07 de 10:07 à 10:25, sautée) |
| Collecte complète | **25 plages en 20 s, 181 846 ticks archivés, 0 échec, 0 tick ignoré** ; 2 plages vides (dimanche 19:30–21:07 UTC, marché fermé) enregistrées comme confirmées vides |
| Couverture après collecte | 24 h couvertes, **0 période manquante** |
| Bougies M1 et M2 reçues de MT5 | 5 000 de chaque demandées (M2 servie par le connecteur 1.33) ; en mémoire 1 500 M1 et 1 500 M2, **0 doublon**, seul trou : le week-end (vendredi 22:00 → dimanche 22:00 UTC, 2 880 M1 / 1 440 M2) |
| Isolation du direct | 43 ticks en direct acceptés pendant ce temps ; l'historique n'a rien ajouté aux compteurs du direct (`frames` = `accepted` = 43) |
| MT5 fermé 3 min (essai 1, première version) | coupure détectée, reconnexion automatique, la période absente (4 min) redemandée : 306 ticks — **défaut trouvé** : ces ticks recoupaient les ticks en direct encore en mémoire et la récupération 3.0 → **306 doublons** écrits dans l'archive |
| Correction puis redémarrage du moteur (≈ 1 min 30 s d'arrêt) | 2 périodes redemandées : 82 ticks fournis, **82 déjà présents, 0 écrit** (le connecteur avait rattrapé le flux) ; un silence réel de 11 s confirmé vide par le terminal ; doublons toujours 306 |
| MT5 fermé 3 min 30 s (essai 2, version corrigée) | « Connection reset by peer » détecté ; reconnexion ; le trou du flux en direct confié au collecteur ; **345 ticks fournis, 344 archivés, 1 déjà présent** ; couverture : **0 manquant**, doublons **toujours 306** (aucun nouveau) |
| Fin d'essai | 347 ticks en direct, 0 manquant (numérotation), 0 doublon, 0 rejet ; mode MONITOR, **0 ordre** ; moteur arrêté proprement (code 0), MT5 fermé |

Remarque : au début de la séance, un `aegisd --version` (option inexistante) a démarré par erreur
un moteur avec la configuration par défaut (port 7878, dossier de développement `data/`, ignoré
par git) pendant environ 10 minutes, sans terminal connecté ; il a été arrêté.

**NON VÉRIFIÉ** : connecteur 1.33 sous Windows natif ; collecte sur plusieurs jours ; autres
instruments que EURUSD ; erreur réelle de `CopyTicksRange` (jamais survenue : cas couvert par les
tests seulement).

## 4.1.0 — résultats (2026-12-07)

### Tests automatisés

`./scripts/test.sh` : **397 réussis, 0 échoué** (macOS arm64, version 4.1.0, exécuté deux fois
dont une après les corrections clippy). 15 tests ajoutés :

| Où | Ce qui est vérifié |
|---|---|
| `aegis-core/src/latency.rs` | statistiques de l'aller-retour (médiane, p95, max, pertes, « non mesuré » sans réponse) |
| `aegis-core/tests/e2e.rs` `link_round_trip_is_measured_on_the_bridge` | moteur réel + simulateur : les sondes reçoivent une réponse, l'aller-retour apparaît dans `connection.link` |
| `aegis-protocol/tests/mql5_compat.rs` `link_probe_round_trip_matches_the_connector` | trames `ping` / `pong` identiques à celles du connecteur MQL5 |
| `aegis-tick/src/color.rs` (5) | M1 et M2 rouges en formation → SELL avec raison, vertes → BUY, données manquantes / doji / spread trop large → pas de signal, mode clôturé (créneaux complets seulement), validation des paramètres |
| `aegisd/tests/telegram.rs` (5) | commandes (avec ou sans nom du bot), autorisation (conversation privée + liste), limitation et dédoublonnage, configuration refusée sans utilisateur autorisé ou avec un événement inconnu, jeton jamais écrit dans la configuration, réponses tirées d'un vrai moteur relié au simulateur et marquées SIMULATEUR |
| `aegisd/tests/mcp.rs` (2) | permissions analysées, `real` refusée ; contre un vrai moteur : outils listés selon les permissions, appels hors permissions refusés sans effet, candidat enregistré sans lancement, lancement DÉMO soumis à confirmation, journal d'audit |

`cargo clippy --workspace --all-targets` : aucun avertissement dans le code ajouté (les 4 relevés
ont été corrigés) ; les avertissements de style antérieurs (arguments nombreux, types complexes…)
restent, la CI ne les rend pas bloquants.

### Desktop

`npm run build` (typage strict + vite) réussi ; `cargo check` de `desktop/src-tauri` réussi.
Fenêtre native 4.1 **non ouverte** (thème NEXUS, panneaux Liaison et Bot Telegram non vus).

### Essai réel MT5 (Mac / Wine, compte démo, MONITOR)

Voir `docs/SPRINT1_REPORT.md` § 3 : session établie en 151 ms après le démarrage de l'EA ;
aller-retour médian 16,4 ms (p95 17,7, 0 perte) puis 61,4 ms après redémarrage du moteur ;
636 ticks EURUSD acceptés, 0 manquant ; CPU du moteur 3,3 %, mémoire 24–71 Mo ; fermeture de
MT5 et redémarrage du moteur détectés et rattrapés ; M1/M2 en FORWARD : 44 SELL expliqués,
refusés par le contrôle des coûts, 0 transaction. **Aucun ordre envoyé.**

### CI GitHub de la 4.1.0 (observée)

Exécution 47801209113 (étiquette `v4.1.0`) : tests **397 réussis, 0 échec sous Linux et sous
Windows** ; moteurs serveur, installateurs Windows / Linux (installés et retirés), connecteur
MQL5 compilé : réussis ; job `release` réussi, **pré-version `v4.1.0` créée par la CI** avec
16 fichiers. Jobs macOS **annulés par GitHub** (runner refusé pour ce compte) : pas de `.dmg`
4.1.0.

### NON VÉRIFIÉ (4.1)

Telegram réel (aucun jeton) ; client MCP réel ; exécution DÉMO et latence d'ordre ; Windows
natif ; fenêtre native 4.1 ; installateurs 4.1.0 (dépendent de la CI de l'étiquette `v4.1.0`).

## 4.0.0 — résultats (2026-12-06)

### Tests automatisés

`./scripts/test.sh` : **382 réussis, 0 échoué** (macOS, version 4.0.0). 24 tests ajoutés :

| Où | Ce qui est vérifié |
|---|---|
| `aegis-tick` (`indic`, `named`, `rules`, `nl`) | EMA / RSI Wilder / ATR / régime ; V1 à V6 construites et validées, V2 exige N observations confirmées par symbole, V6 choisit selon le régime et explique choix et rejets ; règles : persistance, ET / OU, miroir, mesures indisponibles, validation et contrôle de logique ; phrase → règles (compris, hypothèses, non compris) ; `cargo test -p aegis-tick` : 42 réussis |
| `aegis-risk` | heure de reset et fuseau, totaux hebdomadaires, objectif hebdomadaire ; lancement manuel : seuil de probabilité informatif sauf demande ; `cargo test -p aegis-risk` : 74 réussis |
| `aegis-core` (`profiles`, `studio`, `assistant`) | objectifs en montant et en %, brut et net ; validation et différences de profils ; profils fournis valides et séparés démo / réel ; perte du jour avec le flottant ; identifiants et variantes des stratégies ; nombres et stratégies reconnus par l'assistant |
| **bout en bout** `a_research_strategy_launched_by_hand_trades_in_demo_and_every_state_is_explained` | moteur réel + protocole réel + simulateur : stratégie personnelle au stade Recherche lancée à la main en DÉMO depuis MONITOR (autorisation créée par le lancement) et en FORWARD ; RISK BLOCKED (jour non autorisé) puis, jour autorisé, **ordre réel au simulateur** ; contrôle `lancement_manuel` ; seuil de probabilité informatif ; positions simulées du forward ; objectif atteint → entrées bloquées ; arrêt du lancement → autorisation révoquée |
| **bout en bout** `quick_lab_v6_assistant_and_profiles_work_on_the_real_engine_and_survive_a_restart` | V6 en forward avec diagnostics ; Quick Lab sur ticks synthétiques ; assistant (4 phrases de la directive, modification de V2 cible 12 / stop 18, risque, marché) ; profils appliquer / restaurer / importer / comparer ; thème AURORA par défaut puis OBSIDIAN ; versions, retour, export / import, duplication ; **tout retrouvé après redémarrage** |
| `tests/architecture.rs` | `grant_autonomy` n'est appelé que dans `command.rs` (l'assistant ne peut pas créer d'autorisation) |

Deux défauts trouvés par ces tests et corrigés avant la version : décision d'une stratégie
personnelle refusée par la clé étrangère `decisions → strategies` ; historique des WAIT figé
après le premier. Les deux tests de bout en bout ont réussi 3 fois de suite.

### Desktop

- `npm run build` (`tsc --noEmit` strict + `vite build`) : réussi, sans erreur ni
  avertissement de typage. `cargo check` de `desktop/src-tauri` (version 4.0.0) : réussi.
- **Rendu vérifié dans Chrome sans fenêtre** (mode aperçu `VITE_AEGIS_PREVIEW=1`) avec les
  **vraies réponses** d'un moteur 4.0 isolé (copie de la configuration, ports 17878/17879,
  simulateur) sur lequel V6 et V2 étaient lancées en FORWARD, une stratégie personnelle
  enregistrée et testée au Quick Lab, des objectifs enregistrés, deux messages envoyés à
  l'assistant et un profil créé : Dashboard (dont objectif du jour, perte maximale, stratégies
  lancées, dernier signal), Strategies, Strategy Builder, Quick Lab, Signal IA, Adaptive
  Engine, AI Assistant (proposition en attente avec Confirmer / Annuler), Daily Objectives,
  Profils & historique, Apparence — thème AURORA, et Dashboard / Signal IA / Apparence en
  OBSIDIAN. Bandeau de mode affiché : SIMULATEUR · SIMULATION · EXÉCUTION SUSPENDUE (mode
  MONITOR) · objectif du jour 0,00 / 5,00 USD.
- **Défaut trouvé par ce rendu et corrigé** : la page AI Assistant restait vide (« c2 is not a
  function ») : un effet React renvoyait la promesse que `scrollIntoView` rend dans les Chrome
  récents. Corrigé, page re-rendue correctement.

### NON VÉRIFIÉ (4.0)

- Fenêtre native Tauri 4.0 non ouverte ; clics dans l'interface non faits (commandes
  vérifiées par les tests du moteur et par appels directs à l'API).
- Aucune stratégie V1–V6 ni personnelle sur un vrai terminal MT5 ; aucun lancement RÉEL
  (jamais de compte réel).

### CI GitHub de la 4.0 (observée)

- Exécution **47694793572** (`main`, `296c1ed`) et **47696398136** (étiquette `v4.0.0`) :
  tests **382 réussis, 0 échec sous Linux (Ubuntu 22.04) et sous Windows** (journaux
  téléchargés et recomptés) ; moteurs Linux et Windows construits et démarrés avec le
  simulateur (`/health` → ok, version 4.0.0) ; installateurs Windows (`.exe`, deux `.msi`)
  installés en silence, moteur installé lancé, désinstallés avec fichiers retirés ; `.deb`
  installé puis retiré, `.rpm` installé et retiré dans Fedora 40, AppImage extraite, moteur
  lancé ; connecteur compilé par MetaEditor (job `mql5`). Sommes SHA-256 de la CI revérifiées
  après téléchargement. Le test macOS est refusé par GitHub pour ce compte (« cancelled ») ; le
  job `release` est donc sauté et les livrables sont assemblés à la main depuis les artefacts.

## A. Tests automatisés (3.0)

Commande : `./scripts/test.sh`. Résultat : **358 réussis, 0 échoué** sur macOS (3.0.2, 2026-12-03 soir) ; mêmes tests
réussis par la CI sous **Windows** et **Linux** (§ D : exécutions 47189838325 et 47193869100, 358 + 358). Ignorés volontairement, lancés à part :
tests réseau et de capacité (§ B, C).

| Ajouts 3.0 | Tests | Ce qui est vérifié |
|---|---|---|
| `aegis-tick` séquenceur | 5 | cotations invalides/croisées refusées ; doublons ; tick tardif archivé, trop ancien refusé ; trou de numérotation → demande de récupération exacte ; ticks récupérés jamais réinjectés en direct ; silence → statistiques remises à zéro ; saut de prix suspect ; reconnexion → plage manquée demandée |
| `aegis-tick` caractéristiques | 4 | tendance (vitesse, déséquilibre, persistance, cassure), oscillation, retournement et accélération, fenêtre élargie quand les ticks sont rares, fausse cassure |
| `aegis-tick` stratégies | 5 | 10 stratégies distinctes, paramètres validés et reconstruits ; aucune ne se déclenche sur du bruit pur (sauf l'oscillation, par conception) ; spread large et ticks dégradés les font taire ; le multi-unités exige et suit le contexte ; l'oscillation achète le bas de zone |
| `aegis-tick` fusion | 3 | absence de signal = WAIT expliqué ; mouvement net = BUY avec niveaux et coûts ; contradictions (sens opposés, contexte des bougies, actualités, coûts, poids appris nul) → WAIT |
| `aegis-tick` sortie | 4 | petit gain sécurisé au retournement ; stop virtuel et flux figé = clôture d'urgence ; point mort puis maintien ; clôture d'une position qui stagne |
| `aegis-tick` backtest | 3 | rejeu déterministe, net = brut − commission, latence respectée, coûts plus élevés ⇒ résultat plus faible ; validation par périodes et verdict ; limite de pertes consécutives |
| `aegis-tick` Fast Learning | 4 | une relation réelle est apprise et validée seulement après assez d'échantillons ; **du bruit n'est jamais validé** ; une inversion de la relation déclenche la dérive ; poids des stratégies suivant leurs résultats |
| `aegis-ticklab` | 3 | encodage sans perte (sur et hors grille des points, volume) ; écriture, relecture, réouverture, lecture par période ; **corruption détectée** ; la rétention garde un lot illisible et supprime un lot vérifié ; découpage des lots par taille et âge |
| `aegis-news::intel` | 6 | RSS/Atom (CDATA, entités, HTML échappé, dates RFC 2822/3339/fuseaux nommés) ; classement, devises, nature des énoncés ; **mots entiers** (Warren ≠ war) ; regroupement des reprises, première publication, corroboration ; chocs (officiel, marché seul insuffisant) ; GDELT, Trading Economics, FMP et leurs erreurs |
| `aegis-core::newsintel` | 1 | réaction du marché mesurée à partir du dernier tick avant publication ; rien n'est affirmé sans tick préalable |
| `aegis-protocol` | +2 | protocole 1.3 tel que produit par le connecteur 1.30 ; `tick_req` ; connecteur 1.2 toujours accepté ; validations |
| `aegis-data` | +1 | migration 0009 : expériences (unicité, plus récentes d'abord), actualités (mise à jour), retour arrière puis réapplication |
| **bout en bout** `tick_first_pipeline_…` | 1 | moteur réel + protocole réel + simulateur : ticks analysés sur 8 fenêtres, décisions expliquées ; **25 trames perdues détectées et récupérées** (`tick_req`) ; archive écrite et vérifiée ; backtest tick sur l'archive ; transactions apprises (moteur synthétique seulement) ; promotion refusée sans preuve ; tout retrouvé après redémarrage |
| **bout en bout** `a_validated_tick_strategy_trades_in_demo_…` | 1 | en DEMO AUTO, avec une preuve hors échantillon : décision tick → contrôles → Risk Guardian → ordre → exécution → **SECURE PROFIT** → clôture au TP (net +2,48 sur le simulateur) → expérience apprise ; probabilité tirée de la preuve, filtre des bougies déclaré non applicable |

Défauts trouvés par ces essais et corrigés : séquencement ignoré pour les ticks simulés ;
cibles tick à la distance minimale exacte du broker (refusées par le broker simulé) ; exposition
excessive détectée correctement par le Risk Guardian sur des stops très serrés (taille de
risque à adapter : documenté) ; mots-clés d'actualités sur des fragments de mots ; HTML
échappé ; délai de réception faussé par l'horloge du simulateur ; statistiques de l'archive
non rafraîchies à faible rythme de ticks.

## B. Mesures de capacité (release, macOS arm64, ticks synthétiques)

`cargo test --release -p aegis-ticklab --test capacity -- --ignored --nocapture`

| Mesure | Résultat |
|---|---|
| Analyse d'un tick (fenêtres + 10 stratégies + fusion) | **médiane 5,0 µs**, p99 12,2 µs, max 127,6 µs ; 177 651 ticks/s |
| Mise à jour du Fast Learning (3 modèles) | **13,8 µs** en moyenne ; 20 000 expériences en 0,28 s dont 80 réentraînements par lot (dernier 0,7 ms) |
| Archive : écriture + relecture de vérification | 318 382 ticks/s ; 5 817 Ko → 2 885 Ko (×2,0, ≈ 15 octets/tick) ; relecture de 200 000 ticks en 0,05 s |
| Moteur de développement (debug) relié au simulateur | 759 µs par tick en moyenne (build non optimisé) |

Ces mesures portent sur le logiciel, pas sur un marché.

## C. Essais réseau réels (2026-12-02)

`cargo test -p aegis-news default_connectors_live -- --ignored --nocapture` :

| Source | Résultat |
|---|---|
| Fed 20, BCE 15, BoE 50, BoJ 47, BNS 20, BoC 10, RBNZ 200, BEA 51, Trésor/OFAC 41, FXStreet 30, ForexLive 25, CNBC 30, MarketWatch 10 articles | **réponses valides**, latence 0,15 à 3,1 s |
| Eurostat | 1 323 éléments, 0 valide (dates sans fuseau) → corrigé (format lu) puis désactivé par défaut (flux de jeux de données) |
| GDELT | **HTTP 429** (limite de fréquence) à chaque essai depuis cette adresse |
| Trading Economics, FMP | **CONFIGURATION REQUIRED** (aucune clé) ; `guest:guest` de Trading Economics refusé (HTTP 410) |
| RBA, BLS, DailyFX | HTTP 403 aux clients automatisés : non intégrés |

`cargo test -p aegis-core --test e2e news_intelligence_collects -- --ignored --nocapture` :
moteur complet, Fed/BCE/FXStreet collectées, analysées, enregistrées et retrouvées après
redémarrage ; FMP signalée CONFIGURATION REQUIRED.

Contrôle visuel : moteur isolé (simulateur + vraies sources), 13 sections rendues dans Chrome
avec les réponses réelles du moteur (mode aperçu) ; 13 sources connectées sur 16 activées.

## D. CI GitHub de la 3.0

**3.0.2** — commit `9c6c53d`, deux exécutions (2026-12-03 au soir) — résultats observés :

| Exécution | Job | Résultat | Ce qui a été observé |
|---|---|---|---|
| **47189838325** (`main`) | test (ubuntu-22.04), test (windows-latest) | réussi | 358 tests réussis, 0 échec (sommes lues dans les journaux) |
| | server, desktop linux-x64 / windows-x64, mql5 | réussi | mêmes contrôles que pour la 3.0.1 ci-dessous (installation, lancement du moteur, désinstallation ; connecteur 0 erreur) |
| **47193869100** (étiquette `v3.0.2`), 1er passage | test (ubuntu-22.04) | **échoué** | `a_position_that_loses_its_stop_at_the_broker_is_protected_again` : la position était déjà fermée quand le test a retiré le stop (course de timing d'un test existant, non modifié en 3.0.2 ; 5/5 en local, vert sur `main` et sous Windows) |
| 47193869100, relance des tests Linux | test (ubuntu-22.04), test (windows-latest) | réussi | 358 tests réussis, 0 échec |
| 47193869100 | server, desktop linux-x64 / windows-x64, mql5 | réussi | `.exe` et `.msi` (en-US, fr-FR) installés, moteur lancé, désinstallés ; `.deb` et `.rpm` installés et retirés, AppImage extraite ; moteurs `/health` → ok 3.0.2 ; `AegisConnector.mq5` et `AegisSelfTest.mq5` → 0 erreur, 0 avertissement |
| les deux | test (macos-14) | annulé | runner refusé par GitHub pour ce compte ; job `release` donc sauté et conclusion globale « cancelled » ; tests macOS faits en local (358 réussis) |

Artefacts de 47193869100 téléchargés le 2026-12-04 : sommes SHA-256 internes des installateurs
Windows et Linux vérifiées (`shasum -c` : OK) ; `aegis.example.toml` Linux identique à celui de
macOS. Les `.ex5` de la CI diffèrent octet par octet de ceux compilés sur le Mac (MetaEditor 6368)
à partir des **mêmes sources** (compilateurs différents) ; ce sont ceux du Mac qui sont publiés,
car ce sont eux qui ont tourné dans le vrai terminal (§ F).

Pré-version GitHub `v3.0.2` (2026-12-04) : 19 fichiers + `SHA256SUMS.txt` envoyés (l'AppImage a
expiré une fois à l'envoi, HTTP 408, renvoyée ensuite) ; les 19 fichiers **retéléchargés depuis
GitHub sont identiques octet par octet** aux fichiers de `RELEASES/` ; `SHA256SUMS-serveurs-renommes.txt`
vérifié (`shasum -c` : OK).

**3.0.1** — exécution **47086498732** (2026-12-03, commit `2e51d19`) — résultats observés :

| Job | Résultat | Ce qui a été observé |
|---|---|---|
| test (ubuntu-22.04) | réussi | 349 tests réussis, 0 échec |
| test (windows-latest) | réussi | 349 tests réussis, 0 échec |
| test (macos-14) | annulé | runner refusé par GitHub pour ce compte ; tests macOS faits en local (349 réussis) |
| server linux-x64 / windows-x64 | réussi | `aegisd` démarré avec le simulateur : `/health` → `{"status":"ok","version":"3.0.1"}` |
| desktop linux-x64 | réussi | `.deb` installé puis retiré (moteur absent ensuite) ; `.rpm` installé dans Fedora 40, moteur lancé, retiré ; AppImage extraite, moteur et application présents, moteur lancé |
| desktop windows-x64 | réussi | `.exe` NSIS installé, moteur lancé, désinstallé (fichiers retirés) ; `.msi` en-US et fr-FR : chacun installé (code 0), moteur lancé, désinstallé, fichiers retirés |
| mql5 | réussi | `AegisConnector.mq5`, `AegisSelfTest.mq5` → 0 erreur, 0 avertissement |

Sommes SHA-256 des installateurs vérifiées après téléchargement (`shasum -c` : OK). macOS
(local) : dmg vérifié par `hdiutil verify`, moteur embarqué démarré : `/health` → ok, 3.0.1.

Stabilité (commits `403ccb4` puis `2e51d19`, même code de tests) : trois exécutions
complètes consécutives entièrement vertes sous Windows et Linux (47084152060, 47084173444,
47086498732).

**Ce qui faisait échouer la CI**, établi à partir des journaux et reproduit en local :
1. 29 tests de bout en bout en parallèle sur des runners à 2 cœurs (la 0.3.0 échouait pareil,
   exécution témoin 46975971364) → `aegis-core` testé un test à la fois.
2. Machine lente : la hausse scriptée (1 pip par tick) dépassait la tolérance de prix et le
   simulateur refusait l'ordre (10004). Prouvé par une trace dans le simulateur : chaque échec du
   test « accusé perdu » correspondait à un refus caché, et le moteur concluait à juste titre
   « non exécuté ». Tolérance élargie dans les tests ; le test vérifie qu'aucun ordre déclaré non
   exécuté n'est sur le compte.
3. Hausse scriptée pouvant partir avant que le test ait armé le moteur → simulateur démarré en
   pause jusqu'à l'armement.
4. **Défaut réel du moteur** : réinstallation de stop envoyée en double (corrigé en 3.0.1).

3.0.0 — exécution 47057963649 (commit `f4bbd8d`) : 348 + 348 tests réussis, installateurs `.exe`
et `.deb` installés et désinstallés, moteurs `ok 3.0.0`, connecteur 0 erreur. Livrables conservés
dans `RELEASES/archive-3.0.0/`.

## E. MT5 macOS / Wine — essai DÉMO en cours (2026-12-03)

Observé sur le Mac de l'utilisateur (un succès ici ne vaut pas validation sous Windows) :

| Étape | Résultat | Preuve |
|---|---|---|
| MT5 installé | **OK** : MetaTrader 5 x64 build 6275, Wine 11.7, Darwin 27.2 | journal `logs/20261203.log` du terminal |
| 1. Compte démo | **OK** : MetaQuotes-Demo, compte démo, **hedging** ; trading activé | même journal, 14:13:02 |
| Dossier de données | `C:\Program Files\MetaTrader 5` dans le préfixe `~/Library/Application Support/net.metaquotes.wine.metatrader5` (pas sous `AppData`) | journal du terminal |
| 2a. Compilation dans le vrai MetaEditor (build 6275, sous Wine) | **OK** : `AegisSelfTest` et `AegisConnector` 1.30 — 0 erreur, 0 avertissement | `MQL5/Experts/AEGIS/*.log` ; `metaeditor64.exe /portable /compile:` (chemin **relatif** obligatoire : un chemin absolu avec espaces ne produit rien) |
| 4. Moteur 3.0.1 | **OK** (depuis les sources, `main`) en MONITOR sur `127.0.0.1:7880`, API 7881 | `data-demo-mac/console.log` |
| 2b. `AegisSelfTest` dans le terminal | **OK** : 18 contrôles `ok` (HMAC RFC 4231, trames, champs, clé de session identique au moteur) puis `ALL PASSED`, 14:33:37 et 14:34:00 | `MQL5/Logs/20261203.log` |
| Connecteur **1.30** attaché (port 7880) | **ÉCHEC constaté** : session établie puis coupée toutes les ~5 s par le terminal (« engine silent for more than 10 s » au bout de 5 s ; « send failed ») | journal Experts 14:49–14:56 ; moteur : 63 connexions acceptées |
| Cause | `OnTimer` relève `now` avant `ReadFrames`, qui met `g_last_rx_ms` à une heure plus récente : `now - g_last_rx_ms` (ulong) déborde. Horloge à la milliseconde sous Wine. Et `SocketSend` partiel traité comme une panne | `mt5/AegisConnector.mq5` |
| Correctif **1.31** | durées via `Elapsed()` sans débordement, `now` relu après la lecture, envoi partiel repris (5 s max), fermeture détectée pendant l'attente du welcome. Compilé 0 erreur / 0 avertissement (MetaEditor sous Wine) | commit `23dad11` |
| 3. Terminal connecté (1.31) | **OK** : « AegisConnector 1.31 / MT5 build 6368 », compte démo 5059844536, solde 50 USD, levier 100, hedging ; **aucune coupure** depuis 12:58:40 UTC (> 90 s observées) ; 26 282 trames, 0 violation de protocole | API `/api/v1/summary` |
| 4. Ticks EURUSD | **OK** : 1 883 acceptés, `missing_by_seq` = 0, 2 trous (dus aux coupures 1.30) récupérés (958 ticks), délai médian 13 ms, 0 rejet ; segments écrits dans `data-demo-mac/ticks/EURUSD/` | API `/api/v1/state` |
| DEMO AUTO 30 min (15:11–15:42 heure locale, solde démo 50 USD, à la demande de l'utilisateur) | **OK pour la tenue, 0 ordre** : connexion sans aucune reconnexion (43,6 min au total) ; 12 768 ticks EURUSD, 0 manquant, 0 rejet, délai médian 45–71 ms ; 13 signaux (7 donchian_breakout, 2 bollinger_reversion, 4 autres), **tous refusés** : `stade_strategie` (9 stratégies au stade Recherche, aucune validée par backtest), `taille_position` (0,5 % de 50 USD = 0,25 USD < volume minimum 0,01), `regime_marche` ; 0 position, 0 ordre, solde intact ; 3 pertes de la liaison MT5 ↔ serveur MetaQuotes (ping ~200 ms), trading refusé pendant la resynchronisation (≈ 2,5 s) | relevés API toutes les 10 min ; journal du terminal |
| 5–14, essai du stop 3.0.1 | **À FAIRE** — les étapes 8 à 11 exigent une stratégie validée (étape 7) et un solde démo suffisant (manipulations dans la fenêtre MT5) | `PROJECT_STATUS.md` « PROCHAINE SÉANCE » |

Constat : l'application installée dans `/Applications` est encore la **3.0.0** (moteur sur 7878) ;
elle n'a pas été remplacée. L'essai utilise donc le moteur 3.0.1 sur le port **7880**.

## F. 3.0.2 — corrections de l'essai, vérifiées sur le Mac (2026-12-03, 21 h 20 → 22 h)

Même Mac, MT5 build 6368 sous Wine 11.7, compte démo 5059844536 (50 USD, hedging) ; moteur
3.0.2 depuis les sources (`main`, non encore étiqueté) sur 127.0.0.1:7880 en **MONITOR**
(aucune autorisation de trading accordée, aucun ordre).

| Point | Résultat | Preuve |
|---|---|---|
| Connecteur 1.31 : `Elapsed()` dans `AegisProtocol.mqh`, toutes les soustractions d'horloge revues (2 restantes corrigées : `ReadLineBlocking`, temps broker) | **OK** : MetaEditor 6368, 0 erreur, 0 avertissement (connecteur et self-test) | `MQL5/Experts/AEGIS/*.log` |
| `AegisSelfTest` 1.31 lancé dans le vrai terminal (fichier de démarrage, sans clic) | **ALL PASSED** : 22 contrôles dont les 4 nouveaux cas `elapsed time` (lecture postérieure → 0, pas de débordement) | `MQL5/Logs/20261203.log`, 21:23:30 |
| Fichier `.set` produit par `aegisd connector-preset` | **OK** : paramètres identiques (clé comprise) au fichier écrit à la main qui avait fonctionné ; **chargé par MT5** : « 7 inputs read from expert 'AEGIS\AegisConnector' set file … AEGIS-connector.set », EA démarré et connecté | journal du terminal 21:43:07 |
| Route `GET /api/v1/connector-preset` | **OK** avec jeton ; **HTTP 401** sans jeton | `curl` sur l'API 7881 |
| Bouton « Exporter les réglages MT5 (.set) » (desktop) | compile (`tsc`, `cargo check`) ; **NON VÉRIFIÉ** dans la fenêtre de l'application (l'application installée est la 3.0.0) | — |
| Deux EA du même compte (celui du profil + celui chargé depuis le `.set`) | **OK** : 3 remplacements de session puis refus du doublon « deux connecteurs du même compte semblent actifs … retirez l'EA AegisConnector en double », session en place conservée ; le garde-fou reste actif tant que le doublon insiste | journal du moteur : 4 sessions acceptées, puis 25 refus du doublon (un toutes les ~5 s) de 21:43:12 à 21:45:13, session en place gardée |
| Historique aux reconnexions | **OK** : après la première demande complète, **3 bougies** par unité de temps (H1, M30, M15, M5, M1) à chaque reconnexion, au lieu de 5 000 | journal du moteur (« 3 bougies EURUSD M1 reçues ») |
| Alerte « solde trop petit » | **OK** à la connexion : « budget de risque 0.25 USD … le volume minimum 0.01 lot risque 0.46 USD avec un stop de 2 x ATR14 M5 et 0.16 USD avec 1.2 x ATR14 M1 (frais compris) … Solde minimal conseillé: 93 USD » | API, alertes |
| — première version de cette alerte | **défaut trouvé en réel et corrigé** : elle n'utilisait que l'ATR M1 (0,6 pip la nuit) et concluait « ça passe », alors que les refus de l'après-midi avaient des stops de 2 à 8,5 pips (stratégies M5) ; stop typique désormais pris sur la plus grande unité de signal, et alerte ajoutée au premier vrai refus `taille_position` | table `decisions` de `data-demo-mac/aegis.db` |
| Session unique après redémarrage | **OK** : 1 connexion, 0 refus, 0 violation de protocole | API |
| GDELT | **OK** : premier appel différé, un seul message « HTTP 429 — nouvel essai dans 30 min (messages suivants omis) » au niveau info | journal du moteur |
| Reprise de session du même compte quand l'ancienne n'est pas libérée | **TESTÉ** par `same_account_reconnection_replaces_the_session_and_fetches_only_missing_history` (simulateur) ; en réel, observé seulement dans le cas des deux EA | `crates/aegis-core/tests/e2e.rs` |

Tests automatisés ajoutés : `engine::history_tests` (2), `preset::tests` (3), `balance::tests` (3),
`same_account_reconnection_…` (e2e), et l'essai « second terminal » d'`unauthenticated_…` porte
désormais sur un **autre compte**.

## E bis. NON VÉRIFIÉ

| Élément | Raison | Procédure |
|---|---|---|
| Scénario DÉMO, étapes 5 à 14, et remise du stop 3.0.1 | aucune stratégie validée, solde démo 50 USD (voir § E, F) ; Windows pas encore essayé | `docs/MT5_GUIDE.md` |
| Bouton « Exporter les réglages MT5 (.set) » dans la fenêtre du desktop | application 3.0.2 non installée sur le Mac | installer la 3.0.2, *Terminal MT5* → Exporter |
| Stratégies tick et modèles sur données réelles | aucune donnée tick réelle collectée | collecter, backtester (`docs/BACKTEST_GUIDE.md`) |
| GDELT, Trading Economics, FMP en réel | limite de fréquence ; aucune clé | `docs/NEWS_SETUP.md` |
| Fenêtre native du desktop 3.0, raccourcis au clavier natif | contrôle fait dans Chrome (aperçu) | ouvrir l'application installée |
| Installateurs sur une vraie machine Windows/Linux de l'utilisateur | vérifiés par la CI seulement (installation et désinstallation automatiques) | installer et lancer |

---

# Historique — rapport 0.3.0


Date : 2026-11-26. Machine de développement : macOS 27 (Darwin 27.2), Apple Silicon (arm64),
Rust 1.100, Node 22. Seuls les résultats **observés** figurent ici ; ce qui n'a pas pu être
exécuté est marqué **NON VÉRIFIÉ** avec la raison. Historique : 223 tests en 0.2.0, 237 avec le
cerveau micro-profits (2026-11-21), **306** en 0.3.0.

## 1. Tests automatisés

Commande : `./scripts/test.sh` (équivalent `cargo test --workspace --all-features`).
Résultat : **306 réussis, 0 échoué, 2 ignorés volontairement** (test réseau du calendrier et
test de capacité, lancés à part : § 3). `cargo clippy --workspace --all-targets` : aucune
erreur, avertissements de style uniquement.

| Module | Tests | Ce qui est couvert |
|---|---|---|
| `aegis-types` | 6 | types, arrondis, volumes, spécifications |
| `aegis-data` | 2 + 14 | migrations, audit chaîné et falsification, journal des transactions, versions de modèles et retour arrière, jeux de données, sauvegarde/restauration, rétention |
| `aegis-autonomy` | 7 | **0.3** — capacités strictement croissantes par profil ; sans autorisation rien ne trade ; DEMO liée à un compte démo et expirante ; LIVE exige configuration, compte réel, phrase, durée et la même configuration de risque (empreinte) ; seule la voie utilisateur confirme ; révocation immédiate ; seule une autorisation DEMO persistante survit au redémarrage |
| `aegis-risk` | 43 + 30 | objectif quotidien et mensuel, comptabilité du jour, Position Intelligence (SECURE, suiveur, clôture partielle unique, cible rapprochée, sortie au temps, jamais d'élargissement) ; **0.3** : réglages du gardien qui ne peuvent que réduire, **garde de protection** (stop manquant remis puis position clôturée si refus, **3.0.1** : une seule réinstallation en cours par position (renvoi après refus ou 5 s sans réponse), modification vérifiée dans l'instantané, prix au-delà du stop prévu), **stop initial** structure / volatilité / bornes broker et spread, **re-entry et couverture** (moyenne à la baisse refusée, nouvelle bougie et nouvelle structure exigées, couverture unique jamais plus grosse que la position), corrélation des rendements, série de pertes qui ne peut que réduire la taille, stop plus large ⇒ volume plus petit, coûts résolus pour chaque cible nette |
| `aegis-protocol` | 4 + 5 + 12 | trames, HMAC (vecteur RFC 4231), poignée de main, anti-rejeu, compatibilité MQL5 ; **0.3** : champs du protocole 1.2 et connecteurs plus anciens acceptés |
| `aegis-market` | 31 | bougies, indicateurs, régimes, qualité ; **0.3** : régimes détaillés, **multi-unités** (un contexte opposé l'emporte sur une majorité, unité absente jamais comptée comme accord), **structure** (swings confirmés, BOS / CHoCH, cassure et fausse cassure, retest, compression / expansion / déplacement / déséquilibre, divergences, sommets égaux), **scanner** (score expliqué et borné, distinct de la probabilité), **audit d'historique** (trous, doublons, aberrations, week-ends) |
| `aegis-strategy` | 6 + 14 | 9 stratégies, absence de regard vers le futur, validation des paramètres |
| `aegis-backtest` | 7 + 12 | coûts, reproductibilité, segments, walk-forward, CSV ; **0.3** : **recherche de paramètres** évaluée en parallèle, classée en apprentissage, rapportée hors échantillon, requêtes bornées |
| `aegis-learning` | 12 | variables, inférence, portail, dérive, parité Python/Rust |
| `aegis-brain` | 13 | choix de cible dans la fourchette nette, frais, calibration, sessions, versions proposées seulement si meilleures, cible de l'utilisateur en pips respectée |
| `aegis-probability` | 10 | triple barrière, IRLS, Platt, Brier/log loss/ECE, absence d'apport sur marché aléatoire, reproductibilité |
| `aegis-news` | 5 (+1 réseau) | calendrier, fuseaux, fenêtres, calendrier indisponible ≠ calme |
| `aegis-shadow` | 5 | champion/challengers, signaux refusés suivis, évaluation historique, tâche indépendante |
| `aegis-execution` | 10 | cycle de vie, idempotence, délais, état inconnu, réconciliation |
| `aegis-simterminal` | 7 | broker simulé (dont mode netting et retrait de stop pour les tests de protection) |
| `aegis-client` | 1 | refus des adresses non sûres, épinglage obligatoire |
| `aegis-core` | 13 + 2 + 29 (+1 capacité) | configuration (l'exemple livré se charge et se valide), qualité d'exécution, dérive, performance, classes d'actifs ; **0.3** : alertes **Telegram** (identifiant de chat, message borné en texte brut) ; **architecture** : seule la voie utilisateur confirme une autorisation, Shadow et stratégies sans accès à l'exécution ni aux permissions ; **bout en bout** avec le vrai protocole TCP et le simulateur : cycle complet, MONITOR, rejets et partiels, acquittement et requête perdus, déconnexion, arrêt d'urgence et redémarrage, drawdown, LIVE désactivé, panne de base, actualités, Shadow, cerveau ; **0.3** : instrument suspendu, **compte netting** reconnu sans empilement, **position qui perd son stop chez le broker protégée à nouveau**, stop adapté sans probabilité empruntée, **autorisations** liées, auditées, révocables, cibles nettes et règles de récupération étudiées à chaque décision, **recherche de paramètres** qui propose seulement + audit de données, **scanner** multi-unités, fonctionnement sans surveillance (heartbeat, sauvegardes, alertes, **notification de test** avec Telegram configuré sans jeton) |
| `aegisd` | 5 + 1 + 1 | chemins confinés, unité systemd, certificat ; API : jeton obligatoire ; API sur vrai TLS avec le client épinglé |
| `desktop/src-tauri` | `cargo check --locked` sans erreur | — |
| `desktop` (TypeScript) | `npm run build` (`tsc` + Vite) sans erreur | — |

## 2. Compilation

### Locale (macOS arm64)

| Cible | Résultat |
|---|---|
| Moteur (`cargo build --release -p aegisd`) | **Vérifié** — 0.3.0, lancé avec le simulateur (§ 4) |
| AEGIS Desktop (`npx tauri build --bundles app`) | **Vérifié** — `AEGIS.app` 0.3.0, 23 Mo, moteur embarqué identique au binaire ci-dessus et démarré en MONITOR ; fenêtre non ouverte pendant cet essai |

### CI GitHub (runners natifs, `.github/workflows/build.yml`)

Exécution du **2026-11-21**, commit `8a96ddb` (version 0.2 + cerveau, connecteur 1.10),
résultats lus sur l'API publique de GitHub :

| Job | Résultat observé |
|---|---|
| `test (ubuntu-22.04)` | réussi |
| `test (windows-latest)` | réussi (échouait aux deux exécutions précédentes ; corrigé par `8a96ddb`, « simulateur plus lent sous Windows ») |
| `test (macos-14)` | **annulé au bout d'une seconde** : GitHub refuse ce runner pour ce compte (« The configuration 'macos-14-arm64-us-xl' is not supported »). Les tests macOS sont faits localement (§ 1) |
| `server` Linux x64 et Windows x64 | réussis (compilation, test de fumée simulateur + API TLS, archive) |
| `desktop` Linux et Windows | réussis (installateurs, installation et désinstallation automatiques) |
| `mql5` | **réussi : connecteur 1.10 et `AegisSelfTest` compilés par MetaEditor, 0 erreur** |

Exécution 0.3 : § 6.

## 3. Capacité (2 000 transactions par jour)

Mesure de la 0.2.0 (`cargo test --release -p aegis-core --test capacity -- --ignored
--nocapture`) : 2 000 entrées et 2 000 sorties par la vraie chaîne logicielle et le broker
**simulé** en 1,66 s ; aller-retour médian 0,76 ms, 99 % 2,47 ms ; décision de risque médiane
7 µs. Non remesuré en 0.3. **Non mesuré** : latence réseau vers MT5 et temps d'exécution du
broker (compte démo réel nécessaire).

## 4. Essais manuels réalisés en 0.3

| Essai | Résultat observé |
|---|---|
| Moteur `aegisd run --simulator` isolé (données temporaires, ports 17878/17879) | démarrage en MONITOR ; 4 000 bougies synthétiques M15 ; backtest `ema_trend` (36 transactions, net +224,35, données SYNTHÉTIQUES) ; audit de données (0 manquante, 0 doublon, 1 aberrante — « good ») ; recherche de paramètres (4 combinaisons sur 4 fils en 11 ms, toutes signalées sur-apprises : aucune recommandation) ; modèle de probabilité (Brier 0,218 / 0,214) ; journal d'audit intègre ; profil RESEARCH AUTONOMY puis DEMO FULL AUTONOMY accordée sur le compte simulé 900001 |
| Même essai, environ 10 min en DEMO AUTO | **aucune position ouverte** : signaux refusés (« aucune probabilité calibrée disponible ; espérance nette non calculable ») — comportement attendu, le modèle étant sur M15 et les signaux sur M1/M5 |
| Interface | 26 sections du moteur capturées ; aperçu (`VITE_AEGIS_PREVIEW=1`) compilé hors du dépôt ; **25 pages** capturées dans Chrome sans fenêtre (1440 × 900) : aucune erreur de console après correction de deux pages qui plantaient (Backtesting, Fast Learning : le résumé n'a pas `meta` dans `strategies`). Pages de positions, ordres, couvertures et latences vues **vides** seulement |

## 5. Ce qui reste à vérifier (avec la procédure)

1. **Connecteur sur compte démo** : `docs/MT5_CONNECTOR.md`, § « Vérification sur compte
   démo » — exécuter `AegisSelfTest`, puis MONITOR, puis DEMO FULL AUTONOMY.
2. **VPS** : installation du service, redémarrage après arrêt forcé, appairage distant
   (`docs/VPS_DEPLOYMENT.md`).
3. **Données réelles** : collecter l'historique broker, entraîner, backtester, lancer la
   recherche de paramètres — aucune stratégie ni aucun modèle n'a été évalué sur un marché réel.
4. **Alertes externes** : configurer un bot Telegram (ou un webhook), puis page
   *Notifications* → « Envoyer une notification de test ».

## 6. CI de la 0.3

Exécution `45893676863` du **2026-11-26** (20:48 → 20:58 UTC), commit `152609a` (0.3.0,
connecteur 1.20), résultats lus sur l'API publique de GitHub :

| Job | Résultat observé |
|---|---|
| `test (ubuntu-22.04)` | **réussi** — tests du workspace 34 s (compilation en cache), clippy |
| `test (windows-latest)` | **réussi** — tests du workspace 119 s, clippy |
| `test (macos-14)` | annulé au bout d'une seconde : runner refusé pour ce compte (voir § 2) |
| `server (ubuntu-22.04)` | **réussi** — moteur release, test de fumée (simulateur + API TLS), archive (6,9 Mo) |
| `server (windows-latest)` | **réussi** — idem, `aegisd.exe` (archive 8,1 Mo) |
| `desktop (ubuntu-22.04)` | **réussi** — AppImage, `.deb`, `.rpm` ; installation et désinstallation du `.deb` |
| `desktop (windows-latest)` | **réussi** — installateurs NSIS et MSI ; installation silencieuse, présence d'`aegisd.exe`, désinstallation |
| `mql5` | **réussi — connecteur 1.20 et `AegisSelfTest` compilés par MetaEditor, 0 erreur** (première compilation de la 1.20) ; `.ex5` dans l'artifact `aegis-connector-mt5` |
| `release` | ignoré (seulement pour une étiquette `v*`) |

Conclusion globale affichée par GitHub : « cancelled », uniquement à cause du job macOS.
Les étapes utilisent `bash` avec `pipefail` (shell par défaut de GitHub) : une erreur de
`cargo test` sous `| tee` fait bien échouer l'étape. Les journaux détaillés et les fichiers
produits sont des *artifacts* de l'exécution (téléchargement réservé à un compte connecté).
**Toujours NON VÉRIFIÉ** : exécution de `AegisSelfTest` et du connecteur dans un terminal.
