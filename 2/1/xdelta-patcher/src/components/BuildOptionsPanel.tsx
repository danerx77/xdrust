import { useState } from "react";
import { ChevronDown, SlidersHorizontal } from "lucide-react";
import { CHECKSUM_LABEL, type BuildOptions, type ChecksumAlgo, type Secondary } from "@/lib/types";
import { cn } from "@/utils/cn";
import { Card, Select, Switch } from "./ui";

export const DEFAULT_IGNORE = ["Thumbs.db", "desktop.ini", ".DS_Store", ".xdp-work-*/", ".xdp-ascii/", "_xdp_backup/"].join("\n");

export const DEFAULT_BUILD_OPTIONS: BuildOptions = {
  level: 6,
  secondary: "default",
  checksum: true,
  srcWindowMB: 64,
  allowSuffix: true,
  includeIdentical: false,
  includeRootFolder: false,
  keepLayout: true,
  makeExe: false,
  makeLocked: false,
  lockMethod: "sha256",
  checksums: ["crc32", "md5", "sha1"],
  writeChecksumFile: true,
  ignore: DEFAULT_IGNORE,
};

export function BuildOptionsPanel({
  value,
  onChange,
  disabled,
}: {
  value: BuildOptions;
  onChange: (v: BuildOptions) => void;
  disabled?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const set = <K extends keyof BuildOptions>(k: K, v: BuildOptions[K]) => onChange({ ...value, [k]: v });
  return (
    <Card>
      <button onClick={() => setOpen(!open)} className="flex w-full items-center justify-between px-5 py-3.5">
        <span className="flex items-center gap-2 text-sm font-semibold text-slate-100">
          <SlidersHorizontal className="h-4 w-4 text-slate-400" />
          Opcje zaawansowane (xdelta)
        </span>
        <ChevronDown className={cn("h-4 w-4 text-slate-400 transition", open && "rotate-180")} />
      </button>
      {open && (
        <div className={cn("space-y-4 border-t border-white/[0.07] px-5 py-4", disabled && "pointer-events-none opacity-60")}>
          <div className="grid grid-cols-2 gap-3">
            <label className="space-y-1">
              <span className="block text-xs text-slate-400">Poziom kompresji</span>
              <Select
                className="w-full"
                value={value.level}
                onChange={(v) => set("level", v)}
                options={[0, 1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => ({
                  value: n,
                  label: n === 0 ? "0 – bez kompresji" : n === 6 ? "6 – domyślny" : n === 9 ? "9 – maksymalny" : String(n),
                }))}
              />
            </label>
            <label className="space-y-1">
              <span className="block text-xs text-slate-400">Kompresja wtórna</span>
              <Select<Secondary>
                className="w-full"
                value={value.secondary}
                onChange={(v) => set("secondary", v)}
                options={[
                  { value: "default", label: "Domyślna" },
                  { value: "none", label: "Wyłączona" },
                  { value: "lzma", label: "LZMA" },
                  { value: "djw", label: "DJW" },
                  { value: "fgk", label: "FGK" },
                ]}
              />
            </label>
            <label className="col-span-2 space-y-1">
              <span className="block text-xs text-slate-400">Okno źródła (pamięć na duże pliki)</span>
              <Select
                className="w-full"
                value={value.srcWindowMB}
                onChange={(v) => set("srcWindowMB", v)}
                options={[64, 128, 256, 512, 1024, 2048].map((n) => ({
                  value: n,
                  label: n === 64 ? "64 MB – domyślne" : n >= 1024 ? `${n / 1024} GB` : `${n} MB`,
                }))}
              />
              <span className="block text-[11px] leading-relaxed text-slate-500">
                Większe okno daje lepsze delty dla ogromnych plików (kosztem RAM). Wartość jest zapisywana w patchu.
              </span>
            </label>
          </div>
          <Switch
            checked={value.checksum}
            onChange={(v) => set("checksum", v)}
            label="Suma kontrolna Adler32 w patchu"
            hint="Dodatkowa weryfikacja xdelta (oprócz SHA-256, które program zawsze sprawdza)."
          />
          <Switch
            checked={value.allowSuffix}
            onChange={(v) => set("allowSuffix", v)}
            label="Inteligentne dopasowanie po strukturze"
            hint="Gdy plik nie leży w identycznej ścieżce, szuka oryginału po wspólnym końcu ścieżki (np. Mod/Gra/data/a.bin ↔ data/a.bin)."
          />
          <div className="space-y-2 rounded-xl border border-white/10 bg-black/20 p-3">
            <div className="text-xs font-medium text-slate-300">Sumy kontrolne zapisywane w patchu</div>
            <div className="flex flex-wrap gap-2">
              <span className="rounded-lg border border-emerald-400/30 bg-emerald-500/10 px-2.5 py-1 text-xs text-emerald-200" title="Zawsze włączone – to ona decyduje o poprawności plików">
                SHA-256 (zawsze)
              </span>
              {(["crc32", "md5", "sha1", "sha512"] as ChecksumAlgo[]).map((a) => {
                const on = value.checksums.includes(a);
                return (
                  <label
                    key={a}
                    className={cn(
                      "flex cursor-pointer items-center gap-1.5 rounded-lg border px-2.5 py-1 text-xs transition",
                      on ? "border-violet-400/50 bg-violet-500/15 text-violet-100" : "border-white/10 text-slate-400 hover:border-white/25"
                    )}
                  >
                    <input
                      type="checkbox"
                      className="h-3.5 w-3.5 accent-violet-500"
                      checked={on}
                      onChange={(e) => set("checksums", e.target.checked ? [...value.checksums, a] : value.checksums.filter((x) => x !== a))}
                    />
                    {CHECKSUM_LABEL[a]}
                  </label>
                );
              })}
            </div>
            <p className="text-[11px] leading-relaxed text-slate-500">
              Każdy plik źródłowy i wynikowy dostaje wszystkie wybrane sumy. Przy stosowaniu patcha program sprawdza je przed i po zapisie. CRC-32 / MD5 / SHA-1 ułatwiają porównanie
              z sumami publikowanymi przez autorów gier i modów.
            </p>
            <Switch
              checked={value.writeChecksumFile}
              onChange={(v) => set("writeChecksumFile", v)}
              label="Zapisz plik z sumami obok patcha (.sha256)"
              hint="Odbiorca może zweryfikować pobrany plik .xdp / .exe w zakładce „Sumy kontrolne”."
            />
          </div>
          <label className="block space-y-1">
            <span className="block text-xs text-slate-400">Ignorowane pliki i foldery (po jednym wzorcu w linii)</span>
            <textarea
              value={value.ignore}
              onChange={(e) => set("ignore", e.target.value)}
              rows={4}
              spellCheck={false}
              className="w-full resize-y rounded-lg border border-white/10 bg-black/30 p-2.5 font-mono text-xs text-slate-200 outline-none focus:border-violet-400/60"
            />
            <span className="block text-[11px] text-slate-500">Wzorce: * ? **, końcowy „/” oznacza folder, np. *.tmp, .git/, saves/**</span>
          </label>
        </div>
      )}
    </Card>
  );
}
