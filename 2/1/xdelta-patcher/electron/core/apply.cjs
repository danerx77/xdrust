'use strict';
/**
 * Stosowanie patcha: plik .xdp + folder główny (oryginał) -> pliki zmodyfikowane
 * z zachowaniem struktury folderów (w nowym folderze albo w miejscu z kopią zapasową).
 */
const fs = require('fs');
const fsp = fs.promises;
const path = require('path');
const { Transform } = require('stream');
const { pipeline } = require('stream/promises');
const xdelta = require('./xdelta.cjs');
const patchfile = require('./patchfile.cjs');
const { matchAll, mapPath } = require('./match.cjs');
const { DEFAULT_IGNORE } = require('./build.cjs');
const U = require('./util.cjs');
const C = require('./checksum.cjs');
const L = require('./lock.cjs');

/** Algorytmy, które patch zapisał dla źródła/wyniku (SHA-256 jest zawsze). */
const algosOf = (h) => ['sha256', ...Object.keys(h || {}).filter((k) => k !== 'sha256' && C.ALGOS[k])];
const wantSource = (e) => ({ ...(e.sourceHashes || {}), sha256: e.sourceSha256 });
const wantTarget = (e) => ({ ...(e.targetHashes || {}), sha256: e.targetSha256 });
const algoNames = (list) => list.map((a) => C.ALGOS[a].label).join(', ');

