# Limites connues (4.1 + AEGIS V1 phases 2 à 6)

Cette liste est volontairement complète. Rien ici n'est caché ailleurs. Les limites propres à
AEGIS 3.0 viennent d'abord ; celles de 0.3 qui restent valables suivent.

## AEGIS V1 — installateurs Windows (CI) : limites

1. Le nom des fichiers porte **4.1.0** alors qu'ils contiennent la V1 (branche `aegis-v1`).
2. Non signés : avertissement SmartScreen.
3. Test e2e `brain_takes_a_micro_profit…` : délai dépassé une fois sur Linux (CI 48144950854),
   réussi à la relance et sur le Mac ; cause non trouvée.

## AEGIS V1 — version Windows x64 portable : limites

1. **Pas d'installateur dans le zip** : dossier portable, sans raccourci du menu Démarrer. Les
   installateurs `.exe` / `.msi` existent à part (CI 48144950854, voir plus haut).
2. **Non signé** : Windows SmartScreen avertit au premier lancement.
3. **Jamais ouvert sur un vrai Windows** : seul le moteur a tourné (sous Wine) ; l'interface
   n'a pas été lancée (Wine n'a pas WebView2).
4. **Chaîne GNU au lieu de MSVC** : compilé par zig (cible `windows-gnu`), différente de celle
   des installateurs officiels (`windows-msvc`) ; `WebView2Loader.dll` doit rester à côté de
   `AEGIS.exe`.
5. Le numéro de version affiché reste **4.1.0**.

## AEGIS V1 — phase 6 (interface V1) : limites

1. **« Connecter MT5 » ne démarre pas MT5 et n'attache pas l'EA** : AEGIS ne pilote pas le
   terminal. Le bouton enregistre le fichier `.set` du connecteur dans Téléchargements et montre
   l'état réel de la liaison ; l'EA doit être attaché dans MT5 avec ce fichier.
2. **Historique limité** aux 200 derniers ordres AEGIS en base et aux clôtures des 30 derniers
   jours chargées par le moteur ; les compteurs du tableau de bord repartent de zéro à chaque
   démarrage du moteur.
3. **Backtest long** : le client du bureau attend 30 s une réponse ; au-delà, le calcul continue
   dans le moteur et le résultat apparaît dans l'interface à la fin (message affiché).
4. **« Arrêter la stratégie » met tout le moteur en MONITOR** (et révoque l'autorisation
   DÉMO) : c'est voulu (arrêt franc), mais cela arrête aussi l'exécution des autres stratégies
   4.1 si l'une d'elles était autorisée en DÉMO.
5. Compte à rebours de la fenêtre calculé avec l'horloge de l'ordinateur ; les couleurs
   affichées en cours de minute sont provisoires (pas une décision).

## AEGIS V1 — phase 5 (exécution DÉMO) : limites

