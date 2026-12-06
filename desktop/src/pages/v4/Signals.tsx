// SIGNAL IA — every launched strategy, its last explained evaluation per instrument and the
// history of its signals (BUY, SELL, WAIT, NO TRADE, DATA INVALID, RISK BLOCKED), with the
// forward-test (simulation) results. The internal score is never a probability.
import { useState } from "react";
import { Json } from "../../api";
import { Badge, Button, Panel } from "../../components/ui";
import { ConfirmButton, Loaded, Note, PageHeader, useCommand, useView } from "../../components/kit";
import { fmtDateTime, fmtNum, fmtPrice, fmtTime } from "../../format";
import { KIND_LABEL, KIND_TONE, STATE_LABEL, StateBadge } from "./common";

function SignalDetail({ s }: { s: Json }) {
  return (
    <div className="space-y-1 text-xs">
      <div className="flex flex-wrap items-center gap-2">
        <StateBadge state={s.state} />
        <b>{s.strategy_id}</b> v{s.version} · {s.symbol} · {fmtDateTime(s.ts_ms)}
        <span className="num">prix {fmtPrice(s.price)}</span>
        <span className="num">spread {fmtNum(s.spread_points, 1)} pts</span>
        {s.score != null && <span className="num" title="score interne de la stratégie, pas une probabilité">score interne {fmtNum(s.score, 2)}</span>}
      </div>
      <div className="text-fog-400">Régime : {s.regime} · Données : {s.data_quality}</div>
      {(s.reasons ?? []).map((r: string, i: number) => <div key={i} className="text-up-400">✓ {r}</div>)}
      {(s.rejections ?? []).map((r: string, i: number) => <div key={i} className="text-down-400">✗ {r}</div>)}
      {(s.evidence ?? []).length > 0 && <div className="text-fog-400">Conditions / indicateurs : {s.evidence.map((e: Json) => `${e[0]} = ${fmtNum(e[1], 3)}`).join(" · ")}</div>}
      {s.invalidation && <div className="text-fog-400">Invalidation : {s.invalidation}</div>}
      {(s.tp_points > 0 || s.sl_points > 0) && <div className="text-fog-400">Cible {fmtNum(s.tp_points, 1)} pts · stop {fmtNum(s.sl_points, 1)} pts</div>}
      {s.order_cid && <div>Ordre {s.order_cid} (exécution confirmée seulement par le terminal)</div>}
    </div>
  );
}

export default function Signals() {
  const q = useView("studio", 1500);
  const cmd = useCommand(() => q.refresh());
  const [filter, setFilter] = useState("");
  const [open, setOpen] = useState<number | null>(null);
  return (
    <>
      <PageHeader title="Signal IA" subtitle="Chaque évaluation d'une stratégie lancée se termine dans un état expliqué. Le score interne d'une stratégie n'est pas une probabilité : aucune calibration n'est prétendue." />
      <Loaded q={q}>
        {(st: Json) => {
          const launches: Json[] = st.launches ?? [];
          const active = launches.filter((l) => l.active);
          const signals: Json[] = (st.signals ?? []).filter((s: Json) => !filter || s.state === filter);
          return (
            <>
              <Panel title={`Lancements actifs (${active.length})`} pad={false} className="mb-4">
                {active.length === 0 ? <div className="p-4 text-sm text-fog-500">Aucune stratégie lancée. Lancez-en une depuis Strategies ou Quick Lab.</div> : (
                  <table>
                    <thead><tr><th>Stratégie</th><th>Compte</th><th>Instruments</th><th>Depuis</th><th>Forward</th><th /></tr></thead>
                    <tbody>
                      {active.map((l) => {
                        const f = st.forward?.[l.launch_id];
                        return (
                          <tr key={l.launch_id}>
                            <td><b>{l.strategy_name}</b> v{l.version}{l.no_individual_stop && <> <Badge tone="bad">sans stop individuel</Badge></>}<div className="font-mono text-[11px] text-fog-500">{l.launch_id}</div></td>
                            <td><Badge tone={KIND_TONE[l.kind]}>{KIND_LABEL[l.kind]}</Badge>{l.account_login && <div className="text-xs text-fog-500">compte {l.account_login}</div>}{l.paused && <div><Badge tone="warn">suspendue</Badge></div>}</td>
                            <td>{l.symbols.join(", ")}</td>
                            <td className="num text-xs">{fmtDateTime(l.created_ms)}</td>
                            <td className="num text-xs">{f ? `${f.trades} trade(s), ${f.wins} gagnant(s), ${fmtNum(f.net_points, 1)} pts nets` : "—"}</td>
                            <td className="whitespace-nowrap">
                              <Button small onClick={() => cmd.run("pause_launch", { launch_id: l.launch_id, paused: !l.paused })} disabled={cmd.busy}>{l.paused ? "Reprendre" : "Suspendre"}</Button>{" "}
                              <ConfirmButton small kind="danger" label="Arrêter" title={`Arrêter ${l.strategy_name} ?`} body="Plus aucune nouvelle entrée pour ce lancement. Les positions ouvertes restent gérées (sortie intelligente, stops chez le broker, Risk Guardian) et peuvent être clôturées depuis Positions. L'autorisation créée par ce lancement est révoquée s'il était le dernier à l'utiliser." onConfirm={() => cmd.run("stop_launch", { launch_id: l.launch_id, reason: "arrêt depuis Signal IA" })} />
                            </td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                )}
              </Panel>
              <div className="mb-4 grid gap-4 xl:grid-cols-2">
                {(st.runners ?? []).map((r: Json) => (
                  <Panel key={`${r.launch_id}-${r.symbol}`} title={`${r.strategy} · ${r.symbol}`} right={r.paper && <Badge tone="info">position simulée {r.paper.side} à {fmtPrice(r.paper.entry)}</Badge>}>
                    {r.last ? <SignalDetail s={r.last} /> : <span className="text-sm text-fog-500">Aucune évaluation encore (en attente de ticks).</span>}
                  </Panel>
                ))}
              </div>
              <Panel title="Historique des signaux" pad={false} right={
                <select aria-label="filtrer par état" value={filter} onChange={(e) => setFilter(e.target.value)} className="py-0.5 text-xs">
                  <option value="">tous les états</option>
                  {Object.entries(STATE_LABEL).map(([k, v]) => <option key={k} value={k}>{v} ({st.counts?.[v] ?? 0})</option>)}
                </select>
              }>
                {signals.length === 0 ? <div className="p-4 text-sm text-fog-500">Aucun signal.</div> : (
                  <ul>
                    {signals.slice(0, 150).map((s, i) => (
                      <li key={i} className="border-b border-ink-750 px-3 py-1.5">
                        <button className="flex w-full items-center gap-2 text-left text-xs" onClick={() => setOpen(open === i ? null : i)}>
                          <span className="num w-20 text-fog-500">{fmtTime(s.ts_ms)}</span><StateBadge state={s.state} /><span className="w-40 truncate">{s.strategy_id}</span><span className="w-24">{s.symbol}</span>
                          <span className="flex-1 truncate text-fog-400">{(s.rejections?.[0] ?? s.reasons?.[0]) || ""}</span>
                        </button>
                        {open === i && <div className="mt-2 pl-20"><SignalDetail s={s} /></div>}
                      </li>
                    ))}
                  </ul>
                )}
              </Panel>
              <Note>WAIT est conservé au plus toutes les 5 s par stratégie et instrument dans l'historique ; la dernière évaluation (ci-dessus) est toujours à jour. FORWARD = simulation : aucun ordre n'est envoyé.</Note>
            </>
          );
        }}
      </Loaded>
    </>
  );
}
