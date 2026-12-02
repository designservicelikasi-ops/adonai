// TICK BACKTEST — replay of the archived ticks through the live code, with costs,
// latency, walk-forward folds and stress test. Research results, never a promise.
import { useState } from "react";
import { Json } from "../../api";
import { Badge, Button, Panel } from "../../components/ui";
import { EmptyBox, Grid, Note, PageHeader, StatCard, useCommand, useView } from "../../components/kit";
import { TimeChart } from "../../components/Chart";
import { SortTable } from "../../components/table";
import { fmtDateTime, fmtNum, fmtPct } from "../../format";
import { useSymbol } from "../../symbol";

function Metrics({ m, title }: { m: Json; title: string }) {
  return (
    <Panel title={title}>
      <div className="grid grid-cols-2 gap-x-6 gap-y-1 text-sm">
        {[
          ["Transactions", m?.trades], ["Réussite", fmtPct(m?.win_rate, 1)], ["Profit brut", fmtNum(m?.gross_profit, 2)], ["Profit net", fmtNum(m?.net_profit, 2)],
          ["Profit factor", fmtNum(m?.profit_factor, 2)], ["Espérance / transaction", fmtNum(m?.expectancy, 3)], ["Gain moyen", fmtNum(m?.avg_win, 3)], ["Perte moyenne", fmtNum(m?.avg_loss, 3)],
          ["Drawdown max", fmtNum(m?.max_drawdown, 2)], ["Durée moyenne", `${fmtNum((m?.avg_hold_ms ?? 0) / 1000, 1)} s`], ["Coûts", fmtNum(m?.costs, 2)], ["Décisions / WAIT", `${m?.decisions ?? 0} / ${m?.waits ?? 0}`],
        ].map(([k, v]) => <div key={String(k)} className="flex justify-between border-b border-ink-750 py-0.5"><span className="text-fog-400">{k}</span><span className="num">{v ?? "—"}</span></div>)}
      </div>
    </Panel>
  );
}

