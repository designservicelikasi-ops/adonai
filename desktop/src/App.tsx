import { useEffect, useState } from "react";
import { api, ApiError, Json, ProfileView } from "./api";
import { Badge, Button, cx, Modal, Tone, usePoll, useToast } from "./components/ui";
import { ago } from "./format";
import Connection from "./pages/Connection";
import Dashboard from "./pages/Dashboard";
import Performance from "./pages/Performance";
import Trading from "./pages/Trading";
import Decisions from "./pages/Decisions";
import Strategies from "./pages/Strategies";
import Intelligence from "./pages/Intelligence";
import Brain from "./pages/Brain";
import News from "./pages/News";
import Settings from "./pages/Settings";
import System from "./pages/System";
import CommandCenter from "./pages/CommandCenter";
import MarketIntel from "./pages/MarketIntel";
import Scanner from "./pages/Scanner";
import Micro from "./pages/Micro";
import PositionIntel from "./pages/PositionIntel";
import Recovery from "./pages/Recovery";
import Autonomy from "./pages/Autonomy";
import RiskGuardian from "./pages/RiskGuardian";
import Learning from "./pages/Learning";
import Backtesting from "./pages/Backtesting";
import Portfolio from "./pages/Portfolio";
import Mt5 from "./pages/Mt5";
import Security from "./pages/Security";
import Notifications from "./pages/Notifications";
import Audit from "./pages/Audit";
import Command from "./pages/v3/Command";
import LiveMarket from "./pages/v3/LiveMarket";
import AiDecisions from "./pages/v3/AiDecisions";
import FastLearning from "./pages/v3/FastLearning";
import StrategyLab from "./pages/v3/StrategyLab";
import NewsIntel from "./pages/v3/NewsIntel";
import ExitIntel from "./pages/v3/ExitIntel";
import TickLab from "./pages/v3/TickLab";
import TickBacktest from "./pages/v3/TickBacktest";
import { SymbolCtx, useSymbol } from "./symbol";

type PageProps = { s: Json; refresh: () => void; go: (section: string, tab?: string) => void };
interface TabDef { id: string; label: string; keywords?: string; render: (p: PageProps) => JSX.Element }
interface SectionDef { id: string; label: string; icon: string; tabs: TabDef[] }

