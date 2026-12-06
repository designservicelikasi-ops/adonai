// STRATEGIES — V1 to V6 and the user's strategies: versions, duplicate, archive, rollback,
// export / import, manual launch (forward, demo, real). Everything is read from the engine.
import { useState } from "react";
import { api, ApiError, Json } from "../../api";
import { Badge, Button, Modal, Panel, useToast } from "../../components/ui";
import { Loaded, Note, PageHeader, useCommand, useView } from "../../components/kit";
import { fmtDateTime } from "../../format";
import { DEF_KIND, KIND_LABEL, KIND_TONE, LaunchDialog, TextModal } from "./common";

export default function Strategies({ go }: { go: (section: string, tab?: string) => void }) {
  const q = useView("studio", 3000);
  const cmd = useCommand(() => q.refresh());
  const toast = useToast();
  const [launch, setLaunch] = useState<Json | null>(null);
  const [history, setHistory] = useState<Json | null>(null);
  const [exported, setExported] = useState<{ title: string; text: string } | null>(null);
  const [importing, setImporting] = useState(false);
  const [showArchived, setShowArchived] = useState(false);
  const exportDef = async (id: string) => {
    try { setExported({ title: `Export ${id}`, text: await api.command("strategy_export", { id }) }); } catch (e) { toast("bad", (e as ApiError).message); }
  };
  return (
    <>
      <PageHeader
        title="Strategies"
        subtitle="Les six stratégies AEGIS (V1 à V6) et vos stratégies personnelles. Chaque modification crée une version ; un lancement manuel n'exige ni statut Champion ni validation préalable — les limites configurées, le Risk Guardian et l'arrêt d'urgence s'appliquent toujours."
        right={<><Button small onClick={() => setImporting(true)}>Importer</Button><Button small kind="primary" onClick={() => go("studio", "builder")}>Nouvelle stratégie</Button></>}
      />
      <Loaded q={q}>
        {(st: Json) => {
          const defs: Json[] = (st.definitions ?? []).filter((d: Json) => showArchived || !d.archived);
          const active = (id: string) => (st.launches ?? []).filter((l: Json) => l.active && l.strategy_id === id);
          return (
            <>
              <label className="mb-3 flex items-center gap-2 text-xs text-fog-400"><input type="checkbox" checked={showArchived} onChange={(e) => setShowArchived(e.target.checked)} /> afficher les stratégies archivées</label>
              <div className="grid gap-4 xl:grid-cols-2">
                {defs.map((d: Json) => {
                  const runs = active(d.id);
                  const rec = st.recent?.[d.id];
                  const noStop = d.params?.exits?.no_individual_stop;
                  return (
                    <Panel key={d.id} title={`${d.name} · v${d.version}`} right={<><Badge tone={d.kind === "named" ? "gold" : "info"}>{DEF_KIND[d.kind] ?? d.kind}</Badge>{d.archived && <Badge>archivée</Badge>}{noStop && <Badge tone="bad">RISQUE ÉLEVÉ : sans stop individuel</Badge>}</>}>
                      <p className="text-sm text-fog-300">{d.description}</p>
                      <div className="mt-2 flex flex-wrap gap-3 text-xs text-fog-400">
                        <span className="font-mono">{d.id}</span>
                        {d.base && <span>basée sur {d.base}</span>}
                        <span>modifiée {fmtDateTime(d.updated_ms)}</span>
                        <span>{rec ? `${rec[0]} transaction(s) réelle(s), net ${rec[1].toFixed(2)}` : "aucune transaction réelle"}</span>
                      </div>
                      {runs.length > 0 && (
                        <div className="mt-2 flex flex-wrap gap-1">{runs.map((l: Json) => <Badge key={l.launch_id} tone={KIND_TONE[l.kind]} dot>{KIND_LABEL[l.kind]} · {l.symbols.join(", ")}{l.paused ? " · suspendue" : ""}</Badge>)}</div>
                      )}
                      <div className="mt-3 flex flex-wrap gap-2">
                        <Button small kind="primary" disabled={d.archived} onClick={() => setLaunch(d)}>Lancer…</Button>
                        <Button small onClick={() => { localStorage.setItem("aegis.builder.edit", JSON.stringify(d)); go("studio", "builder"); }}>Modifier</Button>
                        <Button small onClick={() => { localStorage.setItem("aegis.quicklab.id", d.id); go("studio", "quicklab"); }}>Quick Lab</Button>
                        <Button small onClick={() => cmd.run("strategy_duplicate", { id: d.id, name: null })} disabled={cmd.busy}>Dupliquer</Button>
                        <Button small kind="ghost" onClick={() => setHistory(d)}>Versions ({d.history.length})</Button>
                        <Button small kind="ghost" onClick={() => exportDef(d.id)}>Exporter</Button>
                        <Button small kind="ghost" onClick={() => cmd.run("strategy_archive", { id: d.id, archived: !d.archived })} disabled={cmd.busy}>{d.archived ? "Désarchiver" : "Archiver"}</Button>
                      </div>
                    </Panel>
                  );
                })}
              </div>
            </>
          );
        }}
      </Loaded>
      <Note>Un lancement garde les paramètres de la version lancée : une nouvelle version ne modifie pas un lancement actif (arrêtez-le puis relancez). Gestion des lancements : Strategy Studio → Signal IA.</Note>
      <LaunchDialog def={launch} onClose={() => setLaunch(null)} onDone={() => q.refresh()} />
      <Modal open={!!history} title={`Versions de ${history?.name ?? ""}`} onClose={() => setHistory(null)}>
        <ul className="max-h-[60vh] w-[min(620px,85vw)] overflow-auto text-sm">
          {(history?.history ?? []).slice().reverse().map((h: Json) => (
            <li key={h.version} className="flex items-center gap-3 border-b border-ink-750 py-2">
              <span className="num w-10 font-semibold">v{h.version}</span>
              <span className="flex-1 text-xs text-fog-400">{fmtDateTime(h.ts_ms)} · {h.author} · {h.note}</span>
              {h.version === history.version ? <Badge tone="gold">actuelle</Badge> : <Button small onClick={async () => { if (await cmd.run("strategy_rollback", { id: history.id, version: h.version })) setHistory(null); }}>Revenir</Button>}
            </li>
          ))}
        </ul>
        <p className="mt-2 text-xs text-fog-500">Revenir à une version en crée une nouvelle : l'historique n'est jamais réécrit.</p>
      </Modal>
      <TextModal open={!!exported} title={exported?.title ?? ""} text={exported?.text ?? ""} onClose={() => setExported(null)} />
      <TextModal open={importing} title="Importer une stratégie (format aegis-strategy)" text="" submitLabel="Importer" onClose={() => setImporting(false)} onSubmit={async (t) => {
        let data: Json;
        try { data = JSON.parse(t); } catch { toast("bad", "JSON invalide"); return; }
        if (await cmd.run("strategy_import", { data })) setImporting(false);
      }} />
    </>
  );
}
