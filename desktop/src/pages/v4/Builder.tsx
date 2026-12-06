// STRATEGY BUILDER — personal strategies as rules on the engine's measures (ticks first,
// candles and context second), a French sentence turned into proposed rules, exits, and the
// parameters of V1–V6 (saved as a new version or as a variant). The engine validates
// everything on save; nothing here is decided by the interface.
import { useEffect, useState } from "react";
import { api, ApiError, Json } from "../../api";
import { Badge, Button, Panel, useToast } from "../../components/ui";
import { Note, PageHeader, useCommand, useView } from "../../components/kit";

const OPS: [string, string][] = [["gt", ">"], ["ge", "≥"], ["lt", "<"], ["le", "≤"], ["between", "entre"], ["abs_gt", "|x| >"], ["abs_lt", "|x| <"]];

const EMPTY_SPEC = (): Json => ({
  name: "Nouvelle stratégie",
  description: "",
  buy: { combine: "all", conditions: [{ measure: "velocity_2s", op: "gt", value: 3, value2: 0, persist: 1 }] },
  sell: null,
  mirror_sell: true,
  persist_max_gap_ms: 5000,
  indicators: { ema_fast: 8, ema_slow: 21, rsi_period: 14, momentum_bars: 5, range_bars: 30 },
  exits: { tp_min_points: 8, tp_vol_mult: 0.6, tp_spread_mult: 3, sl_to_tp: 1.5, sl_min_points: 10, max_spread_points: 25, no_individual_stop: false },
});

function Conditions({ side, set, catalog, onChange }: { side: string; set: Json | null; catalog: Json[]; onChange: (s: Json | null) => void }) {
  if (!set) return <Button small onClick={() => onChange({ combine: "all", conditions: [{ measure: catalog[0]?.id ?? "velocity_2s", op: "gt", value: 0, value2: 0, persist: 1 }] })}>Ajouter des conditions de {side}</Button>;
  const upd = (i: number, patch: Json) => onChange({ ...set, conditions: set.conditions.map((c: Json, k: number) => (k === i ? { ...c, ...patch } : c)) });
  const groups = Array.from(new Set(catalog.map((m) => m.source)));
  return (
    <div className="space-y-2">
      <label className="text-xs text-fog-400">Combinaison{" "}
        <select value={set.combine} onChange={(e) => onChange({ ...set, combine: e.target.value })}><option value="all">toutes les conditions (ET)</option><option value="any">au moins une (OU)</option></select>
      </label>
      {set.conditions.map((c: Json, i: number) => {
        const m = catalog.find((x) => x.id === c.measure);
        return (
          <div key={i} className="flex flex-wrap items-center gap-2 rounded-md border border-ink-750 p-2">
            <select aria-label="mesure" value={c.measure} onChange={(e) => upd(i, { measure: e.target.value })} className="max-w-[260px]">
              {groups.map((g) => <optgroup key={g} label={g}>{catalog.filter((x) => x.source === g).map((x) => <option key={x.id} value={x.id}>{x.label}</option>)}</optgroup>)}
            </select>
            <select aria-label="opérateur" value={c.op} onChange={(e) => upd(i, { op: e.target.value })}>{OPS.map(([k, l]) => <option key={k} value={k}>{l}</option>)}</select>
            <input aria-label="valeur" className="w-20" value={c.value} onChange={(e) => upd(i, { value: Number(e.target.value) })} inputMode="decimal" />
            {c.op === "between" && <>et<input aria-label="valeur 2" className="w-20" value={c.value2} onChange={(e) => upd(i, { value2: Number(e.target.value) })} inputMode="decimal" /></>}
            <span className="text-xs text-fog-500">{m?.unit}</span>
            <label className="text-xs text-fog-400">pendant <input aria-label="persistance" className="w-14" value={c.persist} onChange={(e) => upd(i, { persist: Math.max(0, Math.round(Number(e.target.value) || 0)) })} /> obs.</label>
            <Button small kind="ghost" onClick={() => onChange(set.conditions.length > 1 ? { ...set, conditions: set.conditions.filter((_: Json, k: number) => k !== i) } : null)}>✕</Button>
            {m && <div className="w-full text-[11px] text-fog-500">{m.description}</div>}
          </div>
        );
      })}
      <Button small onClick={() => onChange({ ...set, conditions: [...set.conditions, { measure: catalog[0]?.id ?? "velocity_2s", op: "gt", value: 0, value2: 0, persist: 1 }] })}>+ condition</Button>
    </div>
  );
}

