// Shared pieces of the Strategy Studio pages: signal states, launch kinds, launch dialog.
import { useEffect, useState } from "react";
import { api, ApiError, Json } from "../../api";
import { Badge, Button, Modal, Tone, useToast } from "../../components/ui";
import { useSymbol } from "../../symbol";
import { fmtMoney } from "../../format";

export const STATE_TONE: Record<string, Tone> = { BUY: "ok", SELL: "bad", WAIT: "muted", NO_TRADE: "warn", DATA_INVALID: "bad", RISK_BLOCKED: "warn" };
export const STATE_LABEL: Record<string, string> = { BUY: "BUY", SELL: "SELL", WAIT: "WAIT", NO_TRADE: "NO TRADE", DATA_INVALID: "DATA INVALID", RISK_BLOCKED: "RISK BLOCKED" };
export const KIND_LABEL: Record<string, string> = { forward: "FORWARD (simulation)", demo: "COMPTE DÉMO", real: "COMPTE RÉEL" };
export const KIND_TONE: Record<string, Tone> = { forward: "info", demo: "gold", real: "bad" };
export const DEF_KIND: Record<string, string> = { named: "AEGIS V1–V6", rules: "règles personnelles", variant: "variante" };

export function StateBadge({ state }: { state: string }) {
  return <Badge tone={STATE_TONE[state] ?? "muted"}>{STATE_LABEL[state] ?? state}</Badge>;
}

/** Launch a strategy by hand: preview (account, parameters, limits, warnings), then confirm.
 *  REAL needs the exact phrase with the account number and a duration. */
