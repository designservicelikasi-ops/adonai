import { useState } from "react";
import { api, Json } from "../api";
import { Badge, Button, KV, Panel } from "../components/ui";
import { EmptyBox, Grid, Note, PageHeader, StatCard, useView } from "../components/kit";
import { ago, fmtDateTime, fmtNum, fmtTime } from "../format";

function Q({ q, unit, digits = 1 }: { q: Json; unit: string; digits?: number }) {
  if (!q || !q.count) return <span className="text-fog-500">pas de mesure</span>;
  return <span className="num">{fmtNum(q.p50, digits)} / {fmtNum(q.p95, digits)} / {fmtNum(q.max, digits)} {unit} <span className="text-fog-500">({q.count})</span></span>;
}

/** Exports the connector's inputs as a MetaTrader settings file (.set). Under Wine (MT5 on
 *  macOS / Linux) the shared key cannot be pasted in the EA's dialog: loading this file works. */
function PresetExport({ listening }: { listening: string }) {
  const [host, setHost] = useState("");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ ok: boolean; text: string } | null>(null);
  const everyInterface = listening.startsWith("0.0.0.0") || listening.startsWith("[::]");
  const save = async () => {
    setBusy(true);
    setResult(null);
    try {
      const path = await api.connectorPresetSave(host);
      setResult({ ok: true, text: path });
    } catch (e) {
      setResult({ ok: false, text: String((e as Error).message ?? e) });
    } finally {
      setBusy(false);
    }
  };
  return (
    <Panel title="Réglages du connecteur MT5" className="mt-4">
      <p className="text-xs text-fog-400">
        Fichier <span className="font-mono">.set</span> avec l'adresse, le port, la clé partagée, le numéro magique et les instruments du moteur.
        Dans MT5 : attacher <span className="font-mono">AegisConnector</span> au graphique, onglet <em>Paramètres</em>, bouton <em>Charger</em>, choisir ce fichier, puis <em>OK</em>.
        Indispensable sous Wine (MT5 sur Mac), où la clé ne se colle pas. Le fichier contient la clé : ne le partagez pas.
      </p>
      <div className="mt-3 flex flex-wrap items-end gap-3">
        <label className="text-xs text-fog-400">
          Adresse du moteur vue par MT5 {everyInterface ? "(nécessaire : le moteur écoute sur toutes les interfaces)" : "(facultatif)"}
          <input className="mt-1 w-64 num" value={host} onChange={(e) => setHost(e.target.value)} placeholder={everyInterface ? "192.168.1.20" : (listening.split(":")[0] || "127.0.0.1")} />
        </label>
        <Button kind="primary" disabled={busy} onClick={save}>{busy ? "Export…" : "Exporter les réglages MT5 (.set)"}</Button>
      </div>
      {result && (
        <div className="mt-3">
          <Note tone={result.ok ? "gold" : "warn"}>
            {result.ok ? <>Fichier enregistré : <span className="font-mono">{result.text}</span>. Copiez-le dans le dossier <span className="font-mono">MQL5/Presets</span> de MT5 (Fichier → Ouvrir le dossier des données) pour le voir directement dans <em>Charger</em>.</> : <>Export impossible : {result.text}</>}
          </Note>
        </div>
      )}
    </Panel>
  );
}

