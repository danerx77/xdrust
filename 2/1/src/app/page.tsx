import { formatSize, listProjectFiles, projectVersion, readProjectText } from "@/lib/project";

export const dynamic = "force-dynamic";

const VERSIONS = [
  {
    name: "Pełna",
    bin: "xdp-full",
    tech: "Rust + egui (rust/src/ui)",
    what: "buduje i stosuje patche; podgląd dopasowania z filtrami i zaznaczaniem plików, zakładka „Sumy kontrolne”, dziennik, motyw jasny/ciemny",
    old: "Electron + React (electron/, src/) – zachowana",
  },
  {
    name: "Lite",
    bin: "xdp-lite",
    tech: "Rust + egui (ten sam kod, wariant Lite)",
    what: "stosuje i buduje patche (foldery, para plików, trzy rodzaje patcha), samodzielne .exe, „Sprawdź patch”",
    old: "WinForms C# (lite/XdpLite.cs) – zachowana",
  },
  {
    name: "Lite Mini",
    bin: "xdp-mini",
    tech: "Rust + egui (ten sam kod, wariant Mini)",
    what: "tylko stosuje patche .xdp/.exe, sprawdza integralność, zapisuje samodzielne .exe; interfejs z samymi krótkimi napisami",
    old: "WinForms C# /define:APPLY_ONLY – zachowana",
  },
];

const KINDS = [
  ["Delta", "oryginał + zmodyfikowane pliki", "mały patch z różnicami (VCDIFF); do zastosowania potrzebny oryginał"],
  ["Bez oryginału", "same zmodyfikowane pliki", "pełne kopie plików; oryginał niepotrzebny ani przy budowie, ani przy stosowaniu"],
  ["Oryginał inny", "oryginał-klucz + zmodyfikowane pliki", "tylko .xdp: pełne kopie + opis dowolnego oryginału (manifest v5) – patch uruchomi się tylko z nim"],
];

function group(path: string): string {
  const parts = path.split("/");
  if (parts.length === 1) return "(korzeń)";
  if (["rust", "electron", "scripts"].includes(parts[0]) && parts.length > 2) return `${parts[0]}/${parts[1]}`;
  return parts[0];
}

