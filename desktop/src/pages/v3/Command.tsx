// COMMAND CENTER — the essentials at a glance, all read from the engine every second.
import { Json } from "../../api";
import { Badge, Panel } from "../../components/ui";
import { EmptyBox, Grid, StatCard } from "../../components/kit";
import { TickChart } from "../../components/Spark";
import { useView } from "../../components/kit";
import { ago, fmtMoney, fmtNum, fmtPct, fmtPrice, fmtSigned, fmtTime, tone } from "../../format";
import { useSymbol } from "../../symbol";
import { actionTone } from "./LiveMarket";

export default function Command({ s, go }: { s: Json; go: (page: string) => void }) {
  const { symbol } = useSymbol();
  const tickq = useView("tick", 1000);
  if (!s) return <EmptyBox>Connexion au moteur…</EmptyBox>;
  const ccy = s.account?.currency ?? "";
  const m: Json = (s.markets ?? []).find((x: Json) => x.symbol === symbol);
  const spec: Json = (s.specs ?? []).find((x: Json) => x.symbol === symbol);
  const digits = spec?.digits ?? 5;
  const tb: Json = s.tick_brief ?? {};
  const ts: Json = (tb.symbols ?? []).find((x: Json) => x.symbol === symbol);
  const d: Json = ts?.last_decision;
  const nb: Json = s.news_brief ?? {};
  const learn: Json = (tb.learning ?? []).find((r: Json) => r.data_origin === (s.connection?.terminal === "simulator" ? "synthetic" : "broker"));
  const day: Json = s.day;
  const losses = day ? day.gross_loss : null;
  const recent = ((tickq.data?.symbols ?? []).find((x: Json) => x.symbol === symbol)?.recent ?? []).slice(-300);
  const guardianOk = !s.kill?.active && !s.daily_halt;
  const tile = (page: string) => ({ role: "button", tabIndex: 0, onClick: () => go(page), onKeyDown: (e: React.KeyboardEvent) => e.key === "Enter" && go(page), className: "cursor-pointer" });
  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight">Command Center</h1>
          <p className="text-sm text-fog-400">{symbol || "aucun instrument"} · {s.connection ? `${s.connection.server} #${s.connection.login}` : "terminal déconnecté"} · données {ago(s.now_ms)}</p>
        </div>
      </div>
      <div className="gold-rule" />
      <Grid cols={5}>
        <StatCard label="Bid" value={fmtPrice(m?.tick?.bid, digits)} tone="text-up-400" accent />
        <StatCard label="Ask" value={fmtPrice(m?.tick?.ask, digits)} tone="text-down-400" />
        <StatCard label="Spread" value={m?.spread_points != null ? `${fmtNum(m.spread_points, 1)} pts` : "—"} sub={ts?.activity ? `activité ${ts.activity}` : undefined} />
        <StatCard label="Net du jour" value={fmtSigned(s.daily_net)} tone={tone(s.daily_net)} sub={s.daily_net_pct != null ? fmtPct(s.daily_net_pct / 100, 2) : undefined} />
        <StatCard label="Pertes du jour" value={losses != null ? fmtMoney(losses, ccy) : "—"} tone={losses ? "text-down-400" : undefined} sub={day ? `${day.consecutive_losses} perte(s) consécutive(s)` : undefined} />
      </Grid>
      <Grid cols={5}>
        <div {...tile("execution")}><StatCard label="Positions ouvertes" value={(s.positions ?? []).length} sub={`${(s.pending ?? []).length} ordre(s) en attente`} /></div>
        <StatCard label="Transactions du jour" value={day?.closed_trades ?? 0} sub={day ? `${day.winning_trades} gagnante(s), ${day.entries_sent} entrée(s) envoyée(s)` : undefined} />
        <div {...tile("ai")}><StatCard label="Signaux tick" value={ts ? `${ts.buys} / ${ts.sells}` : "—"} sub={ts ? `achat / vente · ${ts.waits} WAIT` : "aucun tick"} /></div>
        <div {...tile("learning")}><StatCard label="Fast Learning" value={learn ? (learn.validated ? "validé" : learn.drift_active ? "dérive" : "en apprentissage") : "—"} sub={learn ? `${learn.total_seen} expérience(s)` : undefined} tone={learn?.validated ? "text-up-400" : undefined} /></div>
        <div {...tile("risk")}><StatCard label="Risk Guardian" value={guardianOk ? "actif" : s.kill?.active ? "ARRÊT" : "entrées arrêtées"} tone={guardianOk ? "text-up-400" : "text-down-400"} sub={s.drawdown_pct != null ? `drawdown ${fmtNum(s.drawdown_pct, 2)} %` : undefined} /></div>
      </Grid>
      <div className="grid gap-4 xl:grid-cols-3">
        <Panel title={`Ticks ${symbol}`} className="xl:col-span-2" right={<span className="num">{tb.totals ? `${fmtNum(tb.totals.eval_us_mean, 0)} µs / tick` : ""}</span>}>
          <TickChart ticks={recent} height={200} digits={digits} />
        </Panel>
        <Panel title="État de l'IA" right={<button className="text-aegis-300 hover:underline" onClick={() => go("ai")}>détail</button>}>
          {!d ? <EmptyBox>Pas encore de décision.</EmptyBox> : (
            <div className="space-y-2 text-sm">
              <div className="flex items-center gap-2"><Badge tone={actionTone(d.action)}>{d.action}</Badge><span className="num text-fog-400">{fmtTime(d.ts_ms)}</span><span className="ml-auto text-xs text-fog-400">concordance {fmtPct(d.confidence, 0)}</span></div>
              {d.strategy_id && <div className="text-xs text-fog-400">stratégie : {d.strategy_id}</div>}
              <ul className="space-y-1 text-xs">
                {(d.contradictions ?? []).slice(0, 3).map((c: string, i: number) => <li key={`c${i}`} className="text-warn-400">⚠ {c}</li>)}
                {(d.reasons ?? []).slice(0, 3).map((r: string, i: number) => <li key={i} className="text-fog-300">• {r}</li>)}
              </ul>
              {learn && <div className="border-t border-ink-700 pt-2 text-xs text-fog-500">{learn.status}</div>}
            </div>
          )}
        </Panel>
      </div>
      <div className="grid gap-4 xl:grid-cols-3">
        <Panel title="Actualités importantes" className="xl:col-span-2" right={<button className="text-aegis-300 hover:underline" onClick={() => go("news")}>{nb.enabled ? `${nb.connected ?? 0}/${nb.sources ?? 0} sources` : "désactivé"}</button>}>
          {nb.outdated && <div className="mb-2 text-xs text-warn-400">Actualités plus à jour (aucune source depuis 1 h).</div>}
          {(nb.shocks ?? []).map((x: Json, i: number) => <div key={i} className="mb-2 rounded border border-down-500/40 bg-down-500/5 px-3 py-2 text-xs text-down-400">CHOC {x.currencies.join("/")} — entrées suspendues jusqu'à {fmtTime(x.until_ms)}</div>)}
          {(nb.important ?? []).length === 0 ? <EmptyBox>Aucune information importante récente.</EmptyBox> : (
            <ul className="divide-y divide-ink-750">
              {nb.important.map((c: Json) => (
                <li key={c.id} className="flex items-center gap-3 py-1.5 text-sm">
                  <span className="num w-12 text-xs text-fog-500">{fmtTime(c.first_published_ms).slice(0, 5)}</span>
                  <span className="flex-1 truncate">{c.title}</span>
                  <span className="text-xs text-fog-400">{c.currencies.join(" ")}</span>
                  <Badge tone={c.official ? "ok" : "muted"}>{c.official ? "officiel" : c.first_source}</Badge>
                </li>
              ))}
            </ul>
          )}
        </Panel>
        <Panel title="Compte">
          {!s.account ? <EmptyBox>Aucun compte.</EmptyBox> : (
            <div className="space-y-1.5 text-sm">
              {[["Solde", fmtMoney(s.account.balance, ccy)], ["Équité", fmtMoney(s.account.equity, ccy)], ["Flottant", fmtSigned(s.floating_pnl)], ["Marge libre", fmtMoney(s.account.margin_free, ccy)], ["Type", String(s.account.trade_mode).toUpperCase()], ["Archive ticks", tb.lab?.enabled ? `${fmtNum(tb.lab.ticks ?? 0, 0)} ticks` : "désactivée"]].map(([k, v]) => (
                <div key={k} className="flex justify-between border-b border-ink-750 py-0.5"><span className="text-fog-400">{k}</span><span className="num">{v}</span></div>
              ))}
            </div>
          )}
        </Panel>
      </div>
    </div>
  );
}
