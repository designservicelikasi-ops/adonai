//! AEGIS 3.0 NEWS INTELLIGENCE — external financial news, verified and linked to markets.
//!
//! ```text
//! connectors (official RSS, media RSS, GDELT, Trading Economics, FMP)
//!   → collect → validate → normalise → duplicates (clusters) → classify
//!   → entities / currencies → importance → tone & statement type → market impact
//!   → shock detector → trading risk filter
//! ```
//! Rules kept everywhere: an item always carries its source, URL, publication and
//! collection times and the source's reliability tier; nothing is invented (missing
//! fields stay empty); a text tone is never turned into a price direction; a source
//! without an authorised feed or without its API key is reported, not simulated.

use aegis_types::TimestampMs;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};

// ------------------------------------------------------------------ sources

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceTier {
    /// Central bank, statistics office, ministry: the original publication.
    Official,
    /// Recognised news agency.
    Agency,
    /// Financial data provider (API).
    Provider,
    /// Specialised financial media.
    Media,
    /// Aggregator / discovery (GDELT): coverage, not confirmation.
    Aggregator,
    Unverified,
}

impl SourceTier {
    pub fn reliability(self) -> f64 {
        match self {
            SourceTier::Official => 1.0,
            SourceTier::Agency => 0.85,
            SourceTier::Provider => 0.8,
            SourceTier::Media => 0.65,
            SourceTier::Aggregator => 0.4,
            SourceTier::Unverified => 0.2,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            SourceTier::Official => "source officielle",
            SourceTier::Agency => "agence de presse",
            SourceTier::Provider => "fournisseur financier",
            SourceTier::Media => "média spécialisé",
            SourceTier::Aggregator => "agrégateur",
            SourceTier::Unverified => "source non vérifiée",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorKind {
    /// RSS 2.0 or Atom feed.
    Rss,
    /// GDELT DOC 2.0 API (JSON article list).
    Gdelt,
    /// Trading Economics calendar API (key required).
    TradingEconomics,
    /// Financial Modeling Prep forex news API (key required).
    Fmp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectorConfig {
    pub id: String,
    pub name: String,
    pub kind: ConnectorKind,
    pub tier: SourceTier,
    /// Feed or API URL. For key-based APIs, `{key}` is replaced by the key from `key_env`.
    pub url: String,
    /// Environment variable holding the API key (empty = no key needed).
    #[serde(default)]
    pub key_env: String,
    /// Currencies this source is primarily about (central bank feeds), may be empty.
    #[serde(default)]
    pub currencies: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Minimum minutes between two requests to this source (rate limiting).
    #[serde(default = "default_refresh")]
    pub refresh_minutes: u32,
}

fn default_true() -> bool {
    true
}
fn default_refresh() -> u32 {
    15
}

fn rss(id: &str, name: &str, tier: SourceTier, url: &str, cur: &[&str], refresh: u32) -> ConnectorConfig {
    ConnectorConfig { id: id.into(), name: name.into(), kind: ConnectorKind::Rss, tier, url: url.into(), key_env: String::new(), currencies: cur.iter().map(|s| s.to_string()).collect(), enabled: true, refresh_minutes: refresh }
}

/// Connectors whose feeds were checked to answer (2026-12-02). Sources refusing automated
/// clients (RBA, BLS, DailyFX: HTTP 403) and sources without an authorised public feed
/// (Reuters, Bloomberg, Financial Times) are not included: see `docs/NEWS_SETUP.md`.
pub fn default_connectors() -> Vec<ConnectorConfig> {
    use SourceTier::*;
    vec![
        rss("fed", "Federal Reserve", Official, "https://www.federalreserve.gov/feeds/press_all.xml", &["USD"], 10),
        rss("ecb", "European Central Bank", Official, "https://www.ecb.europa.eu/rss/press.html", &["EUR"], 10),
        rss("boe", "Bank of England", Official, "https://www.bankofengland.co.uk/rss/news", &["GBP"], 10),
        rss("boj", "Bank of Japan", Official, "https://www.boj.or.jp/en/rss/whatsnew.xml", &["JPY"], 15),
        rss("snb", "Swiss National Bank", Official, "https://www.snb.ch/public/rss/en/pressrel", &["CHF"], 15),
        rss("boc", "Bank of Canada", Official, "https://www.bankofcanada.ca/content_type/press-releases/feed/", &["CAD"], 15),
        rss("rbnz", "Reserve Bank of New Zealand", Official, "https://www.rbnz.govt.nz/feeds/news", &["NZD"], 15),
        rss("bea", "U.S. Bureau of Economic Analysis", Official, "https://apps.bea.gov/rss/rss.xml", &["USD"], 30),
        // Dataset-catalogue updates (not market news) with dates lacking a time zone: off by default.
        ConnectorConfig { enabled: false, ..rss("eurostat", "Eurostat (mises à jour de jeux de données)", Official, "https://ec.europa.eu/eurostat/api/dissemination/catalogue/rss/en/statistics-update.rss", &["EUR"], 60) },
        rss("treasury_ofac", "U.S. Treasury (OFAC, sanctions)", Official, "https://home.treasury.gov/system/files/126/ofac.xml", &["USD"], 30),
        rss("fxstreet", "FXStreet", Media, "https://www.fxstreet.com/rss/news", &[], 10),
        rss("forexlive", "ForexLive / investingLive", Media, "https://investinglive.com/feed/news", &[], 10),
        rss("cnbc", "CNBC (economy)", Media, "https://search.cnbc.com/rs/search/combinedcms/view.xml?partnerId=wrss01&id=100003114", &[], 10),
        rss("marketwatch", "MarketWatch (top stories)", Media, "https://feeds.content.dowjones.io/public/rss/mw_topstories", &[], 15),
        ConnectorConfig {
            id: "gdelt".into(),
            name: "GDELT (couverture internationale)".into(),
            kind: ConnectorKind::Gdelt,
            tier: Aggregator,
            url: "https://api.gdeltproject.org/api/v2/doc/doc?query=(%22central%20bank%22%20OR%20sanctions%20OR%20%22interest%20rate%22%20OR%20inflation%20OR%20war%20OR%20OPEC)%20sourcelang:english&mode=artlist&format=json&maxrecords=75&timespan=1h&sort=datedesc".into(),
            key_env: String::new(),
            currencies: vec![],
            enabled: true,
            refresh_minutes: 15,
        },
        ConnectorConfig {
            id: "tradingeconomics".into(),
            name: "Trading Economics (calendrier)".into(),
            kind: ConnectorKind::TradingEconomics,
            tier: Provider,
            url: "https://api.tradingeconomics.com/calendar?c={key}&f=json&importance=2,3".into(),
            key_env: "AEGIS_TRADINGECONOMICS_KEY".into(),
            currencies: vec![],
            enabled: true,
            refresh_minutes: 30,
        },
        ConnectorConfig {
            id: "fmp".into(),
            name: "Financial Modeling Prep (actualités forex)".into(),
            kind: ConnectorKind::Fmp,
            tier: Provider,
            url: "https://financialmodelingprep.com/stable/news/forex-latest?page=0&limit=50&apikey={key}".into(),
            key_env: "AEGIS_FMP_KEY".into(),
            currencies: vec![],
            enabled: true,
            refresh_minutes: 30,
        },
    ]
}

// ------------------------------------------------------------------ items

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Category {
    MonetaryPolicy,
    Inflation,
    Employment,
    Gdp,
    InterestRates,
    CentralBank,
    Geopolitical,
    WarConflict,
    Sanctions,
    Energy,
    Commodities,
    FinancialCrisis,
    TradePolicy,
    Government,
    Banking,
    MarketRegulation,
    Other,
}

impl Category {
    /// Weight of the category in the importance score (0..1).
    pub fn weight(self) -> f64 {
        use Category::*;
        match self {
            MonetaryPolicy | InterestRates => 1.0,
            Inflation | Employment => 0.95,
            FinancialCrisis | WarConflict => 0.9,
            CentralBank | Gdp => 0.8,
            Sanctions | Energy | Geopolitical => 0.75,
            TradePolicy | Banking => 0.65,
            Commodities | Government | MarketRegulation => 0.5,
            Other => 0.25,
        }
    }
}

/// What kind of statement an item is (rules, never certainty).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Statement {
    /// Published by the institution itself.
    OfficialFact,
    /// Reported as having happened by a media / agency.
    ReportedFact,
    Forecast,
    Opinion,
    Rumor,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewsItem {
    /// SHA-256 of source + URL (or title + time when there is no URL).
    pub id: String,
    pub cluster_id: String,
    pub source_id: String,
    pub source_name: String,
    pub tier: SourceTier,
    pub url: String,
    pub title: String,
    /// Short summary as published by the source (feed description), truncated, tags removed.
    pub summary: String,
    pub author: String,
    pub language: String,
    pub published_ms: TimestampMs,
    pub collected_ms: TimestampMs,
    pub category: Category,
    pub currencies: Vec<String>,
    pub entities: Vec<String>,
    pub keywords: Vec<String>,
    pub importance: f64,
    /// −1 (negative / dovish) .. +1 (positive / hawkish): lexicon tone of the text only.
    pub tone: f64,
    pub hawkish: i32,
    pub dovish: i32,
    pub statement: Statement,
    pub surprise_words: bool,
    /// "verified" (official source), "single_source", "corroborated" (≥ 2 independent sources).
    pub verification: String,
}

/// One event seen by one or more sources.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cluster {
    pub id: String,
    pub title: String,
    pub first_published_ms: TimestampMs,
    pub first_source: String,
    pub last_update_ms: TimestampMs,
    pub sources: Vec<String>,
    pub items: Vec<String>,
    pub category: Category,
    pub currencies: Vec<String>,
    pub importance: f64,
    pub official: bool,
    pub tone: f64,
    pub verification: String,
    /// Tones of the sources disagree (contradiction between sources).
    pub contradictory: bool,
}

// ------------------------------------------------------------------ parsing

fn strip_tags(s: &str) -> String {
    // Feeds often escape their HTML (&lt;p&gt;): decode first, then remove the tags.
    let decoded = decode_entities(s);
    let s = decoded.as_str();
    let mut out = String::with_capacity(s.len());
    let mut inside = false;
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' => {
                inside = false;
                out.push(' ');
            }
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    decode_entities(&out).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(end) = tail.find(';').filter(|e| *e <= 10) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let ent = &tail[1..end];
        let rep = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match rep {
            Some(c) => {
                out.push(c);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn unwrap_cdata(s: &str) -> &str {
    let t = s.trim();
    t.strip_prefix("<![CDATA[").and_then(|x| x.strip_suffix("]]>")).unwrap_or(t)
}

/// Text content of the first `<tag ...>...</tag>` (namespaced tags allowed).
fn tag_text(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let mut from = 0;
    while let Some(i) = block[from..].find(&open) {
        let start = from + i;
        let after = &block[start + open.len()..];
        // must be the exact tag: next char is space, '>' or '/'
        if !after.starts_with([' ', '>', '/', '\n', '\t', '\r']) {
            from = start + open.len();
            continue;
        }
        let gt = after.find('>')?;
        if after[..gt].ends_with('/') {
            // self-closing: <link href="..."/> (Atom)
            let attrs = &after[..gt];
            return attr(attrs, "href");
        }
        let content_start = start + open.len() + gt + 1;
        let close = format!("</{tag}>");
        let end = block[content_start..].find(&close)?;
        let raw = &block[content_start..content_start + end];
        return Some(unwrap_cdata(raw).to_string());
    }
    None
}

fn attr(attrs: &str, name: &str) -> Option<String> {
    let k = format!("{name}=\"");
    let i = attrs.find(&k)?;
    let rest = &attrs[i + k.len()..];
    Some(decode_entities(&rest[..rest.find('"')?]))
}

/// Parse a publication date (RFC 2822, RFC 3339, or `YYYY-MM-DD HH:MM:SS` UTC).
pub fn parse_date(s: &str) -> Option<TimestampMs> {
    let s = s.trim();
    if let Ok(d) = chrono::DateTime::parse_from_rfc2822(s) {
        return Some(d.timestamp_millis());
    }
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(d.timestamp_millis());
    }
    // RFC 2822 with a named zone ("EST", "EDT"...) not understood by chrono: try without it.
    for (z, off) in [(" EST", "-0500"), (" EDT", "-0400"), (" PST", "-0800"), (" PDT", "-0700"), (" CET", "+0100"), (" CEST", "+0200"), (" UT", "+0000"), (" Z", "+0000")] {
        if let Some(base) = s.strip_suffix(z) {
            if let Ok(d) = chrono::DateTime::parse_from_rfc2822(&format!("{base} {off}")) {
                return Some(d.timestamp_millis());
            }
        }
    }
    for fmt in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S", "%Y%m%dT%H%M%SZ", "%Y%m%d%H%M%S"] {
        if let Ok(d) = chrono::NaiveDateTime::parse_from_str(s, fmt) {
            return Some(d.and_utc().timestamp_millis());
        }
    }
    None
}

/// A raw article before analysis.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RawArticle {
    pub title: String,
    pub url: String,
    pub summary: String,
    pub author: String,
    pub language: String,
    pub published: Option<TimestampMs>,
    pub guid: String,
}

/// RSS 2.0 `<item>` and Atom `<entry>` elements.
pub fn parse_feed(xml: &str) -> Result<Vec<RawArticle>, String> {
    if !(xml.contains("<rss") || xml.contains("<feed") || xml.contains("<rdf:RDF") || xml.contains("<channel")) {
        return Err("réponse qui n'est pas un flux RSS/Atom".into());
    }
    let lang = tag_text(xml, "language").map(|l| strip_tags(&l)).unwrap_or_default();
    let mut out = Vec::new();
    for (open, close) in [("<item", "</item>"), ("<entry", "</entry>")] {
        let mut from = 0;
        while let Some(i) = xml[from..].find(open) {
            let start = from + i;
            let after = &xml[start + open.len()..];
            if !after.starts_with([' ', '>', '\n', '\r', '\t']) {
                from = start + open.len();
                continue;
            }
            let Some(end) = xml[start..].find(close) else { break };
            let block = &xml[start..start + end];
            from = start + end + close.len();
            let title = tag_text(block, "title").map(|t| strip_tags(&t)).unwrap_or_default();
            let url = tag_text(block, "link").map(|l| strip_tags(&l)).filter(|l| !l.is_empty()).or_else(|| tag_text(block, "guid").map(|g| strip_tags(&g))).unwrap_or_default();
            let summary = ["description", "summary", "content"].iter().find_map(|t| tag_text(block, t)).map(|d| strip_tags(&d)).unwrap_or_default();
            let author = ["dc:creator", "author"].iter().find_map(|t| tag_text(block, t)).map(|a| strip_tags(&a)).unwrap_or_default();
            let date = ["pubDate", "published", "updated", "dc:date"].iter().find_map(|t| tag_text(block, t)).and_then(|d| parse_date(&strip_tags(&d)));
            let guid = ["guid", "id"].iter().find_map(|t| tag_text(block, t)).map(|g| strip_tags(&g)).unwrap_or_default();
            out.push(RawArticle { title, url, summary, author, language: lang.clone(), published: date, guid });
        }
    }
    Ok(out)
}

/// GDELT DOC 2.0 `artlist` JSON.
pub fn parse_gdelt(json: &str) -> Result<Vec<RawArticle>, String> {
    if json.trim().is_empty() {
        return Ok(Vec::new()); // GDELT answers an empty body when nothing matches
    }
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("JSON GDELT invalide: {e}"))?;
    let arts = v.get("articles").and_then(|a| a.as_array()).cloned().unwrap_or_default();
    Ok(arts
        .iter()
        .map(|a| RawArticle {
            title: a["title"].as_str().unwrap_or("").trim().to_string(),
            url: a["url"].as_str().unwrap_or("").to_string(),
            summary: String::new(),
            author: a["domain"].as_str().unwrap_or("").to_string(),
            language: a["language"].as_str().unwrap_or("").to_string(),
            published: a["seendate"].as_str().and_then(parse_date),
            guid: String::new(),
        })
        .collect())
}

/// Financial Modeling Prep forex news JSON (array of {title, url, text, publishedDate, site}).
pub fn parse_fmp(json: &str) -> Result<Vec<RawArticle>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("JSON FMP invalide: {e}"))?;
    if let Some(msg) = v.get("Error Message").and_then(|m| m.as_str()) {
        return Err(format!("FMP: {msg}"));
    }
    let arr = v.as_array().ok_or("FMP: réponse inattendue (tableau attendu)")?;
    Ok(arr
        .iter()
        .map(|a| RawArticle {
            title: a["title"].as_str().unwrap_or("").to_string(),
            url: a["url"].as_str().unwrap_or("").to_string(),
            summary: a["text"].as_str().map(strip_tags).unwrap_or_default(),
            author: a["site"].as_str().or(a["publisher"].as_str()).unwrap_or("").to_string(),
            language: "en".into(),
            published: a["publishedDate"].as_str().and_then(parse_date),
            guid: String::new(),
        })
        .collect())
}

