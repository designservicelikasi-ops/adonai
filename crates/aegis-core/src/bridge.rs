//! Network bridge: authenticated TCP endpoint the MT5 connector connects to.
//!
//! One terminal at a time. Nothing a peer sends reaches the engine before the
//! handshake succeeded, and any protocol violation closes the connection.
//!
//! A new authenticated connection from the SAME account and broker server replaces the
//! current session (the terminal reconnected before its previous socket was released, as
//! seen with MT5 under Wine); another account is refused while a session is active.

use aegis_protocol::io::{write_frame, FrameReader};
use aegis_protocol::{server_accept, Body, HelloInfo, NonceCache, ProtoError};
use aegis_types::now_ms;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::BufReader;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Mutex, Notify};

#[derive(Debug)]
pub enum BridgeEvent {
    Connected { conn: u64, info: HelloInfo, peer: String },
    Frame { conn: u64, body: Body },
    Disconnected { conn: u64, reason: String, violation: bool },
    /// A connection attempt that never became a session.
    Refused { peer: String, reason: String },
    /// Link round trip engine -> connector -> engine, measured by the bridge on its monotonic
    /// clock (`Ping`/`Pong`, protocol 1.4). `None`: the probe got no answer within
    /// `PING_TIMEOUT` (always the case with connectors older than 1.32, which ignore it).
    Link { conn: u64, rtt_us: Option<i64> },
}

#[derive(Clone)]
pub struct BridgeConfig {
    pub psk: Arc<Vec<u8>>,
    pub max_skew_ms: i64,
    pub peer_timeout_ms: i64,
}

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const HEARTBEAT_EVERY: Duration = Duration::from_secs(2);
/// Round-trip probes: one every `PING_EVERY`, given up after `PING_TIMEOUT`.
const PING_EVERY: Duration = Duration::from_secs(5);
const PING_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_PINGS_IN_FLIGHT: usize = 8;
/// Connections allowed to be in the handshake at the same time (unauthenticated peers).
const MAX_PENDING_HANDSHAKES: usize = 4;
/// How long a replacing connection waits for the previous session to be released.
const TAKEOVER_WAIT: Duration = Duration::from_secs(5);
/// Two connectors of the same account running at once would replace each other forever:
/// beyond this many replacements within `TAKEOVER_WINDOW_MS`, a new connection is refused
/// and the current session is kept.
const MAX_TAKEOVERS: usize = 3;
const TAKEOVER_WINDOW_MS: i64 = 60_000;

/// The session currently attached to the engine.
struct Active {
    conn: u64,
    login: i64,
    server: String,
    /// Wakes the session's loop so it closes (replaced by a newer connection).
    stop: Arc<Notify>,
}

/// The active session and the times of the recent replacements.
type ActiveSlot = Arc<std::sync::Mutex<(Option<Active>, std::collections::VecDeque<i64>)>>;

/// Accept loop. `outbound` carries the engine's messages for the active terminal.
pub async fn serve(
    listener: TcpListener,
    cfg: BridgeConfig,
    events: mpsc::Sender<BridgeEvent>,
    outbound: mpsc::Receiver<Body>,
) {
    let outbound = Arc::new(Mutex::new(outbound));
    let nonces = Arc::new(Mutex::new(NonceCache::new(cfg.max_skew_ms)));
    let active: ActiveSlot = Arc::new(std::sync::Mutex::new((None, std::collections::VecDeque::new())));
    let pending = Arc::new(AtomicUsize::new(0));
    let mut next_conn = 0u64;
    loop {
        let (stream, addr) = match listener.accept().await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("bridge accept failed: {e}");
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
        let peer = addr.to_string();
        if pending.fetch_add(1, Ordering::SeqCst) >= MAX_PENDING_HANDSHAKES {
            pending.fetch_sub(1, Ordering::SeqCst);
            let _ = events.send(BridgeEvent::Refused { peer, reason: "trop de connexions en cours d'identification".into() }).await;
            continue; // dropping the stream closes it
        }
        next_conn += 1;
        let (conn, cfg, events, outbound, nonces, active, pending) =
            (next_conn, cfg.clone(), events.clone(), outbound.clone(), nonces.clone(), active.clone(), pending.clone());
        tokio::spawn(async move {
            connection(conn, stream, peer, cfg, events, outbound, nonces, active, pending).await;
        });
    }
}

/// Decrements the pending-handshake counter exactly once, whatever path the handshake takes.
struct PendingGuard(Option<Arc<AtomicUsize>>);

