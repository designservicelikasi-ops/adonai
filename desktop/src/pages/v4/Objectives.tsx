// DAILY OBJECTIVES — daily / weekly / monthly targets, limits, reset hour and time zone, the
// policy when a target is reached; PROFILES — saved settings (demo / real kept apart), the
// configuration change history and the backups that can be restored.
import { useEffect, useState } from "react";
import { api, ApiError, Json } from "../../api";
import { Badge, Bar, Button, Modal, Panel, useToast } from "../../components/ui";
import { ConfirmButton, Grid, Loaded, Note, PageHeader, StatCard, useCommand, useView } from "../../components/kit";
import { fmtDateTime, fmtMoney, fmtNum, fmtSigned, tone } from "../../format";
import { TextModal } from "./common";

const PERIODS: [string, string][] = [["daily", "Journalier"], ["weekly", "Hebdomadaire"], ["monthly", "Mensuel"]];
const POLICIES: [string, string][] = [
  ["notify", "Notification uniquement"],
  ["stop_entries", "Suspension des nouvelles entrées (positions ouvertes toujours gérées) — défaut"],
  ["close_confirmed", "Suspension + fermeture des positions AEGIS proposée, à confirmer"],
];

function remaining(ms: number | null | undefined, now: number) {
  if (!ms) return "—";
  const m = Math.max(0, Math.round((ms - now) / 60000));
  return `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, "0")}`;
}

