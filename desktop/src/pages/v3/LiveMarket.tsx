// LIVE MARKET — the tick stream as the engine sees it: prices, microstructure on every
// window, data quality of the sequence. Every figure is computed by the engine.
import { Json } from "../../api";
import { Badge, Panel } from "../../components/ui";
import { EmptyBox, Grid, Loaded, PageHeader, StatCard, useView } from "../../components/kit";
import { Signed, TickChart } from "../../components/Spark";
import { SortTable } from "../../components/table";
import { fmtNum, fmtPrice, fmtTime } from "../../format";
import { useSymbol } from "../../symbol";

const winLabel = (ms: number) => (ms < 1000 ? `${ms} ms` : `${ms / 1000} s`);

export function actionTone(a?: string) {
  return a === "BUY" ? "ok" : a === "SELL" ? "bad" : "muted";
}

export default function LiveMarket({ s }: { s: Json }) {
  const { symbol } = useSymbol();
  const q = useView("tick", 1000);
  const spec = (s?.specs ?? []).find((x: Json) => x.symbol === symbol);
  const digits = spec?.digits ?? 5;
  return (
    <>
      <PageHeader title="Live Market" subtitle="Flux de ticks reçu du terminal, analysé à chaque tick sur huit fenêtres glissantes — aucune attente de clôture de bougie." />
      <Loaded q={q}>
        {(t: Json) => {
          const sym: Json = (t.symbols ?? []).find((x: Json) => x.symbol === symbol) ?? (t.symbols ?? [])[0];
          if (!t.enabled) return <EmptyBox>Le pipeline tick-first est désactivé dans la configuration du moteur ([tick] enabled = false).</EmptyBox>;
          if (!sym) return <EmptyBox>Aucun tick reçu : connectez le terminal MT5 (ou le simulateur de test).</EmptyBox>;
          const f: Json = sym.features;
          const st: Json = sym.stats;
          const d: Json = sym.last_decision;
          return (
            <div className="space-y-4">
              <Grid cols={5}>
                <StatCard label="Bid" value={fmtPrice(f?.bid, digits)} tone="text-up-400" accent />
                <StatCard label="Ask" value={fmtPrice(f?.ask, digits)} tone="text-down-400" />
                <StatCard label="Spread" value={`${fmtNum(f?.spread_points, 1)} pts`} sub={`écart à la moyenne ${fmtNum(f?.spread_z, 1)} σ`} />
                <StatCard label="Activité" value={f?.activity ?? "—"} sub={`rafale ×${fmtNum(f?.burst, 2)} · vitesse ${fmtNum((f?.speed_change ?? 0) * 100, 0)} %`} />
                <StatCard label="Dernière décision" value={<Badge tone={actionTone(d?.action)}>{d?.action ?? "—"}</Badge>} sub={d ? fmtTime(d.ts_ms) : "—"} />
              </Grid>
              <Panel title={`Ticks ${sym.symbol}`} right={<span className="num">{st.accepted} acceptés · délai de réception médian {st.delay_median_ms != null ? `${st.delay_median_ms} ms` : "— (terminal réel seulement)"}</span>}>
                <TickChart ticks={sym.recent} digits={digits} />
              </Panel>
              <Panel title="Microstructure par fenêtre" right={f?.degraded ? <Badge tone="warn">dernier tick suspect ou après interruption</Badge> : <Badge tone="ok">données valides</Badge>}>
                {!f ? <EmptyBox /> : (
                  <div className="overflow-x-auto">
                    <table>
                      <thead>
                        <tr>
                          <th>Fenêtre</th><th className="text-right">Ticks</th><th className="text-right">Ticks/s</th><th>Vitesse (pts/s)</th><th>Accélération</th><th>Momentum</th><th>Pression directionnelle</th>
                          <th className="text-right">Micro-vol.</th><th className="text-right">Oscillation</th><th className="text-right">Persistance</th><th className="text-right">Amplitude</th><th>Signaux</th>
                        </tr>
                      </thead>
                      <tbody>
                        {f.windows.map((w: Json) => (
                          <tr key={w.window_ms}>
                            <td className="num whitespace-nowrap">{winLabel(w.window_ms)}{w.effective_ms > w.window_ms && <span className="ml-1 text-[10px] text-warn-400" title="fenêtre élargie faute de ticks">→ {winLabel(w.effective_ms)}</span>}</td>
                            <td className="text-right num">{w.ticks}</td>
                            <td className="text-right num">{fmtNum(w.frequency, 1)}</td>
                            <td><Signed value={w.velocity} max={20} /></td>
                            <td><Signed value={w.acceleration} max={50} /></td>
                            <td><Signed value={w.momentum} max={4} digits={2} /></td>
                            <td><Signed value={w.imbalance} max={1} digits={2} /></td>
                            <td className="text-right num">{fmtNum(w.micro_volatility, 2)}</td>
                            <td className="text-right num">{fmtNum(w.oscillation, 2)}</td>
                            <td className="text-right num">{fmtNum(w.persistence, 2)}</td>
                            <td className="text-right num">{fmtNum(w.range, 1)}</td>
                            <td className="space-x-1">
                              {w.breakout !== 0 && <Badge tone={w.breakout > 0 ? "ok" : "bad"}>cassure {w.breakout > 0 ? "↑" : "↓"}</Badge>}
                              {w.false_breakout !== 0 && <Badge tone="warn">fausse cassure</Badge>}
                              {w.reversal !== 0 && <Badge tone="info">retournement {w.reversal > 0 ? "↑" : "↓"}</Badge>}
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </Panel>
              <div className="grid gap-4 lg:grid-cols-2">
                <Panel title="Qualité du flux (séquencement)">
                  <Grid cols={3}>
                    <StatCard label="Acceptés" value={st.accepted} />
                    <StatCard label="Doublons" value={st.duplicates} />
                    <StatCard label="Refusés" value={st.rejected} sub={st.last_reject ?? undefined} />
                    <StatCard label="Manquants (séquence)" value={st.missing_by_seq} tone={st.missing_by_seq ? "text-warn-400" : undefined} />
                    <StatCard label="Récupérés" value={st.recovered} sub={`${st.recovery_requests} demande(s)`} />
                    <StatCard label="Suspects / interruptions" value={`${st.suspect} / ${st.gaps}`} />
                  </Grid>
                </Panel>
                <Panel title="Contexte des bougies et coûts">
                  <ul className="space-y-1.5 text-sm">
                    <li>Contexte M1–H1 : <span className="text-fog-300">{sym.context?.mtf_summary || "—"}</span></li>
                    <li>Orientation : {sym.context?.mtf_bias ? <Badge tone={sym.context.mtf_bias[0] === "buy" ? "ok" : "bad"}>{sym.context.mtf_bias[0] === "buy" ? "haussière" : "baissière"} {fmtNum(sym.context.mtf_bias[1] * 100, 0)} %</Badge> : <Badge>neutre</Badge>}</li>
                    <li>Régime M5 : {sym.context?.regime || "—"}</li>
                    <li>Commission : <span className="num">{fmtNum(sym.context?.commission_points, 1)} pts</span> · glissement attendu <span className="num">{fmtNum(sym.context?.slippage_points, 1)} pts</span></li>
                    <li>Actualités : {sym.context?.news_blocked ? <Badge tone="bad">entrées suspendues</Badge> : sym.context?.news_caution ? <Badge tone="warn">prudence</Badge> : <Badge tone="ok">autorisé</Badge>} <span className="text-xs text-fog-400">{sym.context?.news_reason}</span></li>
                  </ul>
                </Panel>
              </div>
              <Panel title="Décisions récentes (BUY / SELL / WAIT)">
                <SortTable
                  rows={sym.decisions ?? []}
                  initial={["ts", "desc"]}
                  filter={(r: Json) => `${r.action} ${r.strategy_id ?? ""} ${(r.reasons ?? []).join(" ")} ${(r.contradictions ?? []).join(" ")}`}
                  cols={[
                    { key: "ts", label: "Heure", render: (r: Json) => <span className="num">{fmtTime(r.ts_ms)}</span>, sort: (r: Json) => r.ts_ms },
                    { key: "action", label: "Décision", render: (r: Json) => <Badge tone={actionTone(r.action)}>{r.action}</Badge>, sort: (r: Json) => r.action },
                    { key: "strategy", label: "Stratégie", render: (r: Json) => r.strategy_id ?? "—", sort: (r: Json) => r.strategy_id ?? "" },
                    { key: "conf", label: "Confiance", align: "right", render: (r: Json) => fmtNum(r.confidence * 100, 0) + " %", sort: (r: Json) => r.confidence },
                    { key: "why", label: "Raisons", render: (r: Json) => <span className="text-xs text-fog-400">{[...(r.contradictions ?? []).map((c: string) => `⚠ ${c}`), ...(r.reasons ?? [])].slice(0, 3).join(" · ")}</span> },
                  ]}
                />
              </Panel>
            </div>
          );
        }}
      </Loaded>
    </>
  );
}
