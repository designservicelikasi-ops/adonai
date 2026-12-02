// NEWS INTELLIGENCE — external sources, events grouped across sources, shocks,
// economic calendar and the market's measured reactions.
import { useState } from "react";
import { Json } from "../../api";
import { Badge, Button, Panel } from "../../components/ui";
import { EmptyBox, Grid, Loaded, Note, PageHeader, StatCard, Tabs, useCommand, useView } from "../../components/kit";
import { SortTable } from "../../components/table";
import { ago, fmtDateTime, fmtNum, fmtPct, fmtTime } from "../../format";

const stateTone = (s: string) => (s === "ok" ? "ok" : s === "configuration_required" ? "warn" : s === "disabled" || s === "pending" ? "muted" : "bad");
const stateLabel: Record<string, string> = { ok: "connecté", error: "erreur", configuration_required: "CONFIGURATION REQUIRED", rate_limited: "limite de requêtes", refused: "accès refusé", disabled: "désactivé", pending: "en attente", stale: "périmé" };
const stmt: Record<string, string> = { official_fact: "fait officiel", reported_fact: "fait rapporté", forecast: "prévision", opinion: "opinion", rumor: "rumeur" };

export default function NewsIntel({ refresh }: { refresh: () => void }) {
  const q = useView("news_intel", 5000);
  const [tab, setTab] = useState<"events" | "items" | "calendar" | "reactions" | "sources">("events");
  const cmd = useCommand(refresh);
  return (
    <>
      <PageHeader
        title="News Intelligence"
        subtitle="Veille financière externe : sources officielles d'abord, regroupement des reprises, importance, devises concernées, chocs d'actualité qui suspendent les entrées, et réactions réelles du marché mesurées sur les ticks."
        right={<Button small onClick={() => cmd.run("news_refresh")} disabled={cmd.busy}>Interroger les sources</Button>}
      />
      <Loaded q={q}>
        {(n: Json) => {
          if (!n.enabled) return <EmptyBox>News Intelligence désactivée ([news_intel] enabled = false).</EmptyBox>;
          const ok = (n.connectors ?? []).filter((c: Json) => c.state === "ok").length;
          return (
            <div className="space-y-4">
              {n.outdated && <Note tone="warn">Aucune source n'a répondu depuis plus d'une heure : les actualités affichées ne sont plus à jour (Internet indisponible ?).</Note>}
              {(n.shocks ?? []).map((s: Json, i: number) => (
                <div key={i} className="rounded-lg border border-down-500/40 bg-down-500/5 px-4 py-3 text-sm text-down-400">
                  <b>CHOC D'ACTUALITÉ</b> ({s.currencies.join(", ")}) — entrées suspendues jusqu'à {fmtTime(s.until_ms)} : {s.reasons.join(" ; ")}
                </div>
              ))}
              <Grid cols={5}>
                <StatCard label="Sources connectées" value={`${ok} / ${(n.connectors ?? []).filter((c: Json) => c.enabled).length}`} accent />
                <StatCard label="Événements (24 h)" value={Object.values(n.by_category ?? {}).reduce((a: number, b) => a + (b as number), 0)} />
                <StatCard label="Articles en mémoire" value={(n.items ?? []).length} />
                <StatCard label="Chocs actifs" value={(n.shocks ?? []).length} tone={(n.shocks ?? []).length ? "text-down-400" : undefined} />
                <StatCard label="Réactions mesurées" value={(n.reactions ?? []).length} />
              </Grid>
              <Tabs value={tab} onChange={setTab} items={[["events", "Événements"], ["items", "Articles"], ["calendar", "Calendrier"], ["reactions", "Réactions du marché"], ["sources", "Sources"]]} />
              {tab === "events" && (
                <SortTable
                  rows={n.clusters ?? []}
                  initial={["t", "desc"]}
                  filter={(c: Json) => `${c.title} ${c.category} ${c.currencies.join(" ")} ${c.sources.join(" ")}`}
                  cols={[
                    { key: "t", label: "Première publication", render: (c: Json) => <span className="num text-xs">{fmtDateTime(c.first_published_ms)}</span>, sort: (c: Json) => c.first_published_ms },
                    { key: "imp", label: "Importance", align: "right", render: (c: Json) => <span className={c.importance >= 0.8 ? "text-down-400 font-medium" : c.importance >= 0.5 ? "text-warn-400" : ""}>{fmtPct(c.importance, 0)}</span>, sort: (c: Json) => c.importance },
                    { key: "title", label: "Événement", render: (c: Json) => <div><div className="text-sm text-fog-100">{c.title}</div><div className="text-xs text-fog-500">{c.first_source}{c.sources.length > 1 ? ` + ${c.sources.length - 1} autre(s)` : ""}</div></div> },
                    { key: "cat", label: "Catégorie", render: (c: Json) => <Badge>{c.category}</Badge>, sort: (c: Json) => c.category },
                    { key: "cur", label: "Devises", render: (c: Json) => c.currencies.join(" ") || "—" },
                    { key: "ver", label: "Vérification", render: (c: Json) => <Badge tone={c.verification === "verified" ? "ok" : c.verification === "corroborated" ? "info" : "muted"}>{c.verification === "verified" ? "officiel" : c.verification === "corroborated" ? "corroboré" : "source unique"}</Badge>, sort: (c: Json) => c.verification },
                    { key: "tone", label: "Tonalité du texte", render: (c: Json) => <span className="text-xs">{c.contradictory ? <Badge tone="warn">sources contradictoires</Badge> : fmtNum(c.tone, 2)}</span>, sort: (c: Json) => c.tone },
                  ]}
                  empty="Aucun événement collecté."
                />
              )}
              {tab === "items" && (
                <SortTable
                  rows={n.items ?? []}
                  initial={["t", "desc"]}
                  filter={(i: Json) => `${i.title} ${i.source_name} ${i.category} ${i.currencies.join(" ")}`}
                  cols={[
                    { key: "t", label: "Publication", render: (i: Json) => <div className="num text-xs">{fmtDateTime(i.published_ms)}<div className="text-fog-500">collecté {ago(i.collected_ms)}</div></div>, sort: (i: Json) => i.published_ms },
                    { key: "src", label: "Source", render: (i: Json) => <div className="text-xs">{i.source_name}<div className="text-fog-500">{i.tier}</div></div>, sort: (i: Json) => i.source_name },
                    { key: "title", label: "Titre", render: (i: Json) => <div><a className="text-sm text-fog-100 hover:text-aegis-300" href={i.url} target="_blank" rel="noreferrer noopener">{i.title}</a>{i.summary && <div className="mt-0.5 line-clamp-2 text-xs text-fog-500">{i.summary}</div>}</div> },
                    { key: "st", label: "Nature", render: (i: Json) => <Badge tone={i.statement === "rumor" ? "warn" : i.statement === "official_fact" ? "ok" : "muted"}>{stmt[i.statement] ?? i.statement}</Badge>, sort: (i: Json) => i.statement },
                    { key: "imp", label: "Importance", align: "right", render: (i: Json) => fmtPct(i.importance, 0), sort: (i: Json) => i.importance },
                    { key: "cur", label: "Devises", render: (i: Json) => i.currencies.join(" ") || "—" },
                  ]}
                  empty="Aucun article."
                />
              )}
              {tab === "calendar" && (
                (n.calendar ?? []).length === 0 ? <EmptyBox>Calendrier détaillé (valeurs réelles, révisions) : source Trading Economics, clé AEGIS_TRADINGECONOMICS_KEY requise. Le calendrier de base reste visible dans l'onglet « Calendrier de base ».</EmptyBox> : (
                  <SortTable
                    rows={n.calendar}
                    initial={["t", "asc"]}
                    filter={(e: Json) => `${e.event} ${e.country} ${e.currency}`}
                    cols={[
                      { key: "t", label: "Heure locale", render: (e: Json) => <span className="num text-xs">{fmtDateTime(e.ts_ms)}</span>, sort: (e: Json) => e.ts_ms },
                      { key: "utc", label: "UTC", render: (e: Json) => <span className="num text-xs">{new Date(e.ts_ms).toISOString().slice(11, 16)}</span> },
                      { key: "ev", label: "Événement", render: (e: Json) => e.event },
                      { key: "c", label: "Pays / devise", render: (e: Json) => `${e.country} · ${e.currency}` },
                      { key: "i", label: "Importance", render: (e: Json) => <Badge tone={e.importance >= 3 ? "bad" : e.importance === 2 ? "warn" : "muted"}>{e.importance}</Badge>, sort: (e: Json) => e.importance },
                      { key: "f", label: "Prévision", align: "right", render: (e: Json) => e.forecast ?? "—" },
                      { key: "p", label: "Précédent", align: "right", render: (e: Json) => e.previous ?? "—" },
                      { key: "a", label: "Réel", align: "right", render: (e: Json) => <b>{e.actual ?? "—"}</b> },
                      { key: "r", label: "Révisé", align: "right", render: (e: Json) => e.revised ?? "—" },
                    ]}
                  />
                )
              )}
              {tab === "reactions" && (
                <div className="space-y-4">
                  <Note>{n.disclaimer}</Note>
                  <Panel title="Synthèse par catégorie et instrument">
                    <SortTable
                      rows={n.reaction_summary ?? []}
                      initial={["n", "desc"]}
                      cols={[
                        { key: "c", label: "Catégorie", render: (r: Json) => r.category, sort: (r: Json) => r.category },
                        { key: "s", label: "Instrument", render: (r: Json) => r.symbol, sort: (r: Json) => r.symbol },
                        { key: "n", label: "Événements", align: "right", render: (r: Json) => r.events, sort: (r: Json) => r.events },
                        { key: "m1", label: "|Mouvement| 1 min", align: "right", render: (r: Json) => `${fmtNum(r.mean_abs_move_60s, 1)} pts`, sort: (r: Json) => r.mean_abs_move_60s },
                        { key: "m5", label: "|Mouvement| 5 min", align: "right", render: (r: Json) => `${fmtNum(r.mean_abs_move_300s, 1)} pts`, sort: (r: Json) => r.mean_abs_move_300s },
                        { key: "sp", label: "Spread après/avant", align: "right", render: (r: Json) => `×${fmtNum(r.mean_spread_ratio, 2)}`, sort: (r: Json) => r.mean_spread_ratio },
                        { key: "ac", label: "Activité après/avant", align: "right", render: (r: Json) => `×${fmtNum(r.mean_activity_ratio, 2)}`, sort: (r: Json) => r.mean_activity_ratio },
                      ]}
                      empty="Aucune réaction mesurée : il faut des ticks archivés autour d'événements importants."
                    />
                  </Panel>
                  <Panel title="Détail par événement">
                    <SortTable
                      rows={n.reactions ?? []}
                      initial={["t", "desc"]}
                      cols={[
                        { key: "t", label: "Publication", render: (r: Json) => <span className="num text-xs">{fmtDateTime(r.published_ms)}</span>, sort: (r: Json) => r.published_ms },
                        { key: "s", label: "Instrument", render: (r: Json) => r.symbol },
                        { key: "e", label: "Événement", render: (r: Json) => <span className="text-xs">{r.title}</span> },
                        ...[1, 5, 30, 60, 300, 900].map((h) => ({ key: `h${h}`, label: h < 60 ? `${h} s` : `${h / 60} min`, align: "right" as const, render: (r: Json) => { const m = (r.moves ?? []).find((x: Json) => x[0] === h)?.[1]; return m == null ? "—" : <span className={m > 0 ? "text-up-400" : m < 0 ? "text-down-400" : ""}>{fmtNum(m, 1)}</span>; } })),
                        { key: "sp", label: "Spread", align: "right", render: (r: Json) => `×${fmtNum(r.spread_ratio, 2)}` },
                      ]}
                    />
                  </Panel>
                </div>
              )}
              {tab === "sources" && (
                <SortTable
                  rows={n.connectors ?? []}
                  initial={["state", "asc"]}
                  cols={[
                    { key: "name", label: "Source", render: (c: Json) => <div>{c.name}<div className="text-xs text-fog-500">{c.tier} · {c.kind}</div></div>, sort: (c: Json) => c.name },
                    { key: "state", label: "État", render: (c: Json) => <Badge tone={stateTone(c.state)}>{stateLabel[c.state] ?? c.state}</Badge>, sort: (c: Json) => c.state },
                    { key: "ok", label: "Dernière réponse", render: (c: Json) => <span className="text-xs">{c.last_ok_ms ? ago(c.last_ok_ms) : "jamais"}</span>, sort: (c: Json) => c.last_ok_ms ?? 0 },
                    { key: "items", label: "Articles (dernier / nouveaux / refusés)", align: "right", render: (c: Json) => `${c.items_last} / ${c.new_last} / ${c.rejected_last}` },
                    { key: "lat", label: "Latence", align: "right", render: (c: Json) => (c.latency_ms != null ? `${c.latency_ms} ms` : "—"), sort: (c: Json) => c.latency_ms },
                    { key: "next", label: "Prochaine requête", render: (c: Json) => <span className="num text-xs">{c.enabled ? fmtTime(c.next_due_ms) : "—"}</span> },
                    { key: "err", label: "Erreur / configuration", render: (c: Json) => <span className="text-xs text-fog-400">{c.last_error ?? ""}{c.key_env && c.state === "configuration_required" ? ` (définir ${c.key_env} dans l'environnement du moteur)` : ""}</span> },
                  ]}
                />
              )}
            </div>
          );
        }}
      </Loaded>
    </>
  );
}
