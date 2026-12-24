import { useCallback, useEffect, useRef, useState } from "react";
import {
  ArrowRight,
  CheckCircle2,
  Download,
  Eraser,
  FileArchive,
  FileLock2,
  FolderInput,
  FolderOutput,
  FolderTree,
  Info,
  Package,
  PackageOpen,
  Play,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  TriangleAlert,
} from "lucide-react";
import { bridge } from "@/lib/bridge";
import { baseName, formatBytes, formatDuration, joinPath } from "@/lib/format";
import { CHECKSUM_LABEL, type ApplyAnalysis, type ApplyResult, type ApplyRow, type ApplyStatus, type OriginalCompat, type PatchHashesResult, type PatchInfo, type Settings, type VerifyPatchResult } from "@/lib/types";
import { useJob } from "@/lib/useJob";
import { HashList } from "@/components/HashList";
import { PathPicker } from "@/components/PathPicker";
import { FileTable, type Column } from "@/components/FileTable";
import { LogPanel, ProgressPanel } from "@/components/ProgressPanel";
import { Badge, Button, Card, CardHeader, Checkbox, Stat, Switch, type Tone } from "@/components/ui";
import { cn } from "@/utils/cn";

interface Props {
  settings: Settings;
  saveSettings: (s: Settings) => void;
  globalBusy: boolean;
  setGlobalBusy: (b: boolean) => void;
}

const STATUS: Record<ApplyStatus, { label: string; tone: Tone }> = {
  exact: { label: "Ta sama ścieżka", tone: "green" },
  suffix: { label: "Po strukturze", tone: "sky" },
  ambiguous: { label: "Niejednoznaczne", tone: "amber" },
  missing: { label: "Brak źródła", tone: "red" },
  add: { label: "Nowy plik", tone: "violet" },
};

/** (1.10.0) Pod polem „Oryginał”: czy wskazany plik/folder jest zgodny z patchem (opis oryginału z patcha albo sumy SHA-256 delt). */
function OriginalStatus({ compat, busy, hasRoot }: { compat: OriginalCompat | null; busy: boolean; hasRoot: boolean }) {
  if (!hasRoot) return null;
  if (busy && !compat) {
    return (
      <div className="mt-3 flex items-center gap-2 rounded-lg border border-white/10 bg-white/[0.03] px-3 py-2 text-xs text-slate-400">
        <RefreshCw className="h-3.5 w-3.5 animate-spin" />
        Sprawdzanie zgodności oryginału z patchem (sumy kontrolne)…
      </div>
    );
  }
  if (!compat) return null;
  const neutral = compat.kind === "none";
  const tone = neutral ? "border-white/10 bg-white/[0.03] text-slate-300" : compat.ok ? "border-emerald-400/25 bg-emerald-400/10 text-emerald-100" : "border-rose-400/25 bg-rose-400/10 text-rose-200";
  const title = neutral
    ? "Oryginał nie jest wymagany"
    : compat.ok
      ? compat.state === "already"
        ? "Pliki są już załatane"
        : "Zgodny z patchem"
      : compat.state === "none-matched"
        ? "Nie pasuje do tego patcha"
        : "Niezgodny z patchem";
  return (
    <div className={cn("mt-3 flex items-start gap-2 rounded-lg border px-3 py-2 text-xs", tone)}>
      {neutral ? <Info className="mt-0.5 h-4 w-4 shrink-0" /> : compat.ok ? <ShieldCheck className="mt-0.5 h-4 w-4 shrink-0" /> : <TriangleAlert className="mt-0.5 h-4 w-4 shrink-0" />}
      <div className="min-w-0">
        <div className="font-medium">
          {title}
          {!neutral && compat.checked > 0 && (
            <span className="ml-2 font-normal opacity-80">
              {compat.verified + compat.already}/{compat.checked} plików · {compat.methodLabel ?? "suma SHA-256"}
            </span>
          )}
        </div>
        <div className="whitespace-pre-wrap break-words opacity-90">{compat.message}</div>
        {compat.problems.length > 0 && (
          <ul className="mt-1 space-y-0.5 opacity-90">
            {compat.problems.slice(0, 4).map((p) => (
              <li key={p.path} className="break-all">
                • <span className="font-mono">{p.path}</span> – {p.detail}
              </li>
            ))}
            {compat.problems.length > 4 && <li>… i {compat.problems.length - 4} kolejnych.</li>}
          </ul>
        )}
      </div>
    </div>
  );
}