/// Calendar entry with forecast / previous / actual / revision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalendarEntry {
    pub id: String,
    pub event: String,
    pub country: String,
    pub currency: String,
    /// 1 low, 2 medium, 3 high.
    pub importance: u8,
    pub ts_ms: TimestampMs,
    pub forecast: Option<String>,
    pub previous: Option<String>,
    pub actual: Option<String>,
    pub revised: Option<String>,
    pub source: String,
}

/// Trading Economics calendar JSON.
pub fn parse_tradingeconomics(json: &str) -> Result<Vec<CalendarEntry>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("JSON Trading Economics invalide: {e}"))?;
    let arr = v.as_array().ok_or("Trading Economics: réponse inattendue (clé invalide ou plan insuffisant ?)")?;
    let s = |a: &serde_json::Value, k: &str| a.get(k).and_then(|x| x.as_str()).map(str::trim).filter(|x| !x.is_empty()).map(String::from);
    Ok(arr
        .iter()
        .filter_map(|a| {
            let ts = s(a, "Date").and_then(|d| parse_date(&d))?;
            Some(CalendarEntry {
                id: a.get("CalendarId").map(|x| x.to_string().trim_matches('"').to_string()).unwrap_or_default(),
                event: s(a, "Event").unwrap_or_default(),
                country: s(a, "Country").unwrap_or_default(),
                currency: s(a, "Currency").unwrap_or_default(),
                importance: a.get("Importance").and_then(|x| x.as_u64()).unwrap_or(0) as u8,
                ts_ms: ts,
                forecast: s(a, "Forecast").or_else(|| s(a, "TEForecast")),
                previous: s(a, "Previous"),
                actual: s(a, "Actual"),
                revised: s(a, "Revised"),
                source: "Trading Economics".into(),
            })
        })
        .collect())
}

