import { useCallback, useEffect, useRef, useState } from "react";
import { CircleAlert, CircleCheck, Hammer, MonitorSmartphone, PackageCheck, ShieldCheck } from "lucide-react";
import { bridge } from "@/lib/bridge";
import type { AppInfo, Settings, XdeltaInfo } from "@/lib/types";
import { ApplyTab } from "@/tabs/ApplyTab";
import { BuildTab } from "@/tabs/BuildTab";
import { ChecksumTab } from "@/tabs/ChecksumTab";
import { cn } from "@/utils/cn";

type Tab = "apply" | "build" | "sums";

const TABS: { id: Tab; label: string; sub: string; icon: typeof Hammer }[] = [
  { id: "apply", label: "Zastosuj patch", sub: "patch + folder główny → pliki", icon: PackageCheck },
  { id: "build", label: "Buduj patch", sub: "zmodyfikowane + oryginał → patch", icon: Hammer },
  { id: "sums", label: "Sumy kontrolne", sub: "CRC-32 · MD5 · SHA-1 · SHA-256", icon: ShieldCheck },
];

export default function App() {
  const [tab, setTab] = useState<Tab>("apply");
  const [settings, setSettings] = useState<Settings | null>(null);
  const [xd, setXd] = useState<XdeltaInfo | null>(null);
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const settingsRef = useRef<Settings>({});

  useEffect(() => {
    void (async () => {
      try {
        const [s, x, i] = await Promise.all([bridge.getSettings(), bridge.xdeltaInfo(), bridge.appInfo()]);
        settingsRef.current = s;
        setSettings(s);
        setXd(x);
        setInfo(i);
      } catch {
        setSettings({});
      }
    })();
  }, []);

  const saveSettings = useCallback((patch: Settings) => {
    settingsRef.current = { ...settingsRef.current, ...patch };
    void bridge.setSettings(patch).catch(() => undefined);
  }, []);

  // upuszczenie pliku poza polami nie może otwierać go w oknie
  useEffect(() => {
    const prevent = (e: DragEvent) => e.preventDefault();
    window.addEventListener("dragover", prevent);
    window.addEventListener("drop", prevent);
    return () => {
      window.removeEventListener("dragover", prevent);
      window.removeEventListener("drop", prevent);
    };
  }, []);

  return (
    <div className="relative min-h-screen bg-[#070b17] text-slate-200 antialiased">
      <div className="pointer-events-none fixed inset-0 -z-0 overflow-hidden">
        <div className="absolute -left-40 -top-40 h-[480px] w-[480px] rounded-full bg-violet-600/20 blur-[120px]" />
        <div className="absolute -right-32 top-1/3 h-[420px] w-[420px] rounded-full bg-cyan-500/10 blur-[120px]" />
      </div>

      <div className="relative z-10 mx-auto max-w-[1500px] px-5 pb-10 pt-5 sm:px-8">
        <header className="flex flex-wrap items-center justify-between gap-4">
          <div className="flex items-center gap-3.5">
            <div className="flex h-11 w-11 items-center justify-center rounded-xl bg-gradient-to-br from-violet-500 to-cyan-400 text-xl font-black text-slate-950 shadow-lg shadow-violet-900/50">
              Δ
            </div>
            <div>
              <h1 className="text-lg font-semibold leading-tight tracking-tight text-white">XDelta Folder Patcher</h1>
              <p className="text-xs text-slate-400">Patche xdelta dla folderów i pojedynczych plików · .xdp i samodzielne .exe · sumy kontrolne</p>
            </div>
          </div>

          <nav className="flex gap-1.5 rounded-2xl border border-white/10 bg-white/[0.04] p-1.5">
            {TABS.map((t) => {
              const Icon = t.icon;
              const active = tab === t.id;
              return (
                <button
                  key={t.id}
                  onClick={() => setTab(t.id)}
                  className={cn(
                    "flex items-center gap-3 rounded-xl px-5 py-2.5 text-left transition",
                    active ? "bg-gradient-to-r from-violet-500 to-cyan-500 text-white shadow-lg shadow-violet-900/40" : "text-slate-300 hover:bg-white/[0.07]"
                  )}
                >
                  <Icon className="h-5 w-5" />
                  <span>
                    <span className="block text-sm font-semibold leading-tight">{t.label}</span>
                    <span className={cn("hidden text-[11px] leading-tight sm:block", active ? "text-white/80" : "text-slate-500")}>{t.sub}</span>
                  </span>
                </button>
              );
            })}
          </nav>

          <div className="flex items-center gap-2 text-xs">
            {busy && (
              <span className="flex items-center gap-1.5 rounded-lg bg-sky-500/15 px-2.5 py-1.5 text-sky-300">
                <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-sky-300" />
                Operacja w toku
              </span>
            )}
            {xd &&
              (xd.ok ? (
                <span className="flex items-center gap-1.5 rounded-lg bg-emerald-500/10 px-2.5 py-1.5 text-emerald-300" title={xd.path}>
                  <CircleCheck className="h-3.5 w-3.5" />
                  xdelta3 {xd.version}
                </span>
              ) : (
                <span className="flex items-center gap-1.5 rounded-lg bg-rose-500/15 px-2.5 py-1.5 text-rose-300" title={xd.error}>
                  <CircleAlert className="h-3.5 w-3.5" />
                  brak xdelta3
                </span>
              ))}
            {info && <span className="rounded-lg bg-white/[0.06] px-2.5 py-1.5 text-slate-400">v{info.version}</span>}
          </div>
        </header>

        {!bridge.isElectron && (
          <div className="mt-5 flex items-start gap-3 rounded-xl border border-amber-400/25 bg-amber-400/10 px-4 py-3 text-sm text-amber-100">
            <MonitorSmartphone className="mt-0.5 h-4 w-4 shrink-0" />
            <span>
              <b>Podgląd w przeglądarce</b> – widoczne są dane demonstracyjne. Prawdziwe patchowanie działa w aplikacji desktopowej: uruchom{" "}
              <code className="rounded bg-black/30 px-1">run.bat</code> albo zbuduj EXE przez <code className="rounded bg-black/30 px-1">build.bat</code>.
            </span>
          </div>
        )}

        {xd && !xd.ok && (
          <div className="mt-5 flex items-start gap-3 rounded-xl border border-rose-400/25 bg-rose-400/10 px-4 py-3 text-sm text-rose-100">
            <CircleAlert className="mt-0.5 h-4 w-4 shrink-0" />
            <span>{xd.error}</span>
          </div>
        )}

        <main className="mt-6">
          {settings ? (
            <>
              <div className={tab === "apply" ? "" : "hidden"}>
                <ApplyTab settings={settings} saveSettings={saveSettings} globalBusy={busy} setGlobalBusy={setBusy} />
              </div>
              <div className={tab === "build" ? "" : "hidden"}>
                <BuildTab settings={settings} saveSettings={saveSettings} globalBusy={busy} setGlobalBusy={setBusy} />
              </div>
              <div className={tab === "sums" ? "" : "hidden"}>
                <ChecksumTab settings={settings} saveSettings={saveSettings} globalBusy={busy} setGlobalBusy={setBusy} />
              </div>
            </>
          ) : (
            <div className="py-24 text-center text-sm text-slate-500">Ładowanie…</div>
          )}
        </main>
      </div>
    </div>
  );
}
