// EXIT INTELLIGENCE — what the tick exit engine decided for each open tick position.
import { Json } from "../../api";
import { Badge, Panel } from "../../components/ui";
import { Loaded, Note, PageHeader, useView } from "../../components/kit";
import { SortTable } from "../../components/table";
import { fmtNum, fmtPrice, fmtTime } from "../../format";

const tone = (a: string) => (a === "EMERGENCY_CLOSE" ? "bad" : a === "CLOSE" ? "warn" : a === "SECURE_PROFIT" ? "ok" : a === "HOLD" ? "muted" : "info");

export default function ExitIntel() {
  const q = useView("tick", 1500);
  return (
    <>
      <PageHeader title="Exit Intelligence" subtitle="Chaque position ouverte par une stratégie tick est réévaluée tick par tick : maintien, sécurisation du gain, clôture, clôture partielle, ajustement de la cible ou clôture d'urgence. Chaque action est justifiée." />
      <Loaded q={q}>
        {(t: Json) => (
          <div className="space-y-4">
            <Note tone={t.sl_mode === "virtual" ? "warn" : "muted"}>
              Mode du stop : {t.sl_mode === "virtual" ? "STOP VIRTUEL — le stop serré est géré ici ; le broker garde toujours un stop d'urgence plus large (jamais de position sans limite)." : "stop classique placé chez le broker."}
            </Note>
            <Panel title="Positions tick suivies">
              <SortTable
                rows={t.open ?? []}
                cols={[
                  { key: "t", label: "Ticket", render: (r: Json) => <span className="num">{r[0]}</span>, sort: (r: Json) => r[0] },
                  { key: "s", label: "Instrument", render: (r: Json) => r[1] },
                  { key: "st", label: "Stratégie", render: (r: Json) => r[2] },
                  { key: "mfe", label: "Meilleur gain", align: "right", render: (r: Json) => `${fmtNum(r[3], 1)} pts`, sort: (r: Json) => r[3] },
                  { key: "mae", label: "Pire perte", align: "right", render: (r: Json) => `${fmtNum(r[4], 1)} pts`, sort: (r: Json) => r[4] },
                ]}
                empty="Aucune position tick ouverte."
              />
            </Panel>
            <Panel title="Actions de sortie (hors HOLD)">
              <SortTable
                rows={t.exits ?? []}
                initial={["ts", "desc"]}
                filter={(r: Json) => `${r.action} ${r.reason} ${r.ticket}`}
                cols={[
                  { key: "ts", label: "Heure", render: (r: Json) => <span className="num">{fmtTime(r.ts_ms)}</span>, sort: (r: Json) => r.ts_ms },
                  { key: "t", label: "Ticket", render: (r: Json) => <span className="num">{r.ticket}</span>, sort: (r: Json) => r.ticket },
                  { key: "a", label: "Action", render: (r: Json) => <Badge tone={tone(r.action)}>{String(r.action).replace("_", " ")}</Badge>, sort: (r: Json) => r.action },
                  { key: "g", label: "Gain", align: "right", render: (r: Json) => `${fmtNum(r.gain_points, 1)} pts`, sort: (r: Json) => r.gain_points },
                  { key: "n", label: "Net", align: "right", render: (r: Json) => `${fmtNum(r.net_points, 1)} pts`, sort: (r: Json) => r.net_points },
                  { key: "l", label: "Nouveau niveau", align: "right", render: (r: Json) => fmtPrice(r.new_level) },
                  { key: "r", label: "Justification", render: (r: Json) => <span className="text-xs text-fog-400">{r.reason}</span> },
                ]}
                empty="Aucune action de sortie pour l'instant."
              />
            </Panel>
          </div>
        )}
      </Loaded>
    </>
  );
}