// AEGIS 3.0 navigation: 13 sections. Each section groups its new views and the pages of
// earlier versions as tabs, so no existing function disappears. Every page reads the engine.
const SECTIONS: SectionDef[] = [
  { id: "command", label: "Command Center", icon: "◆", tabs: [
    { id: "overview", label: "Vue d'ensemble", keywords: "accueil synthèse prix spread profit", render: (p) => <Command s={p.s} go={(x) => p.go(x)} /> },
    { id: "classic", label: "Synthèse 0.3", keywords: "état synthèse", render: (p) => <CommandCenter s={p.s} /> },
  ] },
  { id: "market", label: "Live Market", icon: "◐", tabs: [
    { id: "ticks", label: "Ticks & microstructure", keywords: "tick momentum vitesse accélération spread oscillation pression", render: (p) => <LiveMarket s={p.s} /> },
    { id: "chart", label: "Graphique & compte", keywords: "bougies graphique", render: (p) => <Dashboard s={p.s} refresh={p.refresh} /> },
    { id: "regimes", label: "Régimes multi-unités", keywords: "régimes structure M1 M5 H1 H4", render: () => <MarketIntel /> },
    { id: "scanner", label: "Scanner d'opportunités", keywords: "opportunités score", render: () => <Scanner /> },
  ] },
  { id: "ai", label: "AI Intelligence", icon: "✦", tabs: [
    { id: "decision", label: "Décision tick", keywords: "buy sell wait raisons confiance contradictions", render: (p) => <AiDecisions s={p.s} /> },
    { id: "decisions", label: "Journal des décisions", keywords: "signaux refus", render: (p) => <Decisions s={p.s} /> },
    { id: "brain", label: "Cerveau micro-profits", keywords: "micro profit cible", render: (p) => <Brain s={p.s} /> },
    { id: "probability", label: "Probabilités & Shadow", keywords: "calibration champion challenger", render: (p) => <Intelligence s={p.s} /> },
  ] },
  { id: "learning", label: "Fast Learning", icon: "↯", tabs: [
    { id: "engine", label: "Apprentissage continu", keywords: "expériences modèles champion challenger dérive", render: (p) => <FastLearning refresh={p.refresh} /> },
    { id: "research", label: "Recherche de paramètres", keywords: "sweep audit données", render: (p) => <Learning s={p.s} refresh={p.refresh} /> },
  ] },
  { id: "lab", label: "Strategy Lab", icon: "⚗", tabs: [
    { id: "tick", label: "Stratégies tick", keywords: "momentum reversal breakout oscillation spread volatilité", render: (p) => <StrategyLab refresh={p.refresh} /> },
    { id: "candle", label: "Stratégies bougies", keywords: "paramètres promotion", render: (p) => <Strategies s={p.s} refresh={p.refresh} /> },
  ] },
  { id: "news", label: "News Intelligence", icon: "☰", tabs: [
    { id: "intel", label: "Veille financière", keywords: "actualités banques centrales chocs gdelt sources", render: (p) => <NewsIntel refresh={p.refresh} /> },
    { id: "calendar", label: "Calendrier de base", keywords: "calendrier annonces", render: (p) => <News s={p.s} /> },
  ] },
  { id: "execution", label: "Execution Center", icon: "⇅", tabs: [
    { id: "orders", label: "Positions & ordres", keywords: "trading clôturer modifier", render: (p) => <Trading s={p.s} refresh={p.refresh} /> },
    { id: "exits", label: "Exit Intelligence", keywords: "sortie secure close urgence stop virtuel", render: () => <ExitIntel /> },
    { id: "position", label: "Position Intelligence", keywords: "hold secure stop suiveur", render: (p) => <PositionIntel s={p.s} refresh={p.refresh} /> },
    { id: "micro", label: "Micro-Profit", keywords: "objectifs nets frais", render: (p) => <Micro s={p.s} /> },
    { id: "mt5", label: "Terminal MT5", keywords: "connecteur latence glissement", render: (p) => <Mt5 s={p.s} /> },
  ] },
  { id: "risk", label: "Risk Control", icon: "⛨", tabs: [
    { id: "guardian", label: "Risk Guardian", keywords: "limites drawdown arrêt", render: (p) => <RiskGuardian s={p.s} refresh={p.refresh} /> },
    { id: "config", label: "Limites & modes", keywords: "risque réglages sl tp", render: (p) => <Settings s={p.s} refresh={p.refresh} /> },
    { id: "autonomy", label: "Autonomy Commander", keywords: "autorisation demo live permissions", render: (p) => <Autonomy s={p.s} refresh={p.refresh} /> },
    { id: "portfolio", label: "Exposition", keywords: "multi-actifs corrélations devises", render: (p) => <Portfolio s={p.s} refresh={p.refresh} /> },
    { id: "recovery", label: "Recovery & Hedge", keywords: "re-entry couverture martingale", render: (p) => <Recovery s={p.s} /> },
  ] },
  { id: "ticklab", label: "Tick Data Lab", icon: "▦", tabs: [
    { id: "archive", label: "Archive des ticks", keywords: "compression intégrité rétention lots", render: (p) => <TickLab refresh={p.refresh} /> },
  ] },
  { id: "history", label: "Trade History", icon: "↗", tabs: [
    { id: "performance", label: "Performance & journal", keywords: "résultats statistiques transactions", render: (p) => <Performance s={p.s} /> },
    { id: "audit", label: "Audit", keywords: "traçabilité ordres commandes", render: (p) => <Audit s={p.s} refresh={p.refresh} /> },
  ] },
  { id: "backtest", label: "Backtesting", icon: "⟲", tabs: [
    { id: "tick", label: "Backtest tick", keywords: "rejeu walk-forward hors échantillon", render: (p) => <TickBacktest refresh={p.refresh} /> },
    { id: "candle", label: "Backtest bougies", keywords: "historique", render: (p) => <Backtesting s={p.s} refresh={p.refresh} /> },
  ] },
  { id: "system", label: "System Monitor", icon: "⌁", tabs: [
    { id: "health", label: "Santé & ressources", keywords: "cpu ram stockage journaux sauvegarde", render: (p) => <System s={p.s} refresh={p.refresh} /> },
    { id: "alerts", label: "Notifications", keywords: "alertes avertissements", render: (p) => <Notifications s={p.s} refresh={p.refresh} /> },
    { id: "security", label: "Sécurité", keywords: "clés certificat refus", render: (p) => <Security s={p.s} refresh={p.refresh} /> },
  ] },
  { id: "settings", label: "Settings", icon: "⚙", tabs: [
    { id: "connection", label: "Connexion au moteur", keywords: "appairage jeton url", render: () => <></> },
    { id: "shortcuts", label: "Raccourcis", keywords: "clavier", render: () => <Shortcuts /> },
  ] },
];

