import { useEffect, useMemo, useState, type DragEvent } from "react";
import { CheckCircle2, ClipboardCheck, Eraser, FileCheck2, FilePlus2, FolderPlus, ListChecks, Save, ShieldCheck, TriangleAlert, X } from "lucide-react";
import { bridge } from "@/lib/bridge";
import { detectAlgo, matchedAlgo, normHex } from "@/lib/checksum";
import { baseName, dirName, formatBytes } from "@/lib/format";
import { CHECKSUM_ALL, CHECKSUM_LABEL, type ChecksumAlgo, type ChecksumComputeResult, type ChecksumListResult, type Settings } from "@/lib/types";
import { useJob } from "@/lib/useJob";
import { HashList } from "@/components/HashList";
import { PathPicker } from "@/components/PathPicker";
import { LogPanel, ProgressPanel } from "@/components/ProgressPanel";
import { Badge, Button, Card, CardHeader, Select, Stat } from "@/components/ui";
import { cn } from "@/utils/cn";

interface Props {
  settings: Settings;
  saveSettings: (s: Settings) => void;
  globalBusy: boolean;
  setGlobalBusy: (b: boolean) => void;
}

const DEFAULT_ALGOS: ChecksumAlgo[] = ["crc32", "md5", "sha1", "sha256"];