// ------------------------------------------------------------------ analysis

const CATEGORY_RULES: &[(Category, &[&str])] = &[
    (Category::MonetaryPolicy, &["monetary policy", "policy rate", "rate decision", "fomc", "monetary policy committee", "mpc", "policy statement", "asset purchase", "quantitative", "tapering", "forward guidance", "rate cut", "rate hike", "holds rates", "keeps rates"]),
    (Category::InterestRates, &["interest rate", "rates unchanged", "basis points", "bps", "yield", "treasury yields", "bond yields", "funds rate"]),
    (Category::Inflation, &["inflation", "cpi", "consumer price", "pce", "producer price", "ppi", "hicp", "price index", "deflation"]),
    (Category::Employment, &["employment", "unemployment", "payroll", "nonfarm", "non-farm", "jobless", "labor market", "labour market", "jobs report", "wages"]),
    (Category::Gdp, &["gdp", "gross domestic product", "economic growth", "recession", "national accounts", "output"]),
    (Category::CentralBank, &["central bank", "federal reserve", "the fed", "ecb", "bank of england", "bank of japan", "swiss national bank", "bank of canada", "reserve bank", "governor", "lagarde", "powell", "bailey", "ueda", "speech"]),
    (Category::WarConflict, &["war", "missile", "military", "invasion", "airstrike", "attack", "troops", "conflict", "ceasefire"]),
    (Category::Sanctions, &["sanction", "ofac", "embargo", "designation", "export controls", "asset freeze"]),
    (Category::Energy, &["oil", "crude", "opec", "natural gas", "lng", "brent", "wti", "energy prices", "pipeline"]),
    (Category::Commodities, &["gold", "silver", "copper", "commodity", "commodities", "wheat", "iron ore"]),
    (Category::FinancialCrisis, &["bank run", "default", "bailout", "contagion", "liquidity crisis", "insolvency", "collapse", "systemic"]),
    (Category::TradePolicy, &["tariff", "trade deal", "trade war", "import duties", "trade balance", "wto", "exports", "imports"]),
    (Category::Banking, &["bank", "lender", "capital requirements", "stress test", "deposit"]),
    (Category::MarketRegulation, &["regulator", "regulation", "sec ", "esma", "fca", "supervision", "macroprudential"]),
    (Category::Government, &["government", "parliament", "election", "president", "prime minister", "budget", "fiscal", "treasury secretary", "shutdown"]),
    (Category::Geopolitical, &["geopolitic", "tensions", "summit", "diplomatic", "nato", "china", "russia", "middle east"]),
];

