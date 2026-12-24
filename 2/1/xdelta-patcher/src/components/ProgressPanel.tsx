import { useEffect, useRef, useState } from "react";
import { ChevronDown, Square, Terminal } from "lucide-react";
import type { LogEvent, ProgressEvent } from "@/lib/types";
import { formatTime } from "@/lib/format";
import { cn } from "@/utils/cn";
import { Button, Card, ProgressBar } from "./ui";

export function ProgressPanel({
  progress,
  running,
  onCancel,
}: {
  progress: ProgressEvent | null;
  running: boolean;
  onCancel: () => void;
}) {
  if (!running) return null;
  const p = progress;
  return (
    <Card className="p-5">
      <div className="flex items-center justify-between gap-4">
        <div className="min-w-0">
          <div className="text-sm font-medium text-slate-100">{p?.label ?? "Przygotowanie…"}</div>
          {p?.file && <div className="mt-0.5 truncate font-mono text-xs text-slate-400">{p.file}</div>}
        </div>
        <div className="flex items-center gap-3">
          <span className="text-2xl font-semibold tabular-nums text-white">{Math.round((p?.overall ?? 0) * 100)}%</span>
          <Button size="sm" variant="danger" onClick={onCancel}>
            <Square className="h-3 w-3 fill-current" />
            Anuluj
          </Button>
        </div>
      </div>
      <ProgressBar value={p?.overall ?? 0} className="mt-4 h-2.5" />
      {p?.fileCount ? (
        <div className="mt-3 flex items-center gap-3 text-xs text-slate-400">
          <span className="tabular-nums">
            Plik {Math.min((p.fileIndex ?? 0) + 1, p.fileCount)} z {p.fileCount}
          </span>
          <ProgressBar value={p.fileFrac ?? 0} className="h-1 max-w-48 flex-1 opacity-70" />
        </div>
      ) : null}
    </Card>
  );
}

const colors: Record<LogEvent["level"], string> = {
  info: "text-slate-300",
  warn: "text-amber-300",
  error: "text-rose-300",
  success: "text-emerald-300",
};

export function LogPanel({ logs }: { logs: LogEvent[] }) {
  const [open, setOpen] = useState(true);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (open && ref.current) ref.current.scrollTop = ref.current.scrollHeight;
  }, [logs, open]);
  const errors = logs.filter((l) => l.level === "error").length;
  return (
    <Card>
      <button onClick={() => setOpen(!open)} className="flex w-full items-center justify-between px-5 py-3">
        <span className="flex items-center gap-2 text-sm font-semibold text-slate-100">
          <Terminal className="h-4 w-4 text-slate-400" />
          Dziennik zdarzeń
          <span className="rounded-md bg-white/10 px-1.5 text-[11px] font-normal text-slate-300">{logs.length}</span>
          {errors > 0 && <span className="rounded-md bg-rose-500/20 px-1.5 text-[11px] font-normal text-rose-300">{errors} błędów</span>}
        </span>
        <ChevronDown className={cn("h-4 w-4 text-slate-400 transition", open && "rotate-180")} />
      </button>
      {open && (
        <div ref={ref} className="max-h-52 overflow-auto border-t border-white/[0.07] bg-black/30 px-5 py-3 font-mono text-xs leading-relaxed">
          {logs.length === 0 ? (
            <div className="text-slate-600">Brak zdarzeń. Tutaj pojawi się szczegółowy przebieg operacji.</div>
          ) : (
            logs.map((l, i) => (
              <div key={i} className={cn("whitespace-pre-wrap break-all", colors[l.level])}>
                <span className="mr-2 text-slate-600">{formatTime(l.time)}</span>
                {l.message}
              </div>
            ))
          )}
        </div>
      )}
    </Card>
  );
}