export default function HomePage() {
  const version = projectVersion();
  const files = listProjectFiles();
  const total = files.reduce((s, f) => s + f.size, 0);
  const agents = readProjectText("AGENTS.md");
  const groups = new Map<string, typeof files>();
  for (const f of files) {
    const g = group(f.path);
    if (!groups.has(g)) groups.set(g, []);
    groups.get(g)!.push(f);
  }

  return (
    <main className="mx-auto max-w-5xl px-5 py-10">
      <header className="rounded-3xl bg-slate-900 p-8 text-white shadow-xl">
        <p className="text-xs uppercase tracking-[0.12em] text-sky-300">xdelta-folder-patch · .xdp v1–v5 · wersja {version}</p>
        <h1 className="mt-3 text-4xl font-semibold leading-tight">XDelta Folder Patcher</h1>
        <p className="mt-3 max-w-3xl text-slate-300">
          Masowe tworzenie i stosowanie patchy xdelta dla <b>całych folderów</b> – z zachowaniem struktury podfolderów. Wszystkie trzy wersje programu (pełna, Lite i Lite Mini) zostały przeniesione do{" "}
          <b>Rust</b>: jeden rdzeń, wbudowany silnik delt VCDIFF (bez xdelta3.exe), jeden plik .exe na wersję. Dotychczasowe wersje (Electron/React, WinForms C#) i skrypty <code>.bat</code> zostają w projekcie.
        </p>
        <div className="mt-6 flex flex-wrap gap-3">
          <a href="/api/download" className="rounded-xl bg-sky-400 px-5 py-3 font-semibold text-slate-950 hover:bg-sky-300">
            Pobierz projekt (.zip)
          </a>
          <a href="#agents" className="rounded-xl border border-slate-600 px-5 py-3 font-semibold hover:bg-slate-800">
            Dokumentacja – AGENTS.md
          </a>
        </div>
      </header>

      <section className="mt-8 rounded-2xl bg-white p-6 shadow">
        <h2 className="text-xl font-semibold">Trzy wersje – teraz w Rust</h2>
        <div className="mt-4 overflow-x-auto">
          <table className="w-full text-left text-sm">
            <thead className="text-slate-500">
              <tr>
                <th className="py-2 pr-3">Wersja</th>
                <th className="py-2 pr-3">Plik (Rust)</th>
                <th className="py-2 pr-3">Co potrafi</th>
                <th className="py-2">Poprzednia implementacja</th>
              </tr>
            </thead>
            <tbody className="align-top">
              {VERSIONS.map((v) => (
                <tr key={v.name} className="border-t border-slate-100">
                  <td className="py-3 pr-3 font-semibold">{v.name}</td>
                  <td className="py-3 pr-3">
                    <code className="rounded bg-slate-100 px-1.5 py-0.5">{v.bin}</code>
                    <div className="text-xs text-slate-500">{v.tech}</div>
                  </td>
                  <td className="py-3 pr-3 text-slate-700">{v.what}</td>
                  <td className="py-3 text-slate-500">{v.old}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <p className="mt-3 text-sm text-slate-600">
          Dodatkowo <code>xdp</code> – program wiersza poleceń (<code>build</code>, <code>apply</code>, <code>inspect</code>, <code>verify</code>, <code>check</code>, <code>sum</code>) oraz biblioteka <code>xdp</code> z całą logiką.
        </p>
      </section>

      <section className="mt-6 grid gap-6 md:grid-cols-2">
        <div className="rounded-2xl bg-white p-6 shadow">
          <h2 className="text-xl font-semibold">Trzy rodzaje patcha</h2>
          <ul className="mt-3 space-y-3 text-sm">
            {KINDS.map(([n, t, d]) => (
              <li key={n}>
                <b>{n}</b> – {t}
                <div className="text-slate-600">{d}</div>
              </li>
            ))}
          </ul>
          <p className="mt-3 text-sm text-slate-600">
            Oryginałem może być <b>folder albo pojedynczy plik</b>. Samodzielny patcher <code>.exe</code> = program + patch + stopka <code>XDPEXE01</code>.
          </p>
        </div>
        <div className="rounded-2xl bg-white p-6 shadow">
          <h2 className="text-xl font-semibold">Budowanie (Windows)</h2>
          <ol className="mt-3 list-decimal space-y-2 pl-5 text-sm">
            <li>
              Zainstaluj <a className="text-sky-700 underline" href="https://rustup.rs">Rust</a> (Visual Studio Build Tools – C++).
            </li>
            <li>
              Dwuklik <code>build-rust.bat</code> (albo <code>build.bat</code> → <b>[5] RUST</b>) → pliki w <code>release\</code>.
            </li>
            <li>
              Uruchomienie ze źródeł: <code>run-rust.bat</code> [<code>lite</code>|<code>mini</code>]. Testy: <code>build-rust.bat test</code>.
            </li>
            <li>
              Starsze wersje nadal budują <code>build.bat</code> (Electron, Lite, Mini) i <code>build-lite.bat</code>.
            </li>
          </ol>
          <p className="mt-3 text-sm text-slate-600">Nie są potrzebne Node.js, .NET ani xdelta3.exe – silnik VCDIFF jest wbudowany (opcjonalny xdelta3 tylko do delt z kompresją wtórną ze starszych wersji).</p>
        </div>
      </section>

      <section className="mt-6 rounded-2xl bg-white p-6 shadow">
        <h2 className="text-xl font-semibold">
          Pliki projektu <span className="text-sm font-normal text-slate-500">({files.length} plików, {formatSize(total)})</span>
        </h2>
        <div className="mt-3 space-y-2">
          {[...groups.entries()].map(([g, list]) => (
            <details key={g} className="rounded-lg border border-slate-200 px-3 py-2">
              <summary className="cursor-pointer text-sm font-medium">
                {g} <span className="text-slate-400">· {list.length}</span>
              </summary>
              <ul className="mt-2 grid gap-x-6 text-xs text-slate-700 sm:grid-cols-2">
                {list.map((f) => (
                  <li key={f.path} className="flex justify-between gap-3 border-b border-slate-50 py-0.5">
                    <span className="truncate font-mono">{f.path}</span>
                    <span className="shrink-0 text-slate-400">{formatSize(f.size)}</span>
                  </li>
                ))}
              </ul>
            </details>
          ))}
        </div>
      </section>

      <section id="agents" className="mt-6 rounded-2xl bg-white p-6 shadow">
        <h2 className="text-xl font-semibold">AGENTS.md – opis budowy</h2>
        <p className="text-sm text-slate-600">Dokumentacja „żywa” – każda zmiana w kodzie musi być w niej odzwierciedlona.</p>
        <details className="mt-3" open>
          <summary className="cursor-pointer text-sm font-medium">Pokaż / ukryj</summary>
          <pre className="mt-3 max-h-[70vh] overflow-auto whitespace-pre-wrap rounded-xl bg-slate-950 p-4 text-xs leading-relaxed text-slate-200">{agents}</pre>
        </details>
      </section>
    </main>
  );
}
