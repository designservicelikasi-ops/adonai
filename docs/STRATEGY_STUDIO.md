# Strategy Studio, objectifs, profils et assistant (AEGIS 4.0 / 4.1)

Ce guide décrit ce que la version 4.0 ajoute : les six stratégies nommées V1 à V6, les
stratégies personnelles, le Quick Lab, les lancements manuels, les états de signal, les
objectifs journaliers / hebdomadaires / mensuels, les profils, l'historique des réglages,
l'assistant et les thèmes. Rien de tout cela ne contourne le Risk Guardian, les limites
configurées ou l'arrêt d'urgence.

> AEGIS ne promet aucune rentabilité. Aucune des stratégies V1 à V6 n'a été validée sur des
> données de marché réelles ; le Quick Lab et le forward test sont des outils de décision,
> pas des garanties.

## 1. Les stratégies V1 à V6

| Stratégie | Lit | Idée |
|---|---|---|
| **V1 BASE** | bougies M1 clôturées + vitesse des ticks | référence : EMA 8/21, RSI, momentum et régime ; filtres de spread et de volatilité ; confirmation par la vitesse des ticks |
| **V2 TICK MOMENTUM** | ticks seulement | vitesse, fréquence, accélération, micro-volatilité, persistance, variation du spread, déséquilibre, rafales, filtre de bruit ; confirmation sur plusieurs observations ; n'attend aucune clôture de bougie |
| **V3 PULLBACK** | bougies + ticks | correction contre la tendance des bougies (en ATR) puis reprise de la vitesse des ticks dans le sens de la tendance |
| **V4 RANGE** | bougies + ticks | consolidation : achat près du bas, vente près du haut quand les ticks repartent vers le milieu ; cible au milieu, stop au-delà de la limite |
| **V5 TREND** | bougies (M1..H1) + ticks | tendance : EMA lente orientée, écart EMA en ATR, accord du contexte multi-unités, poussée des ticks |
| **V6 ADAPTIVE** | les cinq précédentes | choisit **une** stratégie selon le régime des bougies, la qualité des ticks, le spread et les **résultats récents réellement obtenus** ; explique le choix et chaque stratégie écartée ; chaque changement est journalisé (`v6_switch` dans l'audit) ; ne modifie jamais leurs paramètres |

Les paramètres de chacune se modifient dans *Strategy Studio → Strategy Builder*
(bouton « Modifier » d'une carte). Chaque enregistrement crée une **version** ; les
précédentes restent consultables et restaurables (« Versions » → « Revenir »). « Dupliquer »
crée une variante indépendante. « Archiver » retire la stratégie des listes sans la supprimer.
« Exporter » / « Importer » échangent une stratégie au format JSON `aegis-strategy`.

### BASE M1/M2 COULEUR (4.1, `m1m2_color`)

Règle de base : une bougie **rouge** (clôture < ouverture) = vendeurs dominants, une bougie
**verte** = acheteurs dominants. Quand M1 **et** M2 sont rouges en même temps → **SELL** ;
vertes en même temps → **BUY** ; sinon **WAIT** avec la raison (« M1 verte, M2 rouge —
couleurs différentes », « M1 sans couleur, M2 rouge — corps trop petit, pas de couleur »,
« M2 illisible : … (trou de données) », « spread … > maximum … »…).

| Paramètre | Défaut | Rôle |
|---|---|---|
| `timeframes_min` | `[1, 2]` | unités qui doivent être d'accord (1 à 4 parmi 1, 2, 3, 4, 5, 6, 10, 12, 15, 20, 30, 60 min) |
| `use_forming` | `true` | lire les bougies **en formation** (direct) ; `false` = dernières bougies clôturées |
| `min_body_points` | `0` | un corps inférieur ou égal n'a pas de couleur (doji) |
| `min_elapsed_share` | `0` | part minimale écoulée de la bougie la plus courte avant d'utiliser sa couleur |
| `allow_buy`, `allow_sell` | `true` | sens autorisés |
| `exits` | cible 8 pts mini, `no_individual_stop = true` | cible, distance de dimensionnement, spread maximal |

- La bougie M1 en formation est construite par le moteur à partir de chaque tick (Bid, comme
  MT5) ; une M2 en formation = la M1 clôturée de son créneau + la M1 en cours. Une minute
  manquante ne donne aucune couleur : un trou de données n'est jamais comblé.
- La stratégie **propose un sens** ; le contrôle des coûts, le Risk Guardian et l'autorisation
  du mode décident. Exemple réel (EURUSD démo, 2026-12-07) : 44 SELL expliqués, tous en
  NO TRADE car « cible 8–12 pts < 2,0 × coûts 11–13 pts » : relever `exits.tp_min_points`
  pour un instrument dont le spread est de cet ordre.
- **Sans stop individuel** par défaut (RISQUE ÉLEVÉ) : les protections globales (perte du jour,
  exposition, volume, positions, spread, données périmées, arrêt d'urgence) et le stop
  d'urgence du Risk Guardian chez le broker restent actifs (D46, D49).
- Une couleur est une observation, **pas une probabilité ni une certitude** : aucune
  performance n'est connue pour cette stratégie.

## 2. Stratégies personnelles (Strategy Builder)

Une stratégie personnelle est un ensemble de **règles** sur les mesures du moteur :

- **ticks** (calculées tick par tick sur 500 ms, 2 s et 10 s) : vitesse, accélération,
  fréquence, micro-volatilité, déséquilibre (compte des hausses / baisses de prix : MT5 ne
  fournit pas de volume acheteur / vendeur en Forex), persistance, rafales, oscillation,
  spread et sa variation… ;
- **bougies M1 clôturées** (contexte secondaire) : EMA rapide / lente, RSI, momentum, range ;
- **contexte** : régime, qualité des données.

Chaque condition a un opérateur (`>`, `≥`, `<`, `≤`, `entre`, `|x| >`, `|x| <`) et une
**persistance** (nombre d'observations consécutives, avec un écart maximal entre deux
observations). Les conditions se combinent en ET ou en OU. La vente peut être déduite de
l'achat (miroir : les mesures directionnelles changent de signe) ou décrite à part.

**Décrire en français** : une phrase comme « Acheter lorsque la vitesse des ticks augmente,
que le spread reste inférieur à 12 points et que le mouvement persiste pendant plusieurs
observations » est transformée en règles **proposées**. Le moteur affiche ce qu'il a
compris, ses hypothèses (par exemple « plusieurs observations » = 3) et les parties non
comprises, qui sont ignorées. Rien n'est enregistré sans votre clic.

**Sorties** : cible minimale en points, multiple de la micro-volatilité, cible au moins
égale à un multiple du spread, stop rapporté à la cible, stop minimal, spread maximal.

**Sans stop-loss individuel (RISQUE ÉLEVÉ)** : option explicite, signalée partout (badge
rouge). La position est alors gérée par la sortie intelligente, **mais le Risk Guardian pose
quand même un stop d'urgence chez le broker** à `studio.no_stop_emergency_multiple`
(défaut 4) fois la distance de stop de la stratégie, et le volume est calculé sur ce stop :
le risque par transaction reste dans la limite configurée. Les limites d'exposition, les
limites journalières et l'arrêt d'urgence restent actifs.

À l'enregistrement le moteur valide les paramètres et contrôle la logique (conditions
contradictoires, persistance impossible, cible inférieure au spread…). Une erreur bloque
l'enregistrement ; un avertissement est affiché.

## 3. Quick Lab

*Strategy Studio → Quick Lab* teste une stratégie enregistrée (ou le brouillon du Builder) :

1. **validation technique** (construction de la stratégie à partir des paramètres) ;
2. **règles** lisibles et **vérification de la logique** ;
3. **signaux sur les ticks actuels** : chaque condition avec sa valeur, et le signal qui
   serait produit maintenant ;
4. **test rapide sur l'historique** : rejeu des ticks archivés (Tick Data Lab) avec coûts,
   latence et validation par périodes ; au moins 1 000 ticks sont nécessaires, sinon l'étape
   est signalée « warning » avec le nombre disponible.

Le Quick Lab **n'exige aucun bon résultat** pour lancer : c'est une aide à la décision.
Le résultat d'un test historique n'est pas une performance future.

## 4. Lancer une stratégie

Le bouton « Lancer… » ouvre un dialogue : type de lancement, instruments (1 à 20), durée,
note, et l'option « exiger le seuil de probabilité ». Le moteur affiche avant confirmation
ce que le lancement implique (avertissements, paramètres, absence de stop individuel).

| Lancement | Ce qui se passe | Conditions |
|---|---|---|
| **FORWARD** (simulation) | signaux réels sur les ticks reçus, positions **simulées** (aucun ordre) ; résultats en points nets dans *Signal IA* | aucune |
| **DÉMO** | ordres réels sur le compte de démonstration, via le Risk Guardian | compte DÉMO (ou simulateur) connecté ; le lancement crée l'autorisation DÉMO de l'Autonomy Commander si aucune n'est active |
| **RÉEL** | ordres réels sur le compte réel | `safety.live_trading_enabled = true`, vrai compte MT5 RÉEL, phrase exacte « `<numéro du compte> J'ACCEPTE LE RISQUE REEL` » et une durée ; jamais restauré après un redémarrage |

**Un lancement manuel n'est jamais bloqué faute de statut Champion ou de validation
préalable** (décision D43) : c'est l'utilisateur qui décide, en connaissance de cause. Le
contrôle « lancement_manuel » remplace le contrôle de stade ; le seuil de probabilité et
l'espérance nette sont **informatifs** pour un lancement manuel, sauf si l'option
« exiger le seuil de probabilité » est cochée. Toutes les autres protections s'appliquent.

Un lancement se **suspend** (plus d'entrées, reprise possible) ou s'**arrête** depuis
*Signal IA*. Arrêter ne ferme pas les positions : elles restent gérées (sortie intelligente,
stops chez le broker, Risk Guardian) et se ferment depuis *Positions & Orders*. L'autorisation
créée par un lancement est révoquée quand le dernier lancement qui l'utilise s'arrête.
L'arrêt d'urgence suspend tous les lancements.

## 5. États d'un signal (Signal IA)

Chaque évaluation d'une stratégie lancée se termine dans un état expliqué :

| État | Sens |
|---|---|
| **BUY** / **SELL** | conditions réunies, contrôles passés : un ordre est envoyé (DÉMO / RÉEL) ou une position simulée ouverte (FORWARD) |
| **WAIT** | conditions non réunies (avec la liste de ce qui manque) |
| **NO TRADE** | signal présent mais refusé par une règle de la stratégie ou de la décision (coûts, spread, position déjà ouverte…) |
| **DATA INVALID** | données insuffisantes ou dégradées (ticks manquants, flux figé, historique trop court) |
| **RISK BLOCKED** | refusé par le Risk Guardian, les objectifs, les jours / sessions autorisés ou l'arrêt d'urgence |

Le **score interne** d'une stratégie n'est pas une probabilité : aucune calibration n'est
prétendue. Un ordre n'est « exécuté » que lorsque le terminal le confirme.

## 6. Objectifs (Daily Objectives)

*Risk Guardian → Daily Objectives* :

- objectif **journalier, hebdomadaire, mensuel** : montant dans la devise du compte ou
  pourcentage d'une base (solde ou fonds propres au début de la période) ;
- **heure de remise à zéro** et **fuseau horaire** (par exemple UTC+2 pour Lubumbashi) ;
- coûts **inclus** (net : commissions, swaps, frais) ou exclus (brut) ;
- quand un objectif est atteint : **notification**, **suspension des nouvelles entrées**
  (défaut ; les positions ouvertes restent gérées) ou **suspension + fermeture proposée**
  des positions AEGIS, qui n'a lieu qu'après votre confirmation ;
- **perte journalière maximale en montant** (réalisé + flottant) : atteinte, elle arrête
  les nouvelles entrées ;
- **pause après N erreurs d'exécution consécutives**, d'une durée donnée ou jusqu'à reprise
  manuelle.

L'objectif se mesure sur les transactions **fermées** ; le flottant est affiché à part et
n'est jamais compté comme gagné. Un objectif n'augmente aucune taille et ne crée aucune
transaction : son seul pouvoir est d'arrêter les entrées. Enregistrer des objectifs actifs
désactive l'objectif de la configuration de risque (un seul objectif à la fois, D44).
Une limite logicielle ne garantit pas un plafond exact de pertes (gap, glissement,
déconnexion).

Le **bandeau de mode**, sous la barre du haut et sur toutes les pages, affiche en permanence :
AUCUN COMPTE / SIMULATEUR / COMPTE DÉMO / COMPTE RÉEL ; ANALYSE / SIMULATION / EXÉCUTION ;
EXÉCUTION ACTIVE / EXÉCUTION SUSPENDUE et la raison ; la progression de l'objectif du jour.

## 7. Profils et historique

*Risk Guardian → Profils & historique* : un profil enregistre la configuration de risque et
les objectifs. Fournis : **Prudent** et **Équilibré** (DÉMO et RÉEL), **Expérimental**
(DÉMO seulement). Les profils DÉMO et RÉEL sont séparés : un profil RÉEL ne s'applique que
sur un compte réel connecté, un profil DÉMO jamais sur un compte réel.

Appliquer un profil **sauvegarde d'abord** les réglages actuels. Chaque changement de
configuration (profil, objectifs, configuration de risque, restauration) est inscrit dans
l'historique : quand, qui, quoi, valeurs avant → après ; « Restaurer l'avant » rétablit la
sauvegarde correspondante. Profils : dupliquer, renommer, supprimer (sauf ceux d'AEGIS),
comparer champ par champ, exporter / importer (format `aegis-profile`).

## 8. AI Assistant

L'assistant fonctionne **par intentions reconnues** dans le moteur, pas comme un modèle de
langage ; il lit l'état réel avant de répondre et n'invente aucun résultat. Il répond par
exemple à : positions ouvertes, « pourquoi V2 n'a pas pris de position ? », comparer V1 et
V2, dernier signal, marché, limites de risque, objectif du jour, erreurs MT5, statistiques
du jour, état. Il prépare aussi des **propositions** : créer une stratégie à partir d'une
phrase (et la tester dans le Quick Lab), modifier les paramètres d'une stratégie, fixer un
objectif, lancer en FORWARD ou en DÉMO, suspendre, arrêter.

Une proposition n'est appliquée qu'après « Confirmer » et expire après 10 minutes.
L'assistant **ne lance jamais sur un compte RÉEL** et **ne peut pas créer d'autorisation
d'exécution** (règle d'architecture vérifiée par un test, D45) : un lancement DÉMO proposé
par l'assistant échoue si aucune autorisation DÉMO n'est déjà active.

## 9. Thèmes

*Settings → Apparence* : **AEGIS AURORA** (principal : blanc cassé, or, graphite),
**OBSIDIAN** (noir profond et or) ou **AEGIS NEXUS** (4.1 : graphite profond, cyan électrique,
ambre pour les avertissements). La préférence est enregistrée par le moteur
(commande `set_ui_prefs`) et conservée après redémarrage, pour toutes les fenêtres.

## 10. Commandes de l'API

Toutes passent par `POST /api/v1/command` (`{"type": …, "args": …}`) : `strategy_save`,
`strategy_duplicate`, `strategy_archive`, `strategy_rollback`, `strategy_export`,
`strategy_import`, `strategy_from_text`, `quick_lab`, `launch_preview`, `launch_strategy`,
`pause_launch`, `stop_launch`, `assistant`, `assistant_confirm`, `assistant_cancel`,
`set_objectives`, `objectives_action`, `profile_save`, `profile_duplicate`,
`profile_rename`, `profile_delete`, `profile_apply`, `profile_compare`, `profile_export`,
`profile_import`, `restore_settings`, `set_ui_prefs`. Vues : `/api/v1/view/studio`,
`assistant`, `objectives`, `profiles` ; `objectives` et `ui_prefs` figurent aussi dans
`/api/v1/summary`.