export function ChecksumTab({ settings, saveSettings, globalBusy, setGlobalBusy }: Props) {
  const job = useJob(setGlobalBusy);
  const [paths, setPaths] = useState<string[]>([]);
  const [draft, setDraft] = useState("");
  const [algos, setAlgos] = useState<ChecksumAlgo[]>((settings.checksumAlgos as ChecksumAlgo[] | undefined) ?? DEFAULT_ALGOS);
  const [expected, setExpected] = useState("");
  const [res, setRes] = useState<ChecksumComputeResult | null>(null);
  const [over, setOver] = useState(false);
  const [err, setErr] = useState("");
  const [saveAlgo, setSaveAlgo] = useState<ChecksumAlgo>("sha256");
  const [saveFmt, setSaveFmt] = useState<"gnu" | "bsd" | "sfv">("gnu");
  const [saveMsg, setSaveMsg] = useState("");
  const [listFile, setListFile] = useState("");
  const [listBase, setListBase] = useState("");
  const [listRes, setListRes] = useState<ChecksumListResult | null>(null);

  useEffect(() => {
    saveSettings({ checksumAlgos: algos });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [algos]);

  const expAlgo = useMemo(() => detectAlgo(expected), [expected]);
  const expTouched = expected.trim().length > 0;

  const addPath = (p: string) => {
    const t = p.trim().replace(/^"|"$/g, "");
    if (!t) return;
    setPaths((prev) => (prev.includes(t) ? prev : [...prev, t]));
    setRes(null);
  };

  const onDrop = async (e: DragEvent) => {
    e.preventDefault();
    setOver(false);
    setErr("");
    if (job.running) return;
    for (const f of Array.from(e.dataTransfer.files)) {
      const p = bridge.getPathForFile(f);
      if (p) addPath(p);
      else setErr("Nie udało się odczytać ścieżki upuszczonego elementu.");
    }
  };

  const toggle = (a: ChecksumAlgo) => setAlgos((prev) => (prev.includes(a) ? prev.filter((x) => x !== a) : CHECKSUM_ALL.filter((x) => x === a || prev.includes(x))));

  const compute = async () => {
    setRes(null);
    setSaveMsg("");
    // jeśli wpisano oczekiwaną sumę, jej algorytm jest liczony zawsze
    const use = expAlgo && !algos.includes(expAlgo) ? [...algos, expAlgo] : algos;
    const r = await job.exec(() => bridge.checksumCompute(paths, use));
    if (r) {
      setRes(r);
      if (!r.algos.includes(saveAlgo)) setSaveAlgo(r.algos[r.algos.length - 1]);
    }
  };

  const saveList = async () => {
    if (!res) return;
    setSaveMsg("");
    try {
      const target = await bridge.pickSaveList(saveFmt, undefined);
      if (!target) return;
      const rel = (x: string) => x;
      const r = await bridge.checksumSaveList(res.rows.filter((x) => !x.error).map((x) => ({ rel: rel(x.rel), hashes: x.hashes })), saveAlgo, saveFmt, target);
      setSaveMsg(`Zapisano ${r.lines} wpisów: ${r.outFile}`);
    } catch (e) {
      setSaveMsg((e as Error).message);
    }
  };

  const verifyList = async () => {
    setListRes(null);
    const r = await job.exec(() => bridge.checksumVerifyList(listFile, listBase || undefined));
    if (r) setListRes(r);
  };

  const clearAll = () => {
    setPaths([]);
    setDraft("");
    setExpected("");
    setRes(null);
    setListFile("");
    setListBase("");
    setListRes(null);
    setSaveMsg("");
    setErr("");
    job.reset();
  };

  const matches = res && expTouched && expAlgo ? res.rows.filter((r) => matchedAlgo(expected, r.hashes)).length : 0;
  const canCompute = paths.length > 0 && algos.length > 0 && !globalBusy;

  return (
    <div className="grid gap-5 xl:grid-cols-[430px_minmax(0,1fr)]">
      <div className="space-y-5">
        <div className="flex justify-end">
          <Button variant="ghost" size="sm" onClick={clearAll} disabled={job.running} title="Zeruje pliki, wyniki i dziennik">
            <Eraser className="h-3.5 w-3.5" />
            Wyczyść wszystko
          </Button>
        </div>

        <Card>
          <CardHeader step={1} title="Pliki i foldery" subtitle="Wskaż dowolne pliki (patch .xdp, samodzielny .exe, zmodyfikowana gra…) albo całe foldery – foldery liczone są rekurencyjnie." />
          <div className="space-y-3 p-4">
            <div
              onDragOver={(e) => {
                e.preventDefault();
                if (!job.running) setOver(true);
              }}
              onDragLeave={() => setOver(false)}
              onDrop={onDrop}
              className={cn("rounded-xl border-2 border-dashed p-4 text-center transition", over ? "border-cyan-400 bg-cyan-400/10" : "border-white/15 bg-white/[0.02]")}
            >
              <ListChecks className="mx-auto mb-1.5 h-6 w-6 text-slate-400" />
              <p className="text-xs text-slate-400">Przeciągnij tutaj pliki lub foldery (można wiele naraz)</p>
              <div className="mt-3 flex flex-wrap justify-center gap-2">
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={job.running}
                  onClick={async () => {
                    try {
                      const p = await bridge.pickFile("Wybierz plik", paths[paths.length - 1]);
                      if (p) addPath(p);
                    } catch (e) {
                      setErr((e as Error).message);
                    }
                  }}
                >
                  <FilePlus2 className="h-3.5 w-3.5" />
                  Dodaj plik…
                </Button>
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={job.running}
                  onClick={async () => {
                    try {
                      const p = await bridge.pickFolder("Wybierz folder", paths[paths.length - 1]);
                      if (p) addPath(p);
                    } catch (e) {
                      setErr((e as Error).message);
                    }
                  }}
                >
                  <FolderPlus className="h-3.5 w-3.5" />
                  Dodaj folder…
                </Button>
              </div>
            </div>
            <div className="flex gap-2">
              <input
                value={draft}
                disabled={job.running}
                spellCheck={false}
                placeholder="…albo wklej ścieżkę i naciśnij Enter"
                onChange={(e) => setDraft(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    addPath(draft);
                    setDraft("");
                  }
                }}
                className="h-9 min-w-0 flex-1 rounded-lg border border-white/10 bg-black/30 px-3 font-mono text-xs text-slate-200 outline-none placeholder:text-slate-600 focus:border-violet-400/60"
              />
              <Button
                size="sm"
                variant="secondary"
                disabled={!draft.trim() || job.running}
                onClick={() => {
                  addPath(draft);
                  setDraft("");
                }}
              >
                Dodaj
              </Button>
            </div>
            {err && <p className="text-xs text-rose-300">{err}</p>}
            {paths.length > 0 && (
              <ul className="max-h-40 divide-y divide-white/[0.05] overflow-auto rounded-lg border border-white/[0.07] bg-black/20">
                {paths.map((p) => (
                  <li key={p} className="flex items-center gap-2 px-3 py-1.5">
                    <span className="min-w-0 flex-1 break-all font-mono text-[11px] text-slate-300" title={p}>
                      {p}
                    </span>
                    <button
                      disabled={job.running}
                      onClick={() => {
                        setPaths((prev) => prev.filter((x) => x !== p));
                        setRes(null);
                      }}
                      className="shrink-0 rounded p-1 text-slate-500 hover:bg-white/10 hover:text-white"
                      title="Usuń"
                    >
                      <X className="h-3.5 w-3.5" />
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </Card>

        <Card>
          <CardHeader step={2} title="Algorytmy" subtitle="Wszystkie wybrane sumy liczone są w jednym przebiegu po pliku." />
          <div className="space-y-3 p-4">
            <div className="flex flex-wrap gap-2">
              {CHECKSUM_ALL.map((a) => {
                const on = algos.includes(a);
                return (
                  <label
                    key={a}
                    className={cn(
                      "flex cursor-pointer items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs transition",
                      on ? "border-violet-400/50 bg-violet-500/15 text-violet-100" : "border-white/10 text-slate-400 hover:border-white/25"
                    )}
                  >
                    <input type="checkbox" className="h-3.5 w-3.5 accent-violet-500" checked={on} disabled={job.running} onChange={() => toggle(a)} />
                    {CHECKSUM_LABEL[a]}
                  </label>
                );
              })}
            </div>
            <div className="flex gap-2 text-[11px]">
              <button className="text-sky-300 hover:underline" onClick={() => setAlgos(DEFAULT_ALGOS)}>
                domyślne
              </button>
              <span className="text-slate-600">·</span>
              <button className="text-sky-300 hover:underline" onClick={() => setAlgos([...CHECKSUM_ALL])}>
                wszystkie
              </button>
            </div>
          </div>
        </Card>

        <Card>
          <CardHeader step={3} title="Porównaj z oczekiwaną sumą" subtitle="Opcjonalnie: wklej sumę podaną przez autora – algorytm zostanie rozpoznany po długości." />
          <div className="space-y-2 p-4">
            <input
              value={expected}
              disabled={job.running}
              spellCheck={false}
              placeholder="np. cbf43926 albo 900150983cd24fb0d6963f7d28e17f72 albo SHA-256…"
              onChange={(e) => setExpected(e.target.value)}
              className="h-9 w-full rounded-lg border border-white/10 bg-black/30 px-3 font-mono text-xs text-slate-200 outline-none placeholder:text-slate-600 focus:border-violet-400/60"
            />
            {expTouched && (
              <p className={cn("text-[11px]", expAlgo ? "text-emerald-300" : "text-amber-300")}>
                {expAlgo ? `Rozpoznano: ${CHECKSUM_LABEL[expAlgo]} (${normHex(expected).length} znaków)` : "Nie rozpoznano sumy – oczekiwano 8, 32, 40, 64 lub 128 znaków szesnastkowych."}
              </p>
            )}
          </div>
        </Card>

        <Button variant="primary" size="lg" className="w-full" onClick={() => void compute()} disabled={!canCompute}>
          <ShieldCheck className="h-4 w-4" />
          Oblicz sumy kontrolne
        </Button>

        <Card>
          <CardHeader step={4} title="Weryfikuj według listy sum" subtitle="Plik .sha256 / .md5 / .sha1 / .sfv (np. dołączony do patcha lub pobrany z internetu) – sprawdzi wszystkie wymienione pliki." />
          <div className="space-y-3 p-4">
            <PathPicker
              label="Plik z listą sum"
              hint="Przeciągnij plik .sha256 / .md5 / .sfv"
              kind="file"
              dialogTitle="Wybierz plik z listą sum"
              icon={<ClipboardCheck className="h-5 w-5" />}
              value={listFile}
              onChange={(v) => {
                setListFile(v);
                setListRes(null);
              }}
              disabled={job.running}
            />
            <PathPicker
              label="Folder z plikami (opcjonalnie)"
              hint={listFile ? `Domyślnie: ${baseName(dirName(listFile))}` : "Domyślnie folder, w którym leży lista"}
              kind="folder"
              dialogTitle="Wybierz folder z plikami do sprawdzenia"
              icon={<FileCheck2 className="h-5 w-5" />}
              value={listBase}
              onChange={setListBase}
              disabled={job.running}
            />
            <Button variant="secondary" className="w-full" onClick={() => void verifyList()} disabled={!listFile || globalBusy}>
              <ListChecks className="h-4 w-4" />
              Sprawdź listę
            </Button>
          </div>
        </Card>
      </div>

      <div className="min-w-0 space-y-5">
        <ProgressPanel progress={job.progress} running={job.running} onCancel={() => void bridge.cancel()} />

        {listRes && <ListResultCard res={listRes} />}

        {res && (
          <Card>
            <div className="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
              <div className="flex items-center gap-3">
                <div className="flex h-10 w-10 items-center justify-center rounded-xl bg-emerald-500/15 text-emerald-300">
                  <CheckCircle2 className="h-5 w-5" />
                </div>
                <div>
                  <h3 className="text-base font-semibold text-slate-100">Obliczono sumy kontrolne</h3>
                  <p className="text-xs text-slate-400">
                    {res.rows.length} plik(ów) · {formatBytes(res.totalBytes)} · {res.algos.map((a) => CHECKSUM_LABEL[a]).join(", ")}
                  </p>
                </div>
              </div>
              {expTouched && expAlgo && (
                <Badge tone={matches > 0 ? "green" : "red"}>
                  {matches > 0 ? `${matches} zgodnych z wpisaną sumą` : "żaden plik nie zgadza się z wpisaną sumą"}
                </Badge>
              )}
            </div>
            <div className="grid grid-cols-2 gap-3 px-5 pb-4 sm:grid-cols-3">
              <Stat label="Pliki" value={res.rows.length} />
              <Stat label="Rozmiar" value={formatBytes(res.totalBytes)} tone="sky" />
              <Stat label="Błędy odczytu" value={res.rows.filter((r) => r.error).length} tone={res.rows.some((r) => r.error) ? "red" : "slate"} />
            </div>
            <div className="max-h-[560px] divide-y divide-white/[0.06] overflow-auto border-t border-white/[0.07]">
              {res.rows.map((r) => {
                const m = expTouched && expAlgo ? matchedAlgo(expected, r.hashes) : null;
                return (
                  <div key={r.path + r.rel} className={cn("px-5 py-3", m && "bg-emerald-500/[0.06]")}>
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="min-w-0 break-all font-mono text-xs text-slate-200">{r.rel}</span>
                      <span className="text-[11px] text-slate-500">{formatBytes(r.size)}</span>
                      {m && <Badge tone="green">zgodna ({CHECKSUM_LABEL[m]})</Badge>}
                      {expTouched && expAlgo && !m && !r.error && res.rows.length === 1 && <Badge tone="red">niezgodna</Badge>}
                    </div>
                    {r.error ? <p className="mt-1 text-xs text-rose-300">{r.error}</p> : <HashList className="mt-1.5" hashes={r.hashes} />}
                  </div>
                );
              })}
            </div>
            <div className="flex flex-wrap items-center gap-2 border-t border-white/[0.07] px-5 py-3.5">
              <span className="text-xs text-slate-400">Zapisz listę:</span>
              <Select<ChecksumAlgo>
                value={saveAlgo}
                onChange={setSaveAlgo}
                options={res.algos.map((a) => ({ value: a, label: CHECKSUM_LABEL[a] }))}
                className="!h-8 text-xs"
              />
              <Select<"gnu" | "bsd" | "sfv">
                value={saveFmt}
                onChange={setSaveFmt}
                options={[
                  { value: "gnu", label: "sha256sum / md5sum" },
                  { value: "bsd", label: "BSD (SHA256 (plik) = …)" },
                  { value: "sfv", label: "SFV (tylko CRC-32)" },
                ]}
                className="!h-8 text-xs"
              />
              <Button size="sm" variant="secondary" onClick={() => void saveList()}>
                <Save className="h-3.5 w-3.5" />
                Zapisz…
              </Button>
              {saveMsg && <span className="break-all text-[11px] text-slate-400">{saveMsg}</span>}
            </div>
          </Card>
        )}

        {!res && !listRes && !job.running && (
          <Card className="flex flex-col items-center px-8 py-16 text-center">
            <div className="mb-4 flex h-16 w-16 items-center justify-center rounded-2xl bg-gradient-to-br from-violet-500/30 to-cyan-500/30 text-cyan-200">
              <ShieldCheck className="h-8 w-8" />
            </div>
            <h3 className="text-lg font-semibold text-slate-100">Sumy kontrolne</h3>
            <p className="mt-2 max-w-xl text-sm leading-relaxed text-slate-400">
              Policz CRC-32, MD5, SHA-1, SHA-256 i SHA-512 plików lub całych folderów, porównaj z sumą od autora albo sprawdź cały folder względem listy
              <span className="font-mono"> .sha256 / .md5 / .sfv</span>. Tych samych sum program używa do kontroli plików źródłowych i wynikowych przy patchowaniu.
            </p>
          </Card>
        )}

        <LogPanel logs={job.logs} />
      </div>
    </div>
  );
}

function ListResultCard({ res }: { res: ChecksumListResult }) {
  const bad = res.rows.filter((r) => r.status !== "ok");
  return (
    <Card className={res.ok ? "border-emerald-400/25" : "border-rose-400/25"}>
      <div className="flex items-start gap-3 p-5">
        <div className={cn("flex h-10 w-10 shrink-0 items-center justify-center rounded-xl", res.ok ? "bg-emerald-500/15 text-emerald-300" : "bg-rose-500/15 text-rose-300")}>
          {res.ok ? <CheckCircle2 className="h-5 w-5" /> : <TriangleAlert className="h-5 w-5" />}
        </div>
        <div className="min-w-0 flex-1">
          <h3 className="text-base font-semibold text-slate-100">{res.ok ? "Wszystkie pliki zgodne z listą" : "Wykryto niezgodności"}</h3>
          <p className="mt-1 break-all font-mono text-xs text-slate-400">{res.baseDir}</p>
        </div>
      </div>
      <div className="grid grid-cols-2 gap-3 px-5 pb-4 sm:grid-cols-4">
        <Stat label="Zgodne" value={res.counts.ok} tone="green" />
        <Stat label="Niezgodne" value={res.counts.mismatch} tone={res.counts.mismatch ? "red" : "slate"} />
        <Stat label="Brak pliku" value={res.counts.missing} tone={res.counts.missing ? "amber" : "slate"} />
        <Stat label="Nierozpoznane" value={res.counts.unknown} tone={res.counts.unknown ? "amber" : "slate"} />
      </div>
      {bad.length > 0 && (
        <ul className="max-h-72 space-y-2 overflow-auto border-t border-white/[0.07] px-5 py-3 text-xs">
          {bad.map((r) => (
            <li key={r.rel}>
              <div className="flex flex-wrap items-center gap-2">
                <Badge tone={r.status === "mismatch" ? "red" : "amber"}>{r.status === "mismatch" ? "niezgodna" : r.status === "missing" ? "brak pliku" : "nierozpoznana"}</Badge>
                <span className="break-all font-mono text-slate-200">{r.rel}</span>
              </div>
              {r.status === "mismatch" && (
                <div className="mt-1 space-y-0.5 pl-1 font-mono text-[11px] text-slate-500">
                  <div className="break-all">oczekiwano: {r.expected}</div>
                  <div className="break-all text-rose-300/80">obliczono: {r.actual}</div>
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}
