// AI INTELLIGENCE — the latest fused decision explained: proposals, contradictions,
// costs, net target, and what the common pipeline (risk, probability) concluded.
import { useState } from "react";
import { Json } from "../../api";
import { Badge, Panel } from "../../components/ui";
import { CheckList, EmptyBox, Grid, Loaded, Note, PageHeader, StatCard, useView } from "../../components/kit";
import { SortTable } from "../../components/table";
import { fmtNum, fmtPct, fmtPrice, fmtTime } from "../../format";
import { useSymbol } from "../../symbol";
import { actionTone } from "./LiveMarket";

export default function AiDecisions({ s }: { s: Json }) {
  const { symbol } = useSymbol();
  const q = useView("tick", 1000);
  const [pick, setPick] = useState<number | null>(null);
  const tickDecisions = (s?.decisions ?? []).filter((d: Json) => String(d.reason ?? "").startsWith("[tick]"));
  return (
    <>
      <PageHeader title="AI Intelligence" subtitle="BUY, SELL ou WAIT, avec ses raisons, ses contradictions et ses coûts. La confiance est un score de concordance des stratégies, pas une probabilité ; une probabilité n'est affichée que si elle provient d'un modèle validé hors échantillon ou d'un backtest hors échantillon." />
      <Loaded q={q}>
        {(t: Json) => {
          const sym: Json = (t.symbols ?? []).find((x: Json) => x.symbol === symbol) ?? (t.symbols ?? [])[0];
          if (!sym) return <EmptyBox>Aucune analyse : aucun tick reçu.</EmptyBox>;
          const list: Json[] = sym.decisions ?? [];
          const d: Json = pick !== null ? list[pick] ?? sym.last_decision : sym.last_decision;
          if (!d) return <EmptyBox>Pas encore de décision.</EmptyBox>;
          const reg: Json = (t.learning ?? []).find((r: Json) => r.data_origin === (s?.connection?.terminal === "simulator" ? "synthetic" : "broker"));
          const pipeline = (d.reasons ?? []).filter((r: string) => r.startsWith("pipeline:"));
          return (
            <div className="space-y-4">
              <Grid cols={5}>
                <StatCard label={`Décision · ${sym.symbol}`} value={<Badge tone={actionTone(d.action)}>{d.action}</Badge>} sub={fmtTime(d.ts_ms)} accent />
                <StatCard label="Prix de référence" value={fmtPrice(d.price)} sub={d.strategy_id ?? "aucune stratégie"} />
                <StatCard label="Confiance (concordance)" value={fmtPct(d.confidence, 0)} sub={`achat ${fmtNum(d.buy_score, 2)} · vente ${fmtNum(d.sell_score, 2)}`} />
                <StatCard label="Coûts estimés" value={`${fmtNum(d.cost_points, 1)} pts`} sub="spread + commission + glissement" />
                <StatCard label="Cible nette" value={d.action === "WAIT" && !d.tp_points ? "—" : `${fmtNum(d.net_target_points, 1)} pts`} sub={d.tp_points ? `cible ${fmtNum(d.tp_points, 1)} · stop ${fmtNum(d.sl_points, 1)} pts` : undefined} tone={d.net_target_points > 0 ? "text-up-400" : undefined} />
              </Grid>
              <div className="grid gap-4 lg:grid-cols-2">
                <Panel title="Raisons">
                  {(d.reasons ?? []).filter((r: string) => !r.startsWith("pipeline:")).length === 0 ? <EmptyBox /> : (
                    <ul className="space-y-1.5 text-sm">{(d.reasons ?? []).filter((r: string) => !r.startsWith("pipeline:")).map((r: string, i: number) => <li key={i} className="text-fog-300">• {r}</li>)}</ul>
                  )}
                  {d.invalidation && <div className="mt-3 text-xs text-fog-400">Invalidation : {d.invalidation}</div>}
                </Panel>
                <Panel title="Facteurs contradictoires">
                  {(d.contradictions ?? []).length === 0 ? <div className="text-sm text-up-400">Aucune contradiction détectée.</div> : (
                    <ul className="space-y-1.5 text-sm">{d.contradictions.map((c: string, i: number) => <li key={i} className="text-warn-400">⚠ {c}</li>)}</ul>
                  )}
                  {pipeline.length > 0 && (
                    <div className="mt-3 border-t border-ink-700 pt-3">
                      <div className="mb-1 text-[11px] uppercase tracking-wider text-fog-500">Pipeline commun (contrôles, probabilité, risque)</div>
                      {pipeline.map((p: string, i: number) => <div key={i} className={p.includes("REFUSÉ") ? "text-sm text-down-400" : p.includes("envoyé") ? "text-sm text-up-400" : "text-sm text-fog-300"}>{p.replace("pipeline: ", "")}</div>)}
                    </div>
                  )}
                </Panel>
              </div>
              <div className="grid gap-4 lg:grid-cols-2">
                <Panel title="Propositions des stratégies">
                  {(d.signals ?? []).length === 0 ? <EmptyBox>Aucune stratégie ne propose d'entrée : WAIT.</EmptyBox> : (
                    <ul className="space-y-2">
                      {d.signals.map((g: Json, i: number) => (
                        <li key={i} className="rounded-lg border border-ink-700 p-2 text-sm">
                          <div className="flex items-center gap-2"><Badge tone={g.side === "buy" ? "ok" : "bad"}>{g.side.toUpperCase()}</Badge><span className="font-medium">{g.strategy_id}</span><span className="ml-auto num text-xs text-fog-400">force {fmtNum(g.strength, 2)} · cible {fmtNum(g.tp_points, 1)} · stop {fmtNum(g.sl_points, 1)} pts</span></div>
                          <div className="mt-1 text-xs text-fog-400">{g.reason}</div>
                        </li>
                      ))}
                    </ul>
                  )}
                </Panel>
                <Panel title="Caractéristiques utilisées">
                  <div className="grid grid-cols-2 gap-x-6 gap-y-1 text-xs">
                    {Object.entries(d.features ?? {}).map(([k, v]) => (
                      <div key={k} className="flex justify-between border-b border-ink-750 py-0.5"><span className="font-mono text-fog-400">{k}</span><span className="num">{fmtNum(v as number, 2)}</span></div>
                    ))}
                  </div>
                </Panel>
              </div>
              <Panel title="Probabilité calibrée (Fast Learning)">
                {reg ? (
                  <Note tone={reg.validated ? "gold" : "muted"}>{reg.status}{reg.validated ? " — utilisée comme source de probabilité, la plus prudente des sources validées l'emporte." : " — aucune probabilité n'est inventée : sans source validée, le risque refuse l'entrée."}</Note>
                ) : <EmptyBox>Moteur d'apprentissage non initialisé.</EmptyBox>}
              </Panel>
              <Panel title="Historique des décisions" right={<span>cliquer une ligne pour l'analyser</span>}>
                <div className="max-h-72 overflow-auto rounded-lg border border-ink-700">
                  <table>
                    <thead><tr><th>Heure</th><th>Décision</th><th>Stratégie</th><th className="text-right">Confiance</th><th>Contradictions</th></tr></thead>
                    <tbody>
                      {list.map((r: Json, i: number) => (
                        <tr key={i} onClick={() => setPick(i)} className="cursor-pointer">
                          <td className="num">{fmtTime(r.ts_ms)}</td><td><Badge tone={actionTone(r.action)}>{r.action}</Badge></td><td>{r.strategy_id ?? "—"}</td>
                          <td className="text-right num">{fmtPct(r.confidence, 0)}</td><td className="text-xs text-warn-400">{(r.contradictions ?? []).join(" · ")}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </Panel>
              <Panel title="Entrées tick passées par le Risk Guardian">
                <SortTable
                  rows={tickDecisions}
                  initial={["ts", "desc"]}
                  cols={[
                    { key: "ts", label: "Heure", render: (r: Json) => <span className="num">{fmtTime(r.ts_ms)}</span>, sort: (r: Json) => r.ts_ms },
                    { key: "sym", label: "Instrument", render: (r: Json) => r.symbol, sort: (r: Json) => r.symbol },
                    { key: "side", label: "Sens", render: (r: Json) => <Badge tone={r.side === "buy" ? "ok" : "bad"}>{String(r.side).toUpperCase()}</Badge> },
                    { key: "out", label: "Issue", render: (r: Json) => <Badge tone={r.outcome === "approved" ? "ok" : r.outcome === "observed" ? "info" : "bad"}>{r.outcome}</Badge>, sort: (r: Json) => r.outcome },
                    { key: "p", label: "Probabilité", align: "right", render: (r: Json) => fmtPct(r.assessment?.micro?.probability, 1), sort: (r: Json) => r.assessment?.micro?.probability },
                    { key: "ev", label: "Espérance nette", align: "right", render: (r: Json) => fmtNum(r.assessment?.micro?.expected_net, 2), sort: (r: Json) => r.assessment?.micro?.expected_net },
                    { key: "checks", label: "Contrôles", render: (r: Json) => <CheckList checks={[...(r.engine_checks ?? []), ...(r.assessment?.checks ?? [])].filter((c: Json) => !c.passed).slice(0, 3)} /> },
                  ]}
                  empty="Aucune entrée tick transmise (stratégies en recherche, mode MONITOR ou aucune opportunité)."
                />
              </Panel>
            </div>
          );
        }}
      </Loaded>
    </>
  );
}