export default function Mt5({ s }: { s: Json }) {
  const gd = useView("guardian", 3000);
  if (!s) return <PageHeader title="Terminal MT5" subtitle="Connexion au moteur…" />;
  const c = s.connection;
  const b = s.bridge ?? {};
  const sim = c?.terminal === "simulator";
  const ex = gd.data?.execution;
  const silence = c ? Math.max(0, (s.now_ms ?? Date.now()) - c.last_rx_ms) : null;
  return (
    <div>
      <PageHeader
        title="Terminal MT5"
        subtitle="Liaison avec le connecteur MQL5 : session authentifiée (HMAC, anti-rejeu), trames échangées, qualité d'exécution mesurée par le moteur."
        right={c ? <Badge tone={sim ? "warn" : "ok"} dot>{sim ? "SIMULATEUR (test)" : "MT5 connecté"}</Badge> : <Badge tone="bad">déconnecté</Badge>}
      />
      {sim && <div className="mb-4"><Note tone="warn">Terminal de test : le simulateur applique les règles du connecteur mais n'est pas un broker. Aucune mesure ci-dessous ne vaut pour un vrai compte.</Note></div>}
      <Grid cols={4}>
        <StatCard label="Compte" value={c ? `#${c.login}` : "—"} sub={c ? `${c.server} · ${String(c.trade_mode).toUpperCase()}` : "aucun terminal connecté"} accent={!!c} />
        <StatCard label="Dernière trame reçue" value={silence == null ? "—" : `${fmtNum(silence / 1000, 1)} s`} sub={c ? `connecté ${ago(c.connected_ms, s.now_ms)}` : ""} tone={silence != null && silence > 5000 ? "text-down-400" : undefined} />
        <StatCard label="Trames" value={c ? `${c.frames_in} / ${c.frames_out}` : "—"} sub="reçues / envoyées" />
        <StatCard label="Ordres rejetés" value={ex ? ex.rejected : "—"} sub={ex && ex.broker_time_missing ? `${ex.broker_time_missing} sans temps broker` : "réponses du broker"} tone={ex?.rejected ? "text-warn-400" : undefined} />
      </Grid>

      <div className="mt-4 grid gap-4 xl:grid-cols-2">
        <Panel title="Session">
          {c ? (
            <KV rows={[
              ["Terminal", sim ? "simulateur AEGIS" : "MetaTrader 5"],
              ["Version du connecteur", c.build || "—"],
              ["Adresse du terminal", c.peer],
              ["Connecté depuis", fmtDateTime(c.connected_ms)],
              ["Mode de marge", s.account?.margin_mode ?? "inconnu"],
              ["Trading autorisé par le terminal", s.account ? (s.account.trade_allowed ? "oui" : "non") : "—"],
            ]} />
          ) : <EmptyBox>Aucun terminal connecté. Lancez le connecteur AEGIS dans MetaTrader 5 (voir docs/MT5_CONNECTOR.md).</EmptyBox>}
        </Panel>
        <Panel title="Pont (bridge)">
          <KV rows={[
            ["Écoute", <span className="font-mono">{b.listening || "—"}</span>],
            ["Connexions acceptées", b.connections_accepted ?? 0],
            ["Poignées de main refusées", b.handshakes_refused ?? 0],
            ["Violations de protocole", b.protocol_violations ?? 0],
            ["Dernier refus", b.last_refusal || "—"],
            ["Dernière déconnexion", b.last_disconnect || "—"],
          ]} />
          <p className="mt-3 text-xs text-fog-400">La liaison est authentifiée mais non chiffrée : gardez-la sur la boucle locale ou dans un tunnel (WireGuard, SSH).</p>
        </Panel>
      </div>

      <Panel title="Liaison AEGIS ↔ MT5 (aller-retour local mesuré)" className="mt-4">
        {!c ? <EmptyBox>Déconnecté : aucune mesure. Les nouvelles entrées sont bloquées tant que le terminal n'est pas reconnecté et que les données ne sont pas fraîches.</EmptyBox> : !c.link?.supported ? (
          <EmptyBox>
            Non mesuré : le connecteur ne répond pas aux sondes de liaison (version antérieure à 1.32{c.link?.unanswered_before_support ? `, ${c.link.unanswered_before_support} sondes sans réponse` : ""}). Installez le connecteur 1.32 pour obtenir la mesure.
          </EmptyBox>
        ) : (
          <>
            <KV rows={[
              ["Dernier aller-retour", `${fmtNum(c.link.last_ms, 2)} ms`],
              ["Moyenne / médiane / 95 % / max", `${fmtNum(c.link.avg_ms, 2)} / ${fmtNum(c.link.p50_ms, 2)} / ${fmtNum(c.link.p95_ms, 2)} / ${fmtNum(c.link.max_ms, 2)} ms`],
              ["Mesures (120 dernières)", `${c.link.samples} — ${c.link.answered} réponses, ${c.link.lost} perdues`],
              ["Dernière réponse", c.link.last_answer_ms ? ago(c.link.last_answer_ms, s.now_ms) : "—"],
            ]} />
            <p className="mt-3 text-xs text-fog-400">
              Sonde envoyée toutes les 5 s par le moteur, renvoyée par le connecteur dès sa lecture : elle inclut la période de lecture du connecteur (InpTimerMs), le réseau local et les vérifications HMAC.
              Elle ne mesure ni le broker ni le marché : le délai d'exécution d'un ordre est dans « Qualité d'exécution » ci-dessous.
            </p>
          </>
        )}
      </Panel>

      <PresetExport listening={String(b.listening ?? "")} />

      <Panel title="Qualité d'exécution (médiane / 95 % / max)" className="mt-4">
        {!ex ? <EmptyBox>Chargement…</EmptyBox> : (
          <>
            <KV rows={[
              ["Temps interne du moteur", <Q q={ex.internal_us} unit="µs" digits={0} />],
              ["Aller-retour complet", <Q q={ex.roundtrip_ms} unit="ms" digits={0} />],
              ["Temps broker", <Q q={ex.broker_ms} unit="ms" />],
              ["Réseau + terminal", <Q q={ex.network_ms} unit="ms" />],
              ["Slippage", <Q q={ex.slippage_points} unit="points" />],
            ]} />
            {(ex.by_symbol ?? []).length > 0 && (
              <div className="mt-3 flex flex-wrap gap-2 text-xs">
                {ex.by_symbol.map((x: Json) => <Badge key={x.symbol} tone="muted">{x.symbol} : slippage médian {fmtNum(x.median_points, 1)} pts ({x.fills})</Badge>)}
              </div>
            )}
          </>
        )}
      </Panel>
      <Panel title="Dernières requêtes" className="mt-4" pad={false}>
        {(ex?.recent ?? []).length === 0 ? <EmptyBox>Aucun ordre envoyé depuis le démarrage.</EmptyBox> : (
          <div className="max-h-80 overflow-y-auto">
            <table>
              <thead><tr><th>Heure</th><th>Action</th><th>Instrument</th><th>Interne</th><th>Aller-retour</th><th>Broker</th><th>Réseau</th><th>Résultat</th></tr></thead>
              <tbody>
                {ex.recent.map((r: Json) => (
                  <tr key={r.cid}>
                    <td className="num text-xs">{fmtTime(r.sent_ms)}</td>
                    <td className="font-mono text-xs">{r.action}</td>
                    <td className="text-xs">{r.symbol}</td>
                    <td className="num text-xs">{r.internal_us == null ? "—" : `${r.internal_us} µs`}</td>
                    <td className="num text-xs">{r.roundtrip_ms == null ? "—" : `${r.roundtrip_ms} ms`}</td>
                    <td className="num text-xs">{r.broker_ms == null ? "—" : `${fmtNum(r.broker_ms, 1)} ms`}</td>
                    <td className="num text-xs">{r.network_ms == null ? "—" : `${fmtNum(r.network_ms, 1)} ms`}</td>
                    <td>{r.ok == null ? <Badge>en attente</Badge> : r.ok ? <Badge tone="ok">ok</Badge> : <Badge tone="bad">refusé</Badge>}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Panel>
    </div>
  );
}
