// STRATEGY LAB — the ten tick strategies: description, stage, parameters, learned weight.
import { useState } from "react";
import { Json } from "../../api";
import { Badge, Button, Modal, Panel, useToast } from "../../components/ui";
import { Loaded, Note, PageHeader, useCommand, useView } from "../../components/kit";
import { fmtNum } from "../../format";

const STAGES: [string, string][] = [["research", "Recherche"], ["demo", "Démo"], ["live_approved", "Approuvée réel"], ["disabled", "Désactivée"]];
const stageTone = (s: string) => (s === "live_approved" ? "bad" : s === "demo" ? "info" : s === "disabled" ? "muted" : "gold");

export default function StrategyLab({ refresh }: { refresh: () => void }) {
  const q = useView("tick", 3000);
  const cmd = useCommand(() => { refresh(); q.refresh(); });
  const [edit, setEdit] = useState<Json | null>(null);
  const [text, setText] = useState("");
  const toast = useToast();
  return (
    <>
      <PageHeader title="Strategy Lab" subtitle="Dix stratégies tick évaluées en parallèle sur les mêmes ticks. Une stratégie reste en recherche tant qu'un backtest tick hors échantillon (au moins 30 transactions, résultat net positif) ne la valide pas ; l'approbation réelle exige des ticks réels du broker." />
      <Note>Le poids de vote est appris des résultats réels (mémoire d'expériences) ; il vaut 1 tant qu'une stratégie a moins de 30 expériences. Modifier les paramètres ramène la stratégie en recherche.</Note>
      <Loaded q={q}>
        {(t: Json) => (
          <div className="mt-4 grid gap-4 xl:grid-cols-2">
            {(t.strategies ?? []).map((s: Json) => (
              <Panel key={s.id} title={s.name} right={<><Badge tone={stageTone(s.stage)}>{STAGES.find((x) => x[0] === s.stage)?.[1] ?? s.stage}</Badge>{!s.enabled && <Badge>désactivée</Badge>}</>}>
                <p className="text-sm text-fog-300">{s.description}</p>
                <div className="mt-3 flex flex-wrap items-center gap-4 text-xs text-fog-400">
                  <span>Signaux : <span className="num text-fog-100">{s.signals}</span></span>
                  <span>Poids appris : <span className="num text-fog-100">{fmtNum(s.weight, 2)}</span></span>
                  <span className="font-mono">{s.id}</span>
                </div>
                <div className="mt-3 flex flex-wrap items-center gap-2">
                  <select aria-label="stade" value={s.stage} onChange={(e) => cmd.run("set_tick_strategy", { id: s.id, stage: e.target.value })} disabled={cmd.busy}>
                    {STAGES.map(([k, l]) => <option key={k} value={k}>{l}</option>)}
                  </select>
                  <Button small onClick={() => cmd.run("set_tick_strategy", { id: s.id, enabled: !s.enabled })} disabled={cmd.busy}>{s.enabled ? "Désactiver" : "Activer"}</Button>
                  <Button small kind="ghost" onClick={() => { setEdit(s); setText(JSON.stringify(s.params, null, 2)); }}>Paramètres</Button>
                </div>
              </Panel>
            ))}
          </div>
        )}
      </Loaded>
      <Modal open={!!edit} title={`Paramètres — ${edit?.name ?? ""}`} onClose={() => setEdit(null)}>
        <p className="mb-2 text-xs text-fog-400">Le moteur valide chaque valeur ; une valeur refusée laisse les paramètres actuels en place. Distances en points.</p>
        <textarea className="h-72 w-[min(560px,80vw)] font-mono text-xs" value={text} onChange={(e) => setText(e.target.value)} aria-label="paramètres JSON" />
        <div className="mt-3 flex justify-end gap-2">
          <Button kind="ghost" onClick={() => setEdit(null)}>Annuler</Button>
          <Button kind="primary" onClick={async () => {
            let params: Json;
            try { params = JSON.parse(text); } catch { toast("bad", "JSON invalide : vérifiez la syntaxe."); return; }
            if (await cmd.run("set_tick_strategy", { id: edit.id, params })) setEdit(null);
          }}>Enregistrer</Button>
        </div>
      </Modal>
    </>
  );
}
