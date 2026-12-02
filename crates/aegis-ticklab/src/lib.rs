//! AEGIS TICK DATA LAB — tick archive for replay, backtests and learning.
//!
//! Ticks are written in **batches** (configurable size or age) as compressed files:
//!
//! ```text
//! <root>/<SYMBOL>/<YYYY-MM-DD>/<first_ts>-<last_ts>-<count>.atk.gz   (data)
//! <root>/<SYMBOL>/<YYYY-MM-DD>/<first_ts>-<last_ts>-<count>.json     (manifest)
//! ```
//!
//! The encoding is lossless (delta + varint, prices as integer points when they sit on
//! the point grid, raw `f64` otherwise). Each batch carries the SHA-256 of its decoded
//! content and of its compressed file. A batch is **read back and compared** with the
//! ticks it came from before the writer forgets them: raw data is never dropped
//! before its archive is proven reconstructible.

use aegis_tick::{RichTick, TickQuality, TickSource};
use aegis_types::TimestampMs;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 4] = b"ATK1";

#[derive(Debug)]
pub enum LabError {
    Io(String),
    Corrupt(String),
}

impl std::error::Error for LabError {}

impl std::fmt::Display for LabError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LabError::Io(e) => write!(f, "erreur disque: {e}"),
            LabError::Corrupt(e) => write!(f, "archive corrompue: {e}"),
        }
    }
}

impl From<std::io::Error> for LabError {
    fn from(e: std::io::Error) -> Self {
        LabError::Io(e.to_string())
    }
}

// ------------------------------------------------------------------ varints

fn put_uv(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn put_iv(out: &mut Vec<u8>, v: i64) {
    put_uv(out, ((v << 1) ^ (v >> 63)) as u64);
}

struct Rd<'a> {
    b: &'a [u8],
    i: usize,
}

impl Rd<'_> {
    fn uv(&mut self) -> Result<u64, LabError> {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let byte = *self.b.get(self.i).ok_or_else(|| LabError::Corrupt("fin de données inattendue".into()))?;
            self.i += 1;
            v |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return Ok(v);
            }
            shift += 7;
            if shift > 63 {
                return Err(LabError::Corrupt("entier trop long".into()));
            }
        }
    }
    fn iv(&mut self) -> Result<i64, LabError> {
        let u = self.uv()?;
        Ok(((u >> 1) as i64) ^ -((u & 1) as i64))
    }
    fn bytes(&mut self, n: usize) -> Result<&[u8], LabError> {
        let s = self.b.get(self.i..self.i + n).ok_or_else(|| LabError::Corrupt("fin de données inattendue".into()))?;
        self.i += n;
        Ok(s)
    }
    fn f64(&mut self) -> Result<f64, LabError> {
        let s = self.bytes(8)?;
        Ok(f64::from_le_bytes(s.try_into().expect("8 bytes")))
    }
}

fn source_code(s: TickSource) -> u8 {
    match s {
        TickSource::Live => 0,
        TickSource::Recovered => 1,
        TickSource::Archive => 2,
        TickSource::Simulated => 3,
    }
}
fn source_of(c: u8) -> TickSource {
    match c {
        1 => TickSource::Recovered,
        2 => TickSource::Archive,
        3 => TickSource::Simulated,
        _ => TickSource::Live,
    }
}
fn quality_code(q: TickQuality) -> u8 {
    match q {
        TickQuality::Ok => 0,
        TickQuality::Suspect => 1,
        TickQuality::AfterGap => 2,
    }
}
fn quality_of(c: u8) -> TickQuality {
    match c {
        1 => TickQuality::Suspect,
        2 => TickQuality::AfterGap,
        _ => TickQuality::Ok,
    }
}

fn on_grid(v: f64, point: f64) -> bool {
    let q = v / point;
    (q - q.round()).abs() < 1e-6 && q.abs() < 9.0e15
}

