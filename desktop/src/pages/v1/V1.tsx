// AEGIS V1 (phase 6): the V1 strategy section — dashboard, strategy, positions, history,
// settings, control centre. Every value comes from the engine (`/api/v1/view/v1`, summary,
// orders, deals, collect). Every button sends a real engine command and shows its answer or
// refusal; nothing is simulated here.
import { ReactNode, useEffect, useMemo, useState } from "react";
import { api, ApiError, Json } from "../../api";
import { Badge, Button, KV, Modal, Panel, Tone, cx, useToast } from "../../components/ui";
import { ConfirmButton, EmptyBox, ErrorBox, Grid, Note, PageHeader, Skeleton, StatCard, useView } from "../../components/kit";
import { SortTable } from "../../components/table";
import { fmtDateTime, fmtNum, fmtPrice, fmtSigned, fmtTime, tone } from "../../format";

type Go = (section: string, tab?: string) => void;

const SIDE: Record<string, string> = { buy: "BUY", sell: "SELL" };
const COLOR: Record<string, [string, string]> = { green: ["verte", "bg-up-500"], red: ["rouge", "bg-down-500"], neutral: ["neutre", "bg-fog-500"] };
const VERDICT: Record<string, [Tone, string]> = { enter: ["ok", "ENTRÉE"], no_signal: ["muted", "pas de signal"], wait: ["info", "attente"], blocked: ["warn", "bloquée"] };
const ORDER_STATUS: Record<string, [Tone, string]> = {
  created: ["muted", "créé"], authorized: ["muted", "autorisé"], sent: ["info", "envoyé"], placed: ["info", "placé"], filled: ["ok", "exécuté"],
  partially_filled: ["warn", "partiel"], rejected: ["bad", "rejeté"], unknown: ["warn", "inconnu"], not_executed: ["muted", "non exécuté"],
};
const MODE_V1: Record<string, [Tone, string]> = { backtest: ["muted", "BACKTEST"], demo: ["info", "DÉMO"], real: ["bad", "RÉEL"] };

function useV1(ms = 1000) {
  return useView("v1", ms);
}

function Candle({ label, color }: { label: string; color: string | null | undefined }) {
  const c = color ? COLOR[color] : null;
  return (
    <span className="inline-flex items-center gap-1.5">
      <span className={cx("inline-block h-3 w-3 rounded-sm", c ? c[1] : "border border-dashed border-fog-500")} aria-hidden />
      <span>{label} {c ? c[0] : "inconnue"}</span>
    </span>
  );
}

function sideBadge(side?: string | null) {
  if (!side) return <span className="text-fog-500">—</span>;
  return <Badge tone={side === "buy" ? "ok" : "bad"}>{SIDE[side] ?? side}</Badge>;
}

function digitsFor(s: Json, symbol?: string) {
  const spec = (s?.specs ?? []).find((x: Json) => x.symbol === symbol);
  return spec?.digits ?? 5;
}

// ---------------------------------------------------------------- state summary

interface Facts {
  connected: boolean;
  simulator: boolean;
  account: Json | null;
  demoAccount: boolean;
  engineMode: string;
  kill: boolean;
}

function facts(s: Json | null): Facts {
  const conn = s?.connection;
  const simulator = conn?.terminal === "simulator";
  const account = s?.account ?? null;
  return {
    connected: !!conn,
    simulator,
    account,
    demoAccount: !!account && (account.trade_mode === "demo" || simulator),
    engineMode: s?.mode ?? "monitor",
    kill: !!s?.kill?.active,
  };
}

function accountLabel(f: Facts) {
  if (!f.connected) return "aucun terminal connecté";
  if (!f.account) return "compte : informations non reçues";
  if (f.simulator) return "SIMULATEUR (adaptateur de test, pas MT5)";
  const kind = f.account.trade_mode === "demo" ? "DÉMO" : f.account.trade_mode === "real" ? "RÉEL" : "CONCOURS";
  return `compte ${kind} ${f.account.login} · ${f.account.server}`;
}

// ---------------------------------------------------------------- dashboard