function Exits({ exits, onChange }: { exits: Json; onChange: (e: Json) => void }) {
  const num = (k: string, label: string, hint: string) => (
    <label className="text-xs text-fog-400" title={hint}>{label}
      <input className="mt-1 w-full" inputMode="decimal" value={exits[k]} onChange={(e) => onChange({ ...exits, [k]: Number(e.target.value) })} />
    </label>
  );
  return (
    <div className="space-y-3">
      <div className="grid grid-cols-3 gap-3">
        {num("tp_min_points", "Cible minimale (pts)", "take profit minimal en points")}
        {num("tp_vol_mult", "Cible × volatilité", "cible = max(minimum, multiple × mouvement attendu)")}
        {num("tp_spread_mult", "Cible ≥ × spread", "la cible couvre au moins ce multiple du spread")}
        {num("sl_to_tp", "Stop / cible", "distance du stop rapportée à la cible")}
        {num("sl_min_points", "Stop minimal (pts)", "stop loss minimal en points")}
        {num("max_spread_points", "Spread maximal (pts)", "aucune entrée au-delà")}
      </div>
      <label className="flex items-start gap-2 rounded-md border border-down-500/40 bg-down-500/5 p-2 text-xs">
        <input type="checkbox" checked={!!exits.no_individual_stop} onChange={(e) => onChange({ ...exits, no_individual_stop: e.target.checked })} />
        <span><b className="text-down-400">RISQUE ÉLEVÉ — sans stop-loss individuel.</b> La position est gérée par la sortie intelligente ; le Risk Guardian pose quand même son stop d'urgence chez le broker et le volume est calculé sur lui. Les limites d'exposition, journalières et l'arrêt d'urgence restent actifs.</span>
      </label>
    </div>
  );
}