/// Lossless binary encoding of a batch (before compression).
pub fn encode(symbol: &str, point: f64, ticks: &[RichTick]) -> Vec<u8> {
    let quantized = point > 0.0 && ticks.iter().all(|t| on_grid(t.bid, point) && on_grid(t.ask, point) && on_grid(t.last, point));
    let has_volume = ticks.iter().any(|t| t.volume != 0.0);
    let mut out = Vec::with_capacity(16 + ticks.len() * 8);
    out.extend_from_slice(MAGIC);
    out.push(quantized as u8 | (has_volume as u8) << 1);
    put_uv(&mut out, symbol.len() as u64);
    out.extend_from_slice(symbol.as_bytes());
    out.extend_from_slice(&point.to_le_bytes());
    put_uv(&mut out, ticks.len() as u64);
    let (mut pts, mut pbid, mut plast) = (0i64, 0i64, 0i64);
    for t in ticks {
        put_iv(&mut out, t.ts_ms - pts);
        pts = t.ts_ms;
        put_iv(&mut out, t.recv_ms - t.ts_ms);
        if quantized {
            let bid = (t.bid / point).round() as i64;
            let ask = (t.ask / point).round() as i64;
            let last = (t.last / point).round() as i64;
            put_iv(&mut out, bid - pbid);
            put_iv(&mut out, ask - bid);
            put_iv(&mut out, last - plast);
            pbid = bid;
            plast = last;
        } else {
            out.extend_from_slice(&t.bid.to_le_bytes());
            out.extend_from_slice(&t.ask.to_le_bytes());
            out.extend_from_slice(&t.last.to_le_bytes());
        }
        if has_volume {
            out.extend_from_slice(&t.volume.to_le_bytes());
        }
        put_uv(&mut out, t.flags as u64);
        put_uv(&mut out, t.seq);
        out.push(source_code(t.source) | quality_code(t.quality) << 4);
    }
    out
}

pub fn decode(bytes: &[u8]) -> Result<(String, f64, Vec<RichTick>), LabError> {
    if bytes.len() < 5 || &bytes[..4] != MAGIC {
        return Err(LabError::Corrupt("en-tête inconnu".into()));
    }
    let mode = bytes[4];
    let (quantized, has_volume) = (mode & 1 == 1, mode & 2 == 2);
    let mut r = Rd { b: bytes, i: 5 };
    let n = r.uv()? as usize;
    let symbol = String::from_utf8(r.bytes(n)?.to_vec()).map_err(|_| LabError::Corrupt("symbole".into()))?;
    let point = r.f64()?;
    let count = r.uv()? as usize;
    if count > 50_000_000 {
        return Err(LabError::Corrupt("nombre de ticks aberrant".into()));
    }
    let mut ticks = Vec::with_capacity(count);
    let (mut pts, mut pbid, mut plast) = (0i64, 0i64, 0i64);
    for _ in 0..count {
        let ts = pts + r.iv()?;
        pts = ts;
        let recv = ts + r.iv()?;
        let (bid, ask, last) = if quantized {
            let bid = pbid + r.iv()?;
            let ask = bid + r.iv()?;
            let last = plast + r.iv()?;
            pbid = bid;
            plast = last;
            (bid as f64 * point, ask as f64 * point, last as f64 * point)
        } else {
            (r.f64()?, r.f64()?, r.f64()?)
        };
        let volume = if has_volume { r.f64()? } else { 0.0 };
        let flags = r.uv()? as u32;
        let seq = r.uv()?;
        let sq = *r.bytes(1)?.first().expect("1 byte");
        ticks.push(RichTick { ts_ms: ts, recv_ms: recv, bid, ask, last, volume, flags, seq, source: source_of(sq & 0x0f), quality: quality_of(sq >> 4) });
    }
    if r.i != bytes.len() {
        return Err(LabError::Corrupt("données en trop après le dernier tick".into()));
    }
    Ok((symbol, point, ticks))
}

fn same(a: &RichTick, b: &RichTick, point: f64) -> bool {
    let tol = point.abs() * 1e-6 + 1e-12;
    a.ts_ms == b.ts_ms
        && a.recv_ms == b.recv_ms
        && (a.bid - b.bid).abs() <= tol
        && (a.ask - b.ask).abs() <= tol
        && (a.last - b.last).abs() <= tol
        && a.volume == b.volume
        && a.flags == b.flags
        && a.seq == b.seq
        && a.source == b.source
        && a.quality == b.quality
}

fn sha(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}

