// TICK DATA LAB — the compressed tick archive: volume, compression, integrity, retention.
import { useState } from "react";
import { Json } from "../../api";
import { Badge, Button, Panel } from "../../components/ui";
import { EmptyBox, Grid, Loaded, Note, PageHeader, StatCard, useCommand, useView } from "../../components/kit";
import { SortTable } from "../../components/table";
import { ago, fmtDateTime, fmtNum } from "../../format";
import { useSymbol } from "../../symbol";

export const bytes = (b?: number | null) => (b == null ? "—" : b < 1024 ? `${b} o` : b < 1048576 ? `${(b / 1024).toFixed(1)} Ko` : b < 1073741824 ? `${(b / 1048576).toFixed(1)} Mo` : `${(b / 1073741824).toFixed(2)} Go`);

export default function TickLab({ refresh }: { refresh: () => void }) {
  const q = useView("tick", 3000);
  const col = useView("collect", 3000);
  const sys = useView("data", 10000);
  const cmd = useCommand(refresh);
  const { symbol } = useSymbol();
  const [hours, setHours] = useState(24);
  return (
    <>
      <PageHeader title="Tick Data Lab" subtitle="Chaque tick valide est archivé en lots compressés. Un lot est relu et comparé aux ticks d'origine avant que ceux-ci soient oubliés ; la rétention ne supprime qu'une archive vérifiée." />
      <Loaded q={q}>
        {(t: Json) => {
          const lab = t.lab ?? {};
          const st = lab.stats ?? {};
          if (!lab.enabled) return <EmptyBox>Archive désactivée ou indisponible{lab.last_error ? ` : ${lab.last_error}` : ""}.</EmptyBox>;
          const syms = Object.entries(st.symbols ?? {}).map(([k, v]) => ({ symbol: k, n: (v as number[])[0], from: (v as number[])[1], to: (v as number[])[2] }));
          return (
            <div className="space-y-4">
              <Grid cols={5}>
                <StatCard label="Ticks archivés" value={fmtNum(st.ticks ?? 0, 0)} sub={`${st.batches ?? 0} lots de ${lab.batch_ticks} ticks max.`} accent />
                <StatCard label="Volume brut" value={bytes(st.raw_bytes)} sub={`compressé ${bytes(st.compressed_bytes)}`} />
                <StatCard label="Taux de compression" value={st.compression_ratio ? `×${fmtNum(st.compression_ratio, 1)}` : "—"} />
                <StatCard label="Estimation mensuelle" value={bytes(st.monthly_estimate_bytes)} sub={st.monthly_estimate_bytes == null ? "au moins 1 h de données nécessaire" : "au rythme observé"} />
                <StatCard label="En attente d'écriture" value={lab.pending} sub={lab.dropped ? `${lab.dropped} perdus (file saturée)` : "aucune perte"} tone={lab.dropped ? "text-down-400" : undefined} />
              </Grid>
              <Grid cols={4}>
                <StatCard label="Dernier lot" value={lab.last_batch ? ago(lab.last_batch.created_ms) : "—"} sub={lab.last_batch ? `${lab.last_batch.count} ticks ${lab.last_batch.symbol}` : undefined} />
                <StatCard label="Lots écrits (session)" value={lab.written} sub={`${lab.errors} erreur(s)`} tone={lab.errors ? "text-warn-400" : undefined} />
                <StatCard label="Dernière vérification" value={lab.last_verify ? `${lab.last_verify.ok}/${lab.last_verify.checked} intacts` : "jamais"} tone={lab.last_verify?.failed?.length ? "text-down-400" : lab.last_verify ? "text-up-400" : undefined} />
                <StatCard label="Rétention" value={lab.retention_days ? `${lab.retention_days} jours` : "illimitée"} sub={`base de données : ${sys.data?.db_ok === false ? "indisponible" : "accessible"}`} />
              </Grid>
              {lab.last_error && <Note tone="warn">Dernière erreur d'écriture : {lab.last_error} — les ticks sont conservés en mémoire jusqu'à une écriture réussie.</Note>}
              {lab.last_verify?.failed?.length > 0 && (
                <Panel title="Lots corrompus détectés">
                  <ul className="text-sm text-down-400">{lab.last_verify.failed.map((f: string[], i: number) => <li key={i}>{f[0]} — {f[1]}</li>)}</ul>
                </Panel>
              )}
              <Panel title="Actions" right={<span className="num">{lab.root}</span>}>
                <div className="flex flex-wrap items-center gap-2">
                  <Button small onClick={() => cmd.run("tick_lab", { action: "flush" })} disabled={cmd.busy}>Écrire les lots en cours</Button>
                  <Button small onClick={() => cmd.run("tick_lab", { action: "verify" })} disabled={cmd.busy}>Vérifier toute l'archive</Button>
                  <Button small kind="ghost" onClick={() => cmd.run("tick_lab", { action: "retention" })} disabled={cmd.busy || !lab.retention_days}>Appliquer la rétention</Button>
                  <span className="mx-2 h-5 w-px bg-ink-700" />
                  <span className="text-sm text-fog-400">Historique du terminal pour {symbol || "—"} :</span>
                  <select value={hours} onChange={(e) => setHours(Number(e.target.value))} aria-label="durée">
                    {[1, 6, 24, 72, 168].map((h) => <option key={h} value={h}>{h} h</option>)}
                  </select>
                  <Button small kind="primary" disabled={!symbol || cmd.busy} onClick={() => cmd.run("collect_tick_history", { symbol, hours })}>Récupérer (CopyTicksRange)</Button>
                </div>
              </Panel>
              <CollectPanel c={col.data} />
              <Panel title="Archive par instrument">
                <SortTable
                  rows={syms}
                  initial={["n", "desc"]}
                  cols={[
                    { key: "s", label: "Instrument", render: (r) => r.symbol, sort: (r) => r.symbol },
                    { key: "n", label: "Ticks", align: "right", render: (r) => fmtNum(r.n, 0), sort: (r) => r.n },
                    { key: "f", label: "Premier tick", render: (r) => <span className="num text-xs">{fmtDateTime(r.from)}</span>, sort: (r) => r.from },
                    { key: "t", label: "Dernier tick", render: (r) => <span className="num text-xs">{fmtDateTime(r.to)}</span>, sort: (r) => r.to },
                    { key: "d", label: "Durée couverte", align: "right", render: (r) => `${fmtNum((r.to - r.from) / 3600000, 1)} h` },
                  ]}
                  empty="Archive vide."
                />
              </Panel>
              {lab.stats?.unverified > 0 && <Badge tone="warn">{lab.stats.unverified} lot(s) jamais vérifié(s)</Badge>}
            </div>
          );
        }}
      </Loaded>
    </>
  );
}