const CURRENCY_RULES: &[(&str, &[&str])] = &[
    ("USD", &["federal reserve", "fomc", "the fed", "powell", "u.s.", "united states", "us economy", "nonfarm", "payroll", "treasury", "dollar", "wall street", "bls", "bea", "pce"]),
    ("EUR", &["ecb", "european central bank", "euro area", "eurozone", "euro zone", "eurostat", "lagarde", "germany", "france", "italy", "spain", "euro "]),
    ("GBP", &["bank of england", "boe", "britain", "united kingdom", "u.k.", "uk economy", "bailey", "sterling", "pound", "gilts"]),
    ("JPY", &["bank of japan", "boj", "japan", "ueda", "yen", "jgb"]),
    ("CHF", &["swiss national bank", "snb", "switzerland", "swiss franc"]),
    ("CAD", &["bank of canada", "canada", "canadian", "loonie", "macklem"]),
    ("AUD", &["reserve bank of australia", "rba", "australia", "aussie dollar", "bullock"]),
    ("NZD", &["reserve bank of new zealand", "rbnz", "new zealand", "kiwi"]),
    ("XAU", &["gold", "bullion", "safe haven", "safe-haven"]),
];

const HAWKISH: &[&str] = &["hike", "raises", "raised", "raise rates", "tighten", "tightening", "hawkish", "higher for longer", "inflation remains elevated", "upside risks to inflation", "reduce balance sheet", "strong", "beat", "stronger than expected", "accelerat", "surge", "rise", "rises", "rose", "growth"];
const DOVISH: &[&str] = &["cut", "lower rates", "lowered rates", "ease", "easing", "dovish", "accommodative", "downside risks", "slowdown", "weaker than expected", "miss", "contraction", "decline", "fell", "falls", "drop", "recession", "unemployment rose"];
const SURPRISE: &[&str] = &["unexpected", "unexpectedly", "surprise", "surprising", "shock", "emergency", "unscheduled", "sudden", "abrupt", "intermeeting"];
const RUMOR: &[&str] = &["sources say", "people familiar", "reportedly", "rumor", "rumour", "according to sources", "unconfirmed", "could be", "said to be"];
const FORECAST: &[&str] = &[" expected", " expects", " forecast", " projected", " projection", " outlook", " preview", " consensus", " seen at", " estimates", " will likely"];
const OPINION: &[&str] = &["analysis", "opinion", "column", "commentary", "we think", "why ", "what to watch", "explainer", "view:"];