export function LaunchDialog({ def, onClose, onDone }: { def: Json | null; onClose: () => void; onDone: () => void }) {
  const toast = useToast();
  const { symbols, symbol } = useSymbol();
  const [kind, setKind] = useState<"forward" | "demo" | "real">("forward");
  const [chosen, setChosen] = useState<string[]>([]);
  const [minutes, setMinutes] = useState("");
  const [gate, setGate] = useState(false);
  const [phrase, setPhrase] = useState("");
  const [note, setNote] = useState("");
  const [preview, setPreview] = useState<Json | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (def) { setKind("forward"); setChosen(symbol ? [symbol] : []); setMinutes(""); setGate(false); setPhrase(""); setNote(""); setPreview(null); }
  }, [def?.id]);
  useEffect(() => {
    if (!def || chosen.length === 0) { setPreview(null); return; }
    api.command("launch_preview", { id: def.id, kind, symbols: chosen }).then((t) => setPreview(JSON.parse(t))).catch((e) => setPreview({ error: (e as ApiError).message }));
  }, [def?.id, kind, chosen.join(",")]);
  if (!def) return null;
  const launch = async () => {
    setBusy(true);
    try {
      const m = Number(minutes);
      toast("ok", await api.command("launch_strategy", { id: def.id, kind, symbols: chosen, confirmation: phrase, duration_minutes: m > 0 ? m : null, probability_gate: gate, note }));
      onDone();
      onClose();
    } catch (e) {
      toast("bad", (e as ApiError).message);
    } finally {
      setBusy(false);
    }
  };
  const a = preview?.account;
  return (
    <Modal open={!!def} title={`Lancer ${def.name} (v${def.version})`} onClose={onClose}>
      <div className="w-[min(620px,85vw)] space-y-3 text-sm">
        <div className="flex gap-2" role="radiogroup" aria-label="type de lancement">
          {(["forward", "demo", "real"] as const).map((k) => (
            <button key={k} role="radio" aria-checked={kind === k} onClick={() => setKind(k)} className={`flex-1 rounded-lg border px-3 py-2 text-left ${kind === k ? "border-aegis-500 bg-aegis-200/40" : "border-ink-700"}`}>
              <div className="font-medium">{KIND_LABEL[k]}</div>
              <div className="text-xs text-fog-400">{k === "forward" ? "signaux + positions simulées, aucun ordre" : k === "demo" ? "ordres réels sur un compte DÉMO" : "ordres RÉELS, confirmation et durée obligatoires"}</div>
            </button>
          ))}
        </div>
        <fieldset>
          <legend className="mb-1 text-xs text-fog-400">Instruments</legend>
          <div className="flex flex-wrap gap-2">
            {symbols.length === 0 && <span className="text-xs text-fog-500">Aucun instrument : connectez le terminal.</span>}
            {symbols.map((x) => (
              <label key={x} className="flex items-center gap-1 text-xs">
                <input type="checkbox" checked={chosen.includes(x)} onChange={(e) => setChosen((c) => (e.target.checked ? [...c, x] : c.filter((y) => y !== x)))} /> {x}
              </label>
            ))}
          </div>
        </fieldset>
        <div className="grid grid-cols-2 gap-3">
          {kind !== "forward" && (
            <label className="text-xs text-fog-400">Durée (minutes{kind === "real" ? ", obligatoire" : ", facultatif"})
              <input className="mt-1 w-full" inputMode="numeric" value={minutes} onChange={(e) => setMinutes(e.target.value)} />
            </label>
          )}
          <label className="text-xs text-fog-400">Note
            <input className="mt-1 w-full" value={note} onChange={(e) => setNote(e.target.value)} />
          </label>
        </div>
        <label className="flex items-start gap-2 text-xs text-fog-300">
          <input type="checkbox" checked={gate} onChange={(e) => setGate(e.target.checked)} />
          <span>Exiger le seuil de probabilité et l'espérance nette (sinon ces contrôles sont affichés à titre informatif ; toutes les autres limites et le Risk Guardian s'appliquent toujours).</span>
        </label>
        {preview?.error && <div className="rounded-md border border-down-500/40 bg-down-500/10 p-2 text-xs text-down-400">{preview.error}</div>}
        {preview && !preview.error && (
          <div className="rounded-lg border border-ink-700 bg-ink-900 p-3 text-xs">
            <div className="mb-1 font-semibold text-fog-300">Ce qui sera lancé</div>
            <div>Compte : {a ? `${a.login} · ${a.server} · ${a.trade_mode} · solde ${fmtMoney(a.balance, a.currency)}` : "aucun compte connecté"} — mode actuel {preview.mode}</div>
            <div>Stratégie : {preview.strategy.name} v{preview.strategy.version} ({DEF_KIND[preview.strategy.kind] ?? preview.strategy.kind}){preview.strategy.no_individual_stop && <Badge tone="bad">SANS STOP INDIVIDUEL</Badge>}</div>
            <div>Limites : risque {preview.risk.risk_per_trade_pct} % / transaction, perte journalière {preview.risk.max_daily_loss_pct} %, {preview.risk.max_open_positions} positions, spread ≤ {preview.risk.max_spread_points} pts</div>
            <details className="mt-1"><summary className="cursor-pointer text-fog-400">Paramètres</summary><pre className="mt-1 max-h-40 overflow-auto font-mono text-[11px]">{JSON.stringify(preview.strategy.params, null, 2)}</pre></details>
            {(preview.warnings ?? []).map((w: string) => <div key={w} className="mt-1 text-warn-400">⚠ {w}</div>)}
          </div>
        )}
        {kind === "real" && (
          <label className="block text-xs text-down-400">Saisissez exactement : <span className="font-mono">{preview?.confirmation_phrase ?? "<numéro de compte> J'ACCEPTE LE RISQUE REEL"}</span>
            <input className="mt-1 w-full font-mono" value={phrase} onChange={(e) => setPhrase(e.target.value)} aria-label="phrase de confirmation" />
          </label>
        )}
        <div className="flex justify-end gap-2">
          <Button kind="ghost" onClick={onClose}>Annuler</Button>
          <Button kind={kind === "real" ? "danger" : "primary"} disabled={busy || chosen.length === 0 || !!preview?.error} onClick={launch}>Confirmer le lancement</Button>
        </div>
      </div>
    </Modal>
  );
}

/** Text shown in a modal with a copy button (export) or typed in (import). */
export function TextModal({ open, title, text, onClose, onSubmit, submitLabel }: { open: boolean; title: string; text: string; onClose: () => void; onSubmit?: (t: string) => void; submitLabel?: string }) {
  const [t, setT] = useState(text);
  useEffect(() => setT(text), [text, open]);
  return (
    <Modal open={open} title={title} onClose={onClose}>
      <textarea className="h-72 w-[min(620px,85vw)] font-mono text-xs" value={t} readOnly={!onSubmit} onChange={(e) => setT(e.target.value)} aria-label={title} />
      <div className="mt-3 flex justify-end gap-2">
        {!onSubmit && <Button onClick={() => navigator.clipboard?.writeText(t)}>Copier</Button>}
        <Button kind="ghost" onClick={onClose}>Fermer</Button>
        {onSubmit && <Button kind="primary" onClick={() => onSubmit(t)}>{submitLabel ?? "Valider"}</Button>}
      </div>
    </Modal>
  );
}