const SHORTCUTS: [string, string][] = [
  ["Ctrl/⌘ K", "Rechercher une page ou une fonction"],
  ["Alt 1 … Alt 9, Alt 0", "Aller aux sections 1 à 10"],
  ["?", "Afficher les raccourcis"],
  ["Échap", "Fermer une fenêtre"],
];

function Shortcuts() {
  return (
    <div className="max-w-xl rounded-xl border border-ink-700 bg-white p-4 shadow-panel">
      <h2 className="mb-3 text-sm font-semibold">Raccourcis clavier</h2>
      <table><tbody>{SHORTCUTS.map(([k, v]) => <tr key={k}><td className="w-48"><kbd className="rounded border border-ink-600 bg-ink-900 px-1.5 py-0.5 font-mono text-xs">{k}</kbd></td><td>{v}</td></tr>)}</tbody></table>
      <ol className="mt-4 list-decimal space-y-0.5 pl-5 text-xs text-fog-400">{SECTIONS.map((x) => <li key={x.id}>{x.label}</li>)}</ol>
    </div>
  );
}

export function modeTone(mode?: string): Tone {
  return mode === "live_auto" ? "bad" : mode === "demo_auto" ? "info" : "muted";
}
export function modeLabel(mode?: string) {
  return mode === "live_auto" ? "LIVE AUTO" : mode === "demo_auto" ? "DEMO AUTO" : "MONITOR";
}

const PROFILE_TONE: Record<string, Tone> = { observer: "muted", research_autonomy: "info", demo_full_autonomy: "gold", live_authorized_autonomy: "bad" };

