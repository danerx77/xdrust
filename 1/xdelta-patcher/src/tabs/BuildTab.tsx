import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowRight,
  PackageOpen,
  CheckCircle2,
  ChevronDown,
  Eraser,
  Equal,
  FilePlus2,
  FileCog,
  FileType2,
  Package,
  FolderCog,
  FolderOutput,
  FolderTree,
  Hammer,
  FileLock2,
  Layers,
  Save,
  Info,
  RefreshCw,
  ShieldCheck,
  TriangleAlert,
} from "lucide-react";
import { bridge } from "@/lib/bridge";
import { baseName, dirName, formatBytes, formatDuration, joinPath } from "@/lib/format";
import type { BuildAnalysis, BuildMode, BuildOptions, BuildResult, BuildRow, BuildStatus, Settings } from "@/lib/types";
import { useJob } from "@/lib/useJob";
import { HashList } from "@/components/HashList";
import { PathPicker } from "@/components/PathPicker";
import { FileTable, type Column } from "@/components/FileTable";
import { LogPanel, ProgressPanel } from "@/components/ProgressPanel";
import { BuildOptionsPanel, DEFAULT_BUILD_OPTIONS } from "@/components/BuildOptionsPanel";
import { Badge, Button, Card, CardHeader, Checkbox, Stat, type Tone } from "@/components/ui";
import { cn } from "@/utils/cn";

interface Props {
  settings: Settings;
  saveSettings: (s: Settings) => void;
  globalBusy: boolean;
  setGlobalBusy: (b: boolean) => void;
}

type RowFilter = BuildStatus | "identical";

const STATUS: Record<RowFilter, { label: string; tone: Tone }> = {
  exact: { label: "Ta sama ścieżka", tone: "green" },
  suffix: { label: "Po strukturze", tone: "sky" },
  ambiguous: { label: "Niejednoznaczne", tone: "amber" },
  new: { label: "Nowy plik", tone: "violet" },
  identical: { label: "Bez zmian", tone: "slate" },
};