export default function Builder({ go }: { go: (section: string, tab?: string) => void }) {
  const q = useView("studio", 10000);
  const toast = useToast();
  const cmd = useCommand(() => q.refresh());
  const catalog: Json[] = q.data?.catalog ?? [];
  const [spec, setSpec] = useState<Json>(EMPTY_SPEC);
  const [editing, setEditing] = useState<Json | null>(null);
  const [params, setParams] = useState("");
  const [note, setNote] = useState("");
  const [text, setText] = useState("");
  const [proposal, setProposal] = useState<Json | null>(null);
  useEffect(() => {
    const raw = localStorage.getItem("aegis.builder.edit");
    if (!raw) return;
    localStorage.removeItem("aegis.builder.edit");
    const d = JSON.parse(raw);
    setEditing(d);
    if (d.kind === "rules") setSpec(d.params);
    else setParams(JSON.stringify(d.params, null, 2));
  }, []);
  const ruleMode = !editing || editing.kind === "rules";
  const fromText = async () => {
    try { setProposal(JSON.parse(await api.command("strategy_from_text", { text }))); } catch (e) { toast("bad", (e as ApiError).message); }
  };
  const save = async (asVariant = false) => {
    if (ruleMode) return cmd.run("strategy_save", { id: editing?.id ?? null, name: spec.name, base: null, params: spec, note });
    let p: Json;
    try { p = JSON.parse(params); } catch { toast("bad", "JSON invalide"); return false; }
    if (asVariant) return cmd.run("strategy_save", { id: null, name: `${editing.name} (variante)`, base: editing.kind === "named" ? editing.id : editing.base, params: p, note });
    return cmd.run("strategy_save", { id: editing.id, name: null, base: null, params: p, note });
  };
  const toQuickLab = () => {
    if (ruleMode) localStorage.setItem("aegis.quicklab.draft", JSON.stringify({ params: spec, base: null }));
    else { try { localStorage.setItem("aegis.quicklab.draft", JSON.stringify({ params: JSON.parse(params), base: editing.kind === "named" ? editing.id : editing.base })); } catch { toast("bad", "JSON invalide"); return; } }
    go("studio", "quicklab");
  };
  return (
    <>
      <PageHeader
        title="Strategy Builder"
        subtitle={editing ? `Modification de ${editing.name} (version ${editing.version}) — l'enregistrement crée la version ${editing.version + 1}.` : "Créez une stratégie personnelle : conditions d'achat / de vente sur les mesures des ticks (puis bougies et contexte), sorties, risque. Le moteur valide tout à l'enregistrement."}
        right={editing && <Button small kind="ghost" onClick={() => { setEditing(null); setSpec(EMPTY_SPEC()); }}>Nouvelle stratégie</Button>}
      />
      {ruleMode && (
        <Panel title="Décrire la stratégie en français" className="mb-4">
          <textarea className="h-20 w-full" placeholder="Ex. : Acheter lorsque la vitesse des ticks augmente, que le spread reste inférieur à 12 points et que le mouvement persiste pendant plusieurs observations." value={text} onChange={(e) => setText(e.target.value)} />
          <div className="mt-2 flex gap-2"><Button onClick={fromText} disabled={!text.trim()}>Proposer des règles</Button></div>
          {proposal && (
            <div className="mt-3 space-y-1 text-sm">
              {proposal.proposal.rules.map((r: string) => <div key={r} className="font-medium">{r}</div>)}
              {proposal.proposal.understood.map((r: string) => <div key={r} className="text-xs text-up-400">✓ {r}</div>)}
              {proposal.proposal.assumptions.map((r: string) => <div key={r} className="text-xs text-warn-400">hypothèse : {r}</div>)}
              {proposal.proposal.unrecognized.map((r: string) => <div key={r} className="text-xs text-down-400">non compris (ignoré) : {r}</div>)}
              {proposal.lint.map((r: string) => <div key={r} className="text-xs text-warn-400">{r}</div>)}
              <div className="text-xs">Validation : <Badge tone={proposal.proposal.validation === "ok" ? "ok" : "bad"}>{proposal.proposal.validation}</Badge></div>
              <Button small kind="primary" disabled={proposal.proposal.validation !== "ok"} onClick={() => { setSpec(proposal.proposal.spec); setProposal(null); }}>Charger dans l'éditeur</Button>
            </div>
          )}
        </Panel>
      )}
      {ruleMode ? (
        <div className="grid gap-4 xl:grid-cols-2">
          <Panel title="Identité">
            <label className="text-xs text-fog-400">Nom<input className="mt-1 w-full" value={spec.name} onChange={(e) => setSpec({ ...spec, name: e.target.value })} /></label>
            <label className="mt-2 block text-xs text-fog-400">Description<textarea className="mt-1 h-16 w-full" value={spec.description} onChange={(e) => setSpec({ ...spec, description: e.target.value })} /></label>
          </Panel>
          <Panel title="Sorties et risque"><Exits exits={spec.exits} onChange={(exits) => setSpec({ ...spec, exits })} /></Panel>
          <Panel title="Conditions d'ACHAT"><Conditions side="achat" set={spec.buy} catalog={catalog} onChange={(buy) => setSpec({ ...spec, buy })} /></Panel>
          <Panel title="Conditions de VENTE">
            <label className="mb-2 flex items-center gap-2 text-xs text-fog-300"><input type="checkbox" checked={spec.mirror_sell} onChange={(e) => setSpec({ ...spec, mirror_sell: e.target.checked, sell: e.target.checked ? null : spec.sell })} /> déduire la vente des conditions d'achat (miroir)</label>
            {!spec.mirror_sell && <Conditions side="vente" set={spec.sell} catalog={catalog} onChange={(sell) => setSpec({ ...spec, sell })} />}
          </Panel>
          <Panel title="Indicateurs des bougies (contexte secondaire)">
            <div className="grid grid-cols-5 gap-2">
              {(["ema_fast", "ema_slow", "rsi_period", "momentum_bars", "range_bars"] as const).map((k) => (
                <label key={k} className="text-xs text-fog-400">{k}<input className="mt-1 w-full" value={spec.indicators[k]} onChange={(e) => setSpec({ ...spec, indicators: { ...spec.indicators, [k]: Math.round(Number(e.target.value) || 0) } })} /></label>
              ))}
            </div>
            <label className="mt-2 block text-xs text-fog-400">Écart maximal entre deux observations consécutives (ms)<input className="mt-1 w-32" value={spec.persist_max_gap_ms} onChange={(e) => setSpec({ ...spec, persist_max_gap_ms: Number(e.target.value) || 0 })} /></label>
          </Panel>
        </div>
      ) : (
        <Panel title={`Paramètres de ${editing.name}`}>
          <p className="mb-2 text-xs text-fog-400">{editing.description}</p>
          <textarea className="h-80 w-full font-mono text-xs" value={params} onChange={(e) => setParams(e.target.value)} aria-label="paramètres JSON" />
        </Panel>
      )}
      <div className="mt-4 flex flex-wrap items-center gap-2">
        <input className="w-80" placeholder="Note de version (facultatif)" value={note} onChange={(e) => setNote(e.target.value)} />
        <Button kind="primary" disabled={cmd.busy} onClick={() => save(false)}>{editing ? `Enregistrer la version ${editing.version + 1}` : "Enregistrer la stratégie"}</Button>
        {editing && editing.kind !== "rules" && <Button disabled={cmd.busy} onClick={() => save(true)}>Enregistrer comme variante</Button>}
        <Button onClick={toQuickLab}>Tester dans Quick Lab</Button>
      </div>
      <Note>Mesures « ticks » = calculées tick par tick sur 500 ms, 2 s et 10 s ; « bougies » = bougies M1 clôturées ; le déséquilibre compte des variations de prix (MT5 ne fournit pas de volumes acheteurs/vendeurs en Forex).</Note>
    </>
  );
}
