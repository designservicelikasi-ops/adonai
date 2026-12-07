import { useState } from "react";
import { Json } from "../api";
import { Badge, Button, Panel, cx } from "../components/ui";
import { EmptyBox, Grid, Note, PageHeader, StatCard, Tabs, useCommand } from "../components/kit";
import { ago, fmtDateTime, fmtTime } from "../format";

export default function Notifications({ s, refresh }: { s: Json; refresh: () => void }) {
  const { run, busy } = useCommand(refresh);
  const [tab, setTab] = useState<"alerts" | "warnings">("alerts");
  const [source, setSource] = useState("");
  if (!s) return <PageHeader title="Notifications" subtitle="Connexion au moteur…" />;
  const alerts: Json[] = s.alerts ?? [];
  const warnings: Json[] = (s.logs ?? []).filter((l: Json) => l.level === "warn" || l.level === "error");
  const list = tab === "alerts" ? alerts : warnings;
  const sources = [...new Set(list.map((x) => x.source))].sort();
  const shown = source ? list.filter((x) => x.source === source) : list;
  const critical = alerts.filter((a) => a.level === "critical").length;
  return (
    <div>
      <PageHeader
        title="Notifications"
        subtitle="Alertes émises par le moteur (déconnexion, stop manquant, autorisation terminée, sauvegarde, base de données…) et avertissements du journal. Rien ici n'est généré par l'interface."
        right={<Button disabled={busy} onClick={() => run("test_notification")} title="Émet une alerte d'avertissement et l'envoie aux canaux configurés">Envoyer une notification de test</Button>}
      />
      <Grid cols={3}>
        <StatCard label="Alertes critiques" value={critical} tone={critical ? "text-down-400" : "text-up-400"} sub={critical ? "à examiner" : "aucune"} accent={critical > 0} />
        <StatCard label="Alertes" value={alerts.length} sub={alerts[0] ? `dernière ${ago(alerts[0].ts_ms, s.now_ms)}` : "aucune depuis le démarrage"} />
        <StatCard label="Avertissements récents" value={warnings.length} sub="dans le journal en mémoire" />
      </Grid>
      <div className="mt-4 flex flex-wrap items-center justify-between gap-3">
        <Tabs value={tab} onChange={(t) => { setTab(t); setSource(""); }} items={[["alerts", `Alertes (${alerts.length})`], ["warnings", `Avertissements (${warnings.length})`]]} />
        {sources.length > 1 && (
          <select value={source} onChange={(e) => setSource(e.target.value)} aria-label="source" className="mb-4">
            <option value="">toutes les sources</option>
            {sources.map((x) => <option key={x} value={x}>{x}</option>)}
          </select>
        )}
      </div>
      <Panel pad={false}>
        {shown.length === 0 ? <EmptyBox>{tab === "alerts" ? "Aucune alerte depuis le démarrage du moteur." : "Aucun avertissement."}</EmptyBox> : (
          <div className="max-h-[560px] overflow-y-auto">
            <table>
              <thead><tr><th>Heure</th><th>Niveau</th><th>Source</th><th>Message</th></tr></thead>
              <tbody>
                {shown.map((a: Json, i: number) => (
                  <tr key={i}>
                    <td className="num whitespace-nowrap text-xs">{tab === "alerts" ? fmtDateTime(a.ts_ms) : fmtTime(a.ts_ms)}</td>
                    <td><Badge tone={a.level === "critical" || a.level === "error" ? "bad" : "warn"}>{a.level}</Badge></td>
                    <td className="font-mono text-xs">{a.source}</td>
                    <td className={cx("text-sm", (a.level === "critical" || a.level === "error") && "text-down-400")}>{a.text}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Panel>
      <TelegramBot t={s?.telegram} />
      <div className="mt-4">
        <Note>Envoi externe (configuration du serveur, section <span className="font-mono">[ops]</span>) : webhook JSON en https (<span className="font-mono">alert_webhook_url</span>) et/ou Telegram (<span className="font-mono">telegram_chat_id</span> ; le jeton du bot se met dans la variable d'environnement <span className="font-mono">AEGIS_TELEGRAM_TOKEN</span>, jamais dans un fichier). Le bouton ci-dessus indique ce qui a été envoyé. Le moteur garde les 100 dernières alertes en mémoire.</Note>
      </div>
    </div>
  );
}

/** Read-only Telegram bot run by the engine (`[telegram]` in the server configuration). */
function TelegramBot({ t }: { t: Json }) {
  const state = !t ? "inconnu" : !t.enabled ? "désactivé" : t.running ? "en marche" : "arrêté";
  return (
    <Panel title="Bot Telegram (lecture seule)" className="mt-4"
      right={<Badge tone={!t ? "muted" : t.running && !t.last_error ? "ok" : t.enabled ? "warn" : "muted"} dot>{state}</Badge>}>
      {!t ? (
        <EmptyBox>État du bot non fourni par ce moteur (moteur intégré au bureau ou version antérieure).</EmptyBox>
      ) : (
        <>
          <Grid cols={4}>
            <StatCard label="Bot" value={t.bot_username ? `@${t.bot_username}` : "—"} sub={`${t.allowed_users} utilisateur(s) autorisé(s)`} />
            <StatCard label="Commandes servies" value={t.commands_answered} sub={t.last_command_ms ? `dernière ${ago(t.last_command_ms)}` : "aucune"} />
            <StatCard label="Accès refusés" value={t.refused} sub="identifiants non autorisés" tone={t.refused ? "text-warn-400" : undefined} />
            <StatCard label="Notifications" value={t.notifications_sent} sub={`${t.notifications_dropped} retenues (fréquence / doublons)`} />
          </Grid>
          {t.last_error && <div className="mt-3"><Note tone="warn">Dernière erreur : {t.last_error}</Note></div>}
          <p className="mt-3 text-xs text-fog-400">
            Commandes : /status, /connection, /results, /positions, /history, /performance, /risk, /help. Événements notifiés : {(t.notify ?? []).join(", ") || "aucun"}.
            Le bot ne peut ni passer d'ordre, ni modifier une limite, ni activer le mode réel. Réglages : section <span className="font-mono">[telegram]</span> du fichier de configuration du moteur (docs/TELEGRAM.md).
          </p>
        </>
      )}
    </Panel>
  );
}