export function V1Dashboard({ s, refresh, go }: { s: Json; refresh: () => void; go: Go }) {
  const q = useV1();
  const v = q.data;
  const f = facts(s);
  const digits = digitsFor(s, v?.settings?.symbol);
  return (
    <div>
      <PageHeader
        title="AEGIS V1 — Tableau de bord"
        subtitle="Stratégie M1/M2 : bougie M1 verte et M2 verte = BUY, les deux rouges = SELL, sinon rien. Take-profit seul, pas de stop-loss individuel, aucune clôture automatique par V1."
      />
      {q.error && !v && <ErrorBox text={q.error} />}
      {!v && !q.error && <Skeleton />}
      {v && (
        <>
          {v.error && <div className="mb-4"><Note tone="warn">V1 arrêtée : {v.error}</Note></div>}
          <Grid cols={4}>
            <StatCard label="Liaison MT5" value={f.connected ? (f.simulator ? "Simulateur" : "Connecté") : "Déconnecté"} tone={f.connected ? (f.simulator ? "text-warn-400" : "text-up-400") : "text-down-400"} sub={accountLabel(f)} />
            <StatCard label="Mode V1" value={MODE_V1[v.settings.mode]?.[1] ?? v.settings.mode} tone={v.settings.mode === "demo" ? "text-info-400" : "text-fog-100"} sub={`moteur ${f.engineMode === "demo_auto" ? "DEMO AUTO" : f.engineMode === "live_auto" ? "LIVE AUTO" : "MONITOR"}`} accent />
            <StatCard label="Positions V1" value={`${v.positions.length} / ${v.settings.max_positions}`} sub={v.in_flight ? `${v.in_flight} ordre(s) envoyé(s), pas encore sur le compte` : `${v.settings.symbol} · ${v.settings.volume} lot · TP ${v.settings.tp_points} pts`} />
            <StatCard label="Arrêt d'urgence" value={f.kill ? "ENGAGÉ" : "non engagé"} tone={f.kill ? "text-down-400" : "text-up-400"} sub={f.kill ? s?.kill?.reason ?? "" : "nouvelles entrées autorisées par cette protection"} />
          </Grid>
          <div className="mt-4 grid gap-4 xl:grid-cols-2">
            <Panel title="Ce que fait V1 maintenant">
              <p className={cx("text-sm", v.execution_block ? "text-warn-400" : "text-fog-200")}>{v.execution}</p>
              <div className="mt-3"><LiveCandles v={v} digits={digits} /></div>
            </Panel>
            <Panel title="Compte" right={f.account ? <span className="num">{f.account.currency}</span> : null}>
              {f.account ? (
                <KV rows={[
                  ["Solde", <span className="num">{fmtNum(f.account.balance)}</span>],
                  ["Équité", <span className="num">{fmtNum(f.account.equity)}</span>],
                  ["Résultat flottant", <span className={cx("num", tone(s?.floating_pnl))}>{fmtSigned(s?.floating_pnl)}</span>],
                  ["Résultat du jour", <span className={cx("num", tone(s?.daily_net))}>{fmtSigned(s?.daily_net)}</span>],
                  ["Levier", <span className="num">1:{f.account.leverage}</span>],
                ]} />
              ) : <EmptyBox>Aucun compte : connectez le terminal MT5 (Centre de contrôle).</EmptyBox>}
            </Panel>
          </div>
          <Panel title="Compteurs depuis le démarrage du moteur" className="mt-4">
            <Counts c={v.counts} />
          </Panel>
          <div className="mt-4">
            <ControlCenter s={s} refresh={refresh} go={go} compact />
          </div>
        </>
      )}
    </div>
  );
}

function Counts({ c }: { c: Json }) {
  const items: [string, number][] = [
    ["Évaluations", c.evaluations], ["Signaux", c.signals], ["Sans signal", c.no_signal], ["Fenêtres manquées", c.missed],
    ["Entrerait (backtest)", c.would_enter], ["Attentes", c.waits], ["Bloquées", c.blocked], ["Ordres envoyés", c.sent],
    ["Non envoyés", c.not_sent], ["Exécutés", c.filled], ["Rejetés", c.rejected], ["Fermées (dont TP)", c.closed],
  ];
  return (
    <div className="grid grid-cols-2 gap-x-6 gap-y-2 text-sm md:grid-cols-4 xl:grid-cols-6">
      {items.map(([k, n]) => (
        <div key={k} className="flex justify-between gap-2 border-b border-ink-700 pb-1">
          <span className="text-fog-400">{k}</span>
          <span className="num">{k.startsWith("Fermées") ? `${n} (${c.closed_tp})` : n}</span>
        </div>
      ))}
    </div>
  );
}

function useNow(ms = 500) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), ms);
    return () => clearInterval(t);
  }, [ms]);
  return now;
}

