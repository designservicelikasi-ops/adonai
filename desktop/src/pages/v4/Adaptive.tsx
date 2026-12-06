// ADAPTIVE ENGINE — V6 ADAPTIVE: for each instrument it runs on, the detected regime, the
// strategy it chose and why, the ones it set aside, every switch (logged and audited), and the
// recent real results it reads.
import { useState } from "react";
import { Json } from "../../api";
import { Badge, Button, Panel } from "../../components/ui";
import { Loaded, Note, PageHeader, useView } from "../../components/kit";
import { fmtDateTime, fmtNum } from "../../format";
import { usePoll } from "../../components/ui";
import { api } from "../../api";
import { LaunchDialog } from "./common";

const V6 = "v6_adaptive";

export default function Adaptive() {
  const q = useView("studio", 2000);
  const logs = usePoll(() => api.view("logs"), 4000, []);
  const [launch, setLaunch] = useState<Json | null>(null);
  const switches: Json[] = (logs.data ?? []).filter((l: Json) => l.source === "studio" && l.text.includes("V6 passe")).slice(0, 30);
  return (
    <>
      <PageHeader title="Adaptive Engine" subtitle="V6 ADAPTIVE choisit, pour chaque instrument, la stratégie (V1 à V5) adaptée au régime de marché détecté sur les bougies clôturées et aux résultats récents réellement obtenus. Chaque choix est expliqué et chaque changement journalisé." />
      <Loaded q={q}>
        {(st: Json) => {
          const def = (st.definitions ?? []).find((d: Json) => d.id === V6);
          const runners: Json[] = (st.runners ?? []).filter((r: Json) => r.diagnostics?.selections);
          return (
            <>
              {runners.length === 0 && (
                <Panel title="V6 n'est pas lancée" className="mb-4">
                  <p className="text-sm text-fog-300">Lancez V6 (forward pour l'observer sans ordre) pour voir ses choix en direct.</p>
                  {def && <Button kind="primary" small onClick={() => setLaunch(def)}>Lancer V6…</Button>}
                </Panel>
              )}
              <div className="grid gap-4 xl:grid-cols-2">
                {runners.flatMap((r: Json) => (r.diagnostics.selections as Json[]).map((s: Json) => (
                  <Panel key={`${r.launch_id}-${s.symbol}`} title={`V6 · ${s.symbol}`} right={<Badge tone="gold">{s.chosen ?? "aucune"}</Badge>}>
                    <div className="text-sm"><b>Régime :</b> {s.regime_label}</div>
                    <div className="text-xs text-fog-400">{s.regime_detail}</div>
                    <div className="mt-2 text-sm"><b>Choix :</b> {s.why_chosen}</div>
                    <ul className="mt-2 space-y-0.5 text-xs text-fog-400">
                      {(s.rejected ?? []).map((x: Json) => <li key={x[0]}>✗ {x[0]} — {x[1]}</li>)}
                    </ul>
                    <div className="mt-2 text-[11px] text-fog-500 font-mono">lancement {r.launch_id}</div>
                  </Panel>
                )))}
              </div>
              <Panel title="Résultats récents lus par V6 (transactions fermées chez le broker)" className="mt-4" pad={false}>
                <table>
                  <thead><tr><th>Stratégie</th><th>Transactions</th><th>Total net</th></tr></thead>
                  <tbody>
                    {Object.entries(st.recent ?? {}).length === 0 && <tr><td colSpan={3} className="text-fog-500">Aucune transaction fermée : V6 choisit alors par régime et par ordre de préférence (et le dit).</td></tr>}
                    {Object.entries(st.recent ?? {}).map(([k, v]: [string, Json]) => <tr key={k}><td>{k}</td><td className="num">{v[0]}</td><td className="num">{fmtNum(v[1], 2)}</td></tr>)}
                  </tbody>
                </table>
              </Panel>
            </>
          );
        }}
      </Loaded>
      <Panel title="Changements de stratégie (journal)" className="mt-4" pad={false}>
        {switches.length === 0 ? <div className="p-4 text-sm text-fog-500">Aucun changement journalisé.</div> : (
          <ul>{switches.map((l: Json, i: number) => <li key={i} className="border-b border-ink-750 px-3 py-1.5 text-xs"><span className="num text-fog-500">{fmtDateTime(l.ts_ms)}</span> — {l.text}</li>)}</ul>
        )}
      </Panel>
      <Note>Chaque changement est aussi inscrit dans l'audit (événement v6_switch).</Note>
      <LaunchDialog def={launch} onClose={() => setLaunch(null)} onDone={() => q.refresh()} />
    </>
  );
}