// ------------------------------------------------------------------ batches on disk

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchMeta {
    pub id: String,
    pub symbol: String,
    pub first_ts: TimestampMs,
    pub last_ts: TimestampMs,
    pub count: u64,
    pub raw_bytes: u64,
    pub compressed_bytes: u64,
    pub content_sha256: String,
    pub file_sha256: String,
    pub created_ms: TimestampMs,
    /// Relative path of the data file under the lab root.
    pub path: String,
    /// Last successful verification (read back, decoded, hashes and content checked).
    pub verified_ms: Option<TimestampMs>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LabStats {
    pub batches: u64,
    pub ticks: u64,
    pub raw_bytes: u64,
    pub compressed_bytes: u64,
    pub compression_ratio: f64,
    pub symbols: BTreeMap<String, (u64, TimestampMs, TimestampMs)>,
    pub first_ts: Option<TimestampMs>,
    pub last_ts: Option<TimestampMs>,
    /// Compressed bytes per 30 days at the observed rate (None under one hour of data).
    pub monthly_estimate_bytes: Option<u64>,
    pub unverified: u64,
    pub last_batch_ms: Option<TimestampMs>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VerifyReport {
    pub checked: u64,
    pub ok: u64,
    pub failed: Vec<(String, String)>,
    pub ticks: u64,
}

pub struct TickLab {
    root: PathBuf,
    index: Vec<BatchMeta>,
}

fn day_of(ts: TimestampMs) -> String {
    aegis_types::format_ts(ts).chars().take(10).collect()
}

fn safe_symbol(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' { c } else { '_' }).collect()
}

impl TickLab {
    /// Open (or create) a lab directory and load every manifest found in it.
    pub fn open(root: &Path) -> Result<TickLab, LabError> {
        std::fs::create_dir_all(root)?;
        let mut index = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir)? {
                let p = e?.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "json") {
                    if let Ok(m) = serde_json::from_slice::<BatchMeta>(&std::fs::read(&p)?) {
                        index.push(m);
                    }
                }
            }
        }
        index.sort_by_key(|m: &BatchMeta| (m.symbol.clone(), m.first_ts));
        Ok(TickLab { root: root.to_path_buf(), index })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn batches(&self) -> &[BatchMeta] {
        &self.index
    }

    /// Write one batch, then read it back and compare it with `ticks` before returning.
    /// On any error nothing is indexed and the caller keeps its ticks.
    pub fn write_batch(&mut self, symbol: &str, point: f64, ticks: &[RichTick], now: TimestampMs) -> Result<BatchMeta, LabError> {
        if ticks.is_empty() {
            return Err(LabError::Io("lot vide".into()));
        }
        let raw = encode(symbol, point, ticks);
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&raw)?;
        let packed = gz.finish()?;
        let first = ticks.iter().map(|t| t.ts_ms).min().unwrap_or(0);
        let last = ticks.iter().map(|t| t.ts_ms).max().unwrap_or(0);
        let dir = self.root.join(safe_symbol(symbol)).join(day_of(first));
        std::fs::create_dir_all(&dir)?;
        let mut stem = format!("{first}-{last}-{}", ticks.len());
        let mut k = 1;
        while dir.join(format!("{stem}.atk.gz")).exists() {
            stem = format!("{first}-{last}-{}-{k}", ticks.len());
            k += 1;
        }
        let data_path = dir.join(format!("{stem}.atk.gz"));
        let tmp = dir.join(format!("{stem}.tmp"));
        {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(&packed)?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, &data_path)?;
        let rel = data_path.strip_prefix(&self.root).unwrap_or(&data_path).to_string_lossy().replace('\\', "/");
        let mut meta = BatchMeta {
            id: stem.clone(),
            symbol: symbol.to_string(),
            first_ts: first,
            last_ts: last,
            count: ticks.len() as u64,
            raw_bytes: raw.len() as u64,
            compressed_bytes: packed.len() as u64,
            content_sha256: sha(&raw),
            file_sha256: sha(&packed),
            created_ms: now,
            path: rel,
            verified_ms: None,
        };
        // Proof of reconstruction before the raw ticks may be forgotten.
        let (_, _, back) = self.read_verified(&meta).inspect_err(|_| {
            let _ = std::fs::remove_file(&data_path);
        })?;
        if back.len() != ticks.len() || !back.iter().zip(ticks).all(|(a, b)| same(a, b, point)) {
            let _ = std::fs::remove_file(&data_path);
            return Err(LabError::Corrupt("relecture différente des ticks écrits".into()));
        }
        meta.verified_ms = Some(now);
        let manifest = dir.join(format!("{stem}.json"));
        let mut f = std::fs::File::create(&manifest)?;
        f.write_all(&serde_json::to_vec_pretty(&meta).map_err(|e| LabError::Io(e.to_string()))?)?;
        f.sync_all()?;
        self.index.push(meta.clone());
        Ok(meta)
    }

    fn read_verified(&self, m: &BatchMeta) -> Result<(String, f64, Vec<RichTick>), LabError> {
        let packed = std::fs::read(self.root.join(&m.path))?;
        if sha(&packed) != m.file_sha256 {
            return Err(LabError::Corrupt(format!("{}: empreinte du fichier différente", m.id)));
        }
        let mut raw = Vec::new();
        GzDecoder::new(&packed[..]).read_to_end(&mut raw)?;
        if sha(&raw) != m.content_sha256 {
            return Err(LabError::Corrupt(format!("{}: empreinte du contenu différente", m.id)));
        }
        let (symbol, point, ticks) = decode(&raw)?;
        if symbol != m.symbol || ticks.len() as u64 != m.count {
            return Err(LabError::Corrupt(format!("{}: symbole ou nombre de ticks différent", m.id)));
        }
        Ok((symbol, point, ticks))
    }

    /// Re-read every batch (hashes, decoding, counts). Updates the manifests' verification time.
    pub fn verify_all(&mut self, now: TimestampMs) -> VerifyReport {
        let mut rep = VerifyReport::default();
        let metas = self.index.clone();
        for (i, m) in metas.iter().enumerate() {
            rep.checked += 1;
            match self.read_verified(m) {
                Ok((_, _, t)) => {
                    rep.ok += 1;
                    rep.ticks += t.len() as u64;
                    self.index[i].verified_ms = Some(now);
                    let manifest = self.root.join(&m.path).with_extension("").with_extension("json");
                    let _ = std::fs::write(manifest, serde_json::to_vec_pretty(&self.index[i]).unwrap_or_default());
                }
                Err(e) => rep.failed.push((m.id.clone(), e.to_string())),
            }
        }
        rep
    }

    /// Ticks of `symbol` within `[from, to]`, sorted by time, exact duplicates removed.
    pub fn read_range(&self, symbol: &str, from: TimestampMs, to: TimestampMs) -> Result<Vec<RichTick>, LabError> {
        let mut out = Vec::new();
        for m in self.index.iter().filter(|m| m.symbol == symbol && m.last_ts >= from && m.first_ts <= to) {
            let (_, _, t) = self.read_verified(m)?;
            out.extend(t.into_iter().filter(|t| t.ts_ms >= from && t.ts_ms <= to));
        }
        out.sort_by(|a, b| a.ts_ms.cmp(&b.ts_ms).then(a.seq.cmp(&b.seq)));
        out.dedup_by(|a, b| a.ts_ms == b.ts_ms && a.bid == b.bid && a.ask == b.ask && a.flags == b.flags);
        Ok(out)
    }

    pub fn stats(&self) -> LabStats {
        let mut s = LabStats::default();
        for m in &self.index {
            s.batches += 1;
            s.ticks += m.count;
            s.raw_bytes += m.raw_bytes;
            s.compressed_bytes += m.compressed_bytes;
            let e = s.symbols.entry(m.symbol.clone()).or_insert((0, m.first_ts, m.last_ts));
            e.0 += m.count;
            e.1 = e.1.min(m.first_ts);
            e.2 = e.2.max(m.last_ts);
            s.first_ts = Some(s.first_ts.map_or(m.first_ts, |x| x.min(m.first_ts)));
            s.last_ts = Some(s.last_ts.map_or(m.last_ts, |x| x.max(m.last_ts)));
            s.last_batch_ms = Some(s.last_batch_ms.map_or(m.created_ms, |x| x.max(m.created_ms)));
            if m.verified_ms.is_none() {
                s.unverified += 1;
            }
        }
        s.compression_ratio = if s.compressed_bytes > 0 { s.raw_bytes as f64 / s.compressed_bytes as f64 } else { 0.0 };
        if let (Some(a), Some(b)) = (s.first_ts, s.last_ts) {
            let span = (b - a) as f64;
            if span >= 3_600_000.0 {
                s.monthly_estimate_bytes = Some((s.compressed_bytes as f64 / span * 30.0 * 86_400_000.0) as u64);
            }
        }
        s
    }

    /// Delete batches whose last tick is older than `days`, only after re-verifying them
    /// (a batch that cannot be read is kept and reported). `days == 0` keeps everything.
    pub fn apply_retention(&mut self, days: i64, now: TimestampMs) -> (u64, Vec<String>) {
        if days <= 0 {
            return (0, Vec::new());
        }
        let cutoff = now - days * 86_400_000;
        let (mut removed, mut problems) = (0, Vec::new());
        let old: Vec<BatchMeta> = self.index.iter().filter(|m| m.last_ts < cutoff).cloned().collect();
        for m in old {
            if let Err(e) = self.read_verified(&m) {
                problems.push(format!("{}: conservé ({e})", m.id));
                continue;
            }
            let data = self.root.join(&m.path);
            let manifest = data.with_extension("").with_extension("json");
            if std::fs::remove_file(&data).is_ok() {
                let _ = std::fs::remove_file(manifest);
                self.index.retain(|x| x.id != m.id || x.symbol != m.symbol);
                removed += 1;
            }
        }
        (removed, problems)
    }
}

