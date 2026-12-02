// Sortable, filterable table used by the AEGIS 3.0 pages. Values come from the engine.
import { ReactNode, useMemo, useState } from "react";
import { cx } from "./ui";

export interface Col<T> {
  key: string;
  label: ReactNode;
  render: (r: T) => ReactNode;
  /** Value used to sort (number or string). Without it the column is not sortable. */
  sort?: (r: T) => number | string | null | undefined;
  align?: "right" | "left";
  title?: string;
}

export function SortTable<T>({ rows, cols, initial, filter, empty = "Aucune donnée pour l'instant.", max = 500, rowKey }: {
  rows: T[];
  cols: Col<T>[];
  initial?: [string, "asc" | "desc"];
  /** Text used by the filter box; without it there is no filter box. */
  filter?: (r: T) => string;
  empty?: ReactNode;
  max?: number;
  rowKey?: (r: T, i: number) => string | number;
}) {
  const [sortKey, setSortKey] = useState(initial?.[0] ?? "");
  const [dir, setDir] = useState<"asc" | "desc">(initial?.[1] ?? "desc");
  const [q, setQ] = useState("");
  const shown = useMemo(() => {
    let r = rows;
    if (filter && q.trim()) {
      const needle = q.trim().toLowerCase();
      r = r.filter((x) => filter(x).toLowerCase().includes(needle));
    }
    const c = cols.find((c) => c.key === sortKey);
    if (c?.sort) {
      const f = c.sort;
      r = [...r].sort((a, b) => {
        const x = f(a), y = f(b);
        if (x === y) return 0;
        if (x === null || x === undefined) return 1;
        if (y === null || y === undefined) return -1;
        return (x < y ? -1 : 1) * (dir === "asc" ? 1 : -1);
      });
    }
    return r;
  }, [rows, cols, sortKey, dir, q, filter]);
  const click = (k: string) => {
    if (k === sortKey) setDir(dir === "asc" ? "desc" : "asc");
    else { setSortKey(k); setDir("desc"); }
  };
  return (
    <div>
      {filter && (
        <div className="mb-2 flex items-center gap-2">
          <input className="w-64" placeholder="Filtrer…" value={q} onChange={(e) => setQ(e.target.value)} aria-label="filtrer le tableau" />
          <span className="text-xs text-fog-500 num">{shown.length} / {rows.length}</span>
        </div>
      )}
      <div className="max-h-[560px] overflow-auto rounded-lg border border-ink-700">
        <table>
          <thead>
            <tr>
              {cols.map((c) => (
                <th key={c.key} title={c.title} className={cx(c.align === "right" && "text-right", c.sort && "cursor-pointer select-none hover:text-fog-100")} onClick={() => c.sort && click(c.key)} aria-sort={sortKey === c.key ? (dir === "asc" ? "ascending" : "descending") : undefined}>
                  {c.label}
                  {sortKey === c.key && <span className="ml-1 text-aegis-300">{dir === "asc" ? "▲" : "▼"}</span>}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {shown.length === 0 && (
              <tr><td colSpan={cols.length} className="py-8 text-center text-sm text-fog-500">{empty}</td></tr>
            )}
            {shown.slice(0, max).map((r, i) => (
              <tr key={rowKey ? rowKey(r, i) : i}>
                {cols.map((c) => <td key={c.key} className={cx(c.align === "right" && "text-right num")}>{c.render(r)}</td>)}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {shown.length > max && <div className="mt-1 text-xs text-fog-500">{max} premières lignes affichées sur {shown.length}.</div>}
    </div>
  );
}