export function Objectives({ s }: { s: Json }) {
  const q = useView("objectives", 2000);
  const cmd = useCommand(() => q.refresh());
  const [o, setO] = useState<Json | null>(null);
  useEffect(() => { if (q.data && !o) setO(q.data.objectives); }, [q.data]);
  const now = s?.now_ms ?? Date.now();
  const target = (k: string) => o?.[k];
  const setTarget = (k: string, t: Json | null) => setO({ ...o, [k]: t });
  return (
    <>
      <PageHeader title="Daily Objectives" subtitle="Un objectif est une cible, jamais une promesse : il n'augmente aucune taille et ne crée aucune transaction ; son seul pouvoir est d'arrêter les nouvelles entrées (ou de proposer une fermeture que vous confirmez). Mesuré sur les transactions FERMÉES ; le flottant est affiché à part." />
      <Loaded q={q}>
        {(v: Json) => (
          <>
            {v.exec_pause && (
              <Panel title="Entrées suspendues après erreurs d'exécution" className="mb-4">
                <p className="text-sm text-down-400">{v.exec_pause[1]} (depuis {fmtDateTime(v.exec_pause[0])})</p>
                <Button kind="primary" small onClick={() => cmd.run("objectives_action", { action: "resume" })}>Reprendre les entrées</Button>
              </Panel>
            )}
            {v.close_proposal && (
              <Panel title="Fermeture proposée — votre confirmation est requise" className="mb-4">
                <p className="text-sm">{v.close_proposal.reason}</p>
                <p className="text-xs text-fog-400">Positions AEGIS concernées : {v.close_proposal.tickets.join(", ")} — proposée le {fmtDateTime(v.close_proposal.ts_ms)}</p>
                <div className="mt-2 flex gap-2">
                  <ConfirmButton small kind="danger" label="Fermer ces positions" title="Fermer les positions AEGIS ?" body="AEGIS demande la clôture de ses positions au terminal. L'exécution n'est confirmée que par le broker (prix, glissement)." onConfirm={() => cmd.run("objectives_action", { action: "confirm_close" })} />
                  <Button small kind="ghost" onClick={() => cmd.run("objectives_action", { action: "dismiss_close" })}>Garder les positions</Button>
                </div>
              </Panel>
            )}
            <Grid cols={5}>
              <StatCard label="Réalisé net (jour)" value={fmtSigned(v.realized_net)} tone={tone(v.realized_net)} sub={`brut ${fmtSigned(v.realized_gross)}`} accent />
              <StatCard label="Flottant (latent)" value={fmtSigned(v.floating)} tone={tone(v.floating)} sub="non compté dans l'objectif" />
              <StatCard label="Coûts du jour" value={v.costs ? fmtMoney(v.costs.total, v.currency) : "—"} sub={v.costs ? `comm. ${fmtNum(v.costs.commissions)} · swaps ${fmtNum(v.costs.swaps)} · spread est. ${fmtNum(v.costs.spread_estimated)}` : undefined} />
              <StatCard label="Perte du jour / limite" value={v.daily_loss ? `${fmtNum(v.daily_loss[0])} / ${fmtNum(v.daily_loss[1])}` : "—"} tone={v.daily_loss && v.daily_loss[0] >= v.daily_loss[1] ? "text-down-400" : undefined} sub="réalisé + flottant" />
              <StatCard label="Remise à zéro dans" value={remaining(v.next_reset_ms, now)} sub={v.next_reset_ms ? fmtDateTime(v.next_reset_ms) : undefined} />
            </Grid>
            <div className="mt-4 grid gap-4 xl:grid-cols-3">
              {v.targets.length === 0 && <Note>Aucun objectif actif{!v.objectives.enabled ? " (objectifs désactivés)" : ""}.</Note>}
              {v.targets.map((t: Json) => (
                <Panel key={t.period} title={`Objectif ${t.period === "day" ? "journalier" : t.period === "week" ? "hebdomadaire" : "mensuel"}`} right={t.reached ? <Badge tone="ok">ATTEINT</Badge> : <Badge>en cours</Badge>}>
                  <div className="num text-2xl font-semibold">{fmtNum(t.achieved)} <span className="text-base text-fog-400">/ {fmtNum(t.amount)} {v.currency}</span></div>
                  <div className="my-2"><Bar value={Math.max(0, Math.min(1, t.progress_pct / 100))} tone={t.reached ? "up" : "gold"} /></div>
                  <div className="text-xs text-fog-400">{fmtNum(t.progress_pct, 0)} % atteint · reste {fmtNum(t.remaining)}{t.unit === "percent" ? ` · ${t.value} % de ${fmtNum(t.base_value)}` : ""}</div>
                </Panel>
              ))}
            </div>
            {v.blocks_entries && <div className="mt-3 rounded-md border border-warn-400/40 bg-warn-400/10 p-2 text-sm text-warn-400">Nouvelles entrées arrêtées : {v.block_reasons.join(" ; ")}</div>}
          </>
        )}
      </Loaded>
      {o && (
        <Panel title="Configurer" className="mt-4">
          <label className="mb-3 flex items-center gap-2 text-sm"><input type="checkbox" checked={o.enabled} onChange={(e) => setO({ ...o, enabled: e.target.checked })} /> Objectifs et limites actifs</label>
          <div className="grid gap-3 md:grid-cols-3">
            {PERIODS.map(([k, label]) => (
              <div key={k} className="rounded-md border border-ink-750 p-2 text-xs">
                <label className="flex items-center gap-2 font-medium"><input type="checkbox" checked={!!target(k)} onChange={(e) => setTarget(k, e.target.checked ? { value: 10, unit: "amount" } : null)} /> {label}</label>
                {target(k) && (
                  <div className="mt-2 flex gap-2">
                    <input aria-label={`valeur ${label}`} className="w-24" inputMode="decimal" value={target(k).value} onChange={(e) => setTarget(k, { ...target(k), value: Number(e.target.value) })} />
                    <select value={target(k).unit} onChange={(e) => setTarget(k, { ...target(k), unit: e.target.value })}><option value="amount">{s?.account?.currency ?? "devise du compte"}</option><option value="percent">% de la base</option></select>
                  </div>
                )}
              </div>
            ))}
          </div>
          <div className="mt-3 grid gap-3 md:grid-cols-4">
            <label className="text-xs text-fog-400">Base d'un % <select className="mt-1 block w-full" value={o.base} onChange={(e) => setO({ ...o, base: e.target.value })}><option value="balance">solde (balance)</option><option value="equity">fonds propres (equity)</option></select></label>
            <label className="text-xs text-fog-400">Heure de remise à zéro (locale) <input className="mt-1 block w-full" value={o.reset_hour} onChange={(e) => setO({ ...o, reset_hour: Math.round(Number(e.target.value) || 0) })} /></label>
            <label className="text-xs text-fog-400">Fuseau horaire
              <select className="mt-1 block w-full" value={o.tz_offset_minutes} onChange={(e) => setO({ ...o, tz_offset_minutes: Number(e.target.value) })}>
                {Array.from({ length: 27 }, (_, i) => (i - 12) * 60).map((m) => <option key={m} value={m}>UTC{m >= 0 ? "+" : "−"}{Math.abs(m / 60)}{m === 120 ? " (Lubumbashi)" : m === 60 ? " (Paris hiver)" : ""}</option>)}
              </select>
            </label>
            <label className="text-xs text-fog-400">Coûts <select className="mt-1 block w-full" value={o.include_costs ? "net" : "gross"} onChange={(e) => setO({ ...o, include_costs: e.target.value === "net" })}><option value="net">inclus (net : commissions, swaps, frais)</option><option value="gross">exclus (brut)</option></select></label>
          </div>
          <label className="mt-3 block text-xs text-fog-400">Quand un objectif est atteint
            <select className="mt-1 block w-full" value={o.policy} onChange={(e) => setO({ ...o, policy: e.target.value })}>{POLICIES.map(([k, l]) => <option key={k} value={k}>{l}</option>)}</select>
          </label>
          <div className="mt-3 grid gap-3 md:grid-cols-3">
            <label className="text-xs text-fog-400">Perte journalière maximale en montant (vide = aucune)
              <input className="mt-1 block w-full" inputMode="decimal" value={o.max_daily_loss_amount ?? ""} onChange={(e) => setO({ ...o, max_daily_loss_amount: e.target.value === "" ? null : Number(e.target.value) })} />
            </label>
            <label className="text-xs text-fog-400">Pause après N erreurs d'exécution de suite (0 = jamais)
              <input className="mt-1 block w-full" value={o.pause_after_exec_errors} onChange={(e) => setO({ ...o, pause_after_exec_errors: Math.round(Number(e.target.value) || 0) })} />
            </label>
            <label className="text-xs text-fog-400">Durée de cette pause en minutes (0 = reprise manuelle)
              <input className="mt-1 block w-full" value={o.exec_error_pause_minutes} onChange={(e) => setO({ ...o, exec_error_pause_minutes: Math.round(Number(e.target.value) || 0) })} />
            </label>
          </div>
          <div className="mt-3 flex gap-2">
            <Button kind="primary" disabled={cmd.busy} onClick={() => cmd.run("set_objectives", o)}>Enregistrer</Button>
            <Button kind="ghost" onClick={() => setO(q.data?.objectives ?? null)}>Annuler les modifications</Button>
          </div>
          <Note>Perte journalière en %, nombre de transactions, pertes consécutives et pause après une série de pertes, exposition, risque par position, spread et volume maximaux, positions simultanées, sessions et jours : Risk Control → Limites & modes. Une limite logicielle ne garantit pas un plafond exact de pertes : un gap, un glissement ou une déconnexion peut produire un résultat différent. Enregistrer des objectifs actifs désactive l'objectif de la configuration de risque (un seul objectif, celui-ci).</Note>
        </Panel>
      )}
    </>
  );
}

