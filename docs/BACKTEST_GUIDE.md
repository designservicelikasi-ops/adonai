# Backtests dans AEGIS 3.0

Deux moteurs complémentaires :

| | Backtest tick (3.0) | Backtest bougies (0.2/0.3) |
|---|---|---|
| Données | ticks archivés (Tick Data Lab) | bougies stockées |
| Code rejoué | le code réel : caractéristiques, 10 stratégies tick, fusion, Exit Intelligence | les 9 stratégies bougies |
| Où | *Backtesting → Backtest tick* ; commande `run_tick_backtest` | *Backtesting → Backtest bougies* |

## Simulation tick

Les ticks sont rejoués dans l'ordre. Une décision BUY/SELL est exécutée au **premier tick
après la latence** (150 ms par défaut), au prix **ask** (achat) ou **bid** (vente) de ce tick,
plus le glissement configuré. La position est surveillée tick par tick : stop atteint (au
prix de déclenchement, glissement compris), cible atteinte, ou sortie de l'Exit Intelligence.
Le spread est celui de chaque tick (variable). Commission par lot aller-retour, glissement
attendu : ceux du Risk Guardian. Limites : pertes consécutives et perte maximale arrêtent les
nouvelles entrées. Une seule position à la fois.

Les exécutions partielles ne sont pas simulées (le volume testé est fixe) ; voir
KNOWN_LIMITATIONS.

## Mesures

Profit brut et net, réussite, profit factor, espérance, gains et pertes moyens, drawdown
maximal, durée moyenne, nombre de transactions et de WAIT, coûts et glissement, résultats
**par stratégie**, **par heure UTC** et **par raison de sortie**, courbe de résultat.

## Validation

- **Dans / hors échantillon** : 70 % les plus anciens / 30 % les plus récents.
- **Walk-forward** : N périodes successives (5 par défaut), espérance par période et écart-type,
  part des périodes positives.
- **Robustesse aux coûts** : hors échantillon rejoué avec commission ×1,5, glissement ×2,
  latence ×2.
- Verdict : NON CONCLUANT (< 30 transactions hors échantillon), REJETÉ (espérance ≤ 0),
  FRAGILE (négatif avec des coûts plus élevés), INSTABLE (< 60 % de périodes positives),
  SUR-APPRENTISSAGE PROBABLE (le hors-échantillon perd plus de 70 % de l'espérance), sinon
  VALIDÉ (recherche).

Le résultat hors échantillon de chaque stratégie (≥ 30 transactions) devient sa **preuve** :
borne basse de Wilson du taux de réussite, utilisée par le Risk Guardian comme probabilité
(la plus prudente des sources validées). Une preuve obtenue sur des ticks simulés n'est
jamais utilisée avec un vrai broker.

Chaque backtest est reproductible (rejeu déterministe, testé) et conservé dans le journal
d'audit avec ses paramètres (configuration, stratégies et poids, période, nombre de ticks).

**Un résultat de backtest n'est pas une performance future.**

## Données

1. Laisser le moteur connecté : chaque tick est archivé (lots de 5 000, compressés, relus et
   vérifiés).
2. Ou *Tick Data Lab* → « Récupérer (CopyTicksRange) » : jusqu'à 168 h d'historique du
   terminal.
3. Au moins 1 000 ticks sont exigés ; en pratique plusieurs jours sont nécessaires pour obtenir
   30 transactions hors échantillon.
