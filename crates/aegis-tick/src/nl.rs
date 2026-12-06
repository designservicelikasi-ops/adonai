//! From a sentence (French, some English) to a [`RuleSpec`] proposal.
//!
//! This is a deterministic vocabulary parser, not a language model: it recognises the
//! measures, directions, comparisons, numbers and persistence words listed below, says
//! what it understood, which defaults it ASSUMED (to be checked by the user), and which
//! parts it did not understand. The result is only a proposal: it is shown, edited and
//! tested before anything is saved.

use crate::rules::{Combine, Condition, Op, RuleSet, RuleSpec};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NlProposal {
    pub spec: RuleSpec,
    /// Each recognised clause and the rule it produced.
    pub understood: Vec<String>,
    /// Defaults chosen where the sentence gave no value.
    pub assumptions: Vec<String>,
    /// Clauses with no recognised measure.
    pub unrecognized: Vec<String>,
    /// Rules as they will be presented (see [`RuleSpec::describe`]).
    pub rules: Vec<String>,
    /// Validation result of the proposal ("ok" or the error).
    pub validation: String,
}

/// Lower-case, accents removed, apostrophes → spaces.
pub fn normalize(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' | 'À' | 'Â' => 'a',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' => 'e',
            'î' | 'ï' | 'Î' => 'i',
            'ô' | 'ö' | 'Ô' => 'o',
            'ù' | 'û' | 'ü' | 'Û' => 'u',
            'ç' | 'Ç' => 'c',
            '\'' | '’' => ' ',
            c => c.to_ascii_lowercase(),
        })
        .collect()
}

/// Numbers in a clause ("1,5" and "0.5" accepted).
pub fn numbers(s: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<f64>| {
        let t = cur.trim_end_matches(['.', ',']).replace(',', ".");
        if let Ok(v) = t.parse::<f64>() {
            out.push(v);
        }
        cur.clear();
    };
    for c in s.chars() {
        if c.is_ascii_digit() || ((c == '.' || c == ',') && !cur.is_empty()) || (c == '-' && cur.is_empty()) {
            cur.push(c);
        } else {
            flush(&mut cur, &mut out);
        }
    }
    flush(&mut cur, &mut out);
    out.retain(|v| v.is_finite());
    out
}

fn has(s: &str, words: &[&str]) -> bool {
    words.iter().any(|w| s.contains(w))
}

fn below(s: &str) -> bool {
    has(s, &["inferieur", "sous ", "moins de", "moins que", "en dessous", "en-dessous", "<", "below", "under", "ne depasse pas", "reste bas", "faible", "basse", "petit"])
}

fn above(s: &str) -> bool {
    has(s, &["superieur", "au-dessus", "au dessus", "plus de", "plus que", ">", "above", "over", "depasse", "eleve", "fort", "haute", "grand"])
}