/** Nazwa pliku patcha bez niedozwolonych znaków i bez rozszerzenia .xdp. */
const cleanName = (n: string) =>
  n
    .trim()
    .replace(/\.xdp$/i, "")
    .replace(/[<>:"/\\|?*\u0000-\u001f]/g, "_")
    .replace(/[. ]+$/, "");

/** Rozdziela pełną ścieżkę pliku na folder i nazwę (bez .xdp). */
function splitFile(full: string): { dir: string; name: string } {
  return { dir: dirName(full), name: cleanName(baseName(full)) };
}

export function BuildTab({ settings, saveSettings, globalBusy, setGlobalBusy }: Props) {
  const job = useJob(setGlobalBusy);
  const [mode, setMode] = useState<BuildMode>(settings.buildMode ?? "folders");
  const [stub, setStub] = useState<{ ok: boolean; path?: string; error?: string } | null>(null);
  const [modDir, setModDir] = useState(settings.modDir ?? "");
  const [origDir, setOrigDir] = useState(settings.origDir ?? "");
  const [outDir, setOutDir] = useState((settings.patchOutDir as string | undefined) ?? "");
  const [options, setOptions] = useState<BuildOptions>({ ...DEFAULT_BUILD_OPTIONS, ...(settings.buildOptions ?? {}) });
  const [patchName, setPatchName] = useState(settings.patchName ?? "");
  const [description, setDescription] = useState("");
  const [analysis, setAnalysis] = useState<BuildAnalysis | null>(null);
  const [excluded, setExcluded] = useState<Set<string>>(new Set());
  const [result, setResult] = useState<BuildResult | null>(null);
  const seq = useRef(0);
  const pair = mode === "files";
  /** Tryb „bez oryginału” (1.6.0): patch tylko ze zmodyfikowanych plików – pełne kopie, oryginał niepotrzebny. */
  const solo = mode === "solo";
  const effOptions = useMemo<BuildOptions>(() => ({ ...options, standalone: solo }), [options, solo]);

  // ---- 3 rodzaje patcha (1.10.0) ----
  // 1. delta (oryginał + zmodyfikowane pliki) · 2. bez oryginału (same zmodyfikowane pliki)
  // 3. „Oryginał inny + zmodyfikowane pliki” – powstaje TYLKO .xdp (bez .exe): pełne kopie zmodyfikowanych plików + opis DOWOLNEGO
  //    oryginału (plik / pliki / folder). Patch uruchomi się dopiero po wskazaniu zgodnego oryginału (suma kontrolna albo rozmiar).
  const lock = !!options.makeLocked;
  /** Rodzaje 2 i 3 nie liczą delt: do patcha trafiają pełne kopie, więc wystarczy sam folder/plik zmodyfikowany. */
  const noDelta = solo || lock;
  const kind: 1 | 2 | 3 = lock ? 3 : solo ? 2 : 1;
  const setKind = (k: 1 | 2 | 3) => {
    // najpierw przełączenie trybu (czyści ścieżki i wyłącza „makeLocked”), potem ustawienie rodzaju
    if (k === 2 && !solo) switchMode("solo");
    if (k !== 2 && mode !== "folders") switchMode("folders");
    setOptions((o) => ({ ...o, makeLocked: k === 3 }));
  };

  // czy dostępny jest wzorzec samodzielnego patchera (XdpLite.exe)?
  useEffect(() => {
    void bridge.stubInfo().then(setStub).catch(() => setStub({ ok: false, error: "Nie udało się sprawdzić wzorca XdpLite.exe." }));
  }, []);

  /** Przełączenie trybu (foldery ↔ pojedyncze pliki) czyści wskazane ścieżki – to inny rodzaj wejścia. */
  const switchMode = (m: BuildMode) => {
    if (m === mode) return;
    seq.current++;
    setMode(m);
    setOptions((o) => ({ ...o, makeLocked: false }));
    setModDir("");
    setOrigDir("");
    setAnalysis(null);
    setExcluded(new Set());
    setResult(null);
    job.reset();
  };

  const analyze = useCallback(async () => {
    if (!modDir || (!noDelta && !origDir)) return;
    const my = ++seq.current;
    setResult(null);
    const r = await job.exec(() => bridge.buildAnalyze({ modifiedDir: modDir, originalDir: solo ? "" : origDir, options: { ...effOptions } }));
    if (my !== seq.current) return;
    setAnalysis(r);
    setExcluded(new Set());
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [modDir, origDir, effOptions, noDelta]);

  // automatyczna analiza po wskazaniu obu folderów (lub zmianie dopasowania); w trybie „bez oryginału” wystarczy folder ze zmianami
  useEffect(() => {
    if (!modDir || (!noDelta && !origDir)) {
      setAnalysis(null);
      return;
    }
    void analyze();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [modDir, origDir, options.allowSuffix, noDelta, lock]);

  // podpowiedź folderu wyjściowego: folder nadrzędny względem folderu ze zmianami
  useEffect(() => {
    if (modDir && !outDir) setOutDir(dirName(modDir));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [modDir]);

  useEffect(() => {
    saveSettings({ modDir, origDir, buildOptions: options, patchName, patchOutDir: outDir, buildMode: mode });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [modDir, origDir, options, patchName, outDir, mode]);

  /** Wyczyść wszystko: ścieżki, nazwy, podgląd, wynik i dziennik. */
  const clearAll = () => {
    seq.current++; // unieważnia analizę, która mogłaby się jeszcze zakończyć
    setModDir("");
    setOrigDir("");
    setOutDir("");
    setPatchName("");
    setDescription("");
    setAnalysis(null);
    setExcluded(new Set());
    setResult(null);
    job.reset();
  };

  const hasAnything = !!(modDir || origDir || outDir || patchName || description || analysis || result || job.logs.length);

  /** Standardowe okno „Zapisz jako…” – folder i nazwa pliku w jednym kroku. */
  const saveAs = async () => {
    try {
      const start = outDir ? joinPath(outDir, `${fileBase}.xdp`) : `${fileBase}.xdp`;
      const p = await bridge.pickSavePatch(start);
      if (!p) return;
      const { dir, name } = splitFile(p);
      setOutDir(dir);
      setPatchName(name);
    } catch (e) {
      job.addLog("error", (e as Error).message);
    }
  };

  const identicalRows = useMemo(() => (analysis ? analysis.rows.filter((r) => r.identical) : []), [analysis]);

  /** Czy dany wiersz trafi do patcha (uwzględnia odznaczenia i opcję „dołącz pliki bez zmian”). */
  const isIncluded = useCallback(
    (r: BuildRow) => !excluded.has(r.rel) && (!r.identical || options.includeIdentical),
    [excluded, options.includeIdentical]
  );
  const included = useMemo(() => (analysis ? analysis.rows.filter(isIncluded) : []), [analysis, isIncluded]);
  const ready = !!analysis && included.length > 0 && !!outDir && (!lock || !!origDir);

  const fileBase = cleanName(patchName) || cleanName(pair ? baseName(modDir).replace(/\.[^.]+$/, "") : baseName(modDir)) || "patch";
  const fileName = `${fileBase}.xdp`;
  const outFile = outDir ? joinPath(outDir, fileName) : "";

  const setIdenticalIncluded = (v: boolean) => {
    setOptions((o) => ({ ...o, includeIdentical: v }));
    if (v) {
      // włączenie opcji = wszystkie pliki bez zmian zaznaczone
      setExcluded((prev) => {
        const n = new Set(prev);
        identicalRows.forEach((r) => n.delete(r.rel));
        return n;
      });
    }
  };

  const build = async (override?: Partial<BuildOptions>, excludedOverride?: Set<string>) => {
    if (!analysis || !outDir) return;
    const opts = { ...effOptions, ...override };
    const name = fileBase;
    const out = joinPath(outDir, `${name}.xdp`);
    setResult(null);
    const r = await job.exec(() =>
      bridge.buildRun({
        modifiedDir: modDir,
        originalDir: solo ? "" : origDir,
        options: opts,
        outFile: out,
        name,
        description,
        excluded: [...(excludedOverride ?? excluded)],
      })
    );
    if (r) setResult(r);
  };

  const rebuildWithIdentical = () => {
    setIdenticalIncluded(true);
    const keep = new Set(excluded);
    identicalRows.forEach((r) => keep.delete(r.rel));
    void build({ includeIdentical: true }, keep);
  };

  const columns: Column<BuildRow>[] = [
    {
      header: "Plik zmodyfikowany",
      cell: (r) => (
        <div className="min-w-0">
          <div className="break-all font-mono text-xs text-slate-200">{r.rel}</div>
          <div className="text-[11px] text-slate-500">{formatBytes(r.size)}</div>
        </div>
      ),
    },
    {
      header: "Oryginał / miejsce w patchu",
      cell: (r) => (
        <div className="flex items-start gap-2">
          <ArrowRight className="mt-0.5 h-3.5 w-3.5 shrink-0 text-slate-600" />
          <div className="min-w-0">
            <div className="break-all font-mono text-xs text-slate-300">{r.status === "new" ? r.storePath : r.origRel}</div>
            <div className="text-[11px] text-slate-500">
              {r.status === "new" ? "brak odpowiednika – zostanie dodany w całości" : formatBytes(r.origSize)}
              {r.candidates.length > 1 && ` · kandydaci: ${r.candidates.length}`}
            </div>
            {options.keepLayout && r.rel !== (r.status === "new" ? r.storePath : r.origRel) && (
              <div className="break-all font-mono text-[11px] text-emerald-300/80">wynik: {r.rel}</div>
            )}
          </div>
        </div>
      ),
    },
    {
      header: "Dopasowanie",
      className: "whitespace-nowrap",
      cell: (r) => (
        <div className="flex flex-col items-start gap-1">
          <Badge tone={STATUS[r.status].tone}>{STATUS[r.status].label}</Badge>
          {r.weak && <Badge tone="amber">tylko nazwa pliku</Badge>}
          {r.renamed && <Badge tone="sky">zmiana nazwy / typu</Badge>}
          {r.identical && (
            <Badge tone="slate">
              <Equal className="h-3 w-3" />
              {options.includeIdentical && !excluded.has(r.rel) ? "bez zmian · w patchu" : "bez zmian · pominięty"}
            </Badge>
          )}
        </div>
      ),
    },
  ];

  const counts = analysis?.counts;
  /** Foldery najwyższego poziomu w folderze zmodyfikowanym (np. exefs, romfs) – do podglądu struktury. */
  const topFolders = useMemo(() => {
    const set = new Set<string>();
    (analysis?.rows ?? []).forEach((r) => r.rel.includes("/") && set.add(r.rel.split("/")[0]));
    return [...set].sort().slice(0, 6);
  }, [analysis]);
  const identicalCount = analysis?.identicalCount ?? identicalRows.length;

  // liczniki filtrów: „bez zmian” jest osobną kategorią (nie liczy się drugi raz w „ta sama ścieżka” itd.)
  const filterCounts = useMemo(() => {
    const c: Record<RowFilter, number> = { exact: 0, suffix: 0, ambiguous: 0, new: 0, identical: 0 };
    (analysis?.rows ?? []).forEach((r) => c[r.identical ? "identical" : r.status]++);
    return c;
  }, [analysis]);

  return (
    <div className="grid gap-5 xl:grid-cols-[400px_minmax(0,1fr)]">
      {/* LEWA KOLUMNA */}
      <div className="space-y-5">
        <div className="flex justify-end">
          <Button variant="ghost" size="sm" onClick={clearAll} disabled={job.running || !hasAnything} title="Usuwa wskazane foldery, nazwy, podgląd, wynik i dziennik">
            <Eraser className="h-3.5 w-3.5" />
            Wyczyść wszystko
          </Button>
        </div>
        <Card>
          <div className="flex gap-1 border-b border-white/10 p-2">
            {([
              ["folders", "Foldery", <FolderTree key="a" className="h-3.5 w-3.5" />],
              ["files", "Para plików", <FileType2 key="b" className="h-3.5 w-3.5" />],
              ["solo", "Bez oryginału", <PackageOpen key="c" className="h-3.5 w-3.5" />],
            ] as const).map(([m, label, icon]) => (
              <button
                key={m}
                onClick={() => switchMode(m)}
                disabled={job.running}
                className={cn(
                  "flex flex-1 items-center justify-center gap-1.5 rounded-lg px-3 py-2 text-xs font-medium transition disabled:opacity-60",
                  mode === m ? "bg-violet-500/25 text-violet-100" : "text-slate-400 hover:bg-white/5 hover:text-slate-200"
                )}
              >
                {icon}
                {label}
              </button>
            ))}
          </div>
          {pair && (
            <p className="px-4 pt-3 text-[11px] leading-relaxed text-slate-400">
              Wskaż <b className="text-slate-200">dwa pojedyncze pliki dowolnego typu</b> – oryginał i wersję docelową. Nazwy i rozszerzenia mogą się różnić: patch zapamięta nazwę wyniku, więc po zastosowaniu powstanie plik o nowej nazwie. Oryginałem może być też plik wykonawczy – wynik dostaje pełną kontrolę sum, a opcja „samodzielny .exe” tworzy z patcha program do uruchomienia dwuklikiem (obok zwykłego <span className="font-mono">.xdp</span>).
            </p>
          )}
          {solo && (
            <p className="px-4 pt-3 text-[11px] leading-relaxed text-slate-400">
              Patch <b className="text-slate-200">tylko ze zmodyfikowanych plików</b>: nie trzeba wskazywać oryginału. Każdy plik z folderu trafia do patcha w całości (skompresowany),
              a po zastosowaniu powstaje dokładnie ta sama struktura folderów. Taki patch <b className="text-slate-200">nie wymaga oryginalnych plików</b> przy stosowaniu – program wykrywa to
              automatycznie. Plik jest większy niż delta, ale działa też tam, gdzie oryginału nie ma (nowe dodatki, paczki zasobów, tłumaczenia).
            </p>
          )}
          <CardHeader step={1} title={pair ? "Plik docelowy (po zmianie)" : "Zmodyfikowane pliki"} subtitle={pair ? "Plik, który ma powstać po zastosowaniu patcha." : "Folder zawierający tylko Twoje zmienione pliki – w tej samej strukturze podfolderów co w oryginale."} />
          <div className="p-4">
            <PathPicker
              key={`mod-${mode}`}
              label={pair ? "Plik zmodyfikowany (docelowy)" : noDelta ? "Folder albo pojedynczy plik zmodyfikowany" : "Folder ze zmodyfikowanymi plikami"}
              hint={pair ? "Przeciągnij plik tutaj" : noDelta ? "Przeciągnij folder lub plik tutaj" : "Przeciągnij folder tutaj"}
              kind={pair ? "file" : noDelta ? "any" : "folder"}
              dialogTitle={pair ? "Wybierz plik zmodyfikowany (docelowy)" : noDelta ? "Wybierz folder lub plik zmodyfikowany" : "Wybierz folder ze zmodyfikowanymi plikami"}
              icon={pair ? <FileCog className="h-5 w-5" /> : <FolderCog className="h-5 w-5" />}
              value={modDir}
              onChange={setModDir}
              disabled={job.running}
            />
          </div>
        </Card>

        {!solo && (
        <Card>
          <CardHeader step={2} title={pair ? "Plik oryginalny" : kind === 3 ? "Oryginał inny (dowolny plik lub folder)" : "Oryginał (folder główny)"} subtitle={kind === 3 ? "Dowolny plik, wiele plików albo folder (np. gra, skrót, inny program). Jego opis zapisze się w patchu – bez zgodnego oryginału patch się nie uruchomi." : pair ? "Plik, od którego patch będzie liczony." : "Program sam odnajdzie w nim odpowiedniki plików po nazwach i strukturze folderów."} />
          <div className="p-4">
            <PathPicker
              key={`orig-${mode}`}
              label={pair ? "Plik oryginalny" : kind === 3 ? "Dowolny plik albo folder oryginału" : "Folder główny z oryginalnymi plikami"}
              hint={pair ? "Przeciągnij plik tutaj" : kind === 3 ? "Przeciągnij folder lub plik tutaj" : "Przeciągnij folder tutaj"}
              kind={pair ? "file" : kind === 3 ? "any" : "folder"}
              dialogTitle={pair ? "Wybierz plik oryginalny" : kind === 3 ? "Wybierz oryginał (folder lub plik)" : "Wybierz folder główny z oryginalnymi plikami"}
              icon={pair ? <FileType2 className="h-5 w-5" /> : <FolderTree className="h-5 w-5" />}
              value={origDir}
              onChange={setOrigDir}
              disabled={job.running}
            />
          </div>
        </Card>
        )}

        <Card>
          <CardHeader step={solo ? 2 : 3} title="Folder wyjściowy i nazwa pliku" subtitle="Wskaż folder i nazwę gotowego pliku .xdp – bez okienka zapisu po kliknięciu „Buduj”." />
          <div className="space-y-3 p-4">
            <PathPicker
              label="Folder na gotowy patch"
              hint="Wybierz lub utwórz folder"
              kind="folder"
              createOk
              dialogTitle="Wybierz (lub utwórz) folder wyjściowy patcha"
              icon={<FolderOutput className="h-5 w-5" />}
              value={outDir}
              onChange={setOutDir}
              disabled={job.running}
            />
            <div>
              <label className="mb-1.5 block text-xs font-medium text-slate-300">Nazwa pliku patcha</label>
              <div className="flex items-stretch gap-2">
                <div className="flex h-10 min-w-0 flex-1 items-center rounded-lg border border-white/10 bg-black/30 focus-within:border-violet-400/60">
                  <input
                    value={patchName}
                    disabled={job.running}
                    spellCheck={false}
                    onChange={(e) => setPatchName(e.target.value)}
                    placeholder={modDir ? baseName(modDir) : "nazwa-patcha"}
                    className="h-full min-w-0 flex-1 bg-transparent px-3 text-sm text-slate-100 outline-none placeholder:text-slate-600"
                  />
                  <span className="pr-3 font-mono text-xs text-slate-500">.xdp</span>
                </div>
                <Button variant="secondary" onClick={() => void saveAs()} disabled={job.running} title="Standardowe okno zapisu: folder + nazwa pliku">
                  <Save className="h-4 w-4" />
                  Zapisz jako…
                </Button>
              </div>
              <p className="mt-1.5 text-[11px] leading-relaxed text-slate-500">
                Puste pole = nazwa folderu ze zmianami{modDir ? <> (<span className="font-mono text-slate-400">{baseName(modDir)}</span>)</> : ""}. Rozszerzenie .xdp dodawane jest automatycznie.
              </p>
            </div>
            {outFile && (
              <p className="break-all rounded-lg bg-black/25 px-3 py-2 font-mono text-[11px] leading-relaxed text-slate-400">
                <span className="text-slate-500">Plik: </span>
                {outFile}
              </p>
            )}
          </div>
        </Card>

        <Card>
          <CardHeader step={solo ? 3 : 4} title="Opis patcha" subtitle="Opcjonalne – zapisywane w pliku patcha i widoczne przy jego stosowaniu." />
          <div className="space-y-3 p-4">
            <textarea
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              rows={2}
              placeholder="Opis / wersja / uwagi…"
              className="w-full resize-none rounded-lg border border-white/10 bg-black/30 p-3 text-sm text-slate-100 outline-none placeholder:text-slate-600 focus:border-violet-400/60"
            />
          </div>
        </Card>

        <Card>
          <CardHeader title="Zawartość patcha" subtitle={solo ? "Każdy plik z folderu trafia do patcha w całości (bez oryginału)." : lock ? "Każdy zmodyfikowany plik trafia do patcha w całości; oryginał służy tylko jako „klucz”." : "Co ma się znaleźć w pliku .xdp oprócz zmienionych plików."} />
          <div className="space-y-3 p-4">
            {!noDelta && (
              <>
            <Checkbox
              checked={options.includeIdentical}
              onChange={setIdenticalIncluded}
              disabled={job.running}
              label="Dołącz pliki bez zmian"
              badge={identicalCount > 0 ? <Badge tone="slate">{identicalCount} w folderze</Badge> : undefined}
              hint="Pliki identyczne z oryginałem (SHA-256) normalnie są pomijane. Po zaznaczeniu trafią do patcha jako pełne kopie – wynik będzie kompletny."
            />
            <Checkbox
              checked={options.keepLayout}
              onChange={(v) => setOptions((o) => ({ ...o, keepLayout: v }))}
              disabled={job.running}
              label="Zachowaj strukturę folderu zmodyfikowanego"
              badge={
                topFolders.length > 0 ? (
                  <Badge tone="sky">
                    <Layers className="h-3 w-3" />
                    {topFolders.join(" + ")}
                  </Badge>
                ) : undefined
              }
              hint="W patchu zapisywane są pełne ścieżki z folderu zmodyfikowanego (np. romfs/… i exefs/…). Po zastosowaniu patcha w nowym folderze struktura wygląda dokładnie tak samo – żaden folder nie „znika”."
            />
              </>
            )}
            <div className="rounded-xl border border-white/10 bg-black/20 p-3">
              <div className="mb-2 flex items-center gap-2 text-[11px] font-semibold uppercase tracking-wider text-slate-400">
                <FileLock2 className="h-3.5 w-3.5 text-violet-300" />
                Rodzaj patcha
              </div>
              <div className="space-y-1.5">
                {([
                  [1, "Delta – oryginał + zmodyfikowane pliki", "Plik .xdp z deltami xdelta. Przy stosowaniu potrzebny jest folder z oryginałem."],
                  [2, "Bez oryginału – same zmodyfikowane pliki", "Plik .xdp z pełnymi kopiami plików. Ani przy budowie, ani przy stosowaniu nie trzeba oryginału."],
                  [3, "Oryginał inny + zmodyfikowane pliki", "Oryginałem może być dowolny plik, wiele plików, skróty albo folder – nie musi pasować do zmodyfikowanych. Jego opis (sumy kontrolne albo rozmiary) leży w patchu; bez wskazania zgodnego oryginału patch się nie uruchomi."],
                ] as const).map(([k, label, hint]) => (
                  <button
                    key={k}
                    type="button"
                    onClick={() => setKind(k)}
                    disabled={job.running}
                    className={cn(
                      "flex w-full items-start gap-2.5 rounded-lg border px-3 py-2.5 text-left transition disabled:opacity-60",
                      kind === k ? "border-violet-400/50 bg-violet-500/15" : "border-white/10 bg-white/[0.02] hover:border-white/20 hover:bg-white/5"
                    )}
                  >
                    <span
                      className={cn(
                        "mt-0.5 flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-full border",
                        kind === k ? "border-violet-300 bg-violet-400" : "border-slate-500"
                      )}
                    >
                      {kind === k && <span className="h-1.5 w-1.5 rounded-full bg-violet-950" />}
                    </span>
                    <span className="min-w-0">
                      <span className={cn("block text-xs font-medium", kind === k ? "text-violet-100" : "text-slate-300")}>{label}</span>
                      <span className="mt-0.5 block text-[11px] leading-relaxed text-slate-500">{hint}</span>
                    </span>
                  </button>
                ))}
              </div>
              {kind === 3 && (
                <div className="mt-2 space-y-2 rounded-lg border border-violet-400/20 bg-violet-500/5 p-2.5">
                  <div className="text-[11px] font-medium text-violet-100">Jak porównać oryginał przy stosowaniu patcha?</div>
                  <div className="grid gap-1.5 sm:grid-cols-2">
                    {([
                      ["sha256", "Suma kontrolna SHA-256", "Dokładnie: każdy plik oryginału musi mieć tę samą sumę. Dłużej przy dużych plikach."],
                      ["size", "Rozmiar plików", "Szybko: tylko nazwy i rozmiary plików. Mniej pewne."],
                    ] as const).map(([m, label, hint]) => (
                      <button
                        key={m}
                        type="button"
                        disabled={job.running}
                        onClick={() => setOptions((o) => ({ ...o, lockMethod: m }))}
                        className={cn(
                          "rounded-md border px-2.5 py-2 text-left transition disabled:opacity-60",
                          (options.lockMethod ?? "sha256") === m ? "border-violet-300/60 bg-violet-500/20" : "border-white/10 bg-white/[0.02] hover:bg-white/5"
                        )}
                      >
                        <span className="block text-[11px] font-medium text-slate-100">{label}</span>
                        <span className="mt-0.5 block text-[10.5px] leading-snug text-slate-500">{hint}</span>
                      </button>
                    ))}
                  </div>
                  <p className="flex items-start gap-1.5 text-[11px] leading-relaxed text-amber-200/90">
                    <TriangleAlert className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                    Wskaż oryginał w kroku 2 (dowolny plik albo folder). Odbiorca musi wskazać ten sam oryginał – inny nie uruchomi patcha. Powstaje wyłącznie plik .xdp.
                  </p>
                </div>
              )}
            </div>
            <Checkbox
              checked={options.makeExe && kind !== 3}
              onChange={(v) => setOptions((o) => ({ ...o, makeExe: v }))}
              disabled={job.running || kind === 3}
              label="Utwórz też samodzielny plik .exe"
              badge={
                stub && !stub.ok ? (
                  <Badge tone="amber">brak wzorca .exe</Badge>
                ) : (
                  <Badge tone="sky">
                    <Package className="h-3 w-3" />
                    patcher
                  </Badge>
                )
              }
              hint={
                kind === 3
                  ? "Rodzaj „Oryginał inny + zmodyfikowane pliki” tworzy wyłącznie plik .xdp."
                  : stub && !stub.ok
                  ? "Obok .xdp powstanie program .exe z wbudowanym patchem (dwuklik → wskazanie folderu → gotowe). Wymaga wzorca bin\XdpApply.exe – zbuduj wersję LITE MINI (build-lite.bat, opcja 2 albo 3)."
                  : "Obok pliku .xdp powstanie program .exe z wbudowanym patchem: odbiorca nie potrzebuje osobnego patchera – uruchamia .exe, wskazuje folder z oryginałem i gotowe."
              }
            />
            {!pair && (
            <Checkbox
              checked={options.includeRootFolder}
              onChange={(v) => setOptions((o) => ({ ...o, includeRootFolder: v }))}
              disabled={job.running}
              label="Dołącz wskazany folder główny"
              badge={modDir ? <Badge tone="violet">{baseName(modDir)}</Badge> : undefined}
              hint="Do patcha zapisywana jest też nazwa folderu ze zmodyfikowanymi plikami – przy stosowaniu zostanie odtworzony w folderze wyjściowym (nie tylko foldery, w których leżą pliki)."
            />
            )}
          </div>
        </Card>

        <BuildOptionsPanel value={options} onChange={setOptions} disabled={job.running} />

        <div className="flex gap-3">
          <Button variant="secondary" size="lg" onClick={() => void analyze()} disabled={!modDir || (!noDelta && !origDir) || globalBusy} title="Przeskanuj foldery ponownie">
            <RefreshCw className="h-4 w-4" />
            Odśwież
          </Button>
          <Button
            variant="primary"
            size="lg"
            className="flex-1"
            onClick={() => void build()}
            disabled={!ready || globalBusy}
            loading={job.running && job.progress?.stage !== "scan" && !!job.progress}
          >
            <Hammer className="h-4 w-4" />
            Buduj patch ({included.length})
          </Button>
        </div>
        {analysis && !outDir && <p className="-mt-3 text-xs text-amber-300">Wskaż folder wyjściowy (krok 3), aby zbudować patch.</p>}
      </div>

      {/* PRAWA KOLUMNA */}
      <div className="min-w-0 space-y-5">
        <ProgressPanel progress={job.progress} running={job.running} onCancel={() => void bridge.cancel()} />

        {result && <BuildResultCard result={result} onRebuildWithIdentical={rebuildWithIdentical} busy={globalBusy} />}

        {!analysis && !job.running && (
          <Card className="flex flex-col items-center px-8 py-16 text-center">
            <div className="mb-4 flex h-16 w-16 items-center justify-center rounded-2xl bg-gradient-to-br from-violet-500/25 to-cyan-500/25 text-cyan-200">
              <Hammer className="h-8 w-8" />
            </div>
            <h3 className="text-lg font-semibold text-slate-100">Zbuduj patch z całych folderów</h3>
            <p className="mt-2 max-w-lg text-sm leading-relaxed text-slate-400">
              Wskaż folder ze zmodyfikowanymi plikami oraz folder główny oryginału. Program znajdzie odpowiedniki plików po strukturze folderów,
              utworzy delty xdelta i spakuje je do jednego pliku <span className="font-mono text-slate-300">.xdp</span> – bez kopiowania całego oryginału.
            </p>
          </Card>
        )}

        {analysis && (
          <Card>
            <CardHeader
              title="Podgląd dopasowania"
              subtitle={`Pliki zmodyfikowane: ${analysis.modCount} · plików w oryginale: ${analysis.origCount}. Odznacz pozycje, których nie chcesz w patchu.`}
              right={job.running && !job.progress ? <Badge tone="sky">analiza…</Badge> : undefined}
            />
            <div className="grid grid-cols-2 gap-3 p-4 sm:grid-cols-3 lg:grid-cols-5">
              <Stat label="Ta sama ścieżka" value={counts?.exact ?? 0} tone="green" />
              <Stat label="Po strukturze" value={counts?.suffix ?? 0} tone="sky" />
              <Stat label="Niejednoznaczne" value={counts?.ambiguous ?? 0} tone="amber" />
              <Stat label="Nowe pliki" value={counts?.new ?? 0} tone="violet" />
              <Stat label="Bez zmian" value={identicalCount} />
            </div>
            {identicalCount > 0 && (
              <div
                className={cn(
                  "mx-4 mb-4 flex flex-wrap items-center gap-3 rounded-xl border px-3 py-2.5 text-xs leading-relaxed",
                  options.includeIdentical ? "border-emerald-400/20 bg-emerald-400/10 text-emerald-200" : "border-slate-400/20 bg-slate-400/10 text-slate-300"
                )}
              >
                <Equal className="h-4 w-4 shrink-0" />
                <span className="min-w-0 flex-1">
                  {options.includeIdentical
                    ? `${identicalCount} plik(ów) bez zmian zostanie dołączonych do patcha jako pełne kopie.`
                    : `${identicalCount} plik(ów) jest identycznych z oryginałem i zostanie pominiętych. Zaznacz „Dołącz pliki bez zmian”, aby trafiły do patcha.`}
                </span>
                {!options.includeIdentical && (
                  <Button size="sm" variant="secondary" onClick={() => setIdenticalIncluded(true)} disabled={job.running}>
                    Dołącz do patcha
                  </Button>
                )}
              </div>
            )}
            {analysis.offset && (
              <div className="mx-4 mb-4 flex items-start gap-2 rounded-xl border border-sky-400/20 bg-sky-400/10 px-3 py-2.5 text-xs leading-relaxed text-sky-200">
                <Info className="mt-0.5 h-4 w-4 shrink-0" />
                <span>
                  Wykryto przesunięcie struktury: <span className="font-mono">{analysis.offset.from || "(korzeń)"}</span> w folderze zmodyfikowanym odpowiada{" "}
                  <span className="font-mono">{analysis.offset.to || "(korzeń)"}</span> w oryginale.
                  {options.keepLayout && (
                    <>
                      {" "}
                      Struktura folderu zmodyfikowanego <b>zostanie zachowana</b> w patchu – po zastosowaniu wynik będzie miał te same foldery (np.{" "}
                      <span className="font-mono">{analysis.offset.from ? `${analysis.offset.from}/…` : "…"}</span>), a nie ścieżki oryginału.
                    </>
                  )}
                </span>
              </div>
            )}
            {(counts?.ambiguous ?? 0) > 0 && (
              <div className="mx-4 mb-4 flex items-start gap-2 rounded-xl border border-amber-400/20 bg-amber-400/10 px-3 py-2.5 text-xs leading-relaxed text-amber-200">
                <TriangleAlert className="mt-0.5 h-4 w-4 shrink-0" />
                <span>Dla części plików istnieje kilka pasujących oryginałów o tej samej nazwie. Sprawdź je lub odznacz – lepiej odwzorować pełną ścieżkę folderów.</span>
              </div>
            )}
            <FileTable
              rows={analysis.rows}
              rowKey={(r) => r.rel}
              searchOf={(r) => `${r.rel} ${r.origRel ?? ""}`}
              statusOf={(r) => (r.identical ? "identical" : r.status)}
              statusOptions={(Object.keys(STATUS) as RowFilter[]).map((k) => ({
                value: k,
                label: STATUS[k].label,
                tone: STATUS[k].tone,
                count: filterCounts[k],
              }))}
              columns={columns}
              selectable={{
                isChecked: isIncluded,
                set: (rows, checked) => {
                  if (checked && !options.includeIdentical && rows.some((r) => r.identical)) {
                    // zaznaczenie pliku „bez zmian” włącza opcję – ale tylko dla zaznaczonych plików
                    const picked = new Set(rows.map((r) => r.rel));
                    setOptions((o) => ({ ...o, includeIdentical: true }));
                    setExcluded((prev) => {
                      const n = new Set(prev);
                      identicalRows.forEach((r) => (picked.has(r.rel) ? n.delete(r.rel) : n.add(r.rel)));
                      rows.forEach((r) => n.delete(r.rel));
                      return n;
                    });
                    return;
                  }
                  setExcluded((prev) => {
                    const n = new Set(prev);
                    rows.forEach((r) => (checked ? n.delete(r.rel) : n.add(r.rel)));
                    return n;
                  });
                },
              }}
              emptyText="Folder ze zmodyfikowanymi plikami jest pusty."
            />
          </Card>
        )}

        <LogPanel logs={job.logs} />
      </div>
    </div>
  );
}

function BuildResultCard({ result, onRebuildWithIdentical, busy }: { result: BuildResult; onRebuildWithIdentical: () => void; busy: boolean }) {
  const [open, setOpen] = useState(true);
  const errors = result.files.filter((f) => f.status === "error");
  const identical = result.files.filter((f) => f.status === "identical");
  const skipped = identical.filter((f) => !f.included).length;
  return (
    <Card className={result.ok ? "border-emerald-400/25" : "border-amber-400/25"}>
      <div className="flex items-start gap-3 p-5">
        <div className={`flex h-10 w-10 shrink-0 items-center justify-center rounded-xl ${result.ok ? "bg-emerald-500/15 text-emerald-300" : "bg-amber-500/15 text-amber-300"}`}>
          {result.ok ? <CheckCircle2 className="h-5 w-5" /> : <TriangleAlert className="h-5 w-5" />}
        </div>
        <div className="min-w-0 flex-1">
          <h3 className="text-base font-semibold text-slate-100">{result.ok ? "Patch został zbudowany" : "Patch nie został zapisany"}</h3>
          {result.message && <p className="mt-1 text-sm text-slate-400">{result.message}</p>}
          {result.outFile && <p className="mt-1 break-all font-mono text-xs text-slate-400">{result.outFile}</p>}
          {result.exeFile && (
            <p className="mt-1 break-all font-mono text-xs text-sky-300/90">
              <Package className="mr-1 inline h-3 w-3" />
              {result.exeFile}
            </p>
          )}
          {result.exeError && <p className="mt-1 text-xs text-amber-300">Nie utworzono pliku .exe: {result.exeError}</p>}
          {result.locked && result.original && (
            <p className="mt-1 flex flex-wrap items-center gap-1.5 text-[11px] text-violet-300/90">
              <FileLock2 className="h-3 w-3" />
              Patch uruchomi się tylko z wskazanym oryginałem ({result.original.rootType === "file" ? "plik" : "folder"} · {result.original.fileCount} plik(ów) ·{" "}
              {result.original.method === "size" ? "rozmiar plików" : "suma SHA-256"}).
            </p>
          )}
          {result.patchHashes && (
            <div className="mt-3 rounded-xl border border-white/10 bg-black/20 p-3">
              <div className="mb-1.5 flex flex-wrap items-center gap-2 text-[11px] text-slate-400">
                <ShieldCheck className="h-3.5 w-3.5 text-emerald-300" />
                Sumy kontrolne pliku {result.outFile ? baseName(result.outFile) : "patcha"} – podaj je odbiorcom
                {result.checksumFile && <span className="font-mono text-slate-500">(zapisano też {baseName(result.checksumFile)})</span>}
              </div>
              <HashList hashes={result.patchHashes} />
              {result.exeHashes && result.exeFile && (
                <>
                  <div className="mb-1.5 mt-2.5 text-[11px] text-slate-400">{baseName(result.exeFile)}</div>
                  <HashList hashes={result.exeHashes} />
                </>
              )}
            </div>
          )}
          {result.keepLayout && (
            <p className="mt-1 text-xs text-slate-500">
              Struktura folderu zmodyfikowanego zapisana w patchu <span className="text-emerald-300">(format v4)</span>
            </p>
          )}
          {result.rootFolder && (
            <p className="mt-1 text-xs text-slate-500">
              Folder główny w patchu: <span className="font-mono text-slate-300">{result.rootFolder}</span>
            </p>
          )}
        </div>
        {result.outFile && (
          <Button size="sm" variant="secondary" onClick={() => void bridge.showItem(result.outFile!)}>
            Pokaż w folderze
          </Button>
        )}
      </div>
      {result.ok && result.counts && (
        <div className="grid grid-cols-2 gap-3 px-5 pb-5 sm:grid-cols-5">
          <Stat label="Delty" value={result.counts.delta} tone="green" />
          <Stat label="Nowe pliki" value={result.counts.added} tone="violet" />
          <Stat label={result.counts.identicalIncluded ? "Bez zmian (w patchu)" : "Bez zmian"} value={result.counts.identical} />
          <Stat label="Rozmiar patcha" value={formatBytes(result.patchSize)} tone="sky" />
          <Stat label="Czas" value={formatDuration(result.durationMs)} />
        </div>
      )}

      {identical.length > 0 && (
        <div className="border-t border-white/[0.07]">
          <button onClick={() => setOpen(!open)} className="flex w-full items-center justify-between gap-3 px-5 py-3 text-left">
            <span className="flex items-center gap-2 text-sm font-medium text-slate-200">
              <Equal className="h-4 w-4 text-slate-400" />
              Pliki bez zmian ({identical.length})
              {skipped > 0 ? <Badge tone="amber">{skipped} pominięto</Badge> : <Badge tone="green">wszystkie w patchu</Badge>}
            </span>
            <ChevronDown className={cn("h-4 w-4 text-slate-400 transition", open && "rotate-180")} />
          </button>
          {open && (
            <div className="space-y-3 px-5 pb-4">
              <ul className="max-h-48 divide-y divide-white/[0.05] overflow-auto rounded-lg border border-white/[0.07] bg-black/20">
                {identical.map((f) => (
                  <li key={f.rel} className="flex items-center justify-between gap-3 px-3 py-1.5">
                    <span className="min-w-0">
                      <span className="block break-all font-mono text-xs text-slate-300">{f.rel}</span>
                      <span className="text-[11px] text-slate-500">{formatBytes(f.targetSize)}</span>
                    </span>
                    <Badge tone={f.included ? "green" : "slate"}>{f.included ? "w patchu" : "pominięty"}</Badge>
                  </li>
                ))}
              </ul>
              {skipped > 0 && (
                <Button size="sm" variant="secondary" onClick={onRebuildWithIdentical} disabled={busy}>
                  <Hammer className="h-3.5 w-3.5" />
                  Zbuduj ponownie z plikami bez zmian
                </Button>
              )}
            </div>
          )}
        </div>
      )}

      {errors.length > 0 && (
        <ul className="space-y-1 border-t border-white/[0.07] px-5 py-3 text-xs text-rose-300">
          {errors.map((e) => (
            <li key={e.rel}>
              <FilePlus2 className="mr-1 inline h-3 w-3" />
              {e.rel}: {e.error}
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}
