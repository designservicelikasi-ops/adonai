// AI ASSISTANT — French assistant inside the engine. It answers from AEGIS's real state and
// turns every change into a proposal the user confirms or cancels here.
import { useEffect, useRef, useState } from "react";
import { api, ApiError, Json } from "../../api";
import { Badge, Button, cx, Panel, useToast } from "../../components/ui";
import { Note, PageHeader, useView } from "../../components/kit";
import { fmtTime } from "../../format";

export default function Assistant() {
  const q = useView("assistant", 1500);
  const toast = useToast();
  const [msg, setMsg] = useState("");
  const [busy, setBusy] = useState(false);
  const end = useRef<HTMLDivElement>(null);
  const messages: Json[] = q.data?.messages ?? [];
  const pending: Json[] = q.data?.pending ?? [];
  useEffect(() => { end.current?.scrollIntoView({ block: "end" }); }, [messages.length]);
  const send = async (text = msg) => {
    if (!text.trim()) return;
    setBusy(true);
    try { await api.command("assistant", { message: text }); setMsg(""); } catch (e) { toast("bad", (e as ApiError).message); } finally { setBusy(false); q.refresh(); }
  };
  const act = async (type: "assistant_confirm" | "assistant_cancel", action_id: string) => {
    try { toast("ok", await api.command(type, { action_id })); } catch (e) { toast("bad", (e as ApiError).message); } finally { q.refresh(); }
  };
  return (
    <>
      <PageHeader title="AI Assistant" subtitle="L'assistant lit l'état réel d'AEGIS (positions, signaux, stratégies, objectifs, erreurs MT5) avant de répondre et n'invente aucun résultat. Il fonctionne par intentions reconnues, pas comme un modèle de langage. Toute modification est une proposition que vous confirmez." />
      <div className="grid gap-4 xl:grid-cols-[1fr_320px]">
        <Panel title="Conversation" pad={false}>
          <div className="h-[56vh] space-y-3 overflow-y-auto p-4" aria-live="polite">
            {messages.length === 0 && <div className="text-sm text-fog-500">Posez une question ou choisissez un exemple à droite.</div>}
            {messages.map((m, i) => {
              const p = m.action_id && pending.find((x) => x.action_id === m.action_id);
              return (
                <div key={i} className={cx("max-w-[85%] rounded-xl px-3 py-2 text-sm", m.role === "user" ? "ml-auto bg-aegis-200/50" : "border border-ink-700 bg-ink-900")}>
                  <div className="mb-0.5 flex items-center gap-2 text-[11px] text-fog-500"><span>{m.role === "user" ? "Vous" : "AEGIS"}</span><span className="num">{fmtTime(m.ts_ms)}</span>{m.intent && <Badge>{m.intent}</Badge>}</div>
                  <div className="whitespace-pre-wrap">{m.text}</div>
                  {p && (
                    <div className="mt-2 flex gap-2">
                      <Button small kind="primary" onClick={() => act("assistant_confirm", p.action_id)}>Confirmer</Button>
                      <Button small kind="ghost" onClick={() => act("assistant_cancel", p.action_id)}>Annuler</Button>
                    </div>
                  )}
                </div>
              );
            })}
            <div ref={end} />
          </div>
          <form className="flex gap-2 border-t border-ink-700 p-3" onSubmit={(e) => { e.preventDefault(); send(); }}>
            <input className="flex-1" placeholder="Ex. : Montre-moi pourquoi la V2 n'a pas pris de position." value={msg} onChange={(e) => setMsg(e.target.value)} aria-label="message" maxLength={4000} />
            <Button kind="primary" type="submit" disabled={busy || !msg.trim()}>Envoyer</Button>
          </form>
        </Panel>
        <div className="space-y-4">
          <Panel title={`Propositions en attente (${pending.length})`}>
            {pending.length === 0 ? <div className="text-xs text-fog-500">Aucune. Une proposition expire après 10 minutes.</div> : pending.map((p) => (
              <div key={p.action_id} className="mb-2 rounded-md border border-aegis-500/40 p-2 text-xs">
                <div>{p.summary}</div>
                <div className="mt-1 flex gap-2"><Button small kind="primary" onClick={() => act("assistant_confirm", p.action_id)}>Confirmer</Button><Button small kind="ghost" onClick={() => act("assistant_cancel", p.action_id)}>Annuler</Button></div>
              </div>
            ))}
          </Panel>
          <Panel title="Exemples">
            <ul className="space-y-1 text-xs">
              {["Crée une stratégie basée sur le momentum des ticks et teste-la sur les données disponibles.", "Montre-moi pourquoi la V2 n'a pas pris de position.", "Configure un objectif journalier de 5 unités de la devise du compte.", "Compare les résultats de V1 et V2 sur la dernière période testée.", "Quelles positions sont ouvertes ?", "Explique le dernier signal.", "Que se passe-t-il sur le marché ?", "Quelles erreurs MT5 ?", "Explique les limites de risque.", "Statistiques du jour"].map((x) => (
                <li key={x}><button className="text-left text-aegis-300 hover:underline" onClick={() => send(x)} disabled={busy}>{x}</button></li>
              ))}
            </ul>
          </Panel>
        </div>
      </div>
      <Note>L'assistant ne lance jamais une stratégie sur un compte RÉEL et ne peut pas créer d'autorisation d'exécution : un lancement démo depuis l'assistant exige qu'une autorisation DÉMO soit déjà active.</Note>
    </>
  );
}
