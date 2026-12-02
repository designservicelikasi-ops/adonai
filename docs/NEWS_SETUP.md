# News Intelligence — configuration des sources (AEGIS 3.0)

AEGIS collecte lui-même l'information financière, la vérifie, la regroupe et la relie aux
instruments suivis. Il n'invente rien : une source sans clé affiche **CONFIGURATION
REQUIRED**, une source qui refuse les clients automatiques est signalée, jamais contournée.

## Sources intégrées par défaut

État constaté le 2026-12-02 depuis la machine de développement :

| Source | Type | Accès | État constaté |
|---|---|---|---|
| Federal Reserve (communiqués) | officielle, RSS | libre | **répond** |
| Banque centrale européenne | officielle, RSS | libre | **répond** |
| Bank of England | officielle, RSS | libre | **répond** |
| Bank of Japan | officielle, RSS | libre | **répond** |
| Banque nationale suisse | officielle, RSS | libre (redirection) | **répond** |
| Bank of Canada | officielle, RSS | libre | **répond** |
| Reserve Bank of New Zealand | officielle, RSS | libre | **répond** |
| U.S. Bureau of Economic Analysis | officielle, RSS | libre | **répond** |
| U.S. Treasury / OFAC (sanctions) | officielle, RSS | libre | **répond** |
| Eurostat | officielle, RSS | libre | répond, **désactivée par défaut** : flux de mises à jour de jeux de données, dates sans fuseau |
| FXStreet | média spécialisé, RSS | libre | **répond** |
| ForexLive (investingLive) | média spécialisé, RSS | libre | **répond** |
| CNBC (économie) | média, RSS | libre | **répond** |
| MarketWatch | média, RSS | libre | **répond** |
| GDELT DOC 2.0 | agrégateur, API | libre, **1 requête / 5 s** | HTTP 429 (limite) depuis cette adresse lors des essais ; AEGIS espace ses requêtes et recule après un refus |
| Trading Economics | fournisseur, API | **clé payante** (`guest:guest` refusé : HTTP 410) | CONFIGURATION REQUIRED |
| Financial Modeling Prep | fournisseur, API | **clé** (plan à vérifier : les actualités forex ne sont pas dans tous les plans) | CONFIGURATION REQUIRED |

Non intégrées, avec la raison :

| Source | Raison |
|---|---|
| Reserve Bank of Australia, U.S. BLS, DailyFX | HTTP 403 aux clients automatisés : AEGIS ne contourne pas ce refus |
| Reuters, Bloomberg, Financial Times | aucun flux public autorisé ; accès sous licence commerciale uniquement. Aucun paywall n'est contourné |

GDELT est une source de **découverte** (couverture médiatique), pas une confirmation : ses
articles ont une fiabilité faible ; un événement n'est « vérifié » que s'il vient d'une source
officielle, « corroboré » s'il est repris par au moins deux sources indépendantes.

## Clés d'API

Les clés se placent dans l'**environnement du moteur**, jamais dans un fichier du dépôt :

```sh
# Linux (service systemd) : /etc/aegis/aegis.env (droits 600), lu par l'unité
AEGIS_TRADINGECONOMICS_KEY=votre_clé
AEGIS_FMP_KEY=votre_clé
```

```powershell
# Windows (service) : variables d'environnement système, puis redémarrer le service
[Environment]::SetEnvironmentVariable("AEGIS_FMP_KEY", "votre_clé", "Machine")
```

La clé n'apparaît jamais dans les journaux ni dans les messages d'erreur (l'URL n'est jamais
reproduite). Sans clé, la source est marquée CONFIGURATION REQUIRED et n'est pas interrogée
(nouvel essai toutes les 6 h).

## Traitement

collecte → validation (titre, date de publication lisible et non future, URL) → regroupement
des reprises (similarité des titres sur 48 h, première publication conservée) → catégorie
(MONETARY_POLICY, INFLATION, EMPLOYMENT, GDP, INTEREST_RATES, CENTRAL_BANK, GEOPOLITICAL,
WAR_CONFLICT, SANCTIONS, ENERGY, COMMODITIES, FINANCIAL_CRISIS, TRADE_POLICY, GOVERNMENT,
BANKING, MARKET_REGULATION, OTHER ; mots entiers) → devises et entités → importance (fiabilité
de la source × poids de la catégorie × nouveauté × nature de l'énoncé × surprise) → tonalité
du texte (lexique ; **jamais** traduite en direction de prix) et nature (fait officiel, fait
rapporté, prévision, opinion, rumeur).

Limitation de fréquence par source (`refresh_minutes`), recul exponentiel après une erreur,
données marquées « périmées » au-delà de 3 périodes, alerte « actualités plus à jour » si
aucune source n'a répondu depuis une heure (les informations déjà stockées restent visibles).

## Choc d'actualité et filtre de risque

Par instrument (devises exposées ; XAUUSD = USD + or + géopolitique), un choc est déclaré
quand le score dépasse 0,5 : rythme d'événements ×4 sur 15 min, publication officielle
importante, termes de surprise, et réaction du marché (spread, rafale de ticks) qui renforce
mais ne suffit jamais seule. Pendant `suspend_min` (10 min), les nouvelles entrées sont
**suspendues** sur l'instrument (contrôle `actualites` du pipeline, décisions tick et
bougies). Le calendrier (fenêtres avant/après les annonces à fort impact) continue de
s'appliquer.

## Réaction du marché

Toutes les 15 min, pour chaque événement important dont la fenêtre de 15 min est passée,
AEGIS lit les ticks archivés (5 min avant, 15 min après) et mesure le mouvement à 1 s, 5 s,
30 s, 1 min, 5 min et 15 min, les extrêmes, le rapport de spread et d'activité. Synthèse par
catégorie et instrument : *News Intelligence → Réactions du marché*. Ce sont des
associations observées, **pas des causes**.

## Vérifier

```sh
cargo test -p aegis-news default_connectors_live -- --ignored --nocapture        # chaque source, en direct
cargo test -p aegis-core --test e2e news_intelligence_collects -- --ignored --nocapture   # moteur complet
```
