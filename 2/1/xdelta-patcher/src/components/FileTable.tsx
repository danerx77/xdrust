import { useMemo, useState, type ReactNode } from "react";
import { Search } from "lucide-react";
import { cn } from "@/utils/cn";
import { Badge, Button, type Tone } from "./ui";

export interface Column<T> {
  header: string;
  cell: (row: T) => ReactNode;
  className?: string;
}

export interface StatusOption {
  value: string;
  label: string;
  tone: Tone;
  count: number;
}

interface Props<T> {
  rows: T[];
  rowKey: (r: T) => string;
  searchOf: (r: T) => string;
  statusOf: (r: T) => string;
  statusOptions: StatusOption[];
  columns: Column<T>[];
  selectable?: {
    isChecked: (r: T) => boolean;
    set: (rows: T[], checked: boolean) => void;
  };
  emptyText?: string;
}

const PAGE = 250;

export function FileTable<T>({ rows, rowKey, searchOf, statusOf, statusOptions, columns, selectable, emptyText }: Props<T>) {
  const [q, setQ] = useState("");
  const [status, setStatus] = useState<string>("all");
  const [limit, setLimit] = useState(PAGE);

  const filtered = useMemo(() => {
    const needle = q.trim().toLowerCase();
    return rows.filter((r) => (status === "all" || statusOf(r) === status) && (!needle || searchOf(r).toLowerCase().includes(needle)));
  }, [rows, q, status, searchOf, statusOf]);

  const visible = filtered.slice(0, limit);
  const allChecked = selectable && filtered.length > 0 && filtered.every((r) => selectable.isChecked(r));

  return (
    <div>
      <div className="flex flex-wrap items-center gap-2 border-b border-white/[0.07] px-4 py-3">
        <div className="relative min-w-48 flex-1">
          <Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-slate-500" />
          <input
            value={q}
            onChange={(e) => {
              setQ(e.target.value);
              setLimit(PAGE);
            }}
            placeholder="Szukaj w ścieżkach…"
            className="h-9 w-full rounded-lg border border-white/10 bg-black/30 pl-9 pr-3 text-sm text-slate-100 outline-none placeholder:text-slate-600 focus:border-violet-400/60"
          />
        </div>
        <div className="flex flex-wrap gap-1.5">
          <button
            onClick={() => setStatus("all")}
            className={cn(
              "rounded-lg px-2.5 py-1.5 text-xs transition",
              status === "all" ? "bg-white/15 text-white" : "text-slate-400 hover:bg-white/[0.07]"
            )}
          >
            Wszystkie <span className="tabular-nums text-slate-400">{rows.length}</span>
          </button>
          {statusOptions
            .filter((s) => s.count > 0)
            .map((s) => (
              <button
                key={s.value}
                onClick={() => {
                  setStatus(status === s.value ? "all" : s.value);
                  setLimit(PAGE);
                }}
                className={cn("rounded-lg px-1 py-0.5 transition", status === s.value ? "bg-white/15" : "hover:bg-white/[0.07]")}
              >
                <Badge tone={s.tone}>
                  {s.label} <span className="tabular-nums">{s.count}</span>
                </Badge>
              </button>
            ))}
        </div>
      </div>

      <div className="max-h-[420px] overflow-auto">
        <table className="w-full min-w-[640px] text-left text-sm">
          <thead className="sticky top-0 z-10 bg-slate-900/95 text-[11px] uppercase tracking-wider text-slate-500 backdrop-blur">
            <tr>
              {selectable && (
                <th className="w-10 px-4 py-2">
                  <input
                    type="checkbox"
                    checked={!!allChecked}
                    onChange={(e) => selectable.set(filtered, e.target.checked)}
                    className="h-3.5 w-3.5 accent-violet-500"
                  />
                </th>
              )}
              {columns.map((c) => (
                <th key={c.header} className={cn("px-3 py-2 font-medium", c.className)}>
                  {c.header}
                </th>
              ))}
            </tr>
          </thead>
          <tbody className="divide-y divide-white/[0.05]">
            {visible.map((r) => (
              <tr key={rowKey(r)} className="hover:bg-white/[0.04]">
                {selectable && (
                  <td className="px-4 py-2">
                    <input
                      type="checkbox"
                      checked={selectable.isChecked(r)}
                      onChange={(e) => selectable.set([r], e.target.checked)}
                      className="h-3.5 w-3.5 accent-violet-500"
                    />
                  </td>
                )}
                {columns.map((c) => (
                  <td key={c.header} className={cn("px-3 py-2 align-top", c.className)}>
                    {c.cell(r)}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
        {filtered.length === 0 && <div className="px-4 py-10 text-center text-sm text-slate-500">{emptyText ?? "Brak pozycji do wyświetlenia."}</div>}
      </div>
      {filtered.length > visible.length && (
        <div className="flex items-center justify-between border-t border-white/[0.07] px-4 py-2 text-xs text-slate-400">
          <span>
            Wyświetlono {visible.length} z {filtered.length}
          </span>
          <Button size="sm" variant="ghost" onClick={() => setLimit(limit + 500)}>
            Pokaż więcej
          </Button>
        </div>
      )}
    </div>
  );
}