/// Lower-case text with every non-alphanumeric character turned into a space, padded.
fn normalise(text: &str) -> String {
    let t: String = text.to_lowercase().chars().map(|c| if c.is_alphanumeric() || c == '%' { c } else { ' ' }).collect();
    format!(" {} ", t.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// True when `kw` occurs at a word start. Keywords of 5+ letters may be followed by more
/// letters (stems: "sanction" matches "sanctions"); shorter ones must be whole words
/// ("war" does not match "Warren").
fn has_word(norm: &str, kw: &str) -> bool {
    let k = normalise(kw);
    let k = k.trim();
    if k.is_empty() {
        return false;
    }
    let needle = format!(" {k}");
    let mut from = 0;
    while let Some(i) = norm[from..].find(&needle) {
        let end = from + i + needle.len();
        let next = norm[end..].chars().next().unwrap_or(' ');
        if next == ' ' || k.chars().count() >= 5 {
            return true;
        }
        from = from + i + 1;
    }
    false
}

fn count(norm: &str, words: &[&str]) -> usize {
    words.iter().filter(|w| has_word(norm, w)).count()
}

pub fn classify(text: &str) -> (Category, Vec<String>) {
    let t = normalise(text);
    let mut best = (Category::Other, 0usize);
    let mut kws = Vec::new();
    for (cat, words) in CATEGORY_RULES {
        let hits: Vec<&str> = words.iter().copied().filter(|w| has_word(&t, w)).collect();
        kws.extend(hits.iter().map(|s| s.to_string()));
        // earlier rules win ties: they are the more specific market drivers
        if hits.len() > best.1 {
            best = (*cat, hits.len());
        }
    }
    kws.sort();
    kws.dedup();
    (best.0, kws)
}

pub fn currencies_of(text: &str, source_currencies: &[String]) -> Vec<String> {
    let t = normalise(text);
    let mut out: Vec<String> = source_currencies.to_vec();
    for (c, words) in CURRENCY_RULES {
        if words.iter().any(|w| has_word(&t, w)) {
            out.push(c.to_string());
        }
    }
    out.sort();
    out.dedup();
    out
}

fn entities_of(text: &str) -> Vec<String> {
    let names = [
        "Federal Reserve", "FOMC", "ECB", "Bank of England", "Bank of Japan", "Swiss National Bank", "Bank of Canada", "Reserve Bank of Australia", "Reserve Bank of New Zealand", "OPEC", "IMF", "World Bank", "Treasury", "Eurostat", "BLS", "BEA", "Powell", "Lagarde", "Bailey", "Ueda", "Macklem",
        "NATO", "China", "Russia", "Ukraine", "Iran", "Israel", "Saudi Arabia", "Japan", "Germany", "United States", "United Kingdom",
    ];
    let mut out: Vec<String> = names.iter().filter(|n| text.contains(*n)).map(|s| s.to_string()).collect();
    out.sort();
    out
}

fn sha_id(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update(b"|");
    }
    hex::encode(&h.finalize()[..12])
}

/// Analyse one raw article. Returns `Err` with the reason when it is not valid
/// (no title, no date, a date in the future, an insecure URL).
pub fn analyse(raw: &RawArticle, c: &ConnectorConfig, now: TimestampMs) -> Result<NewsItem, String> {
    let title = raw.title.trim();
    if title.len() < 8 {
        return Err("titre absent ou trop court".into());
    }
    let published = raw.published.ok_or("date de publication absente ou illisible")?;
    if published > now + 10 * 60_000 {
        return Err("date de publication dans le futur".into());
    }
    if !raw.url.is_empty() && !raw.url.starts_with("https://") && !raw.url.starts_with("http://") {
        return Err("URL invalide".into());
    }
    let summary: String = raw.summary.chars().take(400).collect();
    let text = format!("{title}. {summary}");
    let lower = normalise(&text);
    let (category, keywords) = classify(&text);
    let currencies = currencies_of(&text, &c.currencies);
    let hawkish = count(&lower, HAWKISH) as i32;
    let dovish = count(&lower, DOVISH) as i32;
    let tone = if hawkish + dovish > 0 { (hawkish - dovish) as f64 / (hawkish + dovish) as f64 } else { 0.0 };
    let surprise = count(&lower, SURPRISE) > 0;
    let statement = if count(&lower, RUMOR) > 0 {
        Statement::Rumor
    } else if count(&lower, OPINION) > 0 {
        Statement::Opinion
    } else if count(&lower, FORECAST) > 0 {
        Statement::Forecast
    } else if c.tier == SourceTier::Official {
        Statement::OfficialFact
    } else {
        Statement::ReportedFact
    };
    let novelty = if now - published < 3_600_000 { 1.0 } else if now - published < 86_400_000 { 0.7 } else { 0.4 };
    let statement_w = match statement {
        Statement::OfficialFact => 1.0,
        Statement::ReportedFact => 0.85,
        Statement::Forecast => 0.6,
        Statement::Opinion => 0.35,
        Statement::Rumor => 0.4,
    };
    let fx_relevance = if currencies.is_empty() { 0.5 } else { 1.0 };
    let importance = (category.weight() * c.tier.reliability() * novelty * statement_w * fx_relevance * if surprise { 1.25 } else { 1.0 }).min(1.0);
    let id = if raw.url.is_empty() { sha_id(&[&c.id, title, &published.to_string()]) } else { sha_id(&[&c.id, &raw.url]) };
    Ok(NewsItem {
        id: id.clone(),
        cluster_id: id,
        source_id: c.id.clone(),
        source_name: c.name.clone(),
        tier: c.tier,
        url: raw.url.clone(),
        title: title.to_string(),
        summary,
        author: raw.author.clone(),
        language: raw.language.clone(),
        published_ms: published,
        collected_ms: now,
        category,
        currencies,
        entities: entities_of(&text),
        keywords,
        importance,
        tone,
        hawkish,
        dovish,
        statement,
        surprise_words: surprise,
        verification: if c.tier == SourceTier::Official { "verified".into() } else { "single_source".into() },
    })
}

fn tokens(title: &str) -> HashSet<String> {
    const STOP: &[&str] = &["the", "a", "an", "of", "to", "in", "on", "for", "and", "or", "at", "by", "with", "as", "is", "are", "be", "its", "from", "after", "over", "says", "said"];
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2 && !STOP.contains(w))
        .map(String::from)
        .collect()
}

pub fn similarity(a: &str, b: &str) -> f64 {
    let (x, y) = (tokens(a), tokens(b));
    if x.is_empty() || y.is_empty() {
        return 0.0;
    }
    x.intersection(&y).count() as f64 / x.union(&y).count() as f64
}

/// Groups items about the same event (title similarity within 48 h). Keeps the first known
/// publication, counts each independent source once, marks contradictions between tones.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NewsStore {
    pub items: BTreeMap<String, NewsItem>,
    pub clusters: BTreeMap<String, Cluster>,
}

impl NewsStore {
    /// Insert an item; returns false when the same article was already known.
    pub fn insert(&mut self, mut item: NewsItem) -> bool {
        if self.items.contains_key(&item.id) {
            return false;
        }
        let window = 48 * 3_600_000;
        let found = self
            .clusters
            .values()
            .filter(|c| (c.first_published_ms - item.published_ms).abs() <= window)
            .map(|c| (similarity(&c.title, &item.title), c.id.clone()))
            .filter(|(s, _)| *s >= 0.55)
            .max_by(|a, b| a.0.total_cmp(&b.0));
        match found {
            Some((_, cid)) => {
                item.cluster_id = cid.clone();
                let c = self.clusters.get_mut(&cid).expect("cluster");
                if item.published_ms < c.first_published_ms {
                    c.first_published_ms = item.published_ms;
                    c.first_source = item.source_name.clone();
                }
                c.last_update_ms = c.last_update_ms.max(item.published_ms);
                if !c.sources.contains(&item.source_name) {
                    c.sources.push(item.source_name.clone());
                }
                c.items.push(item.id.clone());
                for cur in &item.currencies {
                    if !c.currencies.contains(cur) {
                        c.currencies.push(cur.clone());
                    }
                }
                c.official |= item.tier == SourceTier::Official;
                c.importance = c.importance.max(item.importance).max((c.importance + 0.1 * (c.sources.len() as f64 - 1.0)).min(1.0));
                let tones: Vec<f64> = c.items.iter().filter_map(|i| self.items.get(i)).map(|i| i.tone).chain(std::iter::once(item.tone)).collect();
                c.contradictory = tones.iter().any(|t| *t > 0.3) && tones.iter().any(|t| *t < -0.3);
                c.tone = tones.iter().sum::<f64>() / tones.len() as f64;
                c.verification = if c.official { "verified".into() } else if c.sources.len() >= 2 { "corroborated".into() } else { "single_source".into() };
            }
            None => {
                let c = Cluster {
                    id: item.id.clone(),
                    title: item.title.clone(),
                    first_published_ms: item.published_ms,
                    first_source: item.source_name.clone(),
                    last_update_ms: item.published_ms,
                    sources: vec![item.source_name.clone()],
                    items: vec![item.id.clone()],
                    category: item.category,
                    currencies: item.currencies.clone(),
                    importance: item.importance,
                    official: item.tier == SourceTier::Official,
                    tone: item.tone,
                    verification: item.verification.clone(),
                    contradictory: false,
                };
                self.clusters.insert(c.id.clone(), c);
            }
        }
        self.items.insert(item.id.clone(), item);
        true
    }

