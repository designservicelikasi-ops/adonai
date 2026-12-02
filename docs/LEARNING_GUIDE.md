# Apprentissage dans AEGIS 3.0 — ticks + bougies, Fast Learning

## Deux sources complémentaires

| Échelle | Ce qui est appris / utilisé | Où |
|---|---|---|
| **Ticks** (principal pour le micro-scalping) | séquences ordonnées de ticks → 8 fenêtres glissantes (100 ms à 10 s, élargies quand le marché est lent) : vitesse, accélération, momentum normalisé, fréquence, pression directionnelle (déséquilibre), micro-volatilité, oscillation, persistance, amplitude, cassures et fausses cassures, retournements, spread et son écart à la normale, rafales, temps entre ticks | `crates/aegis-tick/src/features.rs` |
| **Bougies** (contexte) | M1, M5, M15, M30, H1 du terminal ; H4/D1 reconstruites à partir de H1 UTC ; structure, régime, orientation | `crates/aegis-market`, `aegis_market::mtf::read_tf` |

Le contexte des bougies n'utilise que des **bougies clôturées** avant l'instant considéré (en
direct comme en backtest : `partition_point(open + durée ≤ t)`), donc aucune fuite de données
futures. Une décision tick ne dépend jamais d'une clôture de bougie : le contexte M1-H1
(orientation et force, résumé « M5 haussier, M15 baissier… ») est recalculé chaque seconde et
la fusion peut répondre WAIT quand il contredit les ticks.

Synchronisation : tout est en UTC. L'heure du serveur du broker est convertie par le
connecteur (décalage arrondi au quart d'heure). Le délai de réception (heure du moteur −
heure du broker) est mesuré sur les ticks réels.

## Fast Learning

Chaque transaction tick clôturée (et, sur demande, chaque transaction d'un backtest tick)
devient une **expérience** : vecteur de caractéristiques à la décision (40 valeurs), sens,
alignement avec le contexte des bougies, état des actualités, résultat net réel (frais
compris), gain brut, coûts, excursions favorable/défavorable, durée, raison de sortie. Toutes
les expériences sont gardées en base (`experiences`, migration 0009) ; les plus récentes (50 000
par défaut) sont en mémoire.

Modèles :

- Trois régressions logistiques incrémentales (SGD, taux et régularisations différents) : un
  **champion** et des **challengers**. À chaque expérience, chaque modèle **prédit d'abord puis
  apprend** : ses scores sont donc toujours hors échantillon (évaluation « prequential », la
  forme continue du walk-forward).
- Toutes les 250 expériences, un challenger « batch » est réentraîné sur la fenêtre récente
  (rejeu de mémoire) : entraîné sur les 70 % anciens, noté sur les 30 % récents.
- **Validation** : au moins 200 prédictions hors échantillon et un Brier meilleur que la
  fréquence de base (prédire toujours le taux de réussite observé). Sans validation, **aucune
  probabilité n'est fournie** et le Risk Guardian refuse l'entrée faute de probabilité.
- **Promotion** : un challenger remplace le champion seulement s'il le bat de la marge
  configurée au total *et sur chacune des deux moitiés* de la fenêtre (stabilité).
- **Dérive** : test de Page-Hinkley sur l'erreur du champion ; une dérive le désactive jusqu'à
  une nouvelle validation. Retour à la version précédente possible (*Fast Learning* → « Revenir
  au champion précédent »).
- **Mémoire d'expériences** : recherche des situations comparables (k plus proches voisins sur
  les caractéristiques standardisées) et poids de vote de chaque stratégie appris de ses
  résultats (entre 0,25 et 1,5 ; 1 tant qu'elle a moins de 30 expériences).
- **Séparation des données** : deux moteurs distincts, « broker » et « synthétique ». Les
  expériences issues du simulateur ou de ticks simulés n'alimentent jamais les modèles utilisés
  avec un vrai broker.

L'apprentissage ne bloque jamais l'exécution : une mise à jour coûte environ 14 µs, un
réentraînement par lot moins de 1 ms (mesures en release, TEST_REPORT.md).

## Stratégies tick en parallèle

Les dix stratégies (Tick Momentum, Tick Acceleration, Micro Reversal, Micro Breakout,
Oscillation Capture, Spread-Aware, Volatility Adaptive, Directional Imbalance, Multi-Timeframe,
News-Aware) sont évaluées sur les mêmes ticks ; la fusion pondère leurs propositions par les
poids appris. Chacune reste en **recherche** tant qu'un backtest tick hors échantillon (≥ 30
transactions, résultat net positif) ne la valide pas ; l'approbation réelle exige des ticks
réels du broker.

## Ce qui n'est pas encore démontré

Aucun modèle n'a été validé sur des données réelles : il faut d'abord collecter des ticks du
broker (compte démo), les backtester et laisser le Fast Learning accumuler au moins 200
expériences. Les tests prouvent que le moteur **apprend une relation qui existe**, **refuse de
valider du bruit**, détecte une dérive et ne mélange pas les origines de données.