export function ApplyTab({ settings, saveSettings, globalBusy, setGlobalBusy }: Props) {
  const job = useJob(setGlobalBusy);
  const [patchFile, setPatchFile] = useState(settings.patchFile ?? "");
  const [info, setInfo] = useState<PatchInfo | null>(null);
  const [rootDir, setRootDir] = useState(settings.applyRoot ?? "");
  const [mode, setMode] = useState<"folder" | "inplace">(settings.applyMode ?? "folder");
  const [outDir, setOutDir] = useState(settings.applyOut ?? "");
  const [backup, setBackup] = useState(true);
  const [force, setForce] = useState(false);
  const [verifyWritten, setVerifyWritten] = useState(settings.applyVerifyWritten ?? true);
  const [useRootFolder, setUseRootFolder] = useState(settings.applyUseRootFolder ?? true);
  const [useLayout, setUseLayout] = useState(settings.applyUseLayout ?? true);
  const [analysis, setAnalysis] = useState<ApplyAnalysis | null>(null);
  const [result, setResult] = useState<ApplyResult | null>(null);
  /** (1.10.0) zgodność wskazanego oryginału z patchem – pokazywana pod polem „Oryginał” */
  const [compat, setCompat] = useState<OriginalCompat | null>(null);
  const [compatBusy, setCompatBusy] = useState(false);
  const seq = useRef(0);

  useEffect(() => {
    saveSettings({ patchFile, applyRoot: rootDir, applyMode: mode, applyOut: outDir, applyUseRootFolder: useRootFolder, applyUseLayout: useLayout, applyVerifyWritten: verifyWritten });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [patchFile, rootDir, mode, outDir, useRootFolder, useLayout, verifyWritten]);

  // odczyt informacji o patchu
  useEffect(() => {
    setInfo(null);
    setAnalysis(null);
    setCompat(null);
    setResult(null);
    if (!patchFile) return;
    let alive = true;
    void job.exec(async () => {
      const i = await bridge.applyInspect(patchFile);
      if (alive) setInfo(i);
    });
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [patchFile]);

  /** (1.6.0) Patch bez delt (np. „tylko zmodyfikowane pliki”) nie potrzebuje oryginału – folder główny jest wtedy opcjonalny. */
  const needsRoot = !info || info.requiresOriginal !== false || !!info.locked;
  const rootRequired = needsRoot || mode === "inplace";

  const analyze = useCallback(async () => {
    if (!patchFile || !info || (rootRequired && !rootDir)) return;
    const my = ++seq.current;
    setResult(null);
    setCompat(null);
    const r = await job.exec(() => bridge.applyAnalyze({ patchFile, rootDir }));
    if (my === seq.current) setAnalysis(r);
    if (my !== seq.current || !r) return;
    // (1.10.0) zgodność oryginału z patchem: patch z opisem oryginału → wynik porównania z analizy; delty → sumy SHA-256 plików
    if (r.originalCheck) {
      const oc = r.originalCheck;
      setCompat({ kind: "lock", ok: oc.ok, state: oc.ok ? "ok" : "bad", message: oc.message, total: oc.total, checked: oc.checked, verified: oc.verified, already: 0, wrong: oc.problemCount, missing: 0, rootIsFile: oc.rootIsFile, method: oc.method, methodLabel: oc.methodLabel, problems: oc.problems });
    } else if (info.requiresOriginal !== false || info.identicalCount > 0) {
      setCompatBusy(true);
      const c = await job.exec(() => bridge.applyVerifyOriginal({ patchFile, rootDir }), { keepLogs: true });
      setCompatBusy(false);
      if (my === seq.current) setCompat(c);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [patchFile, rootDir, info, rootRequired]);

  useEffect(() => {
    if (!info || (rootRequired && !rootDir)) {
      setAnalysis(null);
      setCompat(null);
      return;
    }
    void analyze();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rootDir, info, rootRequired]);

  // podpowiedź folderu wyjściowego
  useEffect(() => {
    if (!rootDir || outDir) return;
    const base = rootDir.replace(/[\\/]+$/, "");
    // (1.9.0) dla pojedynczego pliku podpowiadamy folder obok pliku (bez rozszerzenia), nie „plik.ext_patched”
    void bridge
      .stat(base)
      .then((st) => setOutDir((cur) => cur || (st.isFile ? base.replace(/\.[^\\/.]+$/, "") : base) + "_patched"))
      .catch(() => setOutDir((cur) => cur || base + "_patched"));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rootDir]);

  /** Wyczyść wszystko: patch, foldery, podgląd, wynik i dziennik (opcje wracają do domyślnych). */
  const clearAll = () => {
    seq.current++;
    setPatchFile("");
    setInfo(null);
    setRootDir("");
    setOutDir("");
    setAnalysis(null);
    setCompat(null);
    setResult(null);
    setForce(false);
    setUseRootFolder(true);
    setUseLayout(true);
    job.reset();
  };
  const hasAnything = !!(patchFile || rootDir || outDir || info || analysis || result || job.logs.length);

  /** Ścieżka, pod którą plik zostanie zapisany (względem folderu wyjściowego / folderu głównego patcha). */
  const finalPath = (r: ApplyRow) => (mode === "folder" && useLayout && r.layoutRel ? r.layoutRel : r.outRel);

  const applicable = analysis ? analysis.rows.filter((r) => r.status !== "missing").length : 0;
  const ready = !!analysis && analysis.originalCheck?.ok !== false && applicable > 0 && (mode === "inplace" ? !!rootDir : !!outDir);

  const apply = async () => {
    if (!analysis) return;
    if (mode === "inplace") {
      const ok = window.confirm(
        backup
          ? "Pliki w folderze głównym zostaną nadpisane (kopie zapasowe trafią do podfolderu _xdp_backup). Kontynuować?"
          : "UWAGA: pliki w folderze głównym zostaną nadpisane BEZ kopii zapasowej. Kontynuować?"
      );
      if (!ok) return;
    }
    setResult(null);
    const r = await job.exec(() =>
      bridge.applyRun({ patchFile, rootDir, mode, outDir: mode === "folder" ? outDir : undefined, backup, force, useRootFolder, useLayout, verifyWritten })
    );
    if (r) setResult(r);
  };

  const columns: Column<ApplyRow>[] = [
    {
      header: "Plik w patchu",
      cell: (r) => (
        <div className="min-w-0">
          <div className="break-all font-mono text-xs text-slate-200">{r.path}</div>
          <div className="text-[11px] text-slate-500">
            {r.type === "add" ? (r.identical ? "plik bez zmian (pełna kopia)" : "nowy plik") : "delta"} · wynik {formatBytes(r.targetSize)} · patch {formatBytes(r.patchSize)}
          </div>
        </div>
      ),
    },
    {
      header: "Plik źródłowy / cel",
      cell: (r) => (
        <div className="flex items-start gap-2">
          <ArrowRight className="mt-0.5 h-3.5 w-3.5 shrink-0 text-slate-600" />
          <div className="min-w-0">
            <div className={cn("break-all font-mono text-xs", r.status === "missing" ? "text-rose-300" : "text-slate-300")}>
              {r.status === "missing" ? "nie znaleziono w folderze głównym" : r.type === "add" ? r.outRel : r.rootRel}
            </div>
            {r.type === "delta" && r.status !== "missing" && (
              <div className={cn("text-[11px]", r.sizeOk ? "text-slate-500" : "text-amber-400")}>
                {formatBytes(r.rootSize)}
                {!r.sizeOk && ` · oczekiwano ${formatBytes(r.sourceSize)} (inna wersja?)`}
              </div>
            )}
            {r.status !== "missing" && !!finalPath(r) && finalPath(r) !== (r.type === "add" ? r.outRel : r.rootRel) && (
              <div className="break-all font-mono text-[11px] text-emerald-300/80">zapis: {finalPath(r)}</div>
            )}
          </div>
        </div>
      ),
    },
    {
      header: "Status",
      className: "whitespace-nowrap",
      cell: (r) => (
        <div className="flex flex-col items-start gap-1">
          <Badge tone={STATUS[r.status].tone}>{STATUS[r.status].label}</Badge>
          {r.weak && <Badge tone="amber">tylko nazwa pliku</Badge>}
        </div>
      ),
    },
  ];

  const counts = analysis?.counts;

  return (
    <div className="grid gap-5 xl:grid-cols-[400px_minmax(0,1fr)]">
      <div className="space-y-5">
        <div className="flex justify-end">
          <Button variant="ghost" size="sm" onClick={clearAll} disabled={job.running || !hasAnything} title="Usuwa wskazany patch, foldery, podgląd, wynik i dziennik">
            <Eraser className="h-3.5 w-3.5" />
            Wyczyść wszystko
          </Button>
        </div>
        <Card>
          <CardHeader step={1} title="Plik patcha" subtitle="Plik .xdp utworzony w zakładce „Buduj patch” albo samodzielny patcher .exe (z wbudowanym patchem)." />
          <div className="p-4">
            <PathPicker
              label="Patch (.xdp) lub patcher (.exe)"
              hint="Przeciągnij plik patcha tutaj"
              kind="patch"
              dialogTitle="Wybierz patch"
              icon={<FileArchive className="h-5 w-5" />}
              value={patchFile}
              onChange={setPatchFile}
              disabled={job.running}
            />
          </div>
        </Card>

        <Card>
          <CardHeader
            step={2}
            title={!needsRoot && mode === "folder" ? "Oryginał – folder lub plik (opcjonalny)" : mode === "inplace" && !needsRoot ? "Folder lub plik docelowy" : "Oryginał – folder lub plik"}
            subtitle={
              !needsRoot
                ? "Ten patch NIE wymaga oryginalnych plików – możesz pominąć ten krok (oryginał jest potrzebny tylko w trybie „W miejscu”)."
                : "Wskaż FOLDER (program sam znajdzie w podfolderach potrzebne pliki) albo pojedynczy PLIK (dopasowanie po nazwie, sumie SHA-256 lub jedynym wpisie patcha)."
            }
          />
          <div className="p-4">
            <PathPicker
              label={!needsRoot && mode === "folder" ? "Folder lub plik (można pominąć)" : "Folder główny albo pojedynczy plik oryginału"}
              hint="Przeciągnij folder lub plik tutaj"
              kind="any"
              dialogTitle="Wybierz oryginał (folder lub plik)"
              icon={<FolderTree className="h-5 w-5" />}
              value={rootDir}
              onChange={setRootDir}
              disabled={job.running}
            />
            <OriginalStatus compat={compat} busy={compatBusy || (job.running && !!rootDir && !compat)} hasRoot={!!rootDir} />
          </div>
        </Card>

        <Card>
          <CardHeader step={3} title="Gdzie zapisać wynik" subtitle="Struktura folderów i podfolderów zostanie zachowana." />
          <div className="space-y-4 p-4">
            <div className="grid grid-cols-2 gap-1 rounded-xl bg-black/30 p-1">
              {(
                [
                  ["folder", "Nowy folder", FolderOutput],
                  ["inplace", "W miejscu", FolderInput],
                ] as const
              ).map(([m, label, Icon]) => (
                <button
                  key={m}
                  disabled={job.running}
                  onClick={() => setMode(m)}
                  className={cn(
                    "flex items-center justify-center gap-2 rounded-lg py-2 text-sm font-medium transition",
                    mode === m ? "bg-gradient-to-r from-violet-500/80 to-cyan-500/80 text-white shadow" : "text-slate-400 hover:text-white"
                  )}
                >
                  <Icon className="h-4 w-4" />
                  {label}
                </button>
              ))}
            </div>
            {mode === "folder" ? (
              <>
              <PathPicker
                label="Folder wyjściowy"
                hint="Tu trafią zmodyfikowane pliki"
                kind="folder"
                createOk
                dialogTitle="Wybierz (lub utwórz) folder wyjściowy"
                icon={<PackageOpen className="h-5 w-5" />}
                value={outDir}
                onChange={setOutDir}
                disabled={job.running}
              />
              {info?.hasLayout ? (
                <Checkbox
                  checked={useLayout}
                  onChange={setUseLayout}
                  disabled={job.running}
                  label="Odtwórz strukturę folderu z patcha"
                  hint={
                    useLayout ? (
                      <>
                        Pliki trafią do tych samych folderów, co w folderze zmodyfikowanym użytym do budowy patcha. Wyłącz, aby zapisać je pod ścieżkami z folderu głównego.
                      </>
                    ) : (
                      <>Pliki trafią pod ścieżki znalezione w folderze głównym (bez folderów z patcha).</>
                    )
                  }
                />
              ) : info ? (
                <p className="rounded-lg bg-amber-400/10 px-3 py-2 text-[11px] leading-relaxed text-amber-200">
                  Ten patch pochodzi ze starszej wersji programu i nie zawiera struktury folderu zmodyfikowanego – pliki trafią pod ścieżki z folderu głównego. Zbuduj patch ponownie, aby zachować foldery (np. <span className="font-mono">romfs/</span> i <span className="font-mono">exefs/</span>).
                </p>
              ) : null}
              {info?.rootFolder ? (
                <Checkbox
                  checked={useRootFolder}
                  onChange={setUseRootFolder}
                  disabled={job.running}
                  label="Odtwórz folder główny z patcha"
                  hint="Wszystko trafi do podfolderu z nazwą folderu zapisaną w patchu (w folderze wyjściowym)."
                />
              ) : null}
              </>
            ) : (
              <div className="space-y-3">
                <div className="flex items-start gap-2 rounded-xl border border-amber-400/20 bg-amber-400/10 px-3 py-2.5 text-xs leading-relaxed text-amber-200">
                  <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0" />
                  <span>Pliki zostaną załatane bezpośrednio w folderze głównym.</span>
                </div>
                <Switch
                  checked={backup}
                  onChange={setBackup}
                  label="Utwórz kopię zapasową zastępowanych plików"
                  hint="Kopie trafią do podfolderu _xdp_backup/<data> w folderze głównym."
                />
              </div>
            )}
            <Switch
              checked={verifyWritten}
              onChange={setVerifyWritten}
              label="Zweryfikuj zapisane pliki sumami z patcha"
              hint={
                info?.checksums && info.checksums.length > 1
                  ? `Po zapisie każdy plik jest wczytywany z dysku i porównywany ze wszystkimi sumami z patcha (${info.checksums.map((a) => CHECKSUM_LABEL[a]).join(", ")}).`
                  : "Po zapisie każdy plik jest wczytywany z dysku i porównywany z sumą SHA-256 z patcha. Wyłączenie przyspiesza pracę, ale pomija kontrolę zapisu."
              }
            />
            <Switch
              checked={force}
              onChange={setForce}
              label="Ignoruj niezgodność wersji pliku"
              hint="Nie zalecane – pliki o innej sumie (SHA-256 / CRC-32 / MD5 / SHA-1) niż oryginał użyty do patcha też będą próbowały być załatane."
            />
          </div>
        </Card>

        <div className="flex gap-3">
          <Button variant="secondary" size="lg" onClick={() => void analyze()} disabled={!info || (rootRequired && !rootDir) || globalBusy}>
            <RefreshCw className="h-4 w-4" />
            Odśwież
          </Button>
          <Button variant="primary" size="lg" className="flex-1" onClick={apply} disabled={!ready || globalBusy}>
            <Play className="h-4 w-4 fill-current" />
            Zastosuj patch
          </Button>
        </div>
      </div>

      <div className="min-w-0 space-y-5">
        <ProgressPanel progress={job.progress} running={job.running} onCancel={() => void bridge.cancel()} />

        {result && <ApplyResultCard result={result} />}

        {info ? <PatchInfoCard info={info} patchFile={patchFile} busy={globalBusy || job.running} run={(fn) => job.exec(fn, { keepLogs: true })} /> : null}

        {!info && !job.running && (
          <Card className="flex flex-col items-center px-8 py-16 text-center">
            <div className="mb-4 flex h-16 w-16 items-center justify-center rounded-2xl bg-gradient-to-br from-violet-500/25 to-cyan-500/25 text-cyan-200">
              <PackageOpen className="h-8 w-8" />
            </div>
            <h3 className="text-lg font-semibold text-slate-100">Zastosuj patch na całym folderze</h3>
            <p className="mt-2 max-w-lg text-sm leading-relaxed text-slate-400">
              Wskaż plik patcha i folder główny gry/projektu. Program znajdzie potrzebne pliki w podfolderach, zweryfikuje ich wersję (SHA-256),
              zastosuje delty xdelta i zapisze wynik z zachowaniem struktury folderów.
            </p>
          </Card>
        )}

        {analysis && (
          <Card>
            <CardHeader
              title="Podgląd stosowania"
              subtitle={`${analysis.rootIsFile ? "Oryginał: pojedynczy plik" : `Plików w folderze głównym: ${analysis.rootCount}`}. Wersje plików są weryfikowane sumą SHA-256 w trakcie stosowania.`}
            />
            {analysis.originalCheck && (
              <div
                className={`mx-4 mt-4 flex items-start gap-2 rounded-xl border px-3 py-2.5 text-xs leading-relaxed ${
                  analysis.originalCheck.ok ? "border-emerald-400/25 bg-emerald-400/10 text-emerald-100" : "border-rose-400/25 bg-rose-400/10 text-rose-200"
                }`}
              >
                {analysis.originalCheck.ok ? <ShieldCheck className="mt-0.5 h-4 w-4 shrink-0" /> : <TriangleAlert className="mt-0.5 h-4 w-4 shrink-0" />}
                <div className="min-w-0">
                  <div className="font-medium">{analysis.originalCheck.ok ? "Oryginał zgodny z tym, do którego zbudowano patch" : "Oryginał niezgodny – patch nie zostanie zastosowany"}</div>
                  <div className="whitespace-pre-wrap opacity-90">{analysis.originalCheck.message}</div>
                </div>
              </div>
            )}
            <div className="grid grid-cols-2 gap-3 p-4 sm:grid-cols-5">
              <Stat label="Ta sama ścieżka" value={counts?.exact ?? 0} tone="green" />
              <Stat label="Po strukturze" value={counts?.suffix ?? 0} tone="sky" />
              <Stat label="Niejednoznaczne" value={counts?.ambiguous ?? 0} tone="amber" />
              <Stat label="Brak źródła" value={counts?.missing ?? 0} tone="red" />
              <Stat label="Nowe pliki" value={counts?.add ?? 0} tone="violet" />
            </div>
            {(counts?.missing ?? 0) > 0 && (
              <div className="mx-4 mb-4 flex items-start gap-2 rounded-xl border border-rose-400/20 bg-rose-400/10 px-3 py-2.5 text-xs leading-relaxed text-rose-200">
                <TriangleAlert className="mt-0.5 h-4 w-4 shrink-0" />
                <span>
                  {analysis.rootIsFile
                    ? `Wskazany plik pasuje do jednego wpisu patcha – dla pozostałych ${counts?.missing} wpisów nie ma pliku źródłowego i zostaną pominięte. Aby zastosować cały patch, wskaż folder główny.`
                    : `Dla ${counts?.missing} plików nie znaleziono oryginału w wybranym folderze – zostaną pominięte. Sprawdź, czy wskazano właściwy folder główny.`}
                </span>
              </div>
            )}
            {analysis.offset && (
              <div className="mx-4 mb-4 flex items-start gap-2 rounded-xl border border-sky-400/20 bg-sky-400/10 px-3 py-2.5 text-xs leading-relaxed text-sky-200">
                <Info className="mt-0.5 h-4 w-4 shrink-0" />
                <span>
                  Wykryto inną strukturę niż w patchu: <span className="font-mono">{analysis.offset.from || "(korzeń)"}</span> ↔{" "}
                  <span className="font-mono">{analysis.offset.to || "(korzeń)"}</span>. {mode === "folder" && useLayout && info?.hasLayout
                      ? "Ścieżki wyjściowe będą zgodne ze strukturą zapisaną w patchu."
                      : "Ścieżki wyjściowe będą zgodne z Twoim folderem głównym."}
                </span>
              </div>
            )}
            <FileTable
              rows={analysis.rows}
              rowKey={(r) => r.path}
              searchOf={(r) => `${r.path} ${r.rootRel ?? ""}`}
              statusOf={(r) => r.status}
              statusOptions={(Object.keys(STATUS) as ApplyStatus[]).map((k) => ({
                value: k,
                label: STATUS[k].label,
                tone: STATUS[k].tone,
                count: counts?.[k] ?? 0,
              }))}
              columns={columns}
            />
          </Card>
        )}

        <LogPanel logs={job.logs} />
      </div>
    </div>
  );
}

function PatchInfoCard({ info, patchFile, busy, run }: { info: PatchInfo; patchFile: string; busy: boolean; run: <T>(fn: () => Promise<T>) => Promise<T | null> }) {
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [working, setWorking] = useState(false);
  const [verify, setVerify] = useState<VerifyPatchResult | null>(null);
  const [hashes, setHashes] = useState<PatchHashesResult | null>(null);
  useEffect(() => {
    setVerify(null);
    setHashes(null);
    setMsg(null);
  }, [patchFile]);
  /** Zapisuje ten patch jako samodzielny program .exe (Lite + wbudowany patch). */
  const saveExe = async () => {
    setMsg(null);
    try {
      const base = (info.name || "patcher").replace(/[<>:"/\\|?*\u0000-\u001f]/g, "_");
      const target = await bridge.pickSaveExe(`${base}.exe`);
      if (!target) return;
      setWorking(true);
      const r = await bridge.makeExe(patchFile, target);
      setMsg({ ok: true, text: `Zapisano: ${r.outFile} (${formatBytes(r.size)})` });
    } catch (e) {
      setMsg({ ok: false, text: (e as Error).message });
    } finally {
      setWorking(false);
    }
  };
  /** Jawne wypakowanie patcha z .exe do pliku .xdp w miejscu wskazanym przez użytkownika. */
  const extract = async () => {
    setMsg(null);
    try {
      const target = await bridge.pickSaveXdp(`${(info.name || "patch").replace(/[<>:"/\\|?*\u0000-\u001f]/g, "_")}.xdp`);
      if (!target) return;
      setWorking(true);
      const r = await bridge.extractPatch(patchFile, target);
      setMsg({ ok: true, text: `Wypakowano patch: ${r.outFile} (${formatBytes(r.size)})` });
    } catch (e) {
      setMsg({ ok: false, text: (e as Error).message });
    } finally {
      setWorking(false);
    }
  };
  const doVerify = async () => {
    setVerify(null);
    const r = await run(() => bridge.verifyPatch(patchFile));
    if (r) setVerify(r);
  };
  const doHashes = async () => {
    setHashes(null);
    const r = await run(() => bridge.patchHashes(patchFile));
    if (r) setHashes(r);
  };
  const disabled = busy || working;
  return (
    <Card>
      <div className="flex items-start gap-4 p-5">
        <div className="flex h-12 w-12 shrink-0 items-center justify-center rounded-xl bg-gradient-to-br from-violet-500 to-cyan-500 text-white">
          <FileArchive className="h-6 w-6" />
        </div>
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="truncate text-base font-semibold text-slate-100">{info.name || "Patch"}</h3>
            {info.embedded && <Badge tone="violet">patch wbudowany w .exe</Badge>}
            {info.locked && (
              <Badge tone="violet">
                <FileLock2 className="h-3 w-3" />
                oryginał inny + zmodyfikowane pliki
              </Badge>
            )}
            {info.pair && <Badge tone="sky">para plików</Badge>}
            {info.requiresOriginal === false ? <Badge tone="green">nie wymaga oryginału</Badge> : info.requiresOriginal === true ? <Badge tone="amber">wymaga oryginału</Badge> : null}
          </div>
          {info.needsReason && <p className="mt-1 text-[11px] text-slate-500">{info.needsReason}</p>}
          {info.description && <p className="mt-0.5 text-sm text-slate-400">{info.description}</p>}
          {info.embedded && <p className="mt-1 text-[11px] text-slate-500">Patch jest czytany bezpośrednio z pliku .exe – nic nie jest wypakowywane do folderu tymczasowego.</p>}
          {info.locked && info.original && (
            <p className="mt-1 text-[11px] text-violet-300/90">
              Patch uruchomi się tylko z wskazanym oryginałem – dowolnym plikiem, plikami albo folderem ({info.original.fileCount} plik(ów),{" "}
              {info.original.method === "size" ? "porównanie rozmiarów" : "suma kontrolna SHA-256"}). Bez zgodnego oryginału nie zmieni żadnego pliku.
            </p>
          )}
          <p className="mt-1 text-xs text-slate-500">
            Utworzono {new Date(info.createdAt).toLocaleString("pl-PL")} · {info.createdWith} · xdelta {info.xdelta}
          </p>
          <div className="mt-1.5 flex flex-wrap items-center gap-1.5 text-[11px] text-slate-500">
            <ShieldCheck className="h-3.5 w-3.5 text-emerald-300" />
            Sumy w patchu:
            {(info.checksums ?? ["sha256"]).map((a) => (
              <Badge key={a} tone={a === "sha256" ? "green" : "slate"}>
                {CHECKSUM_LABEL[a]}
              </Badge>
            ))}
          </div>
          {msg && <p className={`mt-1 break-all text-xs ${msg.ok ? "text-emerald-300" : "text-rose-300"}`}>{msg.text}</p>}
        </div>
        <div className="flex shrink-0 flex-col gap-2">
          <Button size="sm" variant="secondary" onClick={() => void saveExe()} disabled={disabled} title="Tworzy program .exe z wbudowanym patchem – bez osobnego patchera">
            <Package className="h-3.5 w-3.5" />
            Zapisz jako .exe…
          </Button>
          {info.embedded && (
            <Button size="sm" variant="secondary" onClick={() => void extract()} disabled={disabled} title="Zapisuje wbudowany patch jako zwykły plik .xdp w wybranym miejscu">
              <Download className="h-3.5 w-3.5" />
              Wypakuj .xdp…
            </Button>
          )}
        </div>
      </div>
      <div className="grid grid-cols-2 gap-3 px-5 pb-4 sm:grid-cols-4">
        <Stat label="Plików w patchu" value={info.fileCount} />
        <Stat label="Delty / nowe / bez zmian" value={`${info.deltaCount} / ${info.addedCount} / ${info.identicalCount ?? 0}`} tone="sky" />
        <Stat label="Rozmiar patcha" value={formatBytes(info.patchSize)} tone="violet" />
        <Stat label="Rozmiar wyniku" value={formatBytes(info.targetTotal)} />
      </div>
      <div className="border-t border-white/[0.07] px-5 py-3.5">
        <div className="flex flex-wrap items-center gap-2">
          <Button size="sm" variant="secondary" onClick={() => void doVerify()} disabled={disabled} title="Sprawdza CRC-32 i SHA-256 każdego wpisu patcha – bez oryginalnych plików">
            <ShieldCheck className="h-3.5 w-3.5" />
            Sprawdź integralność patcha
          </Button>
          <Button size="sm" variant="ghost" onClick={() => void doHashes()} disabled={disabled} title="Liczy CRC-32 / MD5 / SHA-1 / SHA-256 pliku patcha – do porównania z sumą podaną przez autora">
            Sumy pliku patcha
          </Button>
          {!info.entryHashes && <span className="text-[11px] text-amber-300">Starszy patch – kontrola obejmie tylko CRC-32 archiwum.</span>}
          {verify && (
            <span className={cn("flex items-center gap-1.5 text-xs font-medium", verify.ok ? "text-emerald-300" : "text-rose-300")}>
              {verify.ok ? <CheckCircle2 className="h-4 w-4" /> : <TriangleAlert className="h-4 w-4" />}
              {verify.ok ? `Patch nienaruszony (${verify.checked} wpisów)` : `USZKODZONY: ${verify.bad} z ${verify.checked} wpisów`}
            </span>
          )}
        </div>
        {verify && !verify.ok && (
          <ul className="mt-2 max-h-32 space-y-1 overflow-auto text-xs text-rose-300">
            {verify.rows
              .filter((r) => r.status === "bad")
              .map((r) => (
                <li key={r.entry}>
                  <span className="font-mono">{r.path}</span> — {r.error}
                </li>
              ))}
          </ul>
        )}
        {hashes && (
          <div className="mt-3 space-y-2 rounded-xl border border-white/10 bg-black/20 p-3">
            <div className="text-[11px] text-slate-400">
              {baseName(hashes.file)} · {formatBytes(hashes.size)}
            </div>
            <HashList hashes={hashes.hashes} />
            {hashes.payloadHashes && (
              <>
                <div className="pt-1 text-[11px] text-slate-400">Wbudowany patch (.xdp) · {formatBytes(hashes.payloadSize)}</div>
                <HashList hashes={hashes.payloadHashes} />
              </>
            )}
          </div>
        )}
      </div>
    </Card>
  );
}

function ApplyResultCard({ result }: { result: ApplyResult }) {
  const c = result.counts;
  const [listMsg, setListMsg] = useState("");
  const withHashes = result.files.filter((f) => f.hashes && (f.status === "patched" || f.status === "added"));
  const saveList = async () => {
    setListMsg("");
    try {
      const target = await bridge.pickSaveList("gnu", joinPath(result.outDir, "sumy.sha256"));
      if (!target) return;
      const r = await bridge.checksumSaveList(
        withHashes.map((f) => ({ rel: f.path, hashes: f.hashes ?? {} })),
        "sha256",
        "gnu",
        target
      );
      setListMsg(`Zapisano ${r.lines} sum SHA-256: ${r.outFile}`);
    } catch (e) {
      setListMsg((e as Error).message);
    }
  };
  const problems = result.files.filter((f) => f.status === "error" || f.status === "mismatch" || f.status === "missing");
  const tone = result.ok ? (problems.length ? "amber" : "emerald") : "rose";
  return (
    <Card className={tone === "emerald" ? "border-emerald-400/25" : tone === "amber" ? "border-amber-400/25" : "border-rose-400/25"}>
      <div className="flex items-start gap-3 p-5">
        <div
          className={cn(
            "flex h-10 w-10 shrink-0 items-center justify-center rounded-xl",
            tone === "emerald" ? "bg-emerald-500/15 text-emerald-300" : tone === "amber" ? "bg-amber-500/15 text-amber-300" : "bg-rose-500/15 text-rose-300"
          )}
        >
          {tone === "emerald" ? <CheckCircle2 className="h-5 w-5" /> : <TriangleAlert className="h-5 w-5" />}
        </div>
        <div className="min-w-0 flex-1">
          <h3 className="text-base font-semibold text-slate-100">
            {tone === "emerald" ? "Patch zastosowany pomyślnie" : tone === "amber" ? "Patch zastosowany z ostrzeżeniami" : "Nie udało się zastosować patcha"}
          </h3>
          <p className="mt-1 break-all font-mono text-xs text-slate-400">{result.outDir}</p>
          {result.backupDir && <p className="mt-1 break-all text-xs text-slate-500">Kopie zapasowe: {result.backupDir}</p>}
          {result.verifiedWritten && withHashes.length > 0 && (
            <p className="mt-1 flex flex-wrap items-center gap-1.5 text-xs text-emerald-300/90">
              <ShieldCheck className="h-3.5 w-3.5" />
              {withHashes.length} plik(ów) zweryfikowano po zapisie (wczytano z dysku i porównano sumy z patcha)
              <button onClick={() => void saveList()} className="ml-1 rounded px-1.5 py-0.5 text-sky-300 underline-offset-2 hover:underline">
                zapisz listę sum…
              </button>
            </p>
          )}
          {listMsg && <p className="mt-1 break-all text-xs text-slate-400">{listMsg}</p>}
        </div>
        <Button size="sm" variant="secondary" onClick={() => void bridge.openPath(result.outDir)}>
          Otwórz folder
        </Button>
      </div>
      <div className="grid grid-cols-2 gap-3 px-5 pb-5 sm:grid-cols-4 lg:grid-cols-7">
        <Stat label="Załatane" value={c.patched} tone="green" />
        <Stat label="Nowe" value={c.added} tone="violet" />
        <Stat label="Już załatane" value={c.already} tone="sky" />
        <Stat label="Brak źródła" value={c.missing} tone={c.missing ? "red" : "slate"} />
        <Stat label="Zła wersja" value={c.mismatch} tone={c.mismatch ? "amber" : "slate"} />
        <Stat label="Błędy" value={c.failed} tone={c.failed ? "red" : "slate"} />
        <Stat label="Czas" value={formatDuration(result.durationMs)} />
      </div>
      {problems.length > 0 && (
        <ul className="max-h-40 space-y-1 overflow-auto border-t border-white/[0.07] px-5 py-3 text-xs text-amber-300">
          {problems.map((p) => (
            <li key={p.path + p.status}>
              <span className="font-mono">{baseName(p.path)}</span> — {p.error ?? p.status}
              <span className="ml-1 text-slate-500">({p.path})</span>
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}
