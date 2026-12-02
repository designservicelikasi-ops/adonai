// FAST LEARNING — measured activity of the incremental learning engine, per data origin.
// Every number is produced by the engine (no estimate, no placeholder).
import { useState } from "react";
import { Json } from "../../api";
import { Badge, Panel } from "../../components/ui";
import { ConfirmButton, EmptyBox, Grid, Loaded, Note, PageHeader, StatCard, Tabs, useCommand, useView } from "../../components/kit";
import { SortTable } from "../../components/table";
import { fmtDateTime, fmtNum, fmtPct } from "../../format";

function ModelRow({ m, role }: { m: Json; role: string }) {
  const gain = m.brier != null && m.base_brier != null ? m.base_brier - m.brier : null;
  return (
    <tr>
      <td><Badge tone={role === "champion" ? "gold" : role === "précédent" ? "muted" : "info"}>{role}</Badge></td>
      <td className="font-mono">{m.id} v{m.version}</td>
      <td className="text-right num">{m.updates}</td>
      <td className="text-right num">{m.scored}</td>
      <td className="text-right num">{fmtNum(m.brier, 4)}</td>
      <td className="text-right num">{fmtNum(m.base_brier, 4)}</td>
      <td className={gain != null && gain > 0 ? "text-right num text-up-400" : "text-right num text-fog-400"}>{gain == null ? "—" : (gain > 0 ? "+" : "") + gain.toFixed(4)}</td>
      <td className="num text-xs">{fmtDateTime(m.created_ms)}</td>
    </tr>
  );
}

export default function FastLearning({ refresh }: { refresh: () => void }) {
  const q = useView("tick", 2000);
  const [origin, setOrigin] = useState<"broker" | "synthetic">("broker");
  const cmd = useCommand(refresh);
  return (
    <>
      <PageHeader title="Fast Learning" subtitle="Chaque transaction clôturée devient une expérience : le modèle prédit d'abord, apprend ensuite (évaluation hors échantillon en continu). Un challenger ne devient champion qu'après validation ; une dérive désactive le champion. Les données synthétiques n'alimentent jamais les modèles utilisés avec un vrai broker." />
      <Tabs value={origin} onChange={setOrigin} items={[["broker", "Données du broker"], ["synthetic", "Simulateur / synthétique"]]} />
      <Loaded q={q}>
        {(t: Json) => {
          const r: Json = (t.learning ?? []).find((x: Json) => x.data_origin === origin);
          if (!r) return <EmptyBox>Moteur d'apprentissage non initialisé.</EmptyBox>;
          const st = r.stats ?? {};
          return (
            <div className="space-y-4">
              <Note tone={r.validated ? "gold" : r.drift_active ? "warn" : "muted"}>{r.status}</Note>
              <Grid cols={5}>
                <StatCard label="Expériences apprises" value={r.total_seen} sub={`${r.in_memory} en mémoire`} accent />
                <StatCard label="Mises à jour de modèles" value={st.updates ?? 0} sub={`${st.refits ?? 0} réentraînements par lot`} />
                <StatCard label="Temps d'apprentissage" value={`${fmtNum(st.update_us_mean, 0)} µs`} sub={`dernier lot ${fmtNum(st.refit_ms_last, 1)} ms`} />
                <StatCard label="Temps d'inférence" value={`${fmtNum(st.inference_us_mean, 1)} µs`} sub={`${st.inferences ?? 0} prédictions`} />
                <StatCard label="Validations" value={`${st.promotions ?? 0} promu(s)`} sub={`${st.drifts ?? 0} dérive(s) · ${st.rollbacks ?? 0} retour(s)`} />
              </Grid>
              <Grid cols={4}>
                <StatCard label="Ticks analysés" value={t.totals?.accepted ?? 0} sub={`${t.totals?.evaluations ?? 0} évaluations`} />
                <StatCard label="Analyse par tick" value={`${fmtNum(t.totals?.eval_us_mean, 0)} µs`} sub={`max ${fmtNum(t.totals?.eval_us_max, 0)} µs`} />
                <StatCard label="Propositions au risque" value={t.totals?.proposals ?? 0} sub={`${t.totals?.entries_sent ?? 0} ordres envoyés`} />
                <StatCard label="Sorties exécutées" value={t.totals?.exits_sent ?? 0} />
              </Grid>
              <Panel title="Champion, challengers et versions précédentes" right={
                <ConfirmButton small label="Revenir au champion précédent" title="Retour au champion précédent ?" body="Le champion actuel redevient challenger ; la version précédente reprend sa place et doit être de nouveau validée hors échantillon avant de fournir une probabilité." disabled={!r.previous?.length} onConfirm={() => cmd.run("tick_model_rollback", { data_origin: origin })} />
              }>
                <div className="overflow-x-auto">
                  <table>
                    <thead><tr><th>Rôle</th><th>Modèle</th><th className="text-right">Mises à jour</th><th className="text-right">Prédictions évaluées</th><th className="text-right">Brier</th><th className="text-right">Référence</th><th className="text-right">Gain</th><th>Créé</th></tr></thead>
                    <tbody>
                      <ModelRow m={r.champion} role="champion" />
                      {(r.challengers ?? []).map((m: Json, i: number) => <ModelRow key={i} m={m} role="challenger" />)}
                      {(r.previous ?? []).map((m: Json, i: number) => <ModelRow key={`p${i}`} m={m} role="précédent" />)}
                    </tbody>
                  </table>
                </div>
                <p className="mt-2 text-xs text-fog-500">Brier = erreur quadratique des probabilités prédites avant de connaître le résultat (plus bas = mieux). Référence = Brier d'une prédiction constante au taux de réussite observé. Validation : au moins le nombre d'échantillons configuré et un gain positif sur la référence.</p>
              </Panel>
              <div className="grid gap-4 lg:grid-cols-2">
                <Panel title="Performance par stratégie (mémoire d'expériences)">
                  <SortTable
                    rows={r.by_strategy ?? []}
                    initial={["n", "desc"]}
                    cols={[
                      { key: "s", label: "Stratégie", render: (x: Json) => x[0], sort: (x: Json) => x[0] },
                      { key: "n", label: "Transactions", align: "right", render: (x: Json) => x[1], sort: (x: Json) => x[1] },
                      { key: "w", label: "Réussite", align: "right", render: (x: Json) => fmtPct(x[2], 0), sort: (x: Json) => x[2] },
                      { key: "e", label: "Net moyen", align: "right", render: (x: Json) => <span className={x[3] > 0 ? "text-up-400" : "text-down-400"}>{fmtNum(x[3], 3)}</span>, sort: (x: Json) => x[3] },
                    ]}
                    empty="Aucune expérience : les transactions tick clôturées et les backtests tick (option « apprendre ») alimentent cette mémoire."
                  />
                </Panel>
                <Panel title="Journal de l'apprentissage">
                  {(r.events ?? []).length === 0 ? <EmptyBox>Aucun événement.</EmptyBox> : (
                    <ul className="max-h-80 space-y-1 overflow-auto text-xs">
                      {r.events.map((e: Json, i: number) => (
                        <li key={i} className="flex gap-2"><span className="num text-fog-500">{fmtDateTime(e.ts_ms)}</span><Badge tone={e.kind === "drift" || e.kind === "invalidated" ? "warn" : e.kind === "promotion" || e.kind === "validated" ? "ok" : "muted"}>{e.kind}</Badge><span className="text-fog-300">{e.detail}</span></li>
                      ))}
                    </ul>
                  )}
                </Panel>
              </div>
            </div>
          );
        }}
      </Loaded>
    </>
  );
}