1. **Pas de stop-loss individuel** (règle V1) : la perte d'une position n'est pas bornée par
   un stop. Les protections globales (perte du jour, 5 positions, volume total, spread, données
   périmées, connexion, arrêt d'urgence, baisse maximale du compte qui engage l'arrêt d'urgence)
   bloquent les **nouvelles** entrées ; elles ne ferment rien et ne garantissent rien.
2. **Compte démo seulement** : refus dans le moteur (mode DEMO AUTO + compte démo), dans les
   paramètres V1 et dans le connecteur 1.34. Le mode RÉEL reste verrouillé.
3. **Connecteur 1.34 à recharger** dans MT5 (le compiler ne recharge pas l'EA attaché). Un
   connecteur 1.33 ou plus ancien refuse toute entrée V1 (« an entry must carry SL and TP »).
4. **Prix d'entrée** : celui du tick déclencheur ; le remplissage réel peut différer de
   `max_slippage_points` au plus (sinon refus du connecteur). Le TP est fixé depuis le prix du
   tick, pas depuis le prix rempli.
5. **Horloge de nouvelle entrée après un rejet** : remise à la valeur précédente en mémoire ;
   si le moteur redémarre entre l'envoi et le rejet, l'entrée rejetée retarde la suivante de
   `reentry_min` au plus (prudent).
6. **Fermeture au TP** : reconnue par le commentaire du deal de clôture (« tp ») ; un broker
   qui écrit autre chose fera compter la fermeture sans la marquer « take-profit ».
7. Les objectifs journaliers d'AEGIS 4.1 ne s'appliquent pas à la V1 (D54).

## AEGIS V1 — phase 4 (backtest V1) : limites

1. **Peu de données** : l'archive de l'essai Mac ne contient qu'environ 39 h continues
   (EURUSD, MetaQuotes-Demo) ; aucune conclusion statistique n'est possible. La profondeur
   dépend du broker (`collect.history_hours`, 168 h maximum).
2. **Latence d'exécution non simulée** : entrée au prix du tick déclencheur (spread réel
   payé). Le TP est rempli exactement à son prix (pas de glissement favorable ou défavorable).
3. **Swap** : montant de la fiche MT5 (converti en devise du compte), compté à une heure UTC
   paramétrable (22 h par défaut, supposée), triple le mercredi, rien samedi/dimanche — le
   calendrier exact du broker n'est pas connu du moteur.
4. **Commission** : paramètre (0 par défaut) ; les conditions réelles du compte ne sont pas
   lues depuis MT5.
5. **Trous de l'archive** : chaque segment continu est simulé à part sur un compte neuf ; les
   positions ouvertes au début d'un trou ont un sort inconnu (comptées « ouvertes »).
6. **Ticks récents** : les ticks encore en mémoire (moins de 5 min, pas encore écrits dans
   l'archive) ne sont pas rejoués ; la commande `tick_lab` `flush` les écrit.
7. Les **929 doublons** de l'archive Mac (essais du 7 et du 8 décembre) restent sur le disque,
   comptés et éliminés à la lecture.

## AEGIS V1 — phase 3 (stratégie M1/M2 V1) : limites

1. **(Levée en phase 5 pour le mode DÉMO.)** En mode BACKTEST, la V1 décide et explique
   (« entrerait BUY … aucun ordre envoyé ») sans rien envoyer. Le chemin d'ordre V1 dédié et
   l'exemption journalisée de la garde sont faits (D54).
2. **Fenêtre lue au premier tick suivant.** La fin de la fenêtre est connue quand le tick
   suivant arrive ; les couleurs sont lues sur le prix à la fin de la fenêtre. Sans tick avant
   la fin de la minute : fenêtre manquée. Décision plus de `stale_ms` (5 s) après la fenêtre :
   entrée bloquée.
3. **Prudence après un démarrage ou une coupure** : une bougie ouverte pendant un trou de
   données (ou avant le premier tick reçu) ne donne pas de signal ; après un démarrage, il faut
   en général attendre la tranche M2 suivante (jusqu'à 2 min).
4. **« Toujours dans le même sens »** est lu comme « M1 et M2 concordent entre elles » : la
   nouvelle entrée prend le sens du signal du moment, qui peut être opposé à celui des positions
   ouvertes (voir D52).
5. **Positions comptées par le commentaire MT5** (`v1-…`) : une position V1 dont le commentaire
   aurait été modifié ne serait pas comptée. Les positions ouvertes à la main ne comptent pas
   dans les 5.
6. **Horloge** : la fraîcheur des ticks suppose que l'horloge de la machine et celle du broker
   (converties en UTC par le connecteur) sont proches ; écart mesuré 69–75 ms sur ce Mac. Un
   broker en avance de plusieurs secondes masquerait d'autant un rejeu.
7. **Les protections limitent les dégâts, elles ne garantissent rien** : sans stop individuel,
   une position peut perdre bien plus que son TP ne rapporte ; la perte du jour n'est vérifiée
   qu'au moment d'une nouvelle entrée.
8. Interface V1 dédiée : pas encore (phase 6). Lecture : `GET /api/v1/view/v1`.

## AEGIS V1 — phase 2 (collecte des données) : limites

1. **Profondeur d'historique = celle du broker.** Le moteur demande `collect.history_hours`
   (24 h par défaut, 168 h maximum) ; ce que le terminal n'a pas est enregistré comme plage
   vide confirmée et affiché comme tel, jamais complété.
2. **Connecteur 1.33 requis** pour la collecte automatique. Avec la 1.32 ou plus ancien, elle
   n'est pas lancée (raison affichée) ; la collecte en direct et la récupération des trous de
   la 3.0 continuent.
3. **306 ticks en double** dans l'archive de l'essai Mac (`data-demo-mac/ticks/EURUSD`), écrits
   par la première version de la phase 2 pendant l'essai réel du 2026-12-07 (défaut corrigé
   ensuite : vidage de la mémoire tampon avant chaque historique, trous confiés au
   collecteur). Ils sont **comptés** dans la couverture (`duplicates`) et **éliminés à la
   lecture** (`read_range`) ; ils ne sont pas supprimés du disque (aucune réécriture d'archive
   vérifiée n'est faite sans demande).
4. **Trous des bougies M1/M2** : le compte inclut les week-ends et fermetures du marché (les
   heures de cotation de l'instrument ne sont pas connues du moteur) ; les plus grands trous
   sont listés avec leurs dates pour que l'utilisateur juge.
5. **Windows natif : NON VÉRIFIÉ** pour le connecteur 1.33 (compilé et exécuté sous Wine sur
   le Mac seulement).
6. Le seuil `collect.join_s` (10 s) : un silence plus court entre deux lots d'archive n'est
   pas redemandé ; un silence plus long l'est une fois puis reste confirmé (vide ou non).

## AEGIS 4.1 — non vérifié

1. **Bot Telegram jamais relié à Telegram** : aucun jeton de bot n'était disponible. Analyse
   des commandes, autorisation, limitation de fréquence et textes des réponses sont vérifiés
   par des tests et sur un vrai moteur relié au simulateur ; l'envoi réel par l'API Telegram
   ne l'est pas.
2. **Serveur MCP** : vérifié par des tests (protocole, permissions, refus, journal) et contre
   un moteur réel ; **pas encore branché dans un client MCP** (Claude Desktop ou autre).
3. **Connecteur 1.32** : compilé (0 erreur, 0 avertissement) et utilisé en réel sur Mac/Wine,
   compte démo, mode MONITOR. Le renvoi de la fiche d'instrument incomplète n'a pas pu être
   reproduit en réel après la correction. **Windows natif : jamais essayé.**
4. **M1/M2 couleur** : 4 min de FORWARD sur EURUSD réel (démo) : 44 signaux SELL, tous refusés
   par le contrôle des coûts avec les réglages par défaut ; **0 transaction**, aucune
   performance connue. Aucun backtest sur données réelles n'a été fait.
5. **Exécution DÉMO, latence d'ordre et glissement** : non mesurés (aucun ordre envoyé ; le
   compte démo de 50 USD est trop petit pour 0,01 lot avec les protections).
6. **Installateurs 4.1.0** : produits par la CI après l'étiquette `v4.1.0` ; macOS uniquement
   si GitHub accorde un runner macOS à ce compte (annulé pour la 4.0.0). Fenêtre native 4.1
   non ouverte (NEXUS vérifié par `npm run build` seulement).

## AEGIS 4.1 — limites de conception

- L'aller-retour mesuré est **local** (moteur ↔ terminal) : il ne comprend ni le broker ni le
  marché. Sa résolution dépend de la période de lecture du connecteur (`InpTimerMs`, 100 ms).
- Le **laboratoire GIST** demandé correspond aux outils existants Fast Learning, Quick Lab et
  Shadow (champion / challengers, walk-forward) ; il n'est pas encore branché sur `m1m2_color`.
- **Linux et macOS** : MetaTrader 5 n'existe que pour Windows ; sur Linux et macOS il tourne
  sous Wine (application officielle MetaQuotes sur Mac), sans garantie de l'éditeur. Pour un
  fonctionnement continu, un PC ou VPS Windows est recommandé ; le moteur et le bureau AEGIS,
  eux, sont natifs sur les trois systèmes.
- Paquets **non signés** (pas de certificat Windows Authenticode ni d'identité Apple
  Developer) : avertissement SmartScreen sous Windows, clic droit → Ouvrir sous macOS.

## AEGIS 4.0 — non vérifié

1. **V1 à V6 et les stratégies personnelles n'ont tourné que sur le simulateur** (tests de bout
   en bout et moteur isolé) : aucune n'a été lancée sur un vrai terminal MT5, aucune
   performance n'est connue. V6 n'a choisi qu'à partir de régimes de bougies synthétiques et
   sans transaction fermée réelle (il le dit : « choix par régime et ordre de préférence »).
2. **Lancement RÉEL** : la chaîne (phrase exacte, durée, autorisation LIVE, refus sans compte
   réel) est testée par des tests unitaires et des refus ; **aucun lancement réel n'a eu lieu**
   (consigne : jamais de compte réel).
3. **Fenêtre native du desktop 4.0 non ouverte** : les pages ont été construites
   (`npm run build`, typage strict) et rendues dans Chrome sans fenêtre (mode aperçu) avec les
   vraies réponses d'un moteur isolé relié au simulateur, dans les deux thèmes. Les clics
   (Confirmer, Lancer…, Appliquer, Restaurer) n'ont pas été faits dans l'interface : les
   commandes qu'ils envoient sont vérifiées par les tests du moteur et par appels directs à
   l'API.
4. **Quick Lab, test historique** : sur une archive vide (moteur neuf) l'étape est signalée
   « warning » (moins de 1 000 ticks) ; le rejeu lui-même est testé sur des ticks synthétiques.

## AEGIS 4.0 — limites de conception

- **L'assistant n'est pas un modèle de langage** : il reconnaît des intentions par mots-clés
  (en français, accents et apostrophes tolérés). Une question hors de ses intentions reçoit la
  liste de ce qu'il sait faire. Il ne lance jamais en RÉEL et ne crée pas d'autorisation.
- **Phrase → règles** : seules les notions du catalogue sont comprises (vitesse, accélération,
  spread, persistance, déséquilibre, volatilité, RSI, EMA…) ; le reste est signalé « non
  compris » et ignoré. Les nombres absents sont remplacés par des hypothèses affichées.
- **Déséquilibre des ticks** : compte des hausses et baisses de prix, pas des volumes
  acheteurs / vendeurs (MT5 ne les fournit pas en Forex).
- **Score interne** d'une stratégie : pas une probabilité, aucune calibration prétendue.
- **Objectifs** : mesurés sur les transactions fermées connues du moteur ; une limite
  logicielle ne garantit pas un plafond exact de pertes (gap, glissement, déconnexion). La
  fermeture proposée ne concerne que les positions ouvertes par AEGIS.
- **WAIT** n'est conservé dans l'historique qu'au plus toutes les 5 s par stratégie et
  instrument (la dernière évaluation reste à jour) ; l'historique des signaux garde les plus
  récents en mémoire.
- **Thème** : un poste qui se connecte à un autre moteur prend la préférence de ce moteur.

## AEGIS 3.0 — non vérifié (à faire avant toute utilisation avec un broker)

1. **Connecteur MQL5 1.31 essayé sur Mac seulement** (MT5 sous Wine, compte démo, 2026-12-03) :
   connexion, ticks sans manque, self-test, fichier `.set` vérifiés en réel. `CopyTicksRange`
   (récupération de trous) a fonctionné après les coupures 1.30. **Jamais essayé sous Windows.**
2. **Aucune transaction DÉMO réelle.** Aucun ordre n'a encore été passé : stratégies au stade
   Recherche et solde démo de 50 USD (trop petit, voir l'alerte « solde trop petit »).
   Étapes 5 à 14 du scénario non réalisées.
3. **Aucune stratégie tick ni aucun modèle validé sur des données réelles.** Les dix stratégies
   tick sont au stade *recherche* ; le Fast Learning n'a appris que de transactions simulées
   (tests). Aucune performance n'est connue.
4. **Clés Trading Economics et FMP non essayées** (aucune clé disponible) : les adaptateurs
   sont testés sur des réponses au format documenté ; l'état CONFIGURATION REQUIRED est vérifié.
5. **GDELT** a répondu HTTP 429 (limite de fréquence) depuis l'adresse de développement
   pendant tous les essais : aucun article GDELT réel n'a été analysé.
6. **Réactions du marché aux actualités** : mesure testée sur des ticks construits ; aucune
   réaction réelle mesurée (il faut des ticks réels archivés autour d'événements).
7. **Fenêtre native du desktop 3.0** non photographiée : les pages ont été rendues dans Chrome
   (mode aperçu) avec les vraies réponses d'un moteur relié au simulateur et aux vraies
   sources d'actualités. Raccourcis Alt+chiffre et palette non essayés au clavier natif.

## AEGIS 3.0 — limites de conception

- **Reprise de session (3.0.2)** : une connexion authentifiée du même compte et du même
  serveur remplace la session en place ; quiconque détient la clé partagée et connaît le
  compte peut donc couper la session courante (il pouvait déjà tout faire avec la clé). Deux
  EA du même compte : refus du doublon après 3 remplacements en 60 s.
- **Alerte « solde trop petit »** : estimation fondée sur l'ATR14 du moment et sur les stops
  par défaut des stratégies intégrées (1,2 et 2 × ATR) ; elle varie avec la volatilité (la nuit,
  l'ATR M1 est faible). Le contrôle qui fait foi reste celui du risque, signal par signal.
- **Fichier `.set`** : il contient la clé partagée en clair (format MetaTrader) ; il est créé
  lisible par l'utilisateur seul, mais une copie dans `MQL5/Presets` reste lisible par MT5.

8. **Backtest tick** : une position à la fois, volume fixe, exécutions partielles non
   simulées, latence constante, pas de file d'attente du carnet ; le spread est celui de
   chaque tick.
9. **Modèles d'apprentissage** : régressions logistiques incrémentales sur 40 caractéristiques
   fixes (+ sens et contexte) ; pas de réseau de séquences ni d'ONNX (aucun avantage mesuré à
   ce stade). La recherche de situations comparables est exacte mais linéaire (≤ 50 000
   expériences en mémoire, toutes les 5 s au plus par instrument).
10. **Expériences réelles** : une clôture partielle est apprise une seule fois, à la clôture
    complète ; le glissement par transaction n'est pas encore rattaché à l'expérience (0).
11. **Contexte des bougies** : H4/D1 restent reconstruites à partir de H1 UTC (barres du broker
    non alignées sur UTC) ; le contexte est recalculé chaque seconde, pas à chaque tick.
12. **News Intelligence** : classement, tonalité et nature des énoncés par règles et lexiques
    anglais (pas de modèle de langage) ; seuils du détecteur de choc fixés par jugement, non
    calibrés sur l'historique ; Eurostat désactivé (flux de jeux de données, dates sans fuseau) ;
    RBA, BLS, DailyFX refusent les clients automatisés ; Reuters, Bloomberg, Financial Times
    sans flux autorisé : non intégrés.
13. **Stop virtuel** : il dépend du moteur ; si le moteur s'arrête, c'est le stop d'urgence
    placé chez le broker (2,5 × par défaut) qui protège. Le volume est calculé sur ce stop
    d'urgence (prudent).
14. **Archive des ticks** : en cas d'échec d'écriture, les ticks restent en mémoire (jusqu'à
    2 millions) ; au-delà, ou si la file vers l'archive est saturée, les ticks perdus sont
    comptés et affichés, pas récupérés automatiquement.
15. **Délai de réception** des ticks mesuré seulement pour un vrai terminal ; il dépend de
    l'horloge du PC (le connecteur convertit l'heure du serveur par quart d'heure).
16. **Récupération après reconnexion** : la plage manquée est demandée au terminal (au plus
    10 min par demande, configurable) ; au-delà, il faut une collecte manuelle (*Tick Data Lab*).

## Limites héritées de 0.3 (toujours valables)

### 0.3 — non vérifié (les points 1 et 2 s'appliquent désormais au connecteur 1.30, voir plus haut)

1. **Connecteur MQL5 1.20 compilé, jamais exécuté.** Le job CI `mql5` (MetaEditor sur un
   runner Windows) l'a compilé avec son auto-test, 0 erreur, le 2026-11-26
   (`TEST_REPORT.md` § 6). L'auto-test `AegisSelfTest` et le connecteur n'ont jamais été
   **exécutés** dans un terminal.
2. **Aucun essai sur un vrai terminal MT5.** Tout le cycle a été validé contre le simulateur,
   qui n'est pas un broker. Latence et comportement réels du broker non mesurés.
3. **Windows et Linux vérifiés par la CI seulement.** Le 2026-11-26 (commit `152609a`), tests,
   moteurs, test de fumée et installateurs Windows et Linux (installation et désinstallation
   automatiques comprises) ont réussi sur des runners natifs. Aucun essai sur une vraie
   machine Windows ou Linux de l'utilisateur. Le test macOS de la CI est refusé par GitHub pour
   ce compte (tests macOS faits localement).
4. **Service Windows** (`windows-service`) et scripts PowerShell d'installation du service :
   jamais exécutés hors de la CI.
5. **Fenêtre native du desktop** non photographiée ; les 25 pages ont été rendues dans Chrome
   avec les vraies réponses du moteur (mode aperçu). Pendant cet essai, aucune position n'a été
   ouverte : tableaux de positions, ordres, couvertures et latences vus **vides** seulement.
   Palette Ctrl/Cmd+K non essayée au clavier.
6. **Aucune stratégie ni aucun modèle évalué sur des données de marché réelles.**
7. **Telegram et webhook** : jamais essayés contre le vrai service (pas de bot ni d'adresse
   de test) ; le refus faute de jeton et le format des messages sont testés.

### 0.3 — limites de conception

8. **Liaison MT5 non chiffrée** (authentifiée, anti-rejeu) : boucle locale ou tunnel.
9. **Un terminal, un compte à la fois.**
10. **Comptes netting** : depuis 0.3 le mode est transmis (protocole 1.2) et AEGIS n'empile ni
   ne compense jamais de position sur un compte netting ; testé contre le simulateur en mode
   netting, **pas contre un vrai compte netting**. Le connecteur 1.20 n'a pas été compilé.
11. **Commission non fournie par MT5** : à saisir (une valeur fausse fausse les coûts).
12. **Swaps** convertis seulement s'ils sont en points ou en devise du compte.
13. **En MONITOR, aucune clôture** ne part (même manuelle).
14. **Arrêt d'urgence en MONITOR ou hors connexion** : annulations/clôtures « en attente ».
15. **Ordres en attente** : gérés partout, mais les 9 stratégies n'émettent que des ordres au
    marché.
16. **Journée comptable = UTC** ; sessions de marché en heures UTC fixes.
17. **Bougies H4/D1** non demandées au terminal (ses barres ne sont pas alignées sur UTC) :
    le scanner les reconstruit à partir des barres H1 UTC, donc elles diffèrent de celles du
    graphique MT5 du broker.
18. **Coût du spread** : estimé à la décision (le broker l'inclut dans le résultat brut) ;
    le slippage est mesuré à l'exécution (entrées), pas à la sortie.
19. **Objectif quotidien mesuré sur le réalisé** (le flottant n'est pas compté).
20. **Exposition par devise** : brute (sans compensation entre positions), donc prudente.
21. **Probability Engine** : un seul horizon de temps par modèle ; grille de scénarios
    bornée (un scénario hors grille n'a pas de probabilité) ; régression logistique (pas de
    modèle non linéaire).
22. **Shadow** : forward papier à 1 lot normalisé, sans slippage ; positions papier perdues au
    redémarrage (les statistiques sont conservées) ; une transaction clôturée partiellement
    est analysée à chaque clôture.
23. **News** : un flux de calendrier (sans valeur publiée), pas d'interprétation par modèle de
    langage (option de la spécification non implémentée, voir D30).
24. **Profil du desktop** : jeton dans un fichier privé, pas dans le trousseau du système.
25. **Montants en `f64`** : suffisant pour le contrôle du risque, pas pour une comptabilité
    officielle (le broker fait foi).
26. **Journal d'audit pendant une panne de base** : écrit dans le fichier journal seulement.
27. **Cerveau micro-profits** : rien n'a été validé sur données réelles. Avec un broker
    cher, la plupart des micro-cibles sont refusées (c'est voulu). Il a besoin d'un modèle de
    probabilité entraîné sur beaucoup d'historique (le réentraînement refuse en dessous d'une
    période de contrôle suffisante) ; sans modèle, il ne peut viser que des cibles plus
    proches que celle de la stratégie. Ses leçons ne distinguent pas deux comptes démo
    différents d'un même type de terminal. La comparaison des versions porte sur la justesse
    des probabilités (Brier), pas directement sur le profit.

28. **Latence broker** : mesurée par le connecteur 1.20 autour de `OrderSend` ; non vérifiée
    sur un vrai terminal (le simulateur mesure son propre traitement).
29. **Stop adaptatif** : sans modèle de scénario entraîné, un stop adapté n'a aucune
    probabilité validée et la transaction est refusée (voulu) ; le mode par défaut reste
    « stratégie ».
30. **Alertes externes** : webhook et Telegram reçoivent toutes les alertes (critiques et
    avertissements), sans filtre de niveau ; un échec d'envoi est journalisé, pas répété.
31. **Autonomy Commander** : une autorisation DEMO peut être conservée après un redémarrage
    (option), une autorisation LIVE jamais ; l'interface ne permet pas de modifier une
    autorisation existante (révoquer puis accorder).

## Ce qu'AEGIS ne fait pas, par principe

- Il ne prend jamais une décision de micro-scalping sans données tick valides ; WAIT est une décision.
- Il ne transforme jamais une tonalité de texte ou une caractéristique de ticks en probabilité de gain sans validation hors échantillon.
- Il n'utilise jamais un modèle ou une preuve obtenus sur des ticks simulés avec un vrai broker.
- Il ne contourne jamais un paywall ni un refus d'accès d'une source d'actualités.
- Il ne promet aucune rentabilité ; un objectif quotidien n'est pas une garantie.
- Il n'augmente jamais la taille après une perte, ne force jamais une transaction pour
  atteindre l'objectif, n'abaisse jamais un seuil de probabilité de l'utilisateur.
- Il n'active jamais LIVE AUTO de lui-même et ne le restaure jamais après un redémarrage.
- Il n'utilise jamais un résultat ou un modèle obtenu sur données synthétiques avec un vrai
  broker.
- Il ne présente jamais le simulateur comme une connexion réelle.