export default function TickBacktest({ refresh }: { refresh: () => void }) {
  const q = useView("tick", 4000);
  const { symbol } = useSymbol();
  const cmd = useCommand(() => { refresh(); q.refresh(); });
  const [origin, setOrigin] = useState("broker");
  const [latency, setLatency] = useState(150);
  const [folds, setFolds] = useState(5);
  const [volume, setVolume] = useState(0.01);
  const [learn, setLearn] = useState(false);
  const [days, setDays] = useState(0);
  const bt: Json = q.data?.last_backtest;
  const run = () => {
    const now = Date.now();
    cmd.run("run_tick_backtest", { symbol, from_ms: days ? now - days * 86400000 : 0, to_ms: 0, strategies: [], volume, latency_ms: latency, folds, learn, data_origin: origin });
  };
  const v: Json = bt?.validation;
  return (
    <>
      <PageHeader title="Backtest tick" subtitle="Rejoue les ticks archivés, dans l'ordre, à travers le code réel (caractéristiques, stratégies, fusion, sortie) avec bid/ask, spread variable, commission, glissement et latence. Hors échantillon = 30 % les plus récents ; validation par périodes successives et test de coûts aggravés." />
      <Panel title="Paramètres">
        <div className="flex flex-wrap items-end gap-3 text-sm">
          <label className="flex flex-col gap-1">Instrument<input value={symbol} readOnly className="w-32" /></label>
          <label className="flex flex-col gap-1">Données<select value={origin} onChange={(e) => setOrigin(e.target.value)}><option value="broker">ticks réels du broker</option><option value="synthetic">simulateur (test seulement)</option></select></label>
          <label className="flex flex-col gap-1">Période<select value={days} onChange={(e) => setDays(Number(e.target.value))}>{[[0, "toute l'archive"], [1, "1 jour"], [7, "7 jours"], [30, "30 jours"]].map(([d, l]) => <option key={d} value={d}>{l}</option>)}</select></label>
          <label className="flex flex-col gap-1">Volume (lots)<input type="number" step="0.01" min="0.01" value={volume} onChange={(e) => setVolume(Number(e.target.value))} className="w-24" /></label>
          <label className="flex flex-col gap-1">Latence (ms)<input type="number" min="0" value={latency} onChange={(e) => setLatency(Number(e.target.value))} className="w-24" /></label>
          <label className="flex flex-col gap-1">Périodes<input type="number" min="2" max="20" value={folds} onChange={(e) => setFolds(Number(e.target.value))} className="w-20" /></label>
          <label className="flex items-center gap-2 pb-2"><input type="checkbox" checked={learn} onChange={(e) => setLearn(e.target.checked)} /> apprendre des transactions</label>
          <Button kind="primary" onClick={run} disabled={!symbol || cmd.busy}>{cmd.busy ? "Calcul…" : "Lancer"}</Button>
        </div>
        <p className="mt-2 text-xs text-fog-500">Commission et glissement : ceux du Risk Guardian. Un résultat hors échantillon d'au moins 30 transactions devient la preuve utilisée par le risque pour cette stratégie.</p>
      </Panel>
      {!bt ? <div className="mt-4"><EmptyBox>Aucun backtest tick dans cette session.</EmptyBox></div> : (
        <div className="mt-4 space-y-4">
          <Note tone="warn">{bt.warning}</Note>
          <Grid cols={5}>
            <StatCard label="Verdict" value={<Badge tone={String(v?.verdict).startsWith("VALIDÉ") ? "ok" : String(v?.verdict).startsWith("REJETÉ") ? "bad" : "warn"}>{String(v?.verdict ?? "—").split(":")[0]}</Badge>} sub={v?.verdict} accent />
            <StatCard label="Ticks rejoués" value={fmtNum(bt.ticks, 0)} sub={`${fmtDateTime(bt.from_ms)} → ${fmtDateTime(bt.to_ms)}`} />
            <StatCard label="Net hors échantillon" value={fmtNum(v?.out_of_sample?.net_profit, 2)} tone={(v?.out_of_sample?.net_profit ?? 0) > 0 ? "text-up-400" : "text-down-400"} sub={`${v?.out_of_sample?.trades ?? 0} transactions`} />
            <StatCard label="Coûts aggravés (HE)" value={fmtNum(v?.stressed_oos_expectancy, 3)} sub="espérance par transaction" />
            <StatCard label="Périodes positives" value={fmtPct(v?.positive_folds, 0)} sub={`écart-type ${fmtNum(v?.fold_expectancy_std, 3)}`} />
          </Grid>
          {bt.equity?.length > 1 && <Panel title="Courbe de résultat (toute la période)"><TimeChart points={bt.equity.map((e: number[]) => ({ t: Math.floor(e[0] / 1000), v: e[1] }))} height={200} priceDigits={2} /></Panel>}
          <div className="grid gap-4 lg:grid-cols-3">
            <Metrics m={bt.metrics} title="Toute la période" />
            <Metrics m={v?.in_sample} title="Dans l'échantillon (70 %)" />
            <Metrics m={v?.out_of_sample} title="Hors échantillon (30 %)" />
          </div>
          <Panel title="Par stratégie">
            <SortTable
              rows={Object.entries(bt.by_strategy ?? {})}
              initial={["n", "desc"]}
              cols={[
                { key: "s", label: "Stratégie", render: (r: Json) => r[0], sort: (r: Json) => r[0] },
                { key: "n", label: "Transactions", align: "right", render: (r: Json) => r[1].trades, sort: (r: Json) => r[1].trades },
                { key: "w", label: "Réussite", align: "right", render: (r: Json) => fmtPct(r[1].win_rate, 1), sort: (r: Json) => r[1].win_rate },
                { key: "e", label: "Espérance", align: "right", render: (r: Json) => fmtNum(r[1].expectancy, 3), sort: (r: Json) => r[1].expectancy },
                { key: "net", label: "Net", align: "right", render: (r: Json) => <span className={r[1].net_profit > 0 ? "text-up-400" : "text-down-400"}>{fmtNum(r[1].net_profit, 2)}</span>, sort: (r: Json) => r[1].net_profit },
                { key: "dd", label: "Drawdown", align: "right", render: (r: Json) => fmtNum(r[1].max_drawdown, 2), sort: (r: Json) => r[1].max_drawdown },
              ]}
            />
          </Panel>
          <div className="grid gap-4 lg:grid-cols-2">
            <Panel title="Par heure (UTC)">
              <SortTable rows={Object.entries(bt.by_hour ?? {})} initial={["h", "asc"]} cols={[
                { key: "h", label: "Heure", render: (r: Json) => `${r[0]} h`, sort: (r: Json) => Number(r[0]) },
                { key: "n", label: "Transactions", align: "right", render: (r: Json) => r[1].trades, sort: (r: Json) => r[1].trades },
                { key: "net", label: "Net", align: "right", render: (r: Json) => fmtNum(r[1].net_profit, 2), sort: (r: Json) => r[1].net_profit },
              ]} />
            </Panel>
            <Panel title="Périodes successives (walk-forward)">
              <SortTable rows={(v?.folds ?? []).map((m: Json, i: number) => ({ i: i + 1, m }))} cols={[
                { key: "i", label: "Période", render: (r: Json) => r.i },
                { key: "n", label: "Transactions", align: "right", render: (r: Json) => r.m.trades },
                { key: "e", label: "Espérance", align: "right", render: (r: Json) => fmtNum(r.m.expectancy, 3) },
                { key: "net", label: "Net", align: "right", render: (r: Json) => <span className={r.m.net_profit > 0 ? "text-up-400" : "text-down-400"}>{fmtNum(r.m.net_profit, 2)}</span> },
              ]} />
            </Panel>
          </div>
          <Panel title="Sorties"><div className="flex flex-wrap gap-2">{Object.entries(bt.by_exit ?? {}).map(([k, n]) => <Badge key={k}>{k}: {String(n)}</Badge>)}</div></Panel>
        </div>
      )}
    </>
  );
}