impl PendingGuard {
    fn release(&mut self) {
        if let Some(p) = self.0.take() {
            p.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        self.release();
    }
}

/// Clears the active slot when the session that owns it ends.
struct ActiveGuard {
    conn: u64,
    slot: ActiveSlot,
}

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        let mut a = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if a.0.as_ref().is_some_and(|a| a.conn == self.conn) {
            a.0 = None;
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn connection(
    conn: u64,
    stream: TcpStream,
    peer: String,
    cfg: BridgeConfig,
    events: mpsc::Sender<BridgeEvent>,
    outbound: Arc<Mutex<mpsc::Receiver<Body>>>,
    nonces: Arc<Mutex<NonceCache>>,
    active: ActiveSlot,
    pending: Arc<AtomicUsize>,
) {
    let mut pending = PendingGuard(Some(pending));
    let _ = stream.set_nodelay(true);
    let (rd, mut wr) = stream.into_split();
    let mut rd = FrameReader::new(BufReader::new(rd));

    // ---- handshake: one frame, bounded in size and time.
    let hello = match tokio::time::timeout(HANDSHAKE_TIMEOUT, rd.next()).await {
        Ok(Ok(Some(line))) => line,
        Ok(Ok(None)) => return refuse(&events, peer, "connexion fermée avant l'identification").await,
        Ok(Err(e)) => return refuse(&events, peer, &format!("lecture impossible: {e}")).await,
        Err(_) => return refuse(&events, peer, "aucune identification reçue").await,
    };
    let accepted = {
        let mut cache = nonces.lock().await;
        server_accept(&cfg.psk, &hello, &mut cache, cfg.max_skew_ms, now_ms())
    };
    let (welcome, mut session, info) = match accepted {
        Ok(v) => v,
        // The peer learns nothing about why it was refused.
        Err(e) => return refuse(&events, peer, &format!("identification refusée: {e}")).await,
    };

    // ---- one session at a time: the same account replaces its previous session.
    let stop = Arc::new(Notify::new());
    let taken: Result<(), String> = {
        let mut guard = active.lock().unwrap_or_else(|e| e.into_inner());
        let (slot, recent) = &mut *guard;
        let now = now_ms();
        while recent.front().is_some_and(|t| now - t > TAKEOVER_WINDOW_MS) {
            recent.pop_front();
        }
        match slot.as_ref() {
            Some(cur) if cur.login != info.login || cur.server != info.server => {
                Err(format!("un terminal est déjà connecté (compte {} sur {})", cur.login, cur.server))
            }
            Some(_) if recent.len() >= MAX_TAKEOVERS => {
                // Every new attempt of the duplicate keeps the guard on; it lifts 60 s after
                // the duplicate stopped trying.
                recent.push_back(now);
                while recent.len() > 4 * MAX_TAKEOVERS {
                    recent.pop_front();
                }
                Err(format!(
                    "deux connecteurs du même compte semblent actifs (sessions remplacées {} fois en {} s) : retirez l'EA AegisConnector en double",
                    MAX_TAKEOVERS,
                    TAKEOVER_WINDOW_MS / 1000
                ))
            }
            cur => {
                if let Some(cur) = cur {
                    cur.stop.notify_one();
                    recent.push_back(now);
                }
                *slot = Some(Active { conn, login: info.login, server: info.server.clone(), stop: stop.clone() });
                Ok(())
            }
        }
    };
    if let Err(why) = taken {
        return refuse(&events, peer, &why).await;
    }
    let _active_guard = ActiveGuard { conn, slot: active.clone() };
    pending.release();
    // The previous session (if any) releases the outbound queue once it has reported its end.
    let mut outbound = match tokio::time::timeout(TAKEOVER_WAIT, outbound.lock()).await {
        Ok(o) => o,
        Err(_) => return refuse(&events, peer, "la session précédente ne se libère pas").await,
    };
    // Replaced again while waiting: give up silently, the newer connection takes over.
    let still_ours = active.lock().unwrap_or_else(|e| e.into_inner()).0.as_ref().map(|a| a.conn) == Some(conn);
    if !still_ours {
        return refuse(&events, peer, "remplacée par une connexion plus récente du même compte").await;
    }
    if write_frame(&mut wr, &welcome).await.is_err() {
        return refuse(&events, peer, "écriture impossible pendant l'identification").await;
    }

    // Anything queued while no terminal was connected is stale: discard it.
    while outbound.try_recv().is_ok() {}
    if events.send(BridgeEvent::Connected { conn, info, peer }).await.is_err() {
        return;
    }

    let mut heartbeat = tokio::time::interval(HEARTBEAT_EVERY);
    let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_secs(1), PING_EVERY);
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut next_pid = 0u64;
    let mut in_flight: std::collections::VecDeque<(u64, std::time::Instant)> = std::collections::VecDeque::new();
    let mut last_rx = now_ms();
    let (reason, violation) = loop {
        tokio::select! {
            frame = rd.next() => {
                let line = match frame {
                    Ok(Some(l)) => l,
                    Ok(None) => break ("connexion fermée par le terminal".to_string(), false),
                    Err(e) => break (format!("erreur réseau: {e}"), e.kind() == std::io::ErrorKind::InvalidData),
                };
                match session.open(&line, now_ms()) {
                    Ok(env) => {
                        last_rx = now_ms();
                        match env.body {
                            Body::Heartbeat {} => {}
                            Body::Pong { pid } => {
                                if let Some(i) = in_flight.iter().position(|(p, _)| *p == pid) {
                                    let (_, sent) = in_flight.remove(i).expect("position found");
                                    let rtt_us = i64::try_from(sent.elapsed().as_micros()).unwrap_or(i64::MAX);
                                    if events.send(BridgeEvent::Link { conn, rtt_us: Some(rtt_us) }).await.is_err() {
                                        break ("moteur arrêté".to_string(), false);
                                    }
                                }
                                // An unknown or late pid is ignored (already counted as lost).
                            }
                            Body::Bye { reason } => break (format!("le terminal s'est déconnecté: {reason}"), false),
                            // Engine-only messages are not accepted from a terminal.
                            Body::Order { .. } | Body::HistoryReq { .. } | Body::TickReq { .. } | Body::Ping { .. } | Body::Welcome { .. } | Body::Hello { .. } => {
                                let _ = send(&mut session, &mut wr, Body::Error { code: "unexpected".into(), msg: "message not allowed in this direction".into() }).await;
                                break ("message interdit dans ce sens".to_string(), true);
                            }
                            body => {
                                if events.send(BridgeEvent::Frame { conn, body }).await.is_err() {
                                    break ("moteur arrêté".to_string(), false);
                                }
                            }
                        }
                    }
                    Err(e) => {
                        let _ = send(&mut session, &mut wr, Body::Error { code: "protocol".into(), msg: "frame rejected".into() }).await;
                        break (format!("trame rejetée: {}", describe(&e)), true);
                    }
                }
            }
            out = outbound.recv() => {
                match out {
                    Some(body) => {
                        if let Err(e) = send(&mut session, &mut wr, body).await {
                            break (format!("envoi impossible: {e}"), false);
                        }
                    }
                    None => break ("moteur arrêté".to_string(), false),
                }
            }
            _ = stop.notified() => {
                let _ = send(&mut session, &mut wr, Body::Bye { reason: "replaced by a new connection of the same account".into() }).await;
                break ("remplacée par une nouvelle connexion du même compte".to_string(), false);
            }
            _ = ping.tick() => {
                let mut lost = 0;
                while in_flight.front().is_some_and(|(_, t)| t.elapsed() >= PING_TIMEOUT) || in_flight.len() >= MAX_PINGS_IN_FLIGHT {
                    in_flight.pop_front();
                    lost += 1;
                }
                for _ in 0..lost {
                    if events.send(BridgeEvent::Link { conn, rtt_us: None }).await.is_err() {
                        break;
                    }
                }
                next_pid += 1;
                // Sent time taken just before sealing: sealing (HMAC) is part of the measured path.
                in_flight.push_back((next_pid, std::time::Instant::now()));
                if let Err(e) = send(&mut session, &mut wr, Body::Ping { pid: next_pid }).await {
                    break (format!("envoi impossible: {e}"), false);
                }
            }
            _ = heartbeat.tick() => {
                if now_ms() - last_rx > cfg.peer_timeout_ms {
                    break (format!("terminal silencieux depuis plus de {} s", cfg.peer_timeout_ms / 1000), false);
                }
                if let Err(e) = send(&mut session, &mut wr, Body::Heartbeat {}).await {
                    break (format!("envoi impossible: {e}"), false);
                }
            }
        }
    };
    let _ = events.send(BridgeEvent::Disconnected { conn, reason, violation }).await;
}

async fn send(
    session: &mut aegis_protocol::Session,
    wr: &mut tokio::net::tcp::OwnedWriteHalf,
    body: Body,
) -> Result<(), String> {
    let line = session.seal(body, now_ms()).map_err(|e| e.to_string())?;
    write_frame(wr, &line).await.map_err(|e| e.to_string())
}

async fn refuse(events: &mpsc::Sender<BridgeEvent>, peer: String, reason: &str) {
    let _ = events.send(BridgeEvent::Refused { peer, reason: reason.to_string() }).await;
}

fn describe(e: &ProtoError) -> String {
    match e {
        ProtoError::BadMac => "authentification invalide".into(),
        ProtoError::Sequence { .. } => format!("séquence invalide (rejeu ou perte): {e}"),
        ProtoError::Stale(_) => format!("horodatage hors fenêtre: {e}"),
        other => other.to_string(),
    }
}