// ------------------------------------------------------------------ batching buffer

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LabConfig {
    pub enabled: bool,
    /// Ticks per batch (1 000, 5 000, 10 000...).
    pub batch_ticks: usize,
    /// A partial batch is written after this age (ms).
    pub max_batch_age_ms: i64,
    /// Archive retention in days (0 = keep forever).
    pub retention_days: i64,
}

impl Default for LabConfig {
    fn default() -> Self {
        LabConfig { enabled: true, batch_ticks: 5_000, max_batch_age_ms: 300_000, retention_days: 0 }
    }
}

impl LabConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !(100..=1_000_000).contains(&self.batch_ticks) {
            return Err("ticklab.batch_ticks must be within 100..1000000".into());
        }
        if !(1_000..=86_400_000).contains(&self.max_batch_age_ms) {
            return Err("ticklab.max_batch_age_ms must be within 1000..86400000".into());
        }
        if !(0..=36_500).contains(&self.retention_days) {
            return Err("ticklab.retention_days must be within 0..36500".into());
        }
        Ok(())
    }
}

/// Accumulates ticks per symbol and says when a batch is due.
#[derive(Debug, Default)]
pub struct Batcher {
    pub cfg: LabConfig,
    buf: HashMap<String, (f64, TimestampMs, Vec<RichTick>)>,
}