function LiveCandles({ v, digits }: { v: Json; digits: number }) {
  const now = useNow();
  const l = v.live;
  if (!l) return <EmptyBox>Aucun tick reçu pour {v.settings.symbol} : pas de bougie en cours.</EmptyBox>;
  const left = Math.max(0, Math.round((l.window_end_ts - now) / 1000));
  return (
    <div className="space-y-2 text-sm">
      <div className="flex flex-wrap items-center gap-4">
        <Candle label="M1" color={l.m1_color} />
        <Candle label="M2" color={l.m2_color} />
        <span className="num text-fog-300">prix {fmtPrice(l.price, digits)}</span>
      </div>
      <div className="text-xs text-fog-400 num">
        M1 ouverte {fmtTime(l.m1_open_ts)} à {fmtPrice(l.m1_open, digits)} · M2 ouverte {fmtTime(l.m2_open_ts)} à {fmtPrice(l.m2_open, digits)}
      </div>
      <div className="text-xs">
        {l.evaluated
          ? <span className="text-fog-400">Minute déjà évaluée ; prochaine évaluation à la fenêtre de la minute suivante.</span>
          : <span className="text-fog-300 num">Fin de la fenêtre d'observation : {fmtTime(l.window_end_ts)} ({left > 0 ? `dans ${left} s` : "dès le prochain tick"})</span>}
      </div>
      <div className="text-[11px] text-fog-500">
        Couleurs provisoires lues au dernier tick ({fmtTime(l.last_ts)}) : ce n'est pas une décision.
        {l.continuous_since ? ` Données continues depuis ${fmtTime(l.continuous_since)}.` : " Données pas encore continues : une bougie ouverte avant n'a pas d'ouverture connue."}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------- strategy

export function V1Strategy({ s }: { s: Json }) {
  const q = useV1();
  const v = q.data;
  const digits = digitsFor(s, v?.settings?.symbol);
  if (!v) return q.error ? <ErrorBox text={q.error} /> : <Skeleton />;
  const last = v.decisions?.[0]?.decision;
  return (
    <div>
      <PageHeader
        title="Stratégie M1 / M2"
        subtitle={`Lecture des bougies ${v.settings.symbol} à la fin d'une fenêtre de ${v.settings.window_s} s après l'ouverture de chaque minute. Délai de nouvelle entrée : ${v.settings.reentry_min} min. Maximum ${v.settings.max_positions} positions.`}
      />
      <div className="grid gap-4 xl:grid-cols-2">
        <Panel title="Bougies en cours">
          <LiveCandles v={v} digits={digits} />
        </Panel>
        <Panel title="Prochaine entrée possible">
          <KV rows={[
            ["Dernière minute évaluée", <span className="num">{fmtTime(v.last_evaluated_m1)}</span>],
            ["Dernière entrée", <span className="num">{v.last_entry_ts ? fmtDateTime(v.last_entry_ts) : "aucune"}</span>],
            ["Positions comptées", <span className="num">{v.positions.length} sur le compte + {v.in_flight} en cours d'envoi</span>],
            ["Nouvelle entrée au plus tôt", <span className="num">{v.positions.length + v.in_flight === 0 ? "dès le prochain signal" : last?.next_entry_ts ? (last.next_entry_ts > Date.now() ? fmtTime(last.next_entry_ts) : "délai écoulé : dès le prochain signal") : "—"}</span>],
            ["Exécution", <span className={v.execution_block ? "text-warn-400" : ""}>{v.settings.mode === "demo" ? (v.execution_block ? `bloquée : ${v.execution_block}` : "ordres envoyés au compte de démonstration") : "aucun ordre (observation)"}</span>],
          ]} />
        </Panel>
      </div>
      <div className="mt-4"><Note>Heures des colonnes : heure locale de cet ordinateur. Les heures écrites dans les explications du moteur sont en UTC.</Note></div>
      <Panel title={`Décisions (${v.decisions.length} dernières)`} className="mt-4" pad={false}>
        <SortTable
          rows={v.decisions as Json[]}
          rowKey={(d: Json, i) => `${d.evaluation?.m1_open_ts ?? i}-${i}`}
          initial={["minute", "desc"]}
          filter={(d: Json) => `${d.action} ${(d.decision?.reasons ?? []).join(" ")} ${d.evaluation?.reason ?? ""}`}
          empty="Aucune minute évaluée depuis le démarrage du moteur."
          cols={[
            { key: "minute", label: "Minute", sort: (d: Json) => d.evaluation?.m1_open_ts, render: (d: Json) => <span className="num">{fmtTime(d.evaluation?.m1_open_ts)}</span> },
            { key: "m1", label: "M1", render: (d: Json) => <Candle label="" color={d.evaluation?.m1?.color} /> },
            { key: "m2", label: "M2", render: (d: Json) => <Candle label="" color={d.evaluation?.m2?.color} /> },
            { key: "signal", label: "Signal", render: (d: Json) => sideBadge(d.evaluation?.signal) },
            { key: "verdict", label: "Décision", render: (d: Json) => { const x = VERDICT[d.decision?.verdict] ?? ["muted", d.evaluation?.outcome === "missed" ? "fenêtre manquée" : "—"]; return <Badge tone={x[0]}>{x[1]}</Badge>; } },
            { key: "why", label: "Explication", render: (d: Json) => <span className="text-xs text-fog-300">{[...(d.decision?.reasons ?? []), ...(d.decision ? [] : [d.evaluation?.reason ?? ""])].filter(Boolean).join(" ; ")}</span> },
            { key: "action", label: "Suite donnée", render: (d: Json) => <span className="text-xs">{d.action}</span> },
          ]}
        />
      </Panel>
    </div>
  );
}

// ---------------------------------------------------------------- positions

export function V1Positions({ s }: { s: Json }) {
  const q = useV1();
  const v = q.data;
  if (!v) return q.error ? <ErrorBox text={q.error} /> : <Skeleton />;
  const digits = digitsFor(s, v.settings.symbol);
  const tickets = new Set((v.positions as Json[]).map((p) => p.ticket));
  const rows = (s?.positions ?? []).filter((p: Json) => tickets.has(p.ticket));
  const others = (s?.positions ?? []).length - rows.length;
  const floating = rows.reduce((a: number, p: Json) => a + p.profit + p.swap + p.commission, 0);
  return (
    <div>
      <PageHeader title="Positions V1" subtitle="Positions ouvertes par V1 sur le compte connecté (numéro magique AEGIS, commentaire v1-). V1 ne ferme aucune position : chacune se ferme à son take-profit, à la main dans MT5, ou par la politique d'arrêt d'urgence si elle est configurée pour clôturer." />
      <Grid cols={4}>
        <StatCard label="Ouvertes" value={`${rows.length} / ${v.settings.max_positions}`} accent />
        <StatCard label="En cours d'envoi" value={v.in_flight} sub="comptées comme positions" />
        <StatCard label="Résultat flottant" value={fmtSigned(floating)} tone={tone(floating)} sub={s?.account?.currency ?? ""} />
        <StatCard label="Autres positions du compte" value={others} sub="non gérées par V1" />
      </Grid>
      <Panel title="Positions" className="mt-4" pad={false}>
        <SortTable
          rows={rows}
          rowKey={(p: Json) => p.ticket}
          initial={["open", "desc"]}
          empty="Aucune position V1 ouverte."
          cols={[
            { key: "ticket", label: "Ticket", render: (p: Json) => <span className="num">{p.ticket}</span> },
            { key: "open", label: "Ouverture", sort: (p: Json) => p.open_ts, render: (p: Json) => <span className="num">{fmtDateTime(p.open_ts)}</span> },
            { key: "side", label: "Sens", render: (p: Json) => sideBadge(p.side) },
            { key: "vol", label: "Volume", align: "right", render: (p: Json) => <span className="num">{p.volume}</span> },
            { key: "price", label: "Prix d'entrée", align: "right", render: (p: Json) => <span className="num">{fmtPrice(p.price_open, digits)}</span> },
            { key: "tp", label: "Take-profit", align: "right", render: (p: Json) => <span className="num">{fmtPrice(p.tp, digits)}</span> },
            { key: "sl", label: "Stop-loss", render: (p: Json) => (p.sl ? <span className="num">{fmtPrice(p.sl, digits)}</span> : <span className="text-fog-500">aucun (règle V1)</span>) },
            { key: "pnl", label: "Résultat", align: "right", sort: (p: Json) => p.profit, render: (p: Json) => <span className={cx("num", tone(p.profit + p.swap + p.commission))}>{fmtSigned(p.profit + p.swap + p.commission)}</span> },
            { key: "cid", label: "Identifiant", render: (p: Json) => <span className="font-mono text-xs">{p.comment}</span> },
          ]}
        />
      </Panel>
      <div className="mt-4"><Note tone="warn">Sans stop-loss individuel, une position peut perdre sans limite propre. Protections globales V1 : nombre maximal de positions, volume total maximal, perte maximale du jour, spread maximal, données périmées, arrêt d'urgence. Ce sont des garde-fous, pas des garanties.</Note></div>
    </div>
  );
}

// ---------------------------------------------------------------- history

export function V1History({ s }: { s: Json }) {
  const orders = useView("orders", 5000);
  const deals = useView("deals", 5000);
  const v1 = useV1(5000);
  const sym = v1.data?.settings?.symbol;
  const digits = digitsFor(s, sym);
  const ord: Json[] = useMemo(() => ((orders.data ?? []) as Json[]).filter((o) => String(o.cid).startsWith("v1-")), [orders.data]);
  const dl: Json[] = useMemo(() => ((deals.data ?? []) as Json[]).filter((d) => String(d.origin).startsWith("v1-")), [deals.data]);
  const net = dl.reduce((a, d) => a + d.profit + d.swap + d.commission + (d.fee ?? 0), 0);
  const tp = dl.filter((d) => String(d.comment).toLowerCase().includes("tp")).length;
  const bt = v1.data?.backtest;
  return (
    <div>
      <PageHeader title="Historique V1" subtitle="Ordres V1 enregistrés dans la base (200 derniers ordres AEGIS) et clôtures reçues du terminal (30 derniers jours). Rien n'est recalculé : ce sont les enregistrements du moteur." />
      <Grid cols={4}>
        <StatCard label="Ordres V1" value={ord.length} sub={`${ord.filter((o) => o.status === "filled").length} exécuté(s), ${ord.filter((o) => o.status === "rejected").length} rejeté(s)`} />
        <StatCard label="Clôtures V1" value={dl.length} sub={`dont ${tp} au take-profit`} />
        <StatCard label="Résultat net des clôtures" value={fmtSigned(net)} tone={tone(net)} sub={s?.account?.currency ?? ""} accent />
        <StatCard label="Dernier backtest" value={bt ? fmtSigned(bt.net_change) : "—"} tone={bt ? tone(bt.net_change) : undefined} sub={bt ? `${bt.counts.entries} entrées simulées · ${bt.take_profits} TP` : "aucun dans cette session"} />
      </Grid>
      {(orders.error || deals.error) && <div className="mt-4"><ErrorBox text={orders.error ?? deals.error ?? ""} /></div>}
      <Panel title="Ordres envoyés" className="mt-4" pad={false}>
        <SortTable
          rows={ord}
          rowKey={(o: Json) => o.cid}
          initial={["at", "desc"]}
          filter={(o: Json) => `${o.cid} ${o.status} ${o.message ?? ""}`}
          empty={orders.data ? "Aucun ordre V1 enregistré." : "Chargement…"}
          cols={[
            { key: "at", label: "Envoyé", sort: (o: Json) => o.created_ms, render: (o: Json) => <span className="num">{fmtDateTime(o.created_ms)}</span> },
            { key: "cid", label: "Identifiant", render: (o: Json) => <span className="font-mono text-xs">{o.cid}</span> },
            { key: "side", label: "Sens", render: (o: Json) => sideBadge(o.side) },
            { key: "vol", label: "Volume", align: "right", render: (o: Json) => <span className="num">{o.volume}</span> },
            { key: "price", label: "Prix demandé", align: "right", render: (o: Json) => <span className="num">{fmtPrice(o.price, digits)}</span> },
            { key: "fill", label: "Prix obtenu", align: "right", render: (o: Json) => <span className="num">{fmtPrice(o.fill_price, digits)}</span> },
            { key: "tp", label: "TP", align: "right", render: (o: Json) => <span className="num">{fmtPrice(o.tp, digits)}</span> },
            { key: "status", label: "Statut", render: (o: Json) => { const x = ORDER_STATUS[o.status] ?? ["muted", o.status]; return <Badge tone={x[0]}>{x[1]}</Badge>; } },
            { key: "ticket", label: "Ticket", render: (o: Json) => <span className="num">{o.ticket ?? "—"}</span> },
            { key: "msg", label: "Message", render: (o: Json) => <span className="text-xs text-fog-400">{o.message ?? ""}</span> },
          ]}
        />
      </Panel>
      <Panel title="Positions fermées" className="mt-4" pad={false}>
        <SortTable
          rows={dl}
          rowKey={(d: Json) => d.deal_ticket}
          initial={["at", "desc"]}
          empty={deals.data ? "Aucune clôture V1 reçue." : "Chargement…"}
          cols={[
            { key: "at", label: "Fermée", sort: (d: Json) => d.ts_ms, render: (d: Json) => <span className="num">{fmtDateTime(d.ts_ms)}</span> },
            { key: "pos", label: "Position", render: (d: Json) => <span className="num">{d.position_ticket}</span> },
            { key: "side", label: "Sens", render: (d: Json) => sideBadge(d.side) },
            { key: "vol", label: "Volume", align: "right", render: (d: Json) => <span className="num">{d.volume}</span> },
            { key: "price", label: "Prix de sortie", align: "right", render: (d: Json) => <span className="num">{fmtPrice(d.price, digits)}</span> },
            { key: "net", label: "Net", align: "right", sort: (d: Json) => d.profit, render: (d: Json) => { const n = d.profit + d.swap + d.commission + (d.fee ?? 0); return <span className={cx("num", tone(n))}>{fmtSigned(n)}</span>; } },
            { key: "why", label: "Commentaire MT5", render: (d: Json) => <span className="font-mono text-xs">{d.comment}</span> },
            { key: "origin", label: "Ordre", render: (d: Json) => <span className="font-mono text-xs">{d.origin}</span> },
          ]}
        />
      </Panel>
      {bt && <BacktestReport r={bt} digits={digits} />}
    </div>
  );
}

const DATA_STATUS: Record<string, [Tone, string]> = { complete: ["ok", "données complètes"], incomplete: ["warn", "données incomplètes"], insufficient: ["bad", "données insuffisantes"] };

function BacktestReport({ r, digits }: { r: Json; digits: number }) {
  const st = DATA_STATUS[r.status] ?? ["muted", r.status];
  return (
    <Panel title="Dernier backtest V1" className="mt-4" right={<Badge tone={st[0]}>{st[1]}</Badge>}>
      <p className="mb-3 text-sm text-fog-200">{r.summary}</p>
      <div className="grid gap-4 md:grid-cols-2">
        <KV rows={[
          ["Période (ticks)", <span className="num">{fmtDateTime(r.first_tick_ts)} → {fmtDateTime(r.last_tick_ts)}</span>],
          ["Ticks rejoués", <span className="num">{r.ticks}</span>],
          ["Évaluations / signaux", <span className="num">{r.counts.evaluations} / {r.counts.buy_signals + r.counts.sell_signals} (BUY {r.counts.buy_signals}, SELL {r.counts.sell_signals})</span>],
          ["Entrées / TP atteints / encore ouvertes", <span className="num">{r.counts.entries} / {r.take_profits} / {r.still_open}</span>],
        ]} />
        <KV rows={[
          ["Résultat réalisé", <span className={cx("num", tone(r.realised_net))}>{fmtSigned(r.realised_net)}</span>],
          ["Positions ouvertes (dernier prix)", <span className={cx("num", tone(r.open_net))}>{fmtSigned(r.open_net)}</span>],
          ["Plus forte baisse", <span className="num">{fmtNum(r.max_drawdown)} ({fmtNum(r.max_drawdown_pct)} %)</span>],
          ["Pire perte flottante", <span className="num">{fmtSigned(r.max_floating_loss)}</span>],
        ]} />
      </div>
      {r.data_notes?.length > 0 && <ul className="mt-3 list-disc pl-5 text-xs text-warn-400">{r.data_notes.map((n: string, i: number) => <li key={i}>{n}</li>)}</ul>}
      <details className="mt-3">
        <summary className="cursor-pointer text-xs text-fog-400">Transactions simulées ({r.trades.length} affichées)</summary>
        <div className="mt-2">
          <SortTable
            rows={r.trades as Json[]}
            rowKey={(t: Json) => t.cid}
            initial={["at", "desc"]}
            cols={[
              { key: "at", label: "Entrée", sort: (t: Json) => t.entry_ts, render: (t: Json) => <span className="num">{fmtDateTime(t.entry_ts)}</span> },
              { key: "side", label: "Sens", render: (t: Json) => sideBadge(t.side) },
              { key: "entry", label: "Prix", align: "right", render: (t: Json) => <span className="num">{fmtPrice(t.entry, digits)}</span> },
              { key: "tp", label: "TP", align: "right", render: (t: Json) => <span className="num">{fmtPrice(t.tp, digits)}</span> },
              { key: "exit", label: "Sortie", render: (t: Json) => <span className="num">{t.exit_ts ? fmtDateTime(t.exit_ts) : "encore ouverte"}</span> },
              { key: "net", label: "Net", align: "right", sort: (t: Json) => t.profit, render: (t: Json) => { const n = t.profit + t.commission + t.swap; return <span className={cx("num", tone(n))}>{fmtSigned(n)}</span>; } },
            ]}
          />
        </div>
      </details>
      <p className="mt-3 text-[11px] text-fog-500">Simulation sur les ticks archivés : exécution au prix du tick, sans glissement ni rejet du broker. Un résultat passé ne garantit rien.</p>
    </Panel>
  );
}

// ---------------------------------------------------------------- settings

const FIELDS: { key: string; label: string; unit?: string; step?: string; help: string }[] = [
  { key: "symbol", label: "Instrument", help: "Symbole exact du terminal MT5." },
  { key: "window_s", label: "Fenêtre d'observation", unit: "s", help: "5 ou 10 secondes après l'ouverture de la minute." },
  { key: "volume", label: "Volume par entrée", unit: "lot", step: "0.01", help: "Volume fixe de chaque ordre." },
  { key: "tp_points", label: "Take-profit", unit: "points", step: "1", help: "Distance du TP depuis le prix d'entrée." },
  { key: "reentry_min", label: "Délai avant nouvelle entrée", unit: "min", help: "Tant qu'une position V1 est ouverte." },
  { key: "max_positions", label: "Positions simultanées max", help: "1 à 5, comptées sur le compte + ordres en cours d'envoi." },
  { key: "max_total_volume", label: "Volume total max", unit: "lot", step: "0.01", help: "Somme des volumes V1 ouverts." },
  { key: "max_daily_loss", label: "Perte maximale du jour", unit: "devise du compte", step: "0.01", help: "Obligatoire : bloque les nouvelles entrées une fois atteinte." },
  { key: "max_spread_points", label: "Spread maximal", unit: "points", step: "0.1", help: "Au-delà, pas d'entrée." },
  { key: "max_slippage_points", label: "Glissement maximal", unit: "points", step: "1", help: "Écart de prix accepté à l'exécution." },
  { key: "stale_ms", label: "Données périmées après", unit: "ms", help: "Pas d'entrée sur un prix plus ancien." },
  { key: "max_tick_gap_s", label: "Trou de données", unit: "s", help: "Au-delà entre deux ticks, les bougies en cours perdent leur ouverture connue." },
];

export function V1SettingsPage() {
  const q = useV1(3000);
  const toast = useToast();
  const [form, setForm] = useState<Record<string, string> | null>(null);
  const [busy, setBusy] = useState(false);
  const saved = q.data?.settings;
  useEffect(() => {
    if (saved && !form) setForm(Object.fromEntries(FIELDS.map((f) => [f.key, String(saved[f.key])])));
  }, [saved, form]);
  if (!q.data || !form) return q.error ? <ErrorBox text={q.error} /> : <Skeleton />;
  const changed = FIELDS.some((f) => String(saved[f.key]) !== form[f.key]);
  const save = async () => {
    const next: Json = { ...saved };
    for (const f of FIELDS) next[f.key] = f.key === "symbol" ? form[f.key] : Number(form[f.key].replace(",", "."));
    setBusy(true);
    try {
      toast("ok", await api.command("v1_set_settings", next));
      setForm(null);
      q.refresh();
    } catch (e) {
      toast("bad", (e as ApiError).message);
    } finally {
      setBusy(false);
    }
  };
  return (
    <div>
      <PageHeader title="Paramètres V1" subtitle="Validés et enregistrés par le moteur (v1-settings.json). Une valeur hors limites est refusée avec la raison. Le mode (BACKTEST / DÉMO) se change dans le Centre de contrôle." />
      <Panel title="Réglages" right={<Badge tone={MODE_V1[saved.mode]?.[0] ?? "muted"}>mode {MODE_V1[saved.mode]?.[1] ?? saved.mode}</Badge>}>
        <form className="grid gap-x-6 gap-y-4 md:grid-cols-2 xl:grid-cols-3" onSubmit={(e) => { e.preventDefault(); save(); }}>
          {FIELDS.map((f) => (
            <label key={f.key} className="block text-sm">
              <span className="text-fog-300">{f.label}{f.unit ? ` (${f.unit})` : ""}</span>
              {f.key === "window_s" ? (
                <select className="mt-1 w-full" value={form[f.key]} onChange={(e) => setForm({ ...form, [f.key]: e.target.value })} aria-label={f.label}>
                  <option value="5">5 s</option>
                  <option value="10">10 s</option>
                </select>
              ) : (
                <input className="mt-1 w-full num" aria-label={f.label} inputMode={f.key === "symbol" ? "text" : "decimal"} step={f.step} value={form[f.key]} onChange={(e) => setForm({ ...form, [f.key]: e.target.value })} />
              )}
              <span className={cx("mt-0.5 block text-[11px]", String(saved[f.key]) !== form[f.key] ? "text-aegis-300" : "text-fog-500")}>
                {String(saved[f.key]) !== form[f.key] ? `modifié (enregistré : ${saved[f.key]}) — ` : ""}{f.help}
              </span>
            </label>
          ))}
          <div className="flex items-center gap-2 md:col-span-2 xl:col-span-3">
            <Button kind="primary" type="submit" disabled={busy || !changed}>{busy ? "Enregistrement…" : "Enregistrer"}</Button>
            <Button kind="ghost" disabled={busy || !changed} onClick={() => setForm(null)}>Annuler les modifications</Button>
          </div>
        </form>
      </Panel>
      <div className="mt-4"><Note>Mode RÉEL : verrouillé dans cette version (refusé par le moteur). Aucune transaction réelle n'est possible depuis V1.</Note></div>
    </div>
  );
}

// ---------------------------------------------------------------- control centre

const HOURS = [1, 6, 24, 72, 168];
const BT_DAYS: [number, string][] = [[1, "24 dernières heures"], [3, "3 derniers jours"], [7, "7 derniers jours"], [30, "30 derniers jours"]];
const PHASE: Record<string, [Tone, string]> = { idle: ["muted", "rien demandé"], planning: ["info", "lecture de l'archive"], running: ["info", "en cours"], done: ["ok", "terminée"], unsupported: ["warn", "impossible"] };

function Step({ n, title, state, children, action }: { n: number; title: string; state: ReactNode; children: ReactNode; action: ReactNode }) {
  return (
    <div className="grid gap-3 border-b border-ink-700 py-3 last:border-b-0 md:grid-cols-[minmax(180px,1fr)_3fr]">
      <div className="flex items-start gap-3">
        <span className="mt-0.5 flex h-6 w-6 shrink-0 items-center justify-center rounded-full border border-aegis-500/60 text-xs text-aegis-300 num">{n}</span>
        <div>
          <div className="text-sm font-medium">{title}</div>
          <div className="mt-1">{state}</div>
        </div>
      </div>
      <div className="min-w-0">
        <div className="text-xs leading-relaxed text-fog-400">{children}</div>
        <div className="mt-2 flex flex-wrap items-center gap-2">{action}</div>
      </div>
    </div>
  );
}

export function ControlCenter({ s, refresh, go, compact }: { s: Json; refresh: () => void; go: Go; compact?: boolean }) {
  const toast = useToast();
  const q = useV1();
  const col = useView("collect", 3000);
  const v = q.data;
  const f = facts(s);
  const [busy, setBusy] = useState<string | null>(null);
  const [hours, setHours] = useState(24);
  const [days, setDays] = useState(7);
  const [balance, setBalance] = useState("1000");
  const [commission, setCommission] = useState("0");
  const [preset, setPreset] = useState<{ ok: boolean; text: string } | null>(null);
  const [killOpen, setKillOpen] = useState(false);
  const [phrase, setPhrase] = useState("");

  const run = async (key: string, type: string, args?: Json) => {
    setBusy(key);
    try {
      toast("ok", await api.command(type, args));
      refresh();
      q.refresh();
      col.refresh();
      return true;
    } catch (e) {
      const m = (e as ApiError).message;
      if (key === "backtest" && m.startsWith("TRANSPORT")) toast("info", "Le backtest continue dans le moteur : le résultat s'affichera ici à la fin.");
      else toast("bad", m);
      return false;
    } finally {
      setBusy(null);
    }
  };

  const connect = async () => {
    if (f.connected) {
      toast("info", `MT5 déjà connecté : ${accountLabel(f)}`);
      return;
    }
    setBusy("connect");
    try {
      setPreset({ ok: true, text: await api.connectorPresetSave() });
    } catch (e) {
      setPreset({ ok: false, text: String((e as Error).message ?? e) });
    } finally {
      setBusy(null);
    }
  };

  if (!v) return q.error ? <ErrorBox text={q.error} /> : <Skeleton />;
  const sym = v.settings.symbol;
  const cs = ((col.data?.symbols ?? []) as Json[]).find((x) => x.symbol === sym);
  const ph = PHASE[cs?.phase] ?? ["muted", cs?.phase ?? "—"];
  const demoOn = v.settings.mode === "demo" && f.engineMode === "demo_auto";
  const startBlock = !f.connected ? "terminal MT5 non connecté" : !f.account ? "informations du compte non reçues" : !f.demoAccount ? "le compte connecté n'est pas un compte de démonstration" : f.kill ? "arrêt d'urgence engagé" : v.error ? "paramètres V1 invalides" : null;
  const covered = cs?.coverage ? Math.round((cs.coverage.covered_ms / Math.max(1, cs.coverage.covered_ms + cs.coverage.missing_ms)) * 100) : null;

  return (
    <Panel title="Centre de contrôle" right={compact ? <button className="text-xs text-aegis-300 hover:underline" onClick={() => go("v1", "control")}>détails</button> : null}>
      <Step
        n={1}
        title="Connecter MT5"
        state={<Badge tone={f.connected ? (f.simulator ? "warn" : "ok") : "bad"} dot={f.connected}>{f.connected ? (f.simulator ? "SIMULATEUR" : "connecté") : "déconnecté"}</Badge>}
        action={<Button onClick={connect} disabled={busy === "connect"}>{f.connected ? "Vérifier" : "Connecter MT5"}</Button>}
      >
        {f.connected
          ? <>{accountLabel(f)}{f.account && !f.simulator ? ` · solde ${fmtNum(f.account.balance)} ${f.account.currency}` : ""}</>
          : <>La connexion est établie par l'EA <span className="font-mono">AegisConnector</span> dans le terminal MT5 (déjà connecté à votre compte de démonstration). AEGIS ne se connecte pas au broker et ne demande aucun mot de passe : ce bouton prépare le fichier de réglages de l'EA.</>}
        {preset && (
          <div className={cx("mt-2 rounded border px-2 py-1.5", preset.ok ? "border-up-500/30 text-fog-300" : "border-down-500/30 text-down-400")}>
            {preset.ok ? (
              <>Fichier enregistré : <span className="font-mono break-all">{preset.text}</span>. Dans MT5 : glisser <span className="font-mono">AegisConnector</span> sur un graphique, onglet <em>Paramètres</em>, <em>Charger</em>, choisir ce fichier, <em>OK</em>. L'état passe à « connecté » ici dès que l'EA répond.</>
            ) : <>Fichier non créé : {preset.text}</>}
          </div>
        )}
      </Step>
      <Step
        n={2}
        title="Démarrer la collecte"
        state={<Badge tone={ph[0]} dot={cs?.phase === "running"}>{ph[1]}</Badge>}
        action={
          <>
            <select value={hours} onChange={(e) => setHours(Number(e.target.value))} aria-label="durée de la collecte" className="py-1 text-sm">
              {HOURS.map((h) => <option key={h} value={h}>{h} h</option>)}
            </select>
            <Button onClick={() => run("collect", "collect_history", { symbol: sym, hours })} disabled={!f.connected || busy === "collect" || cs?.phase === "running" || cs?.phase === "planning"}>Démarrer la collecte</Button>
          </>
        }
      >
        Ticks historiques de {sym} demandés au terminal ; seules les périodes absentes de l'archive sont demandées.
        {cs && <> Reçus {cs.ticks_received}, archivés {cs.ticks_stored}, déjà présents {cs.ticks_already_archived} · tranches {cs.done_ranges}/{cs.planned_ranges}{cs.failed?.length ? `, ${cs.failed.length} en échec` : ""}.</>}
        {covered !== null && <> Archive sur les {col.data?.history_hours} dernières heures : {covered} % couvert.</>}
        {cs?.reason && <span className="text-warn-400"> {cs.reason}</span>}
      </Step>
      <Step
        n={3}
        title="Lancer le backtest"
        state={v.backtest_running ? <Badge tone="info" dot>en cours</Badge> : v.backtest ? <Badge tone="ok">résultat disponible</Badge> : <Badge>aucun</Badge>}
        action={
          <>
            {!compact && (
              <>
                <label className="text-xs text-fog-400">Capital <input className="w-20 py-1 num" value={balance} onChange={(e) => setBalance(e.target.value)} aria-label="capital initial" /></label>
                <label className="text-xs text-fog-400">Commission/lot <input className="w-16 py-1 num" value={commission} onChange={(e) => setCommission(e.target.value)} aria-label="commission par lot" /></label>
              </>
            )}
            <select value={days} onChange={(e) => setDays(Number(e.target.value))} aria-label="période du backtest" className="py-1 text-sm">
              {BT_DAYS.map(([d, l]) => <option key={d} value={d}>{l}</option>)}
            </select>
            <Button onClick={() => run("backtest", "v1_backtest", { from_ms: Date.now() - days * 86_400_000, to_ms: 0, initial_balance: Number(balance.replace(",", ".")), commission_per_lot: Number(commission.replace(",", ".")) })} disabled={v.backtest_running || busy === "backtest"}>
              {v.backtest_running ? "Backtest en cours…" : "Lancer le backtest"}
            </Button>
          </>
        }
      >
        Rejoue la stratégie V1 avec les paramètres enregistrés sur les ticks archivés de {sym} (aucun ordre envoyé).
        {v.backtest && <> Dernier résultat : {v.backtest.summary} <button className="text-aegis-300 hover:underline" onClick={() => go("v1", "history")}>voir le rapport</button></>}
      </Step>
      <Step
        n={4}
        title="Démarrer le mode démo"
        state={demoOn ? <Badge tone="info" dot>DÉMO actif</Badge> : <Badge>{MODE_V1[v.settings.mode]?.[1] ?? v.settings.mode}</Badge>}
        action={
          <ConfirmButton
            kind="primary"
            label="Démarrer le mode démo"
            disabled={!!startBlock || demoOn || busy === "demo"}
            title="Démarrer V1 en mode DÉMO ?"
            body={
              <div className="space-y-2">
                <p>Sur {accountLabel(f)}, le moteur passe en DEMO AUTO et V1 envoie de vrais ordres au marché sur ce compte de démonstration :</p>
                <ul className="list-disc pl-5 text-xs">
                  <li>{sym}, {v.settings.volume} lot par entrée, take-profit {v.settings.tp_points} points ;</li>
                  <li>aucun stop-loss individuel, aucune clôture automatique par V1 ;</li>
                  <li>{v.settings.max_positions} positions au plus, nouvelle entrée après {v.settings.reentry_min} min, perte maximale du jour {v.settings.max_daily_loss}.</li>
                </ul>
                <p className="text-xs text-fog-400">Refusé par le moteur sur un compte réel. Arrêt à tout moment avec « Arrêter la stratégie ».</p>
              </div>
            }
            onConfirm={() => run("demo", "v1_demo_start")}
          />
        }
      >
        {demoOn ? (v.execution_block ? <span className="text-warn-400">Aucun ordre ne part pour l'instant : {v.execution_block}</span> : "Les entrées M1/M2 sont envoyées au compte de démonstration.") : startBlock ? <span className="text-warn-400">Impossible : {startBlock}.</span> : "Compte de démonstration connecté : prêt."}
        <span className="mt-1 block text-fog-500">Mode RÉEL : verrouillé dans cette version.</span>
      </Step>
      <Step
        n={5}
        title="Arrêter la stratégie"
        state={<Badge tone={demoOn ? "muted" : "ok"}>{demoOn ? "V1 envoie des ordres" : "aucun envoi"}</Badge>}
        action={<Button onClick={() => run("stop", "v1_stop")} disabled={busy === "stop"}>Arrêter la stratégie</Button>}
      >
        Moteur en MONITOR puis V1 en BACKTEST : plus aucun ordre. Les positions ouvertes restent avec leur take-profit.
      </Step>
      <Step
        n={6}
        title="Arrêt d'urgence"
        state={<Badge tone={f.kill ? "bad" : "muted"} dot={f.kill}>{f.kill ? "ENGAGÉ" : "non engagé"}</Badge>}
        action={f.kill ? (
          <>
            <input className="w-36 py-1 text-sm" placeholder="RESET AEGIS" value={phrase} onChange={(e) => setPhrase(e.target.value)} aria-label="phrase de réinitialisation" />
            <Button onClick={async () => { if (await run("reset", "reset_kill", { phrase })) setPhrase(""); }} disabled={busy === "reset" || !phrase}>Réinitialiser</Button>
          </>
        ) : <Button kind="danger" onClick={() => setKillOpen(true)}>■ Arrêt d'urgence</Button>}
      >
        Bloque immédiatement toute nouvelle entrée (V1 et autres stratégies). Les positions ouvertes sont traitées selon la politique d'arrêt configurée (par défaut : conservées). Après réinitialisation, le moteur repasse en MONITOR.
      </Step>
      <Modal open={killOpen} title="Engager l'arrêt d'urgence ?" onClose={() => setKillOpen(false)}>
        <p className="mb-4 text-sm text-fog-300">Toutes les nouvelles entrées sont bloquées immédiatement. La réinitialisation exige la phrase « RESET AEGIS ».</p>
        <div className="flex justify-end gap-2">
          <Button kind="ghost" onClick={() => setKillOpen(false)}>Annuler</Button>
          <Button kind="danger" onClick={async () => { await run("kill", "kill", { reason: "arrêt d'urgence depuis le centre de contrôle V1" }); setKillOpen(false); }}>Engager l'arrêt</Button>
        </div>
      </Modal>
    </Panel>
  );
}

export function V1Control({ s, refresh, go }: { s: Json; refresh: () => void; go: Go }) {
  return (
    <div>
      <PageHeader title="Centre de contrôle V1" subtitle="Chaîne de la V1 : connecter MT5 → collecter les ticks → backtester → exécuter en démo. Chaque bouton envoie une vraie commande au moteur et affiche sa réponse ou son refus." />
      <ControlCenter s={s} refresh={refresh} go={go} />
    </div>
  );
}