/** Nazwa folderu głównego z manifestu (jeden bezpieczny segment) albo ''. */
function safeRootFolder(name) {
  const n = String(name || '').trim();
  if (!n || n === '.' || n === '..' || /[\\/:*?"<>|]/.test(n)) return '';
  return n;
}

/** Ścieżka z folderu zmodyfikowanego (`outPath`, format v3) – znormalizowana albo ''. */
function layoutOf(e) {
  const raw = String((e && e.outPath) || '');
  const parts = raw.split(/[\\/]+/).filter((x) => x && x !== '.');
  if (!parts.length || parts.some((x) => x === '..' || x.includes(':'))) return '';
  return parts.join('/');
}

/**
 * Wykrywa, czego patch potrzebuje do zastosowania (wyliczane z TYPÓW wpisów – działa także dla starszych patchy):
 *  - `delta`      → wymaga oryginalnego pliku (xdelta) o zgodnej sumie,
 *  - `identical`  → plik bez zmian: oryginał nie jest konieczny (odtwarzany z patcha), ale jeśli jest – porównywany,
 *  - `add`        → pełna kopia pliku, oryginał niepotrzebny.
 * `requiresOriginal` = patch ma co najmniej jedną deltę. `standalone` = patch zbudowany w trybie „tylko zmodyfikowane pliki”
 * albo po prostu nie zawiera żadnej delty.
 */
function describeNeeds(m) {
  const files = (m && m.files) || [];
  const delta = files.filter((f) => f.type === 'delta').length;
  const identical = files.filter((f) => f.type !== 'delta' && f.identical).length;
  const requiresOriginal = delta > 0;
  let reason;
  if (requiresOriginal) reason = `${delta} plik(ów) to delty xdelta – wymagają oryginalnych plików w folderze głównym (zgodnych sumą SHA-256)`;
  else if (identical) reason = 'brak delt – oryginał nie jest wymagany; pliki „bez zmian” są odtwarzane z patcha';
  else reason = 'patch zawiera pełne kopie plików – oryginał nie jest wymagany';
  return { requiresOriginal, standalone: m && m.standalone === true ? true : !requiresOriginal, reason };
}

async function inspect(patchFile) {
  if (!patchFile) throw new Error('Nie wskazano pliku patcha.');
  const p = await patchfile.openPatch(patchFile);
  try {
    const m = p.manifest;
    const st = await fsp.stat(patchFile);
    let target = 0;
    let delta = 0;
    let added = 0;
    let identical = 0;
    let layout = 0;
    for (const f of m.files) {
      target += f.targetSize || 0;
      if (layoutOf(f)) layout++;
      if (f.type === 'delta') delta++;
      else if (f.identical) identical++;
      else added++;
    }
    return {
      name: m.name,
      description: m.description || '',
      createdAt: m.createdAt,
      createdWith: m.createdWith,
      xdelta: m.xdelta,
      options: m.options,
      version: m.version,
      patchSize: st.size,
      fileCount: m.files.length,
      deltaCount: delta,
      addedCount: added,
      identicalCount: identical,
      rootFolder: safeRootFolder(m.rootFolder),
      embedded: !!p.embedded,
      // (1.10.0) plik wykonawczy z weryfikacją oryginału: opis oryginału wskazanego przy budowie patcha
      locked: !!p.lock,
      original: p.lock ? L.describe(p.lock) : undefined,
      lockInManifest: !!m.lock, // (1.10.0) opis oryginału w manifeście (3. rodzaj: „oryginał inny + zmodyfikowane pliki”, tylko .xdp)
      requiresOriginal: describeNeeds(m).requiresOriginal || !!p.lock,
      standalone: describeNeeds(m).standalone && !p.lock,
      needsReason: p.lock
        ? `patch zawiera pełne kopie plików, ale uruchomi się tylko z wskazanym oryginałem (${L.describe(p.lock).fileCount} plik(ów), ${L.METHOD_LABEL[p.lock.method]}) – bez niego nie ruszy`
        : describeNeeds(m).reason,
      pair: !!m.pair || (m.files.length === 1 && !!layoutOf(m.files[0]) && layoutOf(m.files[0]) !== m.files[0].path),
      checksums: algosUsed(m),
      entryHashes: !!(m.checksums && m.checksums.entryHashes),
      hasLayout: layout > 0,
      layoutTop: layoutTopFolders(m.files),
      targetTotal: target,
      files: m.files.map((f) => ({
        path: f.path,
        outPath: layoutOf(f) || undefined,
        type: f.type,
        identical: !!f.identical,
        targetSize: f.targetSize,
        patchSize: f.patchSize,
        sourceSize: f.sourceSize,
      })),
    };
  } finally {
    p.close();
  }
}

/** Algorytmy sum zapisane w patchu (zawsze SHA-256; nowsze patche także CRC-32/MD5/SHA-1…). */
function algosUsed(m) {
  const set = new Set(['sha256']);
  if (m.checksums && Array.isArray(m.checksums.algorithms)) for (const a of m.checksums.algorithms) if (C.ALGOS[a]) set.add(a);
  for (const f of m.files) {
    for (const h of [f.sourceHashes, f.targetHashes]) if (h) for (const k of Object.keys(h)) if (C.ALGOS[k]) set.add(k);
  }
  return C.ALL.filter((a) => set.has(a));
}

/** Foldery najwyższego poziomu w strukturze folderu zmodyfikowanego (np. exefs, romfs). */
function layoutTopFolders(files) {
  const set = new Set();
  for (const f of files) {
    const l = layoutOf(f);
    if (l && l.includes('/')) set.add(l.split('/')[0]);
  }
  return [...set].sort();
}

async function assertDir(p, label) {
  if (!p) throw new Error(`Nie wskazano folderu: ${label}`);
  let st;
  try {
    st = await fsp.stat(p);
  } catch {
    throw new Error(`Folder nie istnieje: ${label} (${p})`);
  }
  if (!st.isDirectory()) throw new Error(`To nie jest folder: ${label} (${p})`);
}

/**
 * (1.9.0) „Oryginał” może być FOLDEREM albo POJEDYNCZYM PLIKIEM. Zwraca `{ dir, file }`:
 * folder → `{dir: folder, file: null}`; plik → `{dir: folder z plikiem, file: pełna ścieżka pliku}`.
 */
async function resolveRoot(p, label) {
  if (!p) throw new Error(`Nie wskazano folderu ani pliku: ${label}`);
  let st;
  try {
    st = await fsp.stat(p);
  } catch {
    throw new Error(`Ścieżka nie istnieje: ${label} (${p})`);
  }
  if (st.isDirectory()) return { dir: p, file: null };
  if (st.isFile()) return { dir: path.dirname(p), file: p };
  throw new Error(`To nie jest ani plik, ani folder: ${label} (${p})`);
}

/**
 * (1.9.0) Dopasowanie wpisów patcha do JEDNEGO pliku wskazanego jako oryginał. Kolejność:
 *  1) ta sama nazwa pliku (bez wielkości liter) – przy kilku wpisach rozstrzyga suma SHA-256 źródła/wyniku,
 *  2) niezmieniona nazwa nie pasuje → po sumie SHA-256 (plik mógł zostać przemianowany),
 *  3) patch ma dokładnie jeden wpis wymagający źródła → bierzemy go bez względu na nazwę (jak „para plików”).
 * Pozostałe wpisy dostają status „brak źródła” (nie ma dla nich pliku). Wynik ma ten sam kształt co `matchAll`.
 */
async function matchSingleFile(items, file, ctx) {
  const lname = file.rel.toLowerCase();
  const baseOf = (it) => it.rel.split('/').pop().toLowerCase();
  let cached = null;
  const sha = async () => cached || (cached = (await C.hashFile(file.abs, ['sha256'], { ctx })).sha256);
  const sameSum = async (list) => {
    const h = await sha();
    return list.filter((d) => d.entry.sourceSha256 === h || d.entry.targetSha256 === h);
  };
  let chosen = items.filter((d) => baseOf(d) === lname);
  let how = 'nazwa';
  if (chosen.length > 1) {
    const by = await sameSum(chosen);
    if (by.length) chosen = by;
  } else if (!chosen.length) {
    chosen = await sameSum(items);
    how = 'suma SHA-256';
    if (!chosen.length && items.length === 1) {
      chosen = items;
      how = 'jedyny wpis patcha';
    }
  }
  const pick = chosen[0] || null;
  if (pick) ctx.log('info', `Oryginał to pojedynczy plik „${file.rel}” – dopasowano do wpisu „${pick.rel}” (${how})`);
  else if (items.length) ctx.log('warn', `Plik „${file.rel}” nie pasuje do żadnego wpisu patcha (ani nazwą, ani sumą SHA-256).`);
  const results = items.map((it) => {
    if (it !== pick) return { item: it, status: 'none', file: null, candidates: [] };
    return { item: it, status: baseOf(it) === lname && it.rel.toLowerCase() === lname ? 'exact' : 'suffix', weak: false, file, candidates: [] };
  });
  return { results, offset: null };
}

async function plan(patch, rootDir, ctx, options = {}, rootFile = null) {
  const ignore = U.compileIgnore(options.ignore != null ? options.ignore : DEFAULT_IGNORE);
  // patch bez delt (np. „tylko zmodyfikowane pliki”) nie potrzebuje folderu głównego – wtedy nic nie skanujemy
  let rootFiles = [];
  if (rootFile) {
    // (1.9.0) oryginał = pojedynczy plik – nic nie skanujemy
    const st = await fsp.stat(rootFile);
    rootFiles = [{ rel: path.basename(rootFile), abs: rootFile, size: st.size, mtimeMs: st.mtimeMs }];
  } else if (rootDir) {
    ctx.progress({ stage: 'scan', label: 'Skanowanie folderu głównego…', overall: 0 }, true);
    rootFiles = await U.walk(rootDir, { ignore, ctx });
  }
  ctx.check();
  const entries = patch.manifest.files;
  // dopasowujemy wpisy delta oraz pliki „bez zmian” (add + identical) – one też mają odpowiednik w folderze głównym
  const deltas = entries.filter((e) => e.type === 'delta' || e.identical).map((e) => ({ rel: e.path, entry: e }));
  const { results, offset } = rootFile
    ? await matchSingleFile(deltas, rootFiles[0], ctx)
    : matchAll(deltas, rootFiles, { allowSuffix: options.allowSuffix !== false });
  const byPath = new Map(results.map((r) => [r.item.entry.path, r]));
  const rows = entries.map((e) => {
    if (e.type === 'add' && !e.identical) {
      return {
        path: e.path,
        type: 'add',
        status: 'add',
        targetSize: e.targetSize,
        patchSize: e.patchSize,
        outRel: mapPath(e.path, offset),
        layoutRel: layoutOf(e),
        entry: e,
        candidates: [],
      };
    }
    const r = byPath.get(e.path);
    if (e.identical && (!r || !r.file)) {
      // plik bez zmian, którego nie ma w folderze głównym – zostanie odtworzony z patcha
      return {
        path: e.path,
        type: 'add',
        identical: true,
        status: 'add',
        targetSize: e.targetSize,
        patchSize: e.patchSize,
        outRel: mapPath(e.path, offset),
        layoutRel: layoutOf(e),
        entry: e,
        candidates: [],
      };
    }
    if (!r || !r.file) {
      return { path: e.path, type: 'delta', status: 'missing', targetSize: e.targetSize, patchSize: e.patchSize, sourceSize: e.sourceSize, layoutRel: layoutOf(e), entry: e, candidates: [] };
    }
    return {
      path: e.path,
      type: e.type === 'add' ? 'add' : 'delta',
      identical: !!e.identical,
      status: r.status,
      weak: !!r.weak,
      targetSize: e.targetSize,
      patchSize: e.patchSize,
      sourceSize: e.sourceSize,
      rootRel: r.file.rel,
      rootAbs: r.file.abs,
      rootSize: r.file.size,
      sizeOk: r.file.size === (e.identical ? e.targetSize : e.sourceSize),
      outRel: r.file.rel,
      layoutRel: layoutOf(e),
      entry: e,
      candidates: r.candidates,
    };
  });
  return { rows, offset, rootCount: rootFiles.length };
}

/**
 * (1.10.0) Plik wykonawczy z weryfikacją oryginału: porównuje wskazany oryginał (folder lub plik) z opisem
 * zapisanym w .exe przy budowie patcha. Zwraca wynik `lock.verify` albo null, gdy patch nie ma opisu oryginału.
 */
const NEEDS_ORIGINAL = 'Ten patcher wymaga wskazania oryginału (folder albo plik) – jego zgodność jest sprawdzana przed zastosowaniem patcha.';
async function checkOriginal(patch, root, ctx, options = {}) {
  if (!patch.lock) return null;
  if (!root || !root.dir) throw new Error(NEEDS_ORIGINAL);
  ctx.log('info', `Sprawdzam oryginał (${L.METHOD_LABEL[patch.lock.method]}): ${patch.lock.files.length} plik(ów) na liście`);
  return L.verify(patch.lock, root, { ctx, ignore: U.compileIgnore(options.ignore != null ? options.ignore : DEFAULT_IGNORE) });
}

async function analyze({ patchFile, rootDir, options }, ctx) {
  const patch = await patchfile.openPatch(patchFile);
  try {
    const needs = describeNeeds(patch.manifest);
    let root = { dir: '', file: null };
    if (patch.lock && !rootDir) throw new Error(NEEDS_ORIGINAL);
    if (needs.requiresOriginal || rootDir || patch.lock) root = await resolveRoot(rootDir, 'folder główny (oryginał – folder lub plik)');
    const originalCheck = await checkOriginal(patch, root, ctx, options);
    const p = await plan(patch, root.dir, ctx, options, root.file);
    const counts = { exact: 0, suffix: 0, ambiguous: 0, missing: 0, add: 0 };
    for (const r of p.rows) counts[r.status]++;
    return {
      rows: p.rows.map(({ entry, rootAbs, ...rest }) => rest),
      rootFolder: safeRootFolder(patch.manifest.rootFolder),
      rootIsFile: !!root.file,
      ...(originalCheck ? { originalCheck } : {}),
      counts,
      rootCount: p.rootCount,
      offset: p.offset && (p.offset.from || p.offset.to) ? p.offset : null,
    };
  } finally {
    patch.close();
  }
}

/**
 * (1.10.0) Zgodność wskazanego oryginału z patchem – do pokazania POD polem „Oryginał” (bez zastosowania patcha):
 *  - patch z opisem oryginału (3. rodzaj)   → porównanie z opisem (SHA-256 albo rozmiary),
 *  - patch z deltami / plikami „bez zmian”   → sumy SHA-256 dopasowanych plików z `sourceSha256` (zgodny / już załatany / zła wersja / brak),
 *  - patch bez delt                          → oryginał nie jest wymagany (kind: 'none').
 * Zwraca { kind, ok, state, message, total, checked, verified, already, wrong, missing, rootIsFile, method?, methodLabel?, problems[] }.
 */
async function verifyOriginal({ patchFile, rootDir, options }, ctx) {
  const patch = await patchfile.openPatch(patchFile);
  try {
    const needs = describeNeeds(patch.manifest);
    if (!rootDir) throw new Error('Nie wskazano oryginału (folderu ani pliku).');
    const root = await resolveRoot(rootDir, 'oryginał (folder lub plik)');
    if (patch.lock) {
      const r = await checkOriginal(patch, root, ctx, options || {});
      return { kind: 'lock', ok: r.ok, state: r.ok ? 'ok' : 'bad', message: r.message, total: r.total, checked: r.checked, verified: r.verified, already: 0, wrong: r.problemCount, missing: 0, rootIsFile: r.rootIsFile, method: r.method, methodLabel: r.methodLabel, problems: r.problems };
    }
    if (!needs.requiresOriginal && !patch.manifest.files.some((e) => e.identical)) {
      return { kind: 'none', ok: true, state: 'none', message: 'Ten patch nie wymaga oryginału – możesz zostawić to pole puste.', total: 0, checked: 0, verified: 0, already: 0, wrong: 0, missing: 0, rootIsFile: !!root.file, problems: [] };
    }
    const p = await plan(patch, root.dir, ctx, options || {}, root.file);
    const rows = p.rows.filter((r) => r.type === 'delta' || r.identical);
    const needRows = rows.filter((r) => !(r.identical && !r.rootAbs)); // „bez zmian” bez pliku w oryginale – odtworzone z patcha, nie liczy się
    const problems = [];
    let verified = 0;
    let already = 0;
    let wrong = 0;
    let missing = 0;
    let checked = 0;
    const single = !!root.file;
    for (let i = 0; i < needRows.length; i++) {
      ctx.check();
      const r = needRows[i];
      const e = r.entry;
      if (!r.rootAbs) {
        if (single) continue; // pojedynczy plik pasuje najwyżej do jednego wpisu – reszta to „brak źródła” z założenia
        missing++;
        checked++;
        problems.push({ path: r.path, reason: 'missing', detail: 'brak pliku w wskazanym oryginale' });
        continue;
      }
      checked++;
      const want = e.identical ? e.targetSize : e.sourceSize;
      let state;
      let found = '';
      if (r.rootSize !== want && r.rootSize !== e.targetSize) state = 'size';
      else {
        ctx.progress({ stage: 'verify', label: 'Sprawdzanie sum SHA-256 oryginału', file: r.rootRel, fileIndex: i, fileCount: needRows.length, overall: needRows.length ? i / needRows.length : 1 });
        found = (await C.hashFile(r.rootAbs, ['sha256'], { ctx })).sha256;
        const src = e.sourceSha256 || e.targetSha256;
        if (found === src) state = 'ok';
        else if (e.targetSha256 && found === e.targetSha256) state = 'already';
        else state = 'hash';
      }
      if (state === 'ok') verified++;
      else if (state === 'already') already++;
      else {
        wrong++;
        problems.push({
          path: r.path,
          reason: state,
          expectedSize: want,
          foundSize: r.rootSize,
          detail: state === 'size' ? `inny rozmiar (jest ${r.rootSize} B, powinno być ${want} B)` : 'inna wersja pliku (suma SHA-256 się nie zgadza)',
        });
      }
    }
    const ok = checked > 0 && wrong === 0 && missing === 0;
    let message;
    if (!checked) message = 'Wskazany oryginał nie pasuje do żadnego pliku z tego patcha (brak dopasowania po nazwie ani sumie SHA-256).';
    else if (ok && already === checked) message = `Pliki są już załatane (${already} z ${checked}) – suma SHA-256 zgadza się z wynikiem patcha.`;
    else if (ok) message = `Zgodny z patchem – suma SHA-256 zgadza się dla ${verified + already} z ${checked} plików${already ? ` (w tym ${already} już załatanych)` : ''}.`;
    else {
      const parts = [];
      if (wrong) parts.push(`${wrong} z inną wersją`);
      if (missing) parts.push(`${missing} brakujących`);
      message = `Niezgodny z patchem – ${parts.join(', ')} (sprawdzono ${checked} plików, zgodnych ${verified + already}).`;
    }
    ctx.log(ok ? 'success' : 'warn', message);
    return {
      kind: 'delta',
      ok,
      state: !checked ? 'none-matched' : ok ? (already === checked ? 'already' : 'ok') : 'bad',
      message,
      total: needRows.length,
      checked,
      verified,
      already,
      wrong,
      missing,
      rootIsFile: single,
      method: 'sha256',
      methodLabel: L.METHOD_LABEL.sha256,
      problems: problems.slice(0, 200),
    };
  } finally {
    patch.close();
  }
}

const stamp = () => {
  const d = new Date();
  const z = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}${z(d.getMonth() + 1)}${z(d.getDate())}-${z(d.getHours())}${z(d.getMinutes())}${z(d.getSeconds())}`;
};

async function run(req, ctx) {
  const started = Date.now();
  const { patchFile } = req;
  let rootDir = req.rootDir;
  const mode = req.mode === 'inplace' ? 'inplace' : 'folder';
  const force = !!req.force;
  const backup = req.backup !== false;
  const verifyWritten = req.verifyWritten !== false; // po zapisie wczytaj plik z dysku i porównaj WSZYSTKIE sumy z patcha
  const patch = await patchfile.openPatch(patchFile);
  let work;
  try {
  // folder główny jest wymagany tylko dla patcha z deltami albo w trybie „w miejscu” (tam jest folderem docelowym)
  const needs = describeNeeds(patch.manifest);
  let rootFile = null;
  let originalCheck = null;
  if (patch.lock && !rootDir) throw new Error(NEEDS_ORIGINAL);
  if (needs.requiresOriginal || mode === 'inplace' || rootDir || patch.lock) {
    const root = await resolveRoot(rootDir, 'folder główny (oryginał – folder lub plik)');
    rootDir = root.dir;
    rootFile = root.file;
    if (rootFile) ctx.log('info', `Oryginał: pojedynczy plik ${rootFile}`);
    // (1.10.0) bramka: plik wykonawczy z weryfikacją oryginału nie ruszy żadnego pliku, dopóki oryginał nie jest zgodny
    originalCheck = await checkOriginal(patch, root, ctx, req.options || req);
    if (originalCheck && !originalCheck.ok) throw new Error(originalCheck.message);
  } else rootDir = '';
  if (!needs.requiresOriginal) ctx.log('info', `Ten patch nie wymaga oryginału: ${needs.reason}`);
  let destBase;
  if (mode === 'folder') {
    if (!req.outDir) throw new Error('Nie wskazano folderu wyjściowego.');
    if (rootDir && !rootFile && path.resolve(req.outDir).toLowerCase() === path.resolve(rootDir).toLowerCase()) {
      throw new Error('Folder wyjściowy jest taki sam jak folder główny. Wybierz inny albo użyj trybu „w miejscu”.');
    }
    destBase = req.outDir;
  } else destBase = rootDir;

  if (needs.requiresOriginal) {
    const x = await xdelta.locate();
    ctx.log('info', `xdelta3 ${x.version} (${x.path})`);
  }
    // folder główny zapisany w patchu: w trybie „nowy folder” wynik trafia do <wyjście>/<folder główny>/…
    const rootFolder = safeRootFolder(patch.manifest.rootFolder);
    if (mode === 'folder' && rootFolder && req.useRootFolder !== false) {
      destBase = U.safeJoin(destBase, rootFolder);
      ctx.log('info', `Folder główny z patcha: ${rootFolder}`);
    }
    const p = await plan(patch, rootDir, ctx, req.options, rootFile);
    const rows = p.rows;
    // Struktura folderu zmodyfikowanego (np. romfs/…, exefs/…) – tylko w trybie „nowy folder”.
    // W trybie „w miejscu” pliki trafiają tam, gdzie leży oryginał w folderze głównym.
    const useLayout = mode === 'folder' && req.useLayout !== false;
    let layoutN = 0;
    for (const r of rows) {
      r.finalRel = useLayout && r.layoutRel ? r.layoutRel : r.outRel;
      if (useLayout && r.layoutRel) layoutN++;
    }
    if (layoutN) ctx.log('info', `Struktura folderu zmodyfikowanego z patcha: ${layoutN} plik(ów) trafi do ścieżek zgodnych z folderem źródłowym patcha`);
    else if (mode === 'folder' && req.useLayout !== false) ctx.log('info', 'Patch bez zapisanej struktury (starszy format) – ścieżki wynikowe wg folderu głównego.');
    await U.ensureDir(destBase);
    work = await U.makeWorkDir(destBase);
    const backupRoot = path.join(rootDir, '_xdp_backup', stamp());
    let backupUsed = false;

    let total = 1;
    for (const r of rows) total += (r.type === 'delta' ? (r.sourceSize || 0) + (r.targetSize || 0) : (r.targetSize || 0) * (r.rootAbs ? 2 : 1)) + (verifyWritten ? r.targetSize || 0 : 0);
    let done = 0;
    const report = (label, file, idx, frac) =>
      ctx.progress({
        stage: 'apply',
        label,
        file,
        fileIndex: idx,
        fileCount: rows.length,
        fileFrac: Math.min(1, frac),
        overall: Math.min(0.99, done / total),
      });

    const counts = { patched: 0, added: 0, already: 0, missing: 0, mismatch: 0, failed: 0 };
    const files = [];

    /** (1.9.0) Czy ścieżka wskazuje dokładnie ten plik, który jest oryginałem (tryb „nowy folder” w folderze pliku). */
    const isRootFile = (dest) => !!rootFile && path.resolve(dest).toLowerCase() === path.resolve(rootFile).toLowerCase();
    const copyUnlessSame = async (src, dest) => {
      if (isRootFile(dest) || path.resolve(src).toLowerCase() === path.resolve(dest).toLowerCase()) return;
      await U.ensureDir(path.dirname(dest));
      await fsp.copyFile(src, dest);
    };

    const finalize = async (tmp, outRel) => {
      const dest = U.safeJoin(destBase, outRel);
      if (mode === 'folder' && isRootFile(dest)) {
        throw new Error('Plik wynikowy nadpisałby wskazany oryginał – wybierz inny folder wyjściowy albo tryb „w miejscu”.');
      }
      if (mode === 'inplace' && (await U.exists(dest))) {
        if (backup) {
          const bpath = U.safeJoin(backupRoot, outRel);
          await U.moveFile(dest, bpath);
          backupUsed = true;
          try {
            await U.moveFile(tmp, dest);
          } catch (e) {
            await U.moveFile(bpath, dest).catch(() => {});
            throw e;
          }
          return dest;
        }
        await fsp.unlink(dest);
      }
      await U.moveFile(tmp, dest);
      return dest;
    };

    /** Weryfikacja zapisanego pliku (z dysku) wszystkimi sumami z patcha. */
    const verifyDisk = async (dest, e, label, i) => {
      const want = wantTarget(e);
      let seen = 0;
      const h = await C.hashFile(dest, algosOf(e.targetHashes), {
        ctx,
        onBytes: (n) => {
          done += n;
          seen += n;
          report('Weryfikacja zapisanego pliku', label, i, e.targetSize ? seen / e.targetSize : 1);
        },
      });
      const bad = C.diffHashes(want, h);
      if (bad.length) throw new Error(`Weryfikacja zapisanego pliku nie powiodła się (niezgodne sumy: ${algoNames(bad)})${backupUsed ? ' – oryginał jest w kopii zapasowej' : ''}`);
      return h;
    };

    for (let i = 0; i < rows.length; i++) {
      ctx.check();
      const r = rows[i];
      const e = r.entry;
      const tmp = path.join(work, `o-${i}.tmp`);
      try {
        if (r.status === 'missing') {
          counts.missing++;
          files.push({ path: r.path, status: 'missing', error: 'Nie znaleziono pliku źródłowego w folderze głównym' });
          ctx.log('warn', `✗ brak pliku źródłowego: ${r.path}`);
          done += (r.sourceSize || 0) + (r.targetSize || 0);
          continue;
        }

        if (r.type === 'add' && r.rootAbs) {
          // plik „bez zmian” z patcha, który istnieje w folderze głównym
          const same = (await C.hashFile(r.rootAbs, ['sha256'], { ctx })).sha256;
          done += r.targetSize || 0;
          if (same === e.targetSha256) {
            counts.already++;
            files.push({ path: r.finalRel, status: 'already' });
            ctx.log('info', `= bez zmian: ${r.finalRel}`);
            if (mode === 'folder') await copyUnlessSame(r.rootAbs, U.safeJoin(destBase, r.finalRel));
            continue;
          }
          ctx.log('warn', `! plik w folderze głównym różni się od wersji z patcha – zostanie zastąpiony: ${r.finalRel}`);
        }

        if (r.type === 'add') {
          report('Zapisywanie nowego pliku', r.path, i, 0);
          const rs = await patch.openStream(e.entry);
          const h = C.createHasher(algosOf(e.targetHashes));
          let n = 0;
          await pipeline(
            rs,
            new Transform({
              transform(chunk, _e, cb) {
                if (ctx.cancelled) return cb(new U.CancelError());
                h.update(chunk);
                n += chunk.length;
                done += chunk.length;
                report('Zapisywanie nowego pliku', r.path, i, r.targetSize ? n / r.targetSize : 1);
                cb(null, chunk);
              },
            }),
            fs.createWriteStream(tmp)
          );
          const gotAdd = h.digest();
          const badAdd = C.diffHashes(wantTarget(e), gotAdd);
          if (badAdd.length) throw new Error(`Suma kontrolna nowego pliku się nie zgadza (${algoNames(badAdd)}) – patch uszkodzony?`);
          const destAdd = await finalize(tmp, r.finalRel);
          const hashesAdd = verifyWritten ? await verifyDisk(destAdd, e, r.finalRel, i) : gotAdd;
          counts.added++;
          files.push({ path: r.finalRel, status: 'added', hashes: hashesAdd });
          ctx.log('info', `+ ${r.finalRel}`);
          continue;
        }

        // delta
        let seen = 0;
        const total1 = (r.sourceSize || 0) + (r.targetSize || 0) || 1;
        report('Weryfikacja pliku źródłowego', r.rootRel, i, 0);
        const srcH = await C.hashFile(r.rootAbs, algosOf(e.sourceHashes), {
          ctx,
          onBytes: (n) => {
            done += n;
            seen += n;
            report('Weryfikacja pliku źródłowego', r.rootRel, i, seen / total1);
          },
        });
        done += Math.max(0, (r.sourceSize || 0) - seen);
        const srcSha = srcH.sha256;
        const srcBad = srcSha === e.sourceSha256 ? C.diffHashes(wantSource(e), srcH) : ['sha256'];
        if (srcSha === e.targetSha256) {
          counts.already++;
          files.push({ path: r.finalRel, status: 'already' });
          ctx.log('info', `✓ już załatany: ${r.finalRel}`);
          if (mode === 'folder') await copyUnlessSame(r.rootAbs, U.safeJoin(destBase, r.finalRel));
          done += r.targetSize || 0;
          continue;
        }
        if (srcBad.length && !force) {
          counts.mismatch++;
          files.push({ path: r.finalRel, status: 'mismatch', error: `Plik źródłowy różni się od oryginału użytego do zbudowania patcha (inna wersja?) – niezgodne sumy: ${algoNames(srcBad)}`, hashes: srcH });
          ctx.log('warn', `✗ zła wersja pliku źródłowego (niezgodne sumy: ${algoNames(srcBad)}): ${r.rootRel}`);
          done += r.targetSize || 0;
          continue;
        }
        if (srcBad.length) ctx.log('warn', `! wymuszono patchowanie mimo niezgodnej sumy: ${r.rootRel}`);

        const src = await U.prepareSource(r.rootAbs, ctx);
        let res;
        try {
          const input = await patch.openStream(e.entry);
          let outN = 0;
          res = await xdelta.decode({
            source: src.path,
            input,
            output: tmp,
            options: {
              secondary: 'default',
              srcWindowMB: Math.max(Number(patch.manifest.options && patch.manifest.options.srcWindowMB) || 64, 64),
            },
            ctx,
            onOut: (n) => {
              done += n;
              outN += n;
              report('Stosowanie delty (xdelta3)', r.rootRel, i, ((r.sourceSize || 0) + outN) / total1);
            },
          });
        } finally {
          await src.cleanup();
        }
        if (res.sha256 !== e.targetSha256) {
          await fsp.unlink(tmp).catch(() => {});
          throw new Error('Weryfikacja wyniku nie powiodła się (SHA-256 różni się od oczekiwanego)');
        }
        const destP = await finalize(tmp, r.finalRel);
        const hashesP = verifyWritten ? await verifyDisk(destP, e, r.finalRel, i) : { sha256: res.sha256 };
        counts.patched++;
        files.push({ path: r.finalRel, status: 'patched', hashes: hashesP });
        ctx.log('info', `✓ ${r.finalRel}`);
      } catch (err) {
        if (err.cancelled) throw err;
        counts.failed++;
        files.push({ path: r.finalRel || r.path, status: 'error', error: err.message });
        ctx.log('error', `Błąd przy "${r.path}": ${err.message}`);
        await fsp.unlink(tmp).catch(() => {});
      }
    }

    ctx.progress({ stage: 'done', label: 'Gotowe', overall: 1 }, true);
    const okCount = counts.patched + counts.added + counts.already;
    const ok = counts.failed === 0 && okCount > 0;
    ctx.log(ok ? 'success' : 'warn', `Zakończono: załatane ${counts.patched}, nowe ${counts.added}, już załatane ${counts.already}, brak ${counts.missing}, zła wersja ${counts.mismatch}, błędy ${counts.failed}`);
    return {
      ok,
      mode,
      outDir: destBase,
      backupDir: backupUsed ? backupRoot : null,
      verifiedWritten: verifyWritten,
      rootIsFile: !!rootFile,
      ...(originalCheck ? { originalCheck } : {}),
      counts,
      files,
      durationMs: Date.now() - started,
    };
  } finally {
    patch.close();
    await U.removeDir(work);
  }
}

/**
 * Sprawdza integralność patcha BEZ oryginałów: dla każdego wpisu porównuje CRC-32 z nagłówka ZIP oraz SHA-256
 * zapisane w manifeście (suma delty `entrySha256` albo suma pliku `targetSha256` dla wpisów `add`).
 */
async function verifyPatch({ patchFile }, ctx) {
  if (!patchFile) throw new Error('Nie wskazano pliku patcha.');
  const patch = await patchfile.openPatch(patchFile);
  try {
    const files = patch.manifest.files;
    let total = 1;
    for (const f of files) total += f.patchSize || 0;
    let done = 0;
    const rows = [];
    let bad = 0;
    for (let i = 0; i < files.length; i++) {
      ctx.check();
      const f = files[i];
      const info = patch.entryInfo(f.entry);
      const row = { path: f.path, entry: f.entry, size: f.patchSize || 0, status: 'ok', checks: [] };
      if (!info) {
        row.status = 'bad';
        row.error = 'Brak wpisu w archiwum patcha';
      } else {
        const rs = await patch.openStream(f.entry);
        const h = C.createHasher(['crc32', 'sha256']);
        let seen = 0;
        for await (const chunk of rs) {
          if (ctx.cancelled) throw new U.CancelError();
          h.update(chunk);
          done += chunk.length;
          seen += chunk.length;
          ctx.progress({ stage: 'hash', label: 'Sprawdzanie integralności patcha', file: f.path, fileIndex: i, fileCount: files.length, fileFrac: f.patchSize ? seen / f.patchSize : 1, overall: Math.min(0.99, done / total) });
        }
        const got = h.digest();
        const crcOk = parseInt(got.crc32, 16) === (info.crc32 >>> 0);
        row.checks.push({ algo: 'crc32', ok: crcOk });
        if (!crcOk) row.error = 'CRC-32 wpisu ZIP nie zgadza się (uszkodzony plik patcha)';
        const want = f.type === 'delta' ? f.entrySha256 : f.targetSha256;
        if (want) {
          const shaOk = got.sha256 === want;
          row.checks.push({ algo: 'sha256', ok: shaOk });
          if (!shaOk) row.error = (row.error ? row.error + '; ' : '') + 'SHA-256 wpisu nie zgadza się z manifestem';
        }
        if (f.patchSize && seen !== f.patchSize) row.error = (row.error ? row.error + '; ' : '') + `rozmiar wpisu ${seen} ≠ ${f.patchSize}`;
        if (row.error) row.status = 'bad';
      }
      if (row.status === 'bad') {
        bad++;
        ctx.log('error', `✗ ${f.path}: ${row.error}`);
      }
      rows.push(row);
    }
    ctx.progress({ stage: 'done', label: 'Gotowe', overall: 1 }, true);
    const legacy = files.filter((f) => f.type === 'delta' && !f.entrySha256).length;
    ctx.log(bad ? 'error' : 'success', bad ? `Patch jest USZKODZONY: ${bad} z ${files.length} wpisów nie przeszło kontroli` : `Patch jest nienaruszony (${files.length} wpisów sprawdzono)`);
    if (legacy) ctx.log('info', `${legacy} wpisów delta z patcha w starszym formacie – sprawdzono tylko CRC-32 archiwum ZIP.`);
    return {
      ok: bad === 0,
      checked: files.length,
      bad,
      legacy,
      embedded: !!patch.embedded,
      locked: !!patch.lock,
      rows,
    };
  } finally {
    patch.close();
  }
}

/** Sumy kontrolne samego pliku patcha (.xdp albo całego .exe oraz – dla .exe – wbudowanego patcha osobno). */
async function patchHashes({ patchFile }, ctx) {
  const algos = ['crc32', 'md5', 'sha1', 'sha256'];
  const st = await fsp.stat(patchFile);
  const out = { file: patchFile, size: st.size, hashes: await C.hashFile(patchFile, algos, { ctx }) };
  if (/\.exe$/i.test(patchFile)) {
    const E = require('./exe.cjs');
    const foot = await E.readFooter(patchFile).catch(() => null);
    if (foot && foot.kind === 'old') E.assertSupported(foot, patchFile);
    if (foot) {
      out.payloadSize = foot.payloadLen;
      out.payloadHashes = await C.hashRange(patchFile, foot.stubLen, foot.payloadLen, algos, { ctx });
    }
  }
  return out;
}

module.exports = { inspect, analyze, run, verifyPatch, verifyOriginal, patchHashes, describeNeeds };