function TopBar({ s, error, autonomy, onKill, onSearch, onAutonomy, onSettings, onNotifications }: { s: Json | null; error: string | null; autonomy: Json | null; onKill: () => void; onSearch: () => void; onAutonomy: () => void; onSettings: () => void; onNotifications: () => void }) {
  const { symbol, setSymbol, symbols } = useSymbol();
  const [bell, setBell] = useState(false);
  const conn = s?.connection;
  const now = s?.now_ms ?? Date.now();
  const latency = conn ? Math.max(0, now - conn.last_rx_ms) : null;
  const engine: [Tone, string] = error ? ["bad", "Moteur injoignable"] : s ? ["ok", `Moteur ${s.version}`] : ["muted", "Connexion…"];
  const mt5: [Tone, string] = !s ? ["muted", "—"] : conn ? [conn.terminal === "simulator" ? "warn" : "ok", conn.terminal === "simulator" ? "SIMULATEUR (test)" : "MT5 connecté"] : ["bad", "MT5 déconnecté"];
  const alerts: Json[] = s?.alerts ?? [];
  const critical = alerts.filter((a) => a.level === "critical").length;
  return (
    <header className="relative flex h-14 items-center gap-3 border-b border-ink-700 bg-white/95 px-4 backdrop-blur">
      <div className="flex items-center gap-2" title="État du moteur et de la liaison MT5">
        <Badge tone={engine[0]} dot={!error && !!s}>{engine[1]}</Badge>
        <Badge tone={mt5[0]} dot={!!conn}>{mt5[1]}</Badge>
        {conn && <span className="hidden text-xs text-fog-400 num xl:inline">{conn.server} · #{conn.login} · {latency} ms</span>}
      </div>
      <span className="h-6 w-px bg-ink-700" />
      <Badge tone={modeTone(s?.mode)}>{modeLabel(s?.mode)}</Badge>
      {autonomy && (
        <button onClick={onAutonomy} title="Profil d'autonomie (Risk Control)">
          <Badge tone={PROFILE_TONE[autonomy.profile] ?? "muted"}>{autonomy.profile_label}</Badge>
        </button>
      )}
      <label className="flex items-center gap-2 text-xs text-fog-400">
        Instrument
        <select value={symbol} onChange={(e) => setSymbol(e.target.value)} aria-label="instrument" className="py-1 text-sm">
          {symbols.length === 0 && <option value="">—</option>}
          {symbols.map((x) => <option key={x} value={x}>{x}</option>)}
        </select>
      </label>
      {s?.kill?.active && <Badge tone="bad" dot>ARRÊT D'URGENCE</Badge>}
      {s?.daily_halt && !s?.kill?.active && <Badge tone="warn">Entrées arrêtées</Badge>}
      {(s?.news_brief?.shocks ?? []).length > 0 && <Badge tone="bad">Choc d'actualité</Badge>}
      <div className="flex-1" />
      <button onClick={onSearch} className="hidden items-center gap-2 rounded-md border border-ink-700 bg-white px-2.5 py-1 text-xs text-fog-400 hover:border-aegis-500/60 md:flex" title="Recherche globale">
        Rechercher <kbd className="rounded border border-ink-600 px-1 font-mono text-[10px]">{navigator.platform.includes("Mac") ? "⌘" : "Ctrl"} K</kbd>
      </button>
      <div className="relative">
        <button onClick={() => setBell((b) => !b)} aria-label={`notifications (${alerts.length})`} className="relative rounded-md p-1.5 text-fog-400 hover:bg-ink-750" title="Notifications">
          <span aria-hidden>🔔</span>
          {alerts.length > 0 && <span className={cx("absolute -right-0.5 -top-0.5 min-w-[16px] rounded-full px-1 text-center text-[10px] text-white", critical ? "bg-down-500" : "bg-aegis-500")}>{alerts.length > 99 ? "99+" : alerts.length}</span>}
        </button>
        {bell && (
          <div className="absolute right-0 top-9 z-40 w-96 rounded-xl border border-ink-700 bg-white shadow-panel animate-rise" onMouseLeave={() => setBell(false)}>
            <div className="flex items-center justify-between border-b border-ink-700 px-3 py-2 text-xs font-semibold uppercase tracking-wider text-fog-400">Alertes récentes<button className="text-aegis-300 normal-case" onClick={() => { setBell(false); onNotifications(); }}>tout voir</button></div>
            <ul className="max-h-80 overflow-auto">
              {alerts.length === 0 && <li className="px-3 py-6 text-center text-sm text-fog-500">Aucune alerte.</li>}
              {alerts.slice(0, 12).map((a, i) => (
                <li key={i} className="border-b border-ink-750 px-3 py-2 text-xs"><Badge tone={a.level === "critical" ? "bad" : "warn"}>{a.source}</Badge> <span className="text-fog-500 num">{ago(a.ts_ms)}</span><div className="mt-0.5 text-fog-300">{a.text}</div></li>
              ))}
            </ul>
          </div>
        )}
      </div>
      <button onClick={onSettings} aria-label="paramètres" className="rounded-md p-1.5 text-fog-400 hover:bg-ink-750" title="Settings">⚙</button>
      <span className="h-6 w-px bg-ink-700" />
      <Button kind="danger" small onClick={onKill} disabled={!s || s?.kill?.active} title="Bloque toute nouvelle entrée immédiatement">■ Arrêt d'urgence</Button>
    </header>
  );
}

const fold = (x: string) => x.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();

interface Hit { section: SectionDef; tab: TabDef }
const ALL_HITS: Hit[] = SECTIONS.flatMap((section) => section.tabs.map((tab) => ({ section, tab })));

/** Ctrl/Cmd+K: jump to any section or tab by name or keyword. */
function Palette({ open, onClose, onPick, enabled }: { open: boolean; onClose: () => void; onPick: (section: string, tab: string) => void; enabled: (id: string) => boolean }) {
  const [q, setQ] = useState("");
  const [sel, setSel] = useState(0);
  useEffect(() => { if (open) { setQ(""); setSel(0); } }, [open]);
  const items = ALL_HITS.filter((h) => enabled(h.section.id) && (!q || fold(`${h.section.label} ${h.tab.label} ${h.tab.keywords ?? ""}`).includes(fold(q))));
  useEffect(() => setSel(0), [q]);
  if (!open) return null;
  const pick = (h?: Hit) => { if (h) { onPick(h.section.id, h.tab.id); onClose(); } };
  return (
    <div className="fixed inset-0 z-50 flex items-start justify-center bg-[#18202B]/30 pt-[12vh] backdrop-blur-sm" onClick={onClose} role="dialog" aria-modal="true" aria-label="Recherche globale">
      <div className="w-[600px] max-w-[92vw] overflow-hidden rounded-xl border border-ink-600 bg-white shadow-panel animate-rise" onClick={(e) => e.stopPropagation()}>
        <input
          autoFocus
          className="w-full rounded-none border-0 border-b border-ink-700 px-4 py-3 text-base focus:shadow-none"
          placeholder="Aller à… (section, vue, mot-clé : tick, choc, champion, spread…)"
          value={q}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") { e.preventDefault(); setSel((i) => Math.min(items.length - 1, i + 1)); }
            else if (e.key === "ArrowUp") { e.preventDefault(); setSel((i) => Math.max(0, i - 1)); }
            else if (e.key === "Enter") pick(items[sel]);
            else if (e.key === "Escape") onClose();
          }}
        />
        <ul className="max-h-[50vh] overflow-y-auto py-1" role="listbox">
          {items.length === 0 && <li className="px-4 py-6 text-center text-sm text-fog-500">Aucun résultat.</li>}
          {items.map((h, i) => (
            <li key={`${h.section.id}-${h.tab.id}`} role="option" aria-selected={i === sel}>
              <button onMouseEnter={() => setSel(i)} onClick={() => pick(h)} className={cx("flex w-full items-center gap-3 px-4 py-2 text-left text-sm", i === sel ? "bg-aegis-200/50 text-aegis-300" : "text-fog-300")}>
                <span className="w-4 text-center text-fog-500">{h.section.icon}</span>
                <span className="flex-1">{h.tab.label}</span>
                <span className="text-[11px] uppercase tracking-wider text-fog-500">{h.section.label}</span>
              </button>
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}

function parseHash() {
  const h = new URLSearchParams(window.location.hash.slice(1));
  return { section: h.get("page") ?? "command", tab: h.get("tab") ?? "" };
}

export default function App() {
  const toast = useToast();
  const initial = parseHash();
  const [section, setSection] = useState(SECTIONS.some((x) => x.id === initial.section) ? initial.section : "command");
  const [tabs, setTabs] = useState<Record<string, string>>(initial.tab ? { [initial.section]: initial.tab } : {});
  const [profile, setProfile] = useState<ProfileView | null | undefined>(undefined);
  const [killOpen, setKillOpen] = useState(false);
  const [killReason, setKillReason] = useState("");
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [helpOpen, setHelpOpen] = useState(false);
  const [symbol, setSymbol] = useState("");
  const configured = !!profile;
  const sum = usePoll(() => (configured ? api.summary() : Promise.resolve(null)), 1000, [configured]);
  const autonomy = usePoll(() => (configured ? api.view("autonomy") : Promise.resolve(null)), 4000, [configured]);
  const s = sum.data;
  const symbols: string[] = (s?.specs ?? []).map((x: Json) => x.symbol);
  useEffect(() => { if (!symbol && symbols.length) setSymbol(symbols[0]); }, [symbols.join(","), symbol]);

  const go = (sec: string, tab?: string) => {
    setSection(sec);
    if (tab) setTabs((t) => ({ ...t, [sec]: tab }));
  };

  useEffect(() => {
    api.profileLoad()
      .then((p) => {
        setProfile(p);
        if (!p) go("settings", "connection");
      })
      .catch(() => setProfile(null));
  }, []);

  useEffect(() => {
    window.history.replaceState(null, "", `#page=${section}&tab=${tabs[section] ?? ""}`);
  }, [section, tabs]);

  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      const typing = e.target instanceof HTMLElement && ["INPUT", "TEXTAREA", "SELECT"].includes(e.target.tagName);
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") { e.preventDefault(); setPaletteOpen((o) => !o); return; }
      if (e.altKey && /^Digit[0-9]$/.test(e.code)) {
        const n = Number(e.code.slice(5));
        const target = SECTIONS[n === 0 ? 9 : n - 1];
        if (target) { e.preventDefault(); setSection(target.id); }
        return;
      }
      if (!typing && e.key === "?") { e.preventDefault(); setHelpOpen(true); }
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, []);

  const unauthorized = sum.error && sum.error.startsWith("UNAUTHORIZED");
  const enabled = (id: string) => configured || id === "settings";
  const current = SECTIONS.find((x) => x.id === section) ?? SECTIONS[0];
  const tabId = tabs[current.id] && current.tabs.some((t) => t.id === tabs[current.id]) ? tabs[current.id] : current.tabs[0].id;

  const kill = async () => {
    try {
      toast("ok", await api.command("kill", { reason: killReason || "arrêt depuis AEGIS Desktop" }));
      setKillOpen(false);
      setKillReason("");
      sum.refresh();
    } catch (e) {
      toast("bad", (e as ApiError).message);
    }
  };

  const content = () => {
    if (profile === undefined) return null;
    if (!configured || (current.id === "settings" && tabId === "connection"))
      return (
        <Connection
          profile={profile}
          onConnected={(p) => { setProfile(p); go("command"); sum.refresh(); }}
          onForget={() => setProfile(null)}
        />
      );
    const tab = current.tabs.find((t) => t.id === tabId)!;
    return tab.render({ s, refresh: sum.refresh, go });
  };

  return (
    <SymbolCtx.Provider value={{ symbol, setSymbol, symbols }}>
      <div className="flex h-full">
        <aside className="flex w-60 shrink-0 flex-col border-r border-ink-700 bg-ink-950">
          <div className="flex items-center gap-3 px-5 py-4">
            <img src="/aegis-logo.svg" className="h-9 w-9" alt="" />
            <div>
              <div className="text-sm font-semibold tracking-[.35em]">AEGIS</div>
              <div className="text-[10px] text-fog-500">3.0 · tick-first</div>
            </div>
          </div>
          <div className="gold-rule mx-5 mb-2" />
          <nav className="min-h-0 flex-1 overflow-y-auto px-3 pb-3" aria-label="sections">
            {SECTIONS.map((x, i) => (
              <button
                key={x.id}
                disabled={!enabled(x.id)}
                onClick={() => setSection(x.id)}
                aria-current={section === x.id ? "page" : undefined}
                title={i < 10 ? `Alt ${(i + 1) % 10}` : undefined}
                className={cx(
                  "mb-0.5 flex w-full items-center gap-3 rounded-lg px-3 py-2 text-left text-sm transition-colors disabled:opacity-30",
                  section === x.id ? "bg-aegis-500/12 font-medium text-aegis-300 shadow-[inset_2px_0_0_#C6A15B]" : "text-fog-300 hover:bg-ink-800",
                )}
              >
                <span className="w-4 text-center text-fog-500">{x.icon}</span>
                <span className="flex-1">{x.label}</span>
                {i < 10 && <span className="text-[10px] text-fog-500 num">{(i + 1) % 10}</span>}
              </button>
            ))}
          </nav>
          <div className="border-t border-ink-700 px-5 py-3 text-[11px] leading-relaxed text-fog-500">
            {profile ? (
              <>
                <div className="truncate num">{profile.url}</div>
                <div>{profile.local ? "moteur local (processus détaché)" : "moteur distant"}</div>
                <div>Données : {s ? ago(s.now_ms) : "—"}</div>
              </>
            ) : "Aucun moteur configuré"}
          </div>
        </aside>
        <div className="flex min-w-0 flex-1 flex-col">
          {configured && (
            <TopBar s={s} error={sum.error} autonomy={autonomy.data} onKill={() => setKillOpen(true)} onSearch={() => setPaletteOpen(true)} onAutonomy={() => go("risk", "autonomy")} onSettings={() => go("settings")} onNotifications={() => go("system", "alerts")} />
          )}
          {configured && sum.error && (
            <div className="border-b border-down-500/30 bg-down-500/10 px-5 py-2 text-sm text-down-400">
              {unauthorized ? "Le moteur refuse le jeton : reconfigurez la connexion (Settings)." : `Moteur injoignable — ${sum.error}. Les dernières données affichées peuvent être périmées.`}
            </div>
          )}
          {current.tabs.length > 1 && configured && (
            <div className="flex gap-1 overflow-x-auto border-b border-ink-700 bg-ink-900 px-4" role="tablist" aria-label={current.label}>
              {current.tabs.map((t) => (
                <button key={t.id} role="tab" aria-selected={t.id === tabId} onClick={() => go(current.id, t.id)} className={cx("whitespace-nowrap border-b-2 px-3 py-2 text-sm transition-colors", t.id === tabId ? "border-aegis-500 font-medium text-aegis-300" : "border-transparent text-fog-400 hover:text-fog-100")}>
                  {t.label}
                </button>
              ))}
            </div>
          )}
          <main className="min-h-0 flex-1 overflow-y-auto p-5">{content()}</main>
        </div>
        <Palette open={paletteOpen} onClose={() => setPaletteOpen(false)} onPick={(sec, tab) => go(sec, tab)} enabled={enabled} />
        <Modal open={helpOpen} title="Raccourcis clavier" onClose={() => setHelpOpen(false)}><Shortcuts /></Modal>
        <Modal open={killOpen} title="Engager l'arrêt d'urgence ?" onClose={() => setKillOpen(false)}>
          <p className="mb-3 text-sm text-fog-300">
            Toutes les nouvelles entrées sont bloquées immédiatement. Selon la politique configurée, les ordres en attente d'AEGIS sont annulés et les positions conservées avec leurs stops (ou clôturées). La réinitialisation exige la phrase de confirmation.
          </p>
          <input className="mb-4 w-full" placeholder="Raison (facultatif)" value={killReason} onChange={(e) => setKillReason(e.target.value)} />
          <div className="flex justify-end gap-2">
            <Button kind="ghost" onClick={() => setKillOpen(false)}>Annuler</Button>
            <Button kind="danger" onClick={kill}>Engager l'arrêt</Button>
          </div>
        </Modal>
      </div>
    </SymbolCtx.Provider>
  );
}