const KINDS: [string, string][] = [["prudent", "prudent"], ["equilibre", "équilibré"], ["personnalise", "personnalisé"], ["experimental", "expérimental (démo seulement)"]];

export function Profiles() {
  const q = useView("profiles", 4000);
  const cmd = useCommand(() => q.refresh());
  const toast = useToast();
  const [name, setName] = useState("");
  const [kind, setKind] = useState("personnalise");
  const [account, setAccount] = useState("demo");
  const [cmp, setCmp] = useState<[string, string]>(["", ""]);
  const [diff, setDiff] = useState<Json | null>(null);
  const [text, setText] = useState<{ title: string; text: string; import?: boolean } | null>(null);
  const [naming, setNaming] = useState<{ action: "dup" | "ren"; from: string; value: string } | null>(null);
  const call = async (type: string, args: Json) => { try { return await api.command(type, args); } catch (e) { toast("bad", (e as ApiError).message); return null; } };
  return (
    <>
      <PageHeader title="Profils & historique" subtitle="Un profil est un ensemble de réglages (configuration de risque + objectifs), pas une promesse de niveau de risque ou de rentabilité. Les profils DÉMO et RÉEL sont séparés : un profil RÉEL ne s'applique que sur un compte réel connecté, un profil DÉMO jamais sur un compte réel. Chaque application est précédée d'une sauvegarde restaurable." right={<Button small onClick={() => setText({ title: "Importer un profil (format aegis-profile)", text: "", import: true })}>Importer</Button>} />
      <Loaded q={q}>
        {(p: Json) => (
          <>
            <Panel title="Enregistrer les réglages actuels comme profil" className="mb-4">
              <div className="flex flex-wrap items-end gap-2">
                <label className="text-xs text-fog-400">Nom<input className="mt-1 block" value={name} onChange={(e) => setName(e.target.value)} /></label>
                <label className="text-xs text-fog-400">Type<select className="mt-1 block" value={kind} onChange={(e) => setKind(e.target.value)}>{KINDS.map(([k, l]) => <option key={k} value={k}>{l}</option>)}</select></label>
                <label className="text-xs text-fog-400">Compte<select className="mt-1 block" value={account} onChange={(e) => setAccount(e.target.value)}><option value="demo">DÉMO</option><option value="real">RÉEL</option></select></label>
                <Button kind="primary" disabled={!name.trim() || cmd.busy} onClick={() => cmd.run("profile_save", { name, kind, account, note: "" })}>Enregistrer</Button>
              </div>
            </Panel>
            <Panel title={`Profils (${p.profiles.length})`} pad={false} className="mb-4">
              <table>
                <thead><tr><th>Nom</th><th>Compte</th><th>Type</th><th>Risque / transaction</th><th>Perte jour</th><th>Objectifs</th><th /></tr></thead>
                <tbody>
                  {p.profiles.map((x: Json) => (
                    <tr key={x.name}>
                      <td><b>{x.name}</b>{x.builtin && <> <Badge>AEGIS</Badge></>}<div className="text-xs text-fog-500">{x.note}</div></td>
                      <td><Badge tone={x.account === "real" ? "bad" : "info"}>{x.account === "real" ? "RÉEL" : "DÉMO"}</Badge></td>
                      <td>{KINDS.find((k) => k[0] === x.kind)?.[1] ?? x.kind}</td>
                      <td className="num">{x.risk.risk_per_trade_pct} %</td>
                      <td className="num">{x.risk.max_daily_loss_pct} %</td>
                      <td className="text-xs">{x.objectives.enabled ? (x.objectives.daily ? `jour ${x.objectives.daily.value}${x.objectives.daily.unit === "percent" ? " %" : ""}` : "actifs") : "—"}</td>
                      <td className="whitespace-nowrap">
                        <ConfirmButton small kind="primary" label="Appliquer" title={`Appliquer « ${x.name} » ?`} body="Les réglages actuels (configuration de risque et objectifs) sont d'abord sauvegardés, puis remplacés par ceux du profil. La sauvegarde est restaurable depuis l'historique ci-dessous." onConfirm={() => cmd.run("profile_apply", { name: x.name })} />{" "}
                        <Button small onClick={() => setNaming({ action: "dup", from: x.name, value: `${x.name} (copie)` })}>Dupliquer</Button>{" "}
                        {!x.builtin && <Button small kind="ghost" onClick={() => setNaming({ action: "ren", from: x.name, value: x.name })}>Renommer</Button>}{" "}
                        <Button small kind="ghost" onClick={async () => { const t = await call("profile_export", { name: x.name }); if (t) setText({ title: `Export ${x.name}`, text: t }); }}>Exporter</Button>{" "}
                        {!x.builtin && <ConfirmButton small kind="danger" label="Supprimer" title={`Supprimer « ${x.name} » ?`} body="Le profil est supprimé (la suppression est inscrite dans l'historique). Les réglages actuels ne changent pas." onConfirm={() => cmd.run("profile_delete", { name: x.name })} />}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </Panel>
            <Panel title="Comparer deux profils" className="mb-4">
              <div className="flex flex-wrap items-end gap-2">
                {[0, 1].map((i) => (
                  <select key={i} aria-label={`profil ${i + 1}`} value={cmp[i]} onChange={(e) => setCmp(i === 0 ? [e.target.value, cmp[1]] : [cmp[0], e.target.value])}>
                    <option value="">—</option>{p.profiles.map((x: Json) => <option key={x.name}>{x.name}</option>)}
                  </select>
                ))}
                <Button disabled={!cmp[0] || !cmp[1]} onClick={async () => { const t = await call("profile_compare", { a: cmp[0], b: cmp[1] }); if (t) setDiff(JSON.parse(t)); }}>Comparer</Button>
              </div>
              {diff && (
                <table className="mt-3">
                  <thead><tr><th>Réglage</th><th>{diff.a}</th><th>{diff.b}</th></tr></thead>
                  <tbody>
                    {diff.differences.length === 0 && <tr><td colSpan={3}>Aucune différence.</td></tr>}
                    {diff.differences.map((d: Json) => <tr key={d.field}><td className="font-mono text-xs">{d.field}</td><td className="num text-xs">{JSON.stringify(d.a)}</td><td className="num text-xs">{JSON.stringify(d.b)}</td></tr>)}
                  </tbody>
                </table>
              )}
            </Panel>
            <Panel title="Historique des changements de configuration" pad={false}>
              <table>
                <thead><tr><th>Quand</th><th>Qui</th><th>Quoi</th><th>Valeurs (avant → après)</th><th /></tr></thead>
                <tbody>
                  {p.history.length === 0 && <tr><td colSpan={5} className="text-fog-500">Aucun changement enregistré.</td></tr>}
                  {p.history.map((h: Json, i: number) => (
                    <tr key={i}>
                      <td className="num text-xs whitespace-nowrap">{fmtDateTime(h.ts_ms)}</td>
                      <td className="text-xs">{h.actor}</td>
                      <td className="text-xs">{h.what}</td>
                      <td className="text-xs">{h.fields.slice(0, 8).map((f: Json) => <div key={f[0]}><span className="font-mono">{f[0]}</span> : {JSON.stringify(f[1])} → {JSON.stringify(f[2])}</div>)}{h.fields.length > 8 && <div className="text-fog-500">… {h.fields.length - 8} autre(s)</div>}</td>
                      <td>{h.backup_id && <ConfirmButton small label="Restaurer l'avant" title="Restaurer les réglages d'avant ce changement ?" body="La configuration de risque et les objectifs sauvegardés juste avant ce changement sont rétablis ; les réglages actuels sont eux-mêmes sauvegardés d'abord." onConfirm={() => cmd.run("restore_settings", { backup_id: h.backup_id })} />}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </Panel>
          </>
        )}
      </Loaded>
      <Modal open={!!naming} title={naming?.action === "dup" ? `Dupliquer « ${naming?.from} »` : `Renommer « ${naming?.from} »`} onClose={() => setNaming(null)}>
        <input autoFocus className="w-80" value={naming?.value ?? ""} onChange={(e) => naming && setNaming({ ...naming, value: e.target.value })} aria-label="nom du profil" />
        <div className="mt-3 flex justify-end gap-2">
          <Button kind="ghost" onClick={() => setNaming(null)}>Annuler</Button>
          <Button kind="primary" disabled={!naming?.value.trim()} onClick={async () => {
            if (!naming) return;
            const ok = naming.action === "dup" ? await cmd.run("profile_duplicate", { name: naming.from, new_name: naming.value }) : await cmd.run("profile_rename", { name: naming.from, new_name: naming.value });
            if (ok) setNaming(null);
          }}>Valider</Button>
        </div>
      </Modal>
      <TextModal open={!!text} title={text?.title ?? ""} text={text?.text ?? ""} onClose={() => setText(null)} onSubmit={text?.import ? async (t) => {
        let data: Json;
        try { data = JSON.parse(t); } catch { toast("bad", "JSON invalide"); return; }
        if (await cmd.run("profile_import", { data })) setText(null);
      } : undefined} submitLabel="Importer" />
    </>
  );
}