fn split_clauses(s: &str) -> Vec<String> {
    let mut parts = vec![s.to_string()];
    for sep in [";", ",", " et que ", " et qu ", " et ", " lorsque ", " lorsqu ", " quand ", " si ", " alors que ", " tant que ", " puis ", " avec ", " and ", " when ", " if "] {
        parts = parts.iter().flat_map(|p| p.split(sep).map(|x| x.to_string()).collect::<Vec<_>>()).collect();
    }
    parts.into_iter().map(|p| p.trim().trim_start_matches("que ").trim_start_matches("qu ").trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// Parse a description into a rule proposal.
pub fn parse_strategy(text: &str) -> NlProposal {
    let n = normalize(text);
    let mut understood = Vec::new();
    let mut assumptions = Vec::new();
    let mut unrecognized = Vec::new();
    let mut spec = RuleSpec { name: name_from(text), description: text.trim().chars().take(2_000).collect(), ..Default::default() };

    // ---- direction
    let buy = has(&n, &["achet", "achat", "buy", "long", "haussi"]);
    let sell = has(&n, &["vend", "vente", "sell", "short", "baissi"]);
    let both = has(&n, &["deux sens", "les deux", "both", "dans un sens comme dans l autre", "achat et vente", "acheter et vendre"]);
    let (want_buy, mirror) = match (buy, sell, both) {
        (_, _, true) | (true, true, _) => {
            understood.push("sens : achat et vente (la vente est le miroir de l'achat)".into());
            (true, true)
        }
        (false, true, false) => {
            understood.push("sens : vente".into());
            (false, false)
        }
        (true, false, false) => {
            understood.push("sens : achat".into());
            (true, false)
        }
        _ => {
            assumptions.push("aucun sens indiqué : achat ET vente supposés (vente en miroir)".into());
            (true, true)
        }
    };
    // Conditions are written for the BUY side (or SELL only), signed measures oriented.
    let sign = if want_buy { 1.0 } else { -1.0 };
    let signed = |v: f64| v * sign;
    let gt_or_lt = |for_buy: Op| if want_buy { for_buy } else { flip(for_buy) };

    // ---- persistence
    let mut persist = 0u32;
    if has(&n, &["persist", "plusieurs observations", "observations", "confirm", "consecuti", "pendant plusieurs", "plusieurs fois", "durablement"]) {
        let nums_near: Vec<f64> = n.split("observation").next().map(numbers).unwrap_or_default();
        persist = match nums_near.last() {
            Some(v) if *v >= 1.0 && *v <= 100.0 && n.contains("observation") => *v as u32,
            _ => {
                assumptions.push("« plusieurs observations » : 3 observations consécutives supposées".into());
                3
            }
        };
        understood.push(format!("persistance : chaque condition doit tenir {persist} observations consécutives"));
    }

    let mut conds: Vec<Condition> = Vec::new();
    let add = |c: Condition, what: String, conds: &mut Vec<Condition>, understood: &mut Vec<String>| {
        understood.push(what);
        conds.push(c);
    };
    let c = |m: &str, op: Op, v: f64| Condition { measure: m.into(), op, value: v, value2: 0.0, persist: 0 };

    for clause in split_clauses(&n) {
        let nums = numbers(&clause);
        let num = nums.first().copied();
        let before = conds.len();
        let neg_dir = has(&clause, &["diminue", "ralenti", "baisse", "faibli", "decrois", "retombe", "slow"]);
        if has(&clause, &["vitesse", "velocity", "speed", "rapidite"]) {
            if neg_dir {
                add(c("acceleration_2s", gt_or_lt(Op::Lt), 0.0), format!("« {clause} » → la vitesse ralentit (accélération 2 s de signe contraire)"), &mut conds, &mut understood);
            } else {
                let v = match num {
                    Some(v) if v > 0.0 => v,
                    _ => {
                        assumptions.push("seuil de vitesse non donné : 2 pts/s sur 2 s supposés".into());
                        2.0
                    }
                };
                add(c("velocity_2s", gt_or_lt(Op::Gt), signed(v)), format!("« {clause} » → vitesse des ticks 2 s {} {:.2} pts/s", if want_buy { ">" } else { "<" }, signed(v)), &mut conds, &mut understood);
                if has(&clause, &["augmente", "accelere", "hausse", "croit", "monte", "increas", "rise"]) {
                    add(c("acceleration_2s", gt_or_lt(Op::Gt), 0.0), "« la vitesse augmente » → accélération 2 s dans le sens du mouvement".into(), &mut conds, &mut understood);
                }
            }
        } else if has(&clause, &["accelera"]) {
            add(c("acceleration_2s", gt_or_lt(if neg_dir { Op::Lt } else { Op::Gt }), signed(num.unwrap_or(0.0))), format!("« {clause} » → accélération 2 s"), &mut conds, &mut understood);
        } else if clause.contains("spread") {
            if has(&clause, &["stable", "normal", "ne s elargit pas", "ne s ecarte pas"]) {
                add(c("spread_z", Op::Lt, num.unwrap_or(1.5)), format!("« {clause} » → variation du spread (z) < {}", num.unwrap_or(1.5)), &mut conds, &mut understood);
            } else if above(&clause) && !below(&clause) {
                let v = num.unwrap_or(spec.exits.max_spread_points);
                add(c("spread_points", Op::Gt, v), format!("« {clause} » → spread > {v} pts"), &mut conds, &mut understood);
            } else {
                let v = match num {
                    Some(v) if v > 0.0 => v,
                    _ => {
                        assumptions.push(format!("« mon seuil » de spread non chiffré : {} points supposés (à régler)", 20));
                        20.0
                    }
                };
                spec.exits.max_spread_points = spec.exits.max_spread_points.min(v.max(0.1));
                add(c("spread_points", Op::Lt, v), format!("« {clause} » → spread < {v} pts"), &mut conds, &mut understood);
            }
        } else if has(&clause, &["mouvement persiste", "persistance", "le mouvement continue", "directionnel", "persiste"]) {
            add(c("persistence_2s", Op::Gt, num.filter(|v| *v > 0.0 && *v < 1.0).unwrap_or(0.6)), "« le mouvement persiste » → persistance directionnelle 2 s > 0,6".into(), &mut conds, &mut understood);
            add(c("displacement_2s", gt_or_lt(Op::Gt), 0.0), "… dans le sens de l'entrée (déplacement 2 s)".into(), &mut conds, &mut understood);
        } else if clause.contains("momentum") {
            let v = num.unwrap_or(if has(&clause, &["fort", "strong"]) { 2.5 } else { 1.5 });
            add(c("momentum_2s", gt_or_lt(Op::Gt), signed(v)), format!("« {clause} » → momentum normalisé 2 s {} {}", if want_buy { ">" } else { "<" }, signed(v)), &mut conds, &mut understood);
        } else if has(&clause, &["frequence", "nombre de ticks", "activite", "rythme"]) {
            if neg_dir {
                add(c("speed_change", Op::Lt, 0.0), format!("« {clause} » → le rythme des ticks ralentit"), &mut conds, &mut understood);
            } else {
                let v = num.unwrap_or(2.0);
                add(c("frequency_2s", Op::Gt, v), format!("« {clause} » → fréquence 2 s > {v} ticks/s"), &mut conds, &mut understood);
            }
        } else if has(&clause, &["rafale", "brusque", "soudain", "spike", "burst", "mouvement rapide"]) {
            add(c("burst", Op::Gt, num.unwrap_or(1.5)), format!("« {clause} » → rafale (fréquence 1 s / longue) > {}", num.unwrap_or(1.5)), &mut conds, &mut understood);
        } else if has(&clause, &["volatilite", "volatility"]) {
            let v = num.unwrap_or(if below(&clause) { 2.0 } else { 1.0 });
            let op = if below(&clause) { Op::Lt } else { Op::Gt };
            if num.is_none() {
                assumptions.push(format!("seuil de micro-volatilité non donné : {v} pts supposés"));
            }
            add(c("micro_volatility_10s", op, v), format!("« {clause} » → micro-volatilité 10 s {} {v} pts", op.symbol()), &mut conds, &mut understood);
        } else if has(&clause, &["desequilibre", "pression achet", "pression vend", "imbalance"]) {
            add(c("imbalance_2s", gt_or_lt(Op::Gt), signed(num.unwrap_or(0.3))), format!("« {clause} » → déséquilibre des ticks 2 s (compte de variations, pas un volume)"), &mut conds, &mut understood);
        } else if clause.contains("rsi") {
            let v = nums.iter().copied().find(|x| *x > 1.0 && *x < 100.0);
            let (op, val) = if clause.contains("survendu") || clause.contains("oversold") {
                (Op::Lt, v.unwrap_or(30.0))
            } else if clause.contains("surachet") || clause.contains("overbought") {
                (Op::Gt, v.unwrap_or(70.0))
            } else if below(&clause) {
                (Op::Lt, v.unwrap_or(30.0))
            } else {
                (Op::Gt, v.unwrap_or(55.0))
            };
            // RSI thresholds are absolute: written as stated, whatever the side.
            add(c("rsi", op, val), format!("« {clause} » → RSI {} {val}", op.symbol()), &mut conds, &mut understood);
        } else if has(&clause, &["ema", "moyenne mobile", "moyennes mobiles", "tendance"]) {
            let ns: Vec<usize> = nums.iter().filter(|v| **v >= 2.0 && **v <= 400.0 && v.fract() == 0.0).map(|v| *v as usize).collect();
            if ns.len() >= 2 && ns[0] != ns[1] {
                spec.indicators.ema_fast = ns[0].min(ns[1]);
                spec.indicators.ema_slow = ns[0].max(ns[1]);
            }
            // As stated: "au-dessus"/"haussière" → EMA fast > slow, "sous"/"baissière" → <.
            let down = has(&clause, &["baissier", "baisse", "en dessous", "sous", "inferieure", "below"]);
            let op = if down { Op::Lt } else { Op::Gt };
            add(c("ema_gap_atr", op, 0.0), format!("« {clause} » → EMA{} {} EMA{} (bougies clôturées)", spec.indicators.ema_fast, if op == Op::Gt { ">" } else { "<" }, spec.indicators.ema_slow), &mut conds, &mut understood);
        } else if has(&clause, &["cassure", "breakout", "casse"]) {
            add(c("breakout_10s", gt_or_lt(Op::Gt), 0.0), format!("« {clause} » → cassure de l'extrême des 10 dernières secondes"), &mut conds, &mut understood);
        } else if has(&clause, &["retourn", "rebond", "reversal"]) {
            add(c("reversal_2s", gt_or_lt(Op::Gt), 0.0), format!("« {clause} » → retournement sur 2 s"), &mut conds, &mut understood);
        } else if has(&clause, &["contexte", "multi-unite", "unites superieures", "h1"]) {
            add(c("mtf_bias", gt_or_lt(Op::Gt), signed(0.3)), format!("« {clause} » → contexte multi-unités favorable (≥ 0,3)"), &mut conds, &mut understood);
        } else if has(&clause, &["actualite", "news", "annonce"]) {
            add(c("news_blocked", Op::Lt, 0.5), format!("« {clause} » → pas d'actualité bloquante"), &mut conds, &mut understood);
        }
        // ---- exits (may share a clause with nothing else)
        if has(&clause, &["take profit", "objectif de", "cible de", "tp de", "tp a", "gagner"]) && num.is_some_and(|v| v > 0.0) {
            spec.exits.tp_min_points = num.unwrap_or(10.0).max(1.0);
            spec.exits.tp_vol_mult = 0.0;
            understood.push(format!("cible : {} points", spec.exits.tp_min_points));
        } else if has(&clause, &["sans stop", "pas de stop", "aucun stop", "without stop", "no stop"]) {
            spec.exits.no_individual_stop = true;
            understood.push("SANS stop-loss individuel (RISQUE ÉLEVÉ ; le stop d'urgence du Risk Guardian reste posé)".into());
        } else if has(&clause, &["stop loss", "stop-loss", "stop de", "sl de", "perte maximale de"]) && num.is_some_and(|v| v > 0.0) {
            let sl = num.unwrap_or(15.0).max(1.0);
            spec.exits.sl_min_points = sl;
            spec.exits.sl_to_tp = (sl / spec.exits.tp_min_points.max(1.0)).clamp(0.3, 10.0);
            understood.push(format!("stop : {sl} points"));
        } else if conds.len() == before
            && !has(&clause, &["achet", "vend", "acheter", "vendre", "buy", "sell", "observation", "persist", "strategie", "cree", "teste", "basee", "plusieurs"])
            && clause.split_whitespace().count() > 1
        {
            unrecognized.push(clause.clone());
        }
    }
    if persist > 0 {
        for c in conds.iter_mut() {
            c.persist = persist;
        }
    }
    let set = RuleSet { combine: if n.contains(" ou ") && !n.contains(" et ") { Combine::Any } else { Combine::All }, conditions: conds };
    if want_buy {
        spec.buy = Some(set);
        spec.mirror_sell = mirror;
    } else {
        spec.sell = Some(set);
    }
    let rules = spec.describe();
    let validation = match spec.validate() {
        Ok(()) => "ok".to_string(),
        Err(e) => e,
    };
    NlProposal { spec, understood, assumptions, unrecognized, rules, validation }
}

fn flip(op: Op) -> Op {
    match op {
        Op::Gt => Op::Lt,
        Op::Ge => Op::Le,
        Op::Lt => Op::Gt,
        Op::Le => Op::Ge,
        o => o,
    }
}

fn name_from(text: &str) -> String {
    let t: String = text.trim().chars().take(60).collect();
    if t.is_empty() {
        "Stratégie personnelle".into()
    } else if text.trim().chars().count() > 60 {
        format!("{}…", t.trim_end())
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_directive_example_becomes_structured_rules() {
        let p = parse_strategy("Acheter lorsque la vitesse des ticks augmente, que le spread reste inférieur à mon seuil et que le mouvement persiste pendant plusieurs observations.");
        assert_eq!(p.validation, "ok", "{p:?}");
        let buy = p.spec.buy.as_ref().unwrap();
        let ms: Vec<&str> = buy.conditions.iter().map(|c| c.measure.as_str()).collect();
        assert!(ms.contains(&"velocity_2s") && ms.contains(&"acceleration_2s") && ms.contains(&"spread_points") && ms.contains(&"persistence_2s"), "{ms:?}");
        assert!(buy.conditions.iter().all(|c| c.persist == 3), "plusieurs observations = 3");
        assert!(!p.spec.mirror_sell, "achat seulement");
        assert!(p.assumptions.iter().any(|a| a.contains("mon seuil")), "{:?}", p.assumptions);
        assert!(p.assumptions.iter().any(|a| a.contains("3 observations")));
        assert!(p.rules[0].starts_with("ACHETER lorsque"));
        // The proposal really runs.
        assert!(crate::rules::RuleStrategy::new("custom_exemple", p.spec.clone()).is_ok());
    }

    #[test]
    fn numbers_directions_and_exits() {
        let p = parse_strategy("Vendre quand le RSI est au-dessus de 70 et que le spread est inférieur à 12 points, take profit de 15 points, stop de 20 points");
        let sell = p.spec.sell.as_ref().unwrap();
        assert!(p.spec.buy.is_none());
        let rsi = sell.conditions.iter().find(|c| c.measure == "rsi").unwrap();
        // RSI thresholds are absolute: "au-dessus de 70" stays rsi > 70 on the SELL side.
        assert_eq!((rsi.op, rsi.value), (Op::Gt, 70.0));
        let spread = sell.conditions.iter().find(|c| c.measure == "spread_points").unwrap();
        assert_eq!((spread.op, spread.value), (Op::Lt, 12.0));
        assert_eq!(p.spec.exits.tp_min_points, 15.0);
        assert_eq!(p.spec.exits.sl_min_points, 20.0);
        assert_eq!(numbers("1,5 et 0.25 puis -3"), vec![1.5, 0.25, -3.0]);
    }

    #[test]
    fn unknown_words_are_reported_not_invented() {
        let p = parse_strategy("Acheter quand la lune est pleine");
        assert_eq!(p.unrecognized, vec!["la lune est pleine".to_string()]);
        assert!(p.validation != "ok", "no condition: invalid proposal");
        let p = parse_strategy("acheter et vendre quand le momentum est fort, sans stop");
        assert!(p.spec.mirror_sell && p.spec.exits.no_individual_stop);
        assert_eq!(p.spec.buy.as_ref().unwrap().conditions[0].value, 2.5);
    }
}