impl Batcher {
    pub fn new(cfg: LabConfig) -> Batcher {
        Batcher { cfg, buf: HashMap::new() }
    }
    pub fn push(&mut self, symbol: &str, point: f64, t: RichTick, now: TimestampMs) {
        let e = self.buf.entry(symbol.to_string()).or_insert_with(|| (point, now, Vec::new()));
        if e.2.is_empty() {
            e.1 = now;
        }
        e.0 = point;
        e.2.push(t);
    }
    pub fn pending(&self) -> usize {
        self.buf.values().map(|v| v.2.len()).sum()
    }
    /// Batches due now (full, or old enough, or all when `flush_all`).
    pub fn due(&mut self, now: TimestampMs, flush_all: bool) -> Vec<(String, f64, Vec<RichTick>)> {
        let mut out = Vec::new();
        for (sym, (point, started, ticks)) in self.buf.iter_mut() {
            while ticks.len() >= self.cfg.batch_ticks {
                let rest = ticks.split_off(self.cfg.batch_ticks);
                out.push((sym.clone(), *point, std::mem::replace(ticks, rest)));
                *started = now;
            }
            if !ticks.is_empty() && (flush_all || now - *started >= self.cfg.max_batch_age_ms) {
                out.push((sym.clone(), *point, std::mem::take(ticks)));
            }
        }
        out
    }
    /// Give back a batch that could not be written (kept for the next attempt).
    pub fn restore(&mut self, symbol: &str, point: f64, mut ticks: Vec<RichTick>, now: TimestampMs) {
        let e = self.buf.entry(symbol.to_string()).or_insert_with(|| (point, now, Vec::new()));
        ticks.append(&mut e.2);
        e.2 = ticks;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticks(n: usize, start: i64) -> Vec<RichTick> {
        (0..n)
            .map(|i| RichTick {
                ts_ms: start + i as i64 * 137,
                recv_ms: start + i as i64 * 137 + 12,
                bid: 1.10000 + ((i * 7) % 13) as f64 * 0.00001,
                ask: 1.10012 + ((i * 7) % 13) as f64 * 0.00001,
                last: 0.0,
                volume: 0.0,
                flags: 6,
                seq: i as u64 + 1,
                source: if i % 50 == 0 { TickSource::Recovered } else { TickSource::Live },
                quality: if i % 77 == 0 { TickQuality::Suspect } else { TickQuality::Ok },
            })
            .collect()
    }

    #[test]
    fn encoding_is_lossless_on_and_off_the_point_grid() {
        let t = ticks(1_000, 1_700_000_000_000);
        let (s, p, back) = decode(&encode("EURUSD", 0.00001, &t)).unwrap();
        assert_eq!((s.as_str(), p), ("EURUSD", 0.00001));
        assert!(back.iter().zip(&t).all(|(a, b)| same(a, b, 0.00001)));
        let mut odd = t.clone();
        odd[3].bid = 1.100003333;
        odd[3].volume = 2.5;
        let (_, _, back) = decode(&encode("EURUSD", 0.00001, &odd)).unwrap();
        assert_eq!(back[3].bid, 1.100003333);
        assert_eq!(back[3].volume, 2.5);
        assert!(decode(b"nope").is_err());
        let mut bad = encode("EURUSD", 0.00001, &t);
        bad.truncate(bad.len() - 3);
        assert!(decode(&bad).is_err());
    }

    #[test]
    fn write_verify_read_and_detect_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let mut lab = TickLab::open(dir.path()).unwrap();
        let a = ticks(5_000, 1_700_000_000_000);
        let b = ticks(1_000, 1_700_000_000_000 + 5_000 * 137);
        let ma = lab.write_batch("EURUSD", 0.00001, &a, 1).unwrap();
        lab.write_batch("EURUSD", 0.00001, &b, 2).unwrap();
        assert!(ma.verified_ms.is_some() && ma.compressed_bytes < ma.raw_bytes);
        // reopen from disk: manifests are found again
        let mut lab = TickLab::open(dir.path()).unwrap();
        let st = lab.stats();
        assert_eq!((st.batches, st.ticks), (2, 6_000));
        assert!(st.compression_ratio > 1.0);
        let all = lab.read_range("EURUSD", 0, i64::MAX).unwrap();
        assert_eq!(all.len(), 6_000);
        assert!(all.windows(2).all(|w| w[0].ts_ms <= w[1].ts_ms));
        let part = lab.read_range("EURUSD", 1_700_000_000_000 + 1_000, 1_700_000_000_000 + 2_000).unwrap();
        assert!(!part.is_empty() && part.iter().all(|t| (1_700_000_000_000 + 1_000..=1_700_000_000_000 + 2_000).contains(&t.ts_ms)));
        assert_eq!(lab.verify_all(3).ok, 2);
        // corrupt one file: verification and reads must fail loudly
        let p = dir.path().join(&lab.batches()[0].path);
        let mut bytes = std::fs::read(&p).unwrap();
        let k = bytes.len() / 2;
        bytes[k] ^= 0xff;
        std::fs::write(&p, bytes).unwrap();
        let r = lab.verify_all(4);
        assert_eq!((r.ok, r.failed.len()), (1, 1));
        assert!(lab.read_range("EURUSD", 0, i64::MAX).is_err());
        // retention keeps a batch it cannot verify, removes a verified old one
        let (removed, problems) = lab.apply_retention(1, 1_700_000_000_000 + 10 * 86_400_000);
        assert_eq!(removed, 1);
        assert_eq!(problems.len(), 1);
        assert_eq!(lab.batches().len(), 1);
    }

    #[test]
    fn batcher_splits_by_size_and_age_and_restores() {
        let mut b = Batcher::new(LabConfig { batch_ticks: 1_000, max_batch_age_ms: 10_000, ..Default::default() });
        for t in ticks(2_500, 0) {
            b.push("EURUSD", 0.00001, t, 0);
        }
        let due = b.due(1, false);
        assert_eq!(due.iter().map(|d| d.2.len()).collect::<Vec<_>>(), vec![1_000, 1_000]);
        assert_eq!(b.pending(), 500);
        assert!(b.due(5_000, false).is_empty());
        let late = b.due(20_000, false);
        assert_eq!(late[0].2.len(), 500);
        b.restore("EURUSD", 0.00001, late[0].2.clone(), 20_000);
        assert_eq!(b.pending(), 500);
        assert_eq!(b.due(20_001, true)[0].2.len(), 500);
    }
}
