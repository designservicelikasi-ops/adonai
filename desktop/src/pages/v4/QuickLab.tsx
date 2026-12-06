// QUICK LAB — test a strategy quickly: technical validation, logic check, quick backtest on
// the archived ticks, analysis of the current ticks; then forward test, demo or manual launch.
import { useEffect, useState } from "react";
import { api, ApiError, Json } from "../../api";
import { Badge, Button, Panel, useToast } from "../../components/ui";
import { Note, PageHeader, StatCard, Grid, useView } from "../../components/kit";
import { fmtDateTime, fmtNum, fmtPct } from "../../format";
import { useSymbol } from "../../symbol";
import { LaunchDialog } from "./common";

const STEP_LABEL: Record<string, string> = {
  validation_technique: "Validation technique",
  regles: "Règles",
  verification_logique: "Vérification de la logique",
  test_historique: "Test rapide sur l'historique archivé",
  analyse_ticks_actuels: "Signaux sur les ticks actuels",
};
const STEP_TONE: Record<string, "ok" | "bad" | "warn" | "muted"> = { ok: "ok", error: "bad", warning: "warn", skipped: "muted" };

export default function QuickLab() {
  const q = useView("studio", 2000);
  const toast = useToast();
  const { symbol, symbols } = useSymbol();
  const [id, setId] = useState("");
  const [draft, setDraft] = useState<Json | null>(null);
  const [sym, setSym] = useState(symbol);
  const [hours, setHours] = useState("0");
  const [origin, setOrigin] = useState("broker");
  const [busy, setBusy] = useState(false);
  const [launch, setLaunch] = useState<Json | null>(null);
  useEffect(() => {
    const d = localStorage.getItem("aegis.quicklab.draft");
    if (d) { localStorage.removeItem("aegis.quicklab.draft"); setDraft(JSON.parse(d)); setId(""); }
    const i = localStorage.getItem("aegis.quicklab.id");
    if (i) { localStorage.removeItem("aegis.quicklab.id"); setId(i); setDraft(null); }
  }, []);
  useEffect(() => { if (!sym && symbol) setSym(symbol); }, [symbol]);
  const defs: Json[] = (q.data?.definitions ?? []).filter((d: Json) => !d.archived);
  const run = async () => {
    setBusy(true);
    try {
      const req = draft ? { id: null, params: draft.params, base: draft.base, symbol: sym, hours: Number(hours) || 0, data_origin: origin } : { id, params: null, base: null, symbol: sym, hours: Number(hours) || 0, data_origin: origin };
      toast("ok", await api.command("quick_lab", req));
    } catch (e) {
      toast("bad", (e as ApiError).message);
    } finally {
      setBusy(false);
      q.refresh();
    }
  };
  const r: Json = q.data?.quicklab;
  const m = r?.backtest?.metrics;
  const saved = r && defs.find((d) => d.id === r.id);
  return (
    <>
      <PageHeader title="Quick Lab" subtitle="Tester rapidement une stratégie avant de la lancer : validation technique, contrôle de logique, test sur les ticks archivés, signaux sur les ticks actuels. Aucun bon résultat n'est exigé pour lancer : c'est une aide à la décision, pas une garantie." />
      <Panel title="Stratégie à tester" className="mb-4">
        <div className="flex flex-wrap items-end gap-3">
          {draft ? (
            <div className="text-sm">Brouillon du Strategy Builder : <b>{draft.params?.name ?? draft.base}</b> <Button small kind="ghost" onClick={() => setDraft(null)}>choisir une stratégie enregistrée</Button></div>
          ) : (
            <label className="text-xs text-fog-400">Stratégie
              <select className="mt-1 block" value={id} onChange={(e) => setId(e.target.value)}>
                <option value="">—</option>
                {defs.map((d) => <option key={d.id} value={d.id}>{d.name} (v{d.version})</option>)}
              </select>
            </label>
          )}
          <label className="text-xs text-fog-400">Instrument
            <select className="mt-1 block" value={sym} onChange={(e) => setSym(e.target.value)}>{symbols.map((x) => <option key={x}>{x}</option>)}</select>
          </label>
          <label className="text-xs text-fog-400">Historique (heures, 0 = tout)
            <input className="mt-1 block w-24" value={hours} onChange={(e) => setHours(e.target.value)} />
          </label>
          <label className="text-xs text-fog-400">Ticks
            <select className="mt-1 block" value={origin} onChange={(e) => setOrigin(e.target.value)}><option value="broker">du broker (MT5)</option><option value="synthetic">du simulateur</option></select>
          </label>
          <Button kind="primary" disabled={busy || q.data?.quicklab_running || (!draft && !id) || !sym} onClick={run}>{q.data?.quicklab_running ? "Test en cours…" : "Lancer le test"}</Button>
        </div>
      </Panel>
      {!r ? <Note>Aucun test pour l'instant.</Note> : (
        <>
          <Panel title={`Rapport — ${r.name ?? r.id} · ${fmtDateTime(r.ts_ms)}`} right={<Badge tone={r.ok ? "ok" : "bad"}>{r.ok ? "aucune erreur bloquante" : "erreurs à corriger"}</Badge>} className="mb-4">
            <ol className="space-y-2 text-sm">
              {(r.steps ?? []).map((s: Json, i: number) => (
                <li key={i} className="rounded-md border border-ink-750 p-2">
                  <div className="flex items-center gap-2"><Badge tone={STEP_TONE[s.status] ?? "muted"}>{s.status}</Badge><b>{STEP_LABEL[s.step] ?? s.step}</b></div>
                  <div className="mt-1 text-xs text-fog-300">
                    {Array.isArray(s.detail)
                      ? s.detail.map((d: Json, k: number) => typeof d === "string" ? <div key={k}>{d}</div> : (
                          <div key={k} className="mt-1">
                            <b>{d.symbol}</b> {d.degraded && <Badge tone="bad">données dégradées</Badge>} — {d.signal ? `${d.signal.side} (score interne ${fmtNum(d.signal.score, 2)}) : ${d.signal.reason}` : "aucun signal à cet instant"}
                            {(d.detail ?? []).map((x: string) => <div key={x} className="pl-3 text-fog-400">{x}</div>)}
                            <div className="pl-3 text-fog-500">{d.note}</div>
                          </div>
                        ))
                      : String(s.detail)}
                  </div>
                </li>
              ))}
            </ol>
          </Panel>
          {m && (
            <Grid cols={5}>
              <StatCard label="Ticks rejoués" value={fmtNum(r.backtest.ticks, 0)} />
              <StatCard label="Transactions" value={m.trades} />
              <StatCard label="Réussite" value={fmtPct(m.win_rate)} />
              <StatCard label="Résultat net" value={fmtNum(m.net_profit ?? m.net, 2)} />
              <StatCard label="Validation" value={r.backtest.validation?.verdict ?? "—"} />
            </Grid>
          )}
          <Note>{r.limits}</Note>
          <Panel title="Étapes suivantes" className="mt-4">
            <div className="flex flex-wrap gap-2 text-sm">
              {saved ? <Button kind="primary" onClick={() => setLaunch(saved)}>Forward test / démo / lancement…</Button> : <span className="text-xs text-fog-400">Enregistrez d'abord la stratégie (Strategy Builder) pour la lancer.</span>}
            </div>
          </Panel>
        </>
      )}
      <LaunchDialog def={launch} onClose={() => setLaunch(null)} onDone={() => q.refresh()} />
    </>
  );
}