const PHASE: Record<string, [string, "ok" | "warn" | "bad" | "info"]> = {
  idle: ["en attente du terminal", "info"],
  planning: ["recherche des périodes manquantes", "info"],
  running: ["collecte en cours", "info"],
  done: ["terminée", "ok"],
  unsupported: ["non lancée", "warn"],
};

const span = (a: number, b: number) => `${fmtDateTime(a)} → ${fmtDateTime(b)}`;
const mins = (ms: number) => (ms >= 3600000 ? `${fmtNum(ms / 3600000, 1)} h` : `${fmtNum(ms / 60000, 0)} min`);

/** AEGIS V1: history collected at the connection, archive coverage, M1/M2 candle holes. */
function CollectPanel({ c }: { c: Json }) {
  if (!c) return null;
  return (
    <Panel title="Collecte de l'historique (AEGIS V1)" right={<span className="text-xs text-fog-400">{c.enabled ? `automatique à chaque connexion, ${c.history_hours} h` : "désactivée (collect.enabled)"}</span>}>
      {(c.symbols ?? []).length === 0 && <EmptyBox>Aucun instrument reçu du terminal pour l'instant.</EmptyBox>}
      <div className="space-y-4">
        {(c.symbols ?? []).map((s: Json) => {
          const [label, tone] = PHASE[s.phase] ?? [s.phase, "info"];
          const cov = s.coverage;
          return (
            <div key={s.symbol} className="space-y-2">
              <div className="flex flex-wrap items-center gap-2">
                <span className="font-semibold">{s.symbol}</span>
                <Badge tone={tone}>{label}</Badge>
                {s.reason && <span className="text-sm text-warn-400">{s.reason}</span>}
              </div>
              <Grid cols={5}>
                <StatCard label="Plages demandées" value={`${s.done_ranges}/${s.planned_ranges}`} sub={`${s.queued_ranges} en file${s.in_flight ? ", 1 en cours" : ""}`} />
                <StatCard label="Ticks reçus du terminal" value={fmtNum(s.ticks_received, 0)} sub={`${fmtNum(s.ticks_stored, 0)} archivés, ${fmtNum(s.ticks_already_archived, 0)} déjà présents`} />
                <StatCard label="Plages vides" value={s.empty_ranges} sub="le terminal n'a aucun tick sur ces périodes" />
                <StatCard label="Plages en échec" value={(s.failed ?? []).length} tone={(s.failed ?? []).length ? "text-down-400" : undefined} />
                <StatCard label="Couverture" value={cov ? mins(cov.covered_ms) : "—"} sub={cov ? `manquant : ${mins(cov.missing_ms)} — doublons : ${fmtNum(cov.duplicates ?? 0, 0)}` : undefined} tone={cov && (cov.missing_ms > 0 || cov.duplicates > 0) ? "text-warn-400" : cov ? "text-up-400" : undefined} />
              </Grid>
              {cov && (
                <div className="grid gap-3 md:grid-cols-3 text-xs">
                  <div>
                    <div className="mb-1 text-fog-400">Périodes disponibles</div>
                    {(cov.covered ?? []).length === 0 ? <div className="text-fog-500">aucune</div> : (cov.covered ?? []).map((r: number[], i: number) => <div key={i} className="num">{span(r[0], r[1])}</div>)}
                  </div>
                  <div>
                    <div className="mb-1 text-fog-400">Périodes manquantes</div>
                    {(cov.missing ?? []).length === 0 ? <div className="text-up-400">aucune</div> : (cov.missing ?? []).map((r: number[], i: number) => <div key={i} className="num text-warn-400">{span(r[0], r[1])}</div>)}
                  </div>
                  <div>
                    <div className="mb-1 text-fog-400">Sans tick chez le broker</div>
                    {(cov.empty ?? []).length === 0 ? <div className="text-fog-500">aucune</div> : (cov.empty ?? []).map((r: number[], i: number) => <div key={i} className="num">{span(r[0], r[1])}</div>)}
                  </div>
                </div>
              )}
              {(cov?.unreadable ?? []).length > 0 && <Note tone="warn">Lots illisibles dans la période : {cov.unreadable.join(" ; ")}</Note>}
              {s.recovery_ranges > 0 && <div className="text-xs text-fog-400">{s.recovery_ranges} trou(s) du flux en direct confié(s) à la collecte (reconnexion ou trames perdues).</div>}
              {(s.failed ?? []).length > 0 && (
                <ul className="text-xs text-down-400">{s.failed.map((f: Json[], i: number) => <li key={i}>{span(f[0], f[1])} — {f[2]}</li>)}</ul>
              )}
              <div className="grid gap-3 md:grid-cols-2 text-xs">
                {(s.candles ?? []).map((k: Json) => (
                  <div key={k.timeframe} className="rounded border border-ink-700 p-2">
                    <span className="font-semibold">Bougies {k.timeframe}</span> : {fmtNum(k.count, 0)}
                    {k.first_ts ? <span className="num"> ({span(k.first_ts, k.last_ts)})</span> : null}
                    <span className={k.missing_slots ? "text-warn-400" : "text-up-400"}> — {k.missing_slots} manquante(s)</span>
                    {k.duplicates ? <span className="text-down-400">, {k.duplicates} doublon(s)</span> : null}
                    {(k.largest_holes ?? []).length > 0 && <div className="mt-1 text-fog-400">plus grands trous (week-ends et fermetures compris) : {k.largest_holes.map((h: number[]) => `${span(h[0], h[1])} (${h[2]})`).join(" ; ")}</div>}
                  </div>
                ))}
              </div>
            </div>
          );
        })}
      </div>
      <Note>Seules les périodes absentes de l'archive sont demandées au terminal, une plage à la fois. Une plage vide est la réponse du broker, pas un trou à combler : rien n'est inventé. L'historique est archivé pour les backtests et n'est jamais traité comme des données en direct.</Note>
    </Panel>
  );
}
