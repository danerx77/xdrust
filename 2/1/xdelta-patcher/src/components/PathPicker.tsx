import { useEffect, useState, type DragEvent, type ReactNode } from "react";
import { FileText, FolderOpen, X } from "lucide-react";
import { bridge } from "@/lib/bridge";
import { baseName } from "@/lib/format";
import { cn } from "@/utils/cn";
import { Button } from "./ui";

interface Props {
  label: string;
  hint: string;
  /** `any` (1.9.0) = folder LUB pojedynczy plik: dwa przyciski („Folder…” i „Plik…”), upuszczenie jednego i drugiego. */
  kind: "folder" | "patch" | "file" | "any";
  value: string;
  onChange: (path: string) => void;
  dialogTitle: string;
  icon: ReactNode;
  disabled?: boolean;
  createOk?: boolean;
}

/** Pole wyboru ścieżki: przeciągnij i upuść, przycisk „Wybierz…” albo wpisanie/wklejenie ręcznie. */
export function PathPicker({ label, hint, kind, value, onChange, dialogTitle, icon, disabled, createOk }: Props) {
  const [over, setOver] = useState(false);
  const [err, setErr] = useState("");
  const [draft, setDraft] = useState(value);

  useEffect(() => setDraft(value), [value]);

  const commit = (p: string) => {
    setErr("");
    onChange(p);
  };

  const browse = async (as?: "folder" | "file") => {
    try {
      const k = kind === "any" ? (as ?? "folder") : kind;
      const p =
        k === "folder"
          ? await bridge.pickFolder(dialogTitle, value || undefined, createOk)
          : k === "file"
            ? await bridge.pickFile(dialogTitle, value || undefined)
            : await bridge.pickPatch(value || undefined);
      if (p) commit(p);
    } catch (e) {
      setErr((e as Error).message);
    }
  };

  const onDrop = async (e: DragEvent) => {
    e.preventDefault();
    setOver(false);
    if (disabled) return;
    const f = e.dataTransfer.files?.[0];
    if (!f) return;
    const p = bridge.getPathForFile(f);
    if (!p) return setErr("Nie udało się odczytać ścieżki upuszczonego elementu.");
    try {
      const st = await bridge.stat(p);
      if (kind === "folder" && !st.isDir) return setErr("Upuszczono plik – przeciągnij tutaj FOLDER.");
      if (kind === "patch" && !st.isFile) return setErr("Upuszczono folder – przeciągnij tutaj plik patcha (.xdp lub .exe).");
      if (kind === "file" && !st.isFile) return setErr("Upuszczono folder – przeciągnij tutaj pojedynczy PLIK.");
      commit(p);
    } catch (er) {
      setErr((er as Error).message);
    }
  };

  return (
    <div
      onDragOver={(e) => {
        e.preventDefault();
        if (!disabled) setOver(true);
      }}
      onDragLeave={() => setOver(false)}
      onDrop={onDrop}
      className={cn(
        "rounded-xl border-2 border-dashed p-3.5 transition",
        over ? "border-cyan-400 bg-cyan-400/10" : value ? "border-white/15 bg-black/20" : "border-white/15 bg-white/[0.02] hover:border-violet-400/50",
        disabled && "opacity-60"
      )}
    >
      <div className="flex items-center gap-3">
        <div
          className={cn(
            "flex h-11 w-11 shrink-0 items-center justify-center rounded-xl",
            value ? "bg-gradient-to-br from-violet-500/30 to-cyan-500/30 text-cyan-200" : "bg-white/[0.06] text-slate-400"
          )}
        >
          {icon}
        </div>
        <div className="min-w-0 flex-1">
          <div className="text-sm font-medium text-slate-100">{label}</div>
          <div className="truncate text-xs text-slate-400">{value ? baseName(value) : hint}</div>
        </div>
        {kind === "any" ? (
          <div className="flex shrink-0 gap-1.5">
            <Button size="sm" variant="secondary" onClick={() => void browse("folder")} disabled={disabled}>
              <FolderOpen className="h-3.5 w-3.5" />
              Folder…
            </Button>
            <Button size="sm" variant="secondary" onClick={() => void browse("file")} disabled={disabled}>
              <FileText className="h-3.5 w-3.5" />
              Plik…
            </Button>
          </div>
        ) : (
          <Button size="sm" variant="secondary" onClick={() => void browse()} disabled={disabled}>
            <FolderOpen className="h-3.5 w-3.5" />
            Wybierz…
          </Button>
        )}
      </div>
      <div className="mt-3 flex items-center gap-2">
        <input
          value={draft}
          disabled={disabled}
          spellCheck={false}
          placeholder={kind === "any" ? "Upuść folder lub plik tutaj albo wklej ścieżkę…" : kind === "folder" ? "Upuść folder tutaj lub wklej ścieżkę…" : kind === "file" ? "Upuść plik tutaj lub wklej ścieżkę…" : "Upuść plik .xdp / .exe tutaj lub wklej ścieżkę…"}
          onChange={(e) => setDraft(e.target.value)}
          onBlur={() => draft !== value && commit(draft.trim())}
          onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
          className="h-9 min-w-0 flex-1 rounded-lg border border-white/10 bg-black/30 px-3 font-mono text-xs text-slate-200 outline-none placeholder:text-slate-600 focus:border-violet-400/60"
        />
        {value && !disabled && (
          <button
            onClick={() => commit("")}
            title="Wyczyść"
            className="flex h-9 w-9 items-center justify-center rounded-lg text-slate-400 hover:bg-white/10 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        )}
      </div>
      {err && <p className="mt-2 text-xs text-rose-300">{err}</p>}
    </div>
  );
}