    /// Forget items and clusters older than `keep_ms` (they stay in the database).
    pub fn prune(&mut self, now: TimestampMs, keep_ms: i64) {
        self.items.retain(|_, i| now - i.published_ms <= keep_ms);
        let items = &self.items;
        self.clusters.retain(|_, c| c.items.iter().any(|i| items.contains_key(i)));
    }
}

// ------------------------------------------------------------------ instruments and shocks

/// Currencies an instrument is exposed to, including indirect drivers.
pub fn instrument_exposure(symbol: &str) -> Vec<String> {
    let s = symbol.to_uppercase();
    let mut out = Vec::new();
    for c in ["EUR", "USD", "GBP", "JPY", "CHF", "CAD", "AUD", "NZD", "XAU", "XAG"] {
        if s.contains(c) {
            out.push(c.to_string());
        }
    }
    if out.contains(&"XAU".to_string()) || out.contains(&"XAG".to_string()) {
        // gold: dollar, real rates, safe-haven demand
        if !out.contains(&"USD".to_string()) {
            out.push("USD".into());
        }
    }
    out
}

/// Categories that matter for an instrument beyond its currencies (e.g. geopolitics for gold, oil for CAD).
pub fn instrument_categories(symbol: &str) -> Vec<Category> {
    let s = symbol.to_uppercase();
    let mut v = vec![Category::MonetaryPolicy, Category::InterestRates, Category::Inflation, Category::Employment, Category::Gdp, Category::CentralBank, Category::FinancialCrisis];
    if s.contains("XAU") || s.contains("XAG") {
        v.extend([Category::Geopolitical, Category::WarConflict, Category::Sanctions]);
    }
    if s.contains("CAD") {
        v.push(Category::Energy);
    }
    if s.contains("AUD") || s.contains("NZD") {
        v.push(Category::Commodities);
    }
    v
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShockConfig {
    /// Look-back window for the article rate (minutes).
    pub window_min: i64,
    /// Baseline window (minutes) to compare against.
    pub baseline_min: i64,
    /// Article rate this many times the baseline (and at least `min_items`) = surge.
    pub surge_ratio: f64,
    pub min_items: usize,
    /// Importance at or above which one official item alone is a shock.
    pub official_importance: f64,
    /// Entries stay suspended this long after a shock (minutes).
    pub suspend_min: i64,
    /// Market confirmation: spread z-score / tick burst above these strengthen the shock.
    pub spread_z: f64,
    pub burst: f64,
}

impl Default for ShockConfig {
    fn default() -> Self {
        ShockConfig { window_min: 15, baseline_min: 240, surge_ratio: 4.0, min_items: 4, official_importance: 0.85, suspend_min: 10, spread_z: 3.0, burst: 3.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shock {
    pub ts_ms: TimestampMs,
    pub currencies: Vec<String>,
    pub score: f64,
    pub reasons: Vec<String>,
    pub cluster_ids: Vec<String>,
    pub until_ms: TimestampMs,
}

/// Shock detection for one currency set, from the clusters and the market reaction.
pub fn detect_shock(store: &NewsStore, currencies: &[String], market: Option<(f64, f64)>, now: TimestampMs, cfg: &ShockConfig) -> Option<Shock> {
    let relevant = |c: &Cluster| c.currencies.iter().any(|x| currencies.contains(x));
    let recent: Vec<&Cluster> = store.clusters.values().filter(|c| relevant(c) && now - c.last_update_ms <= cfg.window_min * 60_000 && c.last_update_ms <= now).collect();
    let base_n = store.clusters.values().filter(|c| relevant(c) && now - c.first_published_ms <= cfg.baseline_min * 60_000).count() as f64;
    let rate_now = recent.len() as f64 / cfg.window_min as f64;
    let rate_base = (base_n / cfg.baseline_min as f64).max(1.0 / cfg.baseline_min as f64);
    let mut score = 0.0f64;
    let mut reasons = Vec::new();
    if recent.len() >= cfg.min_items && rate_now >= cfg.surge_ratio * rate_base {
        score += 0.4;
        reasons.push(format!("{} événements en {} min (×{:.1} le rythme habituel)", recent.len(), cfg.window_min, rate_now / rate_base));
    }
    let official: Vec<&&Cluster> = recent.iter().filter(|c| c.official && c.importance >= cfg.official_importance).collect();
    if !official.is_empty() {
        score += 0.5;
        reasons.push(format!("publication officielle importante: « {} »", official[0].title));
    }
    if recent.iter().any(|c| store.items.get(&c.id).is_some_and(|i| i.surprise_words) && c.importance >= 0.6) {
        score += 0.2;
        reasons.push("termes de surprise / urgence dans une information importante".into());
    }
    if let Some((spread_z, burst)) = market {
        if spread_z >= cfg.spread_z || burst >= cfg.burst {
            score += if score > 0.0 { 0.3 } else { 0.1 };
            reasons.push(format!("réaction du marché: spread {spread_z:.1} écarts-types, rafale de ticks ×{burst:.1}"));
        }
    }
    if score < 0.5 {
        return None;
    }
    Some(Shock {
        ts_ms: now,
        currencies: currencies.to_vec(),
        score: score.min(1.0),
        reasons,
        cluster_ids: recent.iter().map(|c| c.id.clone()).collect(),
        until_ms: now + cfg.suspend_min * 60_000,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn(tier: SourceTier, cur: &[&str]) -> ConnectorConfig {
        rss("t", "Test source", tier, "https://x", cur, 10)
    }

    #[test]
    fn rss_and_atom_feeds_are_parsed_with_cdata_entities_and_dates() {
        let rss = r#"<?xml version="1.0"?><rss version="2.0"><channel><language>en</language>
          <item><title><![CDATA[Fed raises rates by 25 basis points]]></title><link>https://fed.gov/a</link>
          <description>&lt;p&gt;The FOMC &amp; staff...&lt;/p&gt;</description><pubDate>Wed, 02 Dec 2026 19:00:00 GMT</pubDate><guid>g1</guid></item>
          <item><title>ECB keeps rates unchanged</title><link>https://ecb.eu/b</link><pubDate>Wed, 02 Dec 2026 13:15:00 +0100</pubDate></item>
        </channel></rss>"#;
        let a = parse_feed(rss).unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].title, "Fed raises rates by 25 basis points");
        assert_eq!(a[0].summary, "The FOMC & staff...");
        assert_eq!(a[0].published, Some(1_796_238_000_000));
        assert_eq!(a[1].published, Some(1_796_213_700_000)); // 13:15 +01:00 = 12:15 UTC
        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><title>Bank of Japan statement</title><link href="https://boj.or.jp/x"/><updated>2026-12-02T10:00:00+09:00</updated><summary>Policy</summary></entry></feed>"#;
        let b = parse_feed(atom).unwrap();
        assert_eq!((b[0].url.as_str(), b[0].published), ("https://boj.or.jp/x", Some(1_796_173_200_000))); // 10:00 +09:00 = 01:00 UTC
        assert!(parse_feed("<html>nope</html>").is_err());
        assert_eq!(parse_date("Wed, 02 Dec 2026 14:00:00 EST"), Some(1_796_238_000_000));
        assert_eq!(parse_date("20261202T190000Z"), Some(1_796_238_000_000));
    }

    #[test]
    fn analysis_classifies_maps_currencies_and_separates_statement_types() {
        let now = 1_796_238_000_000;
        let raw = RawArticle { title: "Federal Reserve raises interest rate unexpectedly".into(), url: "https://fed.gov/a".into(), published: Some(now - 60_000), ..Default::default() };
        let i = analyse(&raw, &conn(SourceTier::Official, &["USD"]), now).unwrap();
        assert!(matches!(i.category, Category::MonetaryPolicy | Category::InterestRates | Category::CentralBank));
        assert!(i.currencies.contains(&"USD".to_string()));
        assert_eq!(i.statement, Statement::OfficialFact);
        assert!(i.surprise_words && i.importance > 0.8 && i.tone > 0.0);
        let rumor = RawArticle { title: "ECB could cut rates, sources say".into(), url: "https://m/x".into(), published: Some(now), ..Default::default() };
        let r = analyse(&rumor, &conn(SourceTier::Media, &[]), now).unwrap();
        assert_eq!(r.statement, Statement::Rumor);
        assert!(r.currencies.contains(&"EUR".to_string()));
        assert!(r.importance < i.importance);
        // invalid items are refused with a reason
        assert!(analyse(&RawArticle { title: "x".into(), published: Some(now), ..Default::default() }, &conn(SourceTier::Media, &[]), now).is_err());
        assert!(analyse(&RawArticle { title: "A long enough title".into(), published: None, ..Default::default() }, &conn(SourceTier::Media, &[]), now).is_err());
        assert!(analyse(&RawArticle { title: "A long enough title".into(), published: Some(now + 86_400_000), ..Default::default() }, &conn(SourceTier::Media, &[]), now).is_err());
    }

    #[test]
    fn keywords_match_whole_words_not_fragments() {
        let (c, _) = classify("Remembering Warren Buffett: leaders mourn investing legend");
        assert_ne!(c, Category::WarConflict);
        assert_eq!(classify("Missile strikes as war escalates").0, Category::WarConflict);
        assert_eq!(classify("New sanctions on oil exports").0, Category::Sanctions);
        assert!(!currencies_of("Federal budget talks in Ottawa", &[]).contains(&"USD".to_string()) || currencies_of("Federal budget talks in Ottawa", &[]).is_empty());
        assert!(currencies_of("The Fed and the U.S. economy", &[]).contains(&"USD".to_string()));
        assert!(currencies_of("Bank of Canada", &[]).contains(&"CAD".to_string()));
    }

    #[test]
    fn duplicates_are_grouped_first_publication_kept_and_corroboration_counted() {
        let now = 1_796_238_000_000;
        let mut st = NewsStore::default();
        let mk = |title: &str, url: &str, src: &str, tier, t| {
            let mut c = conn(tier, &[]);
            c.name = src.into();
            c.id = src.into();
            analyse(&RawArticle { title: title.into(), url: url.into(), published: Some(t), ..Default::default() }, &c, now).unwrap()
        };
        assert!(st.insert(mk("Bank of Canada cuts policy rate to 2.25%", "https://a/1", "FXStreet", SourceTier::Media, now - 120_000)));
        assert!(st.insert(mk("Bank of Canada cuts its policy rate to 2.25 %", "https://b/2", "CNBC", SourceTier::Media, now - 60_000)));
        assert!(st.insert(mk("Bank of Canada cuts policy rate to 2.25 per cent", "https://boc/3", "Bank of Canada", SourceTier::Official, now - 300_000)));
        assert!(!st.insert(mk("Bank of Canada cuts policy rate to 2.25%", "https://a/1", "FXStreet", SourceTier::Media, now - 120_000)), "same article");
        assert!(st.insert(mk("Gold climbs as safe-haven demand rises", "https://a/9", "FXStreet", SourceTier::Media, now)));
        assert_eq!(st.clusters.len(), 2);
        let c = st.clusters.values().find(|c| c.sources.len() == 3).unwrap();
        assert_eq!(c.first_source, "Bank of Canada");
        assert_eq!(c.verification, "verified");
        assert!(c.currencies.contains(&"CAD".to_string()));
    }

    #[test]
    fn shocks_need_official_or_surging_news_and_market_confirmation_strengthens() {
        let now = 1_796_238_000_000;
        let mut st = NewsStore::default();
        let off = analyse(&RawArticle { title: "Federal Reserve announces emergency rate cut".into(), url: "https://fed/1".into(), published: Some(now - 60_000), ..Default::default() }, &conn(SourceTier::Official, &["USD"]), now).unwrap();
        st.insert(off);
        let usd = vec!["USD".to_string()];
        let s = detect_shock(&st, &usd, Some((4.0, 5.0)), now, &ShockConfig::default()).expect("shock");
        assert!(s.score >= 0.8 && s.until_ms > now && s.reasons.len() >= 2);
        assert!(detect_shock(&st, &["JPY".to_string()], None, now, &ShockConfig::default()).is_none());
        // a market move alone is not a news shock
        assert!(detect_shock(&NewsStore::default(), &usd, Some((9.0, 9.0)), now, &ShockConfig::default()).is_none());
        assert_eq!(instrument_exposure("XAUUSD"), vec!["USD".to_string(), "XAU".to_string()]);
        assert!(instrument_categories("XAUUSD").contains(&Category::WarConflict));
    }

    #[test]
    fn provider_payloads_are_parsed_and_errors_reported() {
        let g = parse_gdelt(r#"{"articles":[{"url":"https://n/1","title":"OPEC agrees output cut","seendate":"20261202T180000Z","domain":"n.com","language":"English"}]}"#).unwrap();
        assert_eq!((g.len(), g[0].published), (1, Some(1_796_234_400_000)));
        assert!(parse_gdelt("").unwrap().is_empty());
        let te = parse_tradingeconomics(r#"[{"CalendarId":"1","Date":"2026-12-04T13:30:00","Country":"United States","Event":"Non Farm Payrolls","Currency":"USD","Importance":3,"Actual":"","Previous":"150K","Forecast":"180K","Revised":""}]"#).unwrap();
        assert_eq!((te[0].importance, te[0].actual.clone(), te[0].previous.as_deref()), (3, None, Some("150K")));
        assert!(parse_tradingeconomics(r#"{"message":"invalid key"}"#).is_err());
        assert!(parse_fmp(r#"{"Error Message":"Invalid API KEY."}"#).unwrap_err().contains("Invalid"));
        let f = parse_fmp(r#"[{"title":"EUR/USD rises","url":"https://f/1","text":"x","publishedDate":"2026-12-02 18:00:00","site":"fxs"}]"#).unwrap();
        assert_eq!(f[0].published, Some(1_796_234_400_000));
    }
}

// ------------------------------------------------------------------ fetching

/// What one connector run produced.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FetchOutcome {
    pub articles: Vec<RawArticle>,
    pub calendar: Vec<CalendarEntry>,
    pub latency_ms: u64,
    pub bytes: usize,
}

/// Why a connector produced nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FetchError {
    /// The API key environment variable is not set: nothing is attempted.
    ConfigurationRequired(String),
    /// HTTP 429 or a provider's rate-limit message.
    RateLimited(String),
    /// HTTP 401/403: access refused (bad key, plan too low, or automated clients refused).
    Refused(String),
    Network(String),
    Parse(String),
}

impl FetchError {
    pub fn label(&self) -> String {
        match self {
            FetchError::ConfigurationRequired(v) => format!("CONFIGURATION REQUIRED: variable d'environnement {v} absente"),
            FetchError::RateLimited(m) => format!("limite de requêtes atteinte: {m}"),
            FetchError::Refused(m) => format!("accès refusé: {m}"),
            FetchError::Network(m) => format!("réseau: {m}"),
            FetchError::Parse(m) => format!("format: {m}"),
        }
    }
}

/// Fetch one connector (blocking; call it outside the engine loop).
pub fn fetch_connector(c: &ConnectorConfig) -> Result<FetchOutcome, FetchError> {
    let mut url = c.url.clone();
    if !c.key_env.is_empty() {
        let key = std::env::var(&c.key_env).ok().filter(|k| !k.trim().is_empty()).ok_or_else(|| FetchError::ConfigurationRequired(c.key_env.clone()))?;
        url = url.replace("{key}", key.trim());
    }
    if !url.starts_with("https://") {
        return Err(FetchError::Network("seules les adresses https:// sont acceptées".into()));
    }
    let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(20)).redirects(5).user_agent("AEGIS-News/3.0").build();
    let started = std::time::Instant::now();
    let body = match agent.get(&url).call() {
        Ok(r) => {
            let mut buf = Vec::new();
            use std::io::Read;
            r.into_reader().take(4 * 1024 * 1024).read_to_end(&mut buf).map_err(|e| FetchError::Network(e.to_string()))?;
            String::from_utf8_lossy(&buf).into_owned()
        }
        // Never echo the URL: it may contain the API key.
        Err(ureq::Error::Status(429, _)) => return Err(FetchError::RateLimited("HTTP 429".into())),
        Err(ureq::Error::Status(code @ (401 | 403), _)) => return Err(FetchError::Refused(format!("HTTP {code}"))),
        Err(ureq::Error::Status(code, _)) => return Err(FetchError::Network(format!("HTTP {code}"))),
        Err(ureq::Error::Transport(t)) => return Err(FetchError::Network(t.kind().to_string())),
    };
    let latency_ms = started.elapsed().as_millis() as u64;
    let bytes = body.len();
    let mut out = FetchOutcome { latency_ms, bytes, ..Default::default() };
    match c.kind {
        ConnectorKind::Rss => out.articles = parse_feed(&body).map_err(FetchError::Parse)?,
        ConnectorKind::Gdelt => {
            if body.contains("Please limit requests") {
                return Err(FetchError::RateLimited("GDELT: une requête toutes les 5 s au plus".into()));
            }
            out.articles = parse_gdelt(&body).map_err(FetchError::Parse)?
        }
        ConnectorKind::Fmp => out.articles = parse_fmp(&body).map_err(|e| if e.contains("Invalid") || e.contains("Limit") { FetchError::Refused(e) } else { FetchError::Parse(e) })?,
        ConnectorKind::TradingEconomics => out.calendar = parse_tradingeconomics(&body).map_err(FetchError::Parse)?,
    }
    Ok(out)
}

#[cfg(test)]
mod live {
    use super::*;

    /// Network test (run with `--ignored`): every default connector answers or reports why.
    #[test]
    #[ignore]
    fn default_connectors_live() {
        let now = aegis_types::now_ms();
        for c in default_connectors() {
            match fetch_connector(&c) {
                Ok(o) => {
                    let ok = o.articles.iter().filter_map(|a| analyse(a, &c, now).ok()).count();
                    eprintln!("OK   {:<18} {:>4} articles ({ok} valides), {} calendrier, {} ms, {} octets", c.id, o.articles.len(), o.calendar.len(), o.latency_ms, o.bytes);
                }
                Err(e) => eprintln!("FAIL {:<18} {}", c.id, e.label()),
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }
}
