'use strict';
/**
 * Weryfikacja oryginału (od 1.10.0) – 3. rodzaj patcha: „ORYGINAŁ INNY + ZMODYFIKOWANE PLIKI” (tylko plik .xdp, bez .exe).
 *
 * Przy budowie patcha wskazano oryginał: DOWOLNY plik, wiele plików albo folder ze strukturą podfolderów (skróty, inne gry itp. –
 * nie musi mieć nic wspólnego ze zmodyfikowanymi plikami). Jego opis trafia do manifestu patcha (`manifest.lock`, format v5);
 * dla zgodności wstecznej ten sam opis może leżeć też w pliku .exe (stopka `XDPEXE03`, patrz exe.cjs):
 *
 *   {
 *     "kind": "xdp-original", "version": 1,
 *     "method": "sha256" | "size",          // jak porównywać: suma kontrolna SHA-256 albo (szybko) sam rozmiar
 *     "rootType": "folder" | "file",        // czym był wskazany oryginał
 *     "rootName": "NazwaFolderu",
 *     "createdAt": "ISO", "createdWith": "…",
 *     "files": [ { "path": "data/maps/level1.bin", "size": 123, "sha256": "…" } ]
 *   }
 *
 * Przy uruchomieniu użytkownik wskazuje „Oryginał” (folder albo plik) – normalne pole programu.
 * `verify` porównuje go z opisem. Zgodność = zezwolenie na zastosowanie patcha; niezgodność = patch nie rusza żadnego pliku.
 *
 * Zasady dopasowania (muszą być identyczne w lite/XdpLite.cs → Engine.VerifyOriginal):
 *  - oryginał = FOLDER: dla każdego wpisu szukamy plików o tej samej nazwie (bez wielkości liter), z najdłuższym wspólnym
 *    „ogonem” ścieżki; wpis jest zgodny, gdy KTÓRYKOLWIEK kandydat o najlepszym ogonie ma ten sam rozmiar (i sumę przy `sha256`).
 *    Wszystkie wpisy muszą być zgodne.
 *  - oryginał = POJEDYNCZY PLIK: zgodność z KTÓRYMKOLWIEK wpisem (ta sama nazwa albo – gdy nazwa inna – ten sam rozmiar i suma).
 *    Tak samo jak przy stosowaniu patcha na jednym pliku (1.9.0) pozostałe wpisy nie są sprawdzane.
 */
const path = require('path');
const U = require('./util.cjs');
const C = require('./checksum.cjs');

const fs = require('fs');
const KIND = 'xdp-original';
const METHODS = ['sha256', 'size'];
const METHOD_LABEL = { sha256: 'suma kontrolna SHA-256', size: 'rozmiar plików (szybko)' };

/** Tworzy opis oryginału z listy `{ path, size, sha256 }`. */
function build({ files, method, rootType, rootName, createdWith }) {
  const m = METHODS.includes(method) ? method : 'sha256';
  const list = (files || [])
    .map((f) => ({ path: String(f.path).replace(/\\/g, '/'), size: Number(f.size) || 0, ...(f.sha256 ? { sha256: String(f.sha256).toLowerCase() } : {}) }))
    .sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
  if (!list.length) throw new Error('Brak plików oryginału do zapisania w pliku wykonawczym.');
  if (m === 'sha256' && list.some((f) => !f.sha256)) throw new Error('Brak sumy SHA-256 dla części plików oryginału.');
  return {
    kind: KIND,
    version: 1,
    method: m,
    rootType: rootType === 'file' ? 'file' : 'folder',
    rootName: rootName || '',
    createdAt: new Date().toISOString(),
    createdWith: createdWith || 'XDelta Folder Patcher',
    files: list,
  };
}

/** Sprawdza i normalizuje opis wczytany z pliku .exe. */
function normalize(lock) {
  if (!lock || lock.kind !== KIND) throw new Error('Opis oryginału w pliku .exe jest nieprawidłowy (brak znacznika „xdp-original”).');
  if (!Array.isArray(lock.files) || !lock.files.length) throw new Error('Opis oryginału w pliku .exe jest pusty.');
  return {
    ...lock,
    method: METHODS.includes(lock.method) ? lock.method : 'sha256',
    rootType: lock.rootType === 'file' ? 'file' : 'folder',
    files: lock.files.map((f) => ({ path: String(f.path || '').replace(/\\/g, '/'), size: Number(f.size) || 0, sha256: f.sha256 ? String(f.sha256).toLowerCase() : '' })),
  };
}

/** Krótki opis do interfejsu (bez listy plików). */
function describe(lock) {
  if (!lock) return null;
  let total = 0;
  for (const f of lock.files) total += f.size;
  return {
    method: lock.method,
    methodLabel: METHOD_LABEL[lock.method],
    rootType: lock.rootType,
    rootName: lock.rootName || '',
    fileCount: lock.files.length,
    totalSize: total,
  };
}

/**
 * (1.10.0) Buduje opis z DOWOLNEGO oryginału (folder ze strukturą albo pojedynczy plik): skanuje pliki, zapisuje rozmiary
 * i – przy `method:'sha256'` – sumy SHA-256. `exclude` = ścieżki bezwzględne do pominięcia (np. tworzony właśnie patch).
 */
async function scan({ originalPath, method, ignore, exclude, ctx, createdWith }) {
  const st = await fs.promises.stat(originalPath).catch(() => null);
  if (!st) throw new Error(`Nie istnieje: oryginał (${originalPath})`);
  const m = METHODS.includes(method) ? method : 'sha256';
  const skip = new Set((exclude || []).map((x) => path.resolve(x).toLowerCase()));
  let files;
  let rootType = 'folder';
  if (st.isFile()) {
    rootType = 'file';
    files = [{ rel: path.basename(originalPath), abs: originalPath, size: st.size }];
  } else if (st.isDirectory()) {
    if (ctx) ctx.progress({ stage: 'scan', label: 'Skanowanie oryginału…', overall: 0 }, true);
    files = (await U.walk(originalPath, { ignore: ignore || (() => false), ctx })).filter((f) => !skip.has(path.resolve(f.abs).toLowerCase()));
  } else throw new Error(`Nieobsługiwany typ ścieżki: oryginał (${originalPath})`);
  if (!files.length) throw new Error('Wskazany oryginał nie zawiera żadnych plików – nie ma czego porównywać.');
  let total = 0;
  for (const f of files) total += f.size;
  let done = 0;
  const list = [];
  for (let i = 0; i < files.length; i++) {
    if (ctx) ctx.check();
    const f = files[i];
    const entry = { path: f.rel, size: f.size };
    if (m === 'sha256') {
      entry.sha256 = (
        await C.hashFile(f.abs, ['sha256'], {
          ctx,
          onBytes: (n) => {
            done += n;
            if (ctx) ctx.progress({ stage: 'hash', label: 'Sumy kontrolne oryginału', file: f.rel, fileIndex: i, fileCount: files.length, overall: total ? Math.min(1, done / total) : 1 });
          },
        })
      ).sha256;
    }
    list.push(entry);
  }
  return build({ files: list, method: m, rootType, rootName: rootType === 'file' ? path.basename(originalPath) : path.basename(path.resolve(originalPath)), createdWith });
}

const lowerParts = (rel) => rel.split('/').map((s) => s.toLowerCase());

function tail(a, b) {
  let n = 0;
  while (n < a.length && n < b.length && a[a.length - 1 - n] === b[b.length - 1 - n]) n++;
  return n;
}

/**
 * Porównuje oryginał z opisem.
 * @param lock  opis z pliku .exe
 * @param root  { dir, file } – wynik `apply.resolveRoot` (file = null dla folderu)
 * @returns { ok, method, total, checked, verified, problems[], rootIsFile, message }
 */
async function verify(lock, root, { ctx, ignore } = {}) {
  const method = lock.method;
  const useHash = method === 'sha256';
  const rootIsFile = !!root.file;
  const log = (lvl, msg) => ctx && ctx.log(lvl, msg);
  let files;
  if (rootIsFile) {
    const st = await require('fs').promises.stat(root.file);
    files = [{ rel: path.basename(root.file), abs: root.file, size: st.size }];
  } else {
    if (ctx) ctx.progress({ stage: 'scan', label: 'Sprawdzanie oryginału – skanowanie…', overall: 0 }, true);
    files = await U.walk(root.dir, { ignore: ignore || (() => false), ctx });
  }
  for (const f of files) f.lparts = lowerParts(f.rel);
  const byName = new Map();
  for (const f of files) {
    const k = f.lparts[f.lparts.length - 1];
    if (!byName.has(k)) byName.set(k, []);
    byName.get(k).push(f);
  }
  const cache = new Map();
  const total = lock.files.length;
  let seen = 0;
  const sha = async (f) => {
    if (cache.has(f.abs)) return cache.get(f.abs);
    const h = (await C.hashFile(f.abs, ['sha256'], { ctx })).sha256;
    cache.set(f.abs, h);
    return h;
  };
  const same = async (f, e) => {
    if (f.size !== e.size) return false;
    if (!useHash) return true;
    return (await sha(f)) === e.sha256;
  };
  const report = (label, rel) =>
    ctx && ctx.progress({ stage: 'verify', label, file: rel, fileIndex: seen, fileCount: total, overall: total ? seen / total : 1 });
  const problems = [];
  let verified = 0;
  let checked = 0;

  if (rootIsFile) {
    const f = files[0];
    const fl = f.lparts[f.lparts.length - 1];
    let hit = null;
    // 1) wpis o tej samej nazwie; 2) przemianowany plik – po rozmiarze i sumie
    const named = lock.files.filter((e) => lowerParts(e.path).pop() === fl);
    for (const e of named) if (!hit && (await same(f, e))) hit = e;
    if (!hit && !named.length) for (const e of lock.files) if (!hit && e.size === f.size && (await same(f, e))) hit = e;
    checked = 1;
    if (hit) verified = 1;
    else {
      const e0 = named[0] || null;
      problems.push({
        path: f.rel,
        reason: e0 ? (e0.size !== f.size ? 'size' : 'hash') : 'unknown',
        expectedSize: e0 ? e0.size : undefined,
        foundSize: f.size,
        detail: e0 ? 'ten plik nie jest tym, który wskazano przy budowie patcha' : 'plik nie występuje na liście oryginału tego patcha',
      });
    }
  } else {
    for (const e of lock.files) {
      if (ctx) ctx.check();
      seen++;
      report(useHash ? 'Sprawdzanie sum kontrolnych oryginału' : 'Sprawdzanie rozmiarów oryginału', e.path);
      checked++;
      const el = lowerParts(e.path);
      const cands = byName.get(el[el.length - 1]) || [];
      if (!cands.length) {
        problems.push({ path: e.path, reason: 'missing', expectedSize: e.size, detail: 'brak pliku w wskazanym oryginale' });
        continue;
      }
      let best = 0;
      for (const c of cands) best = Math.max(best, tail(el, c.lparts));
      const tier = cands.filter((c) => tail(el, c.lparts) === best);
      let ok = false;
      for (const c of tier) {
        if (await same(c, e)) {
          ok = true;
          break;
        }
      }
      if (ok) verified++;
      else {
        const c0 = tier[0];
        const sizeBad = !tier.some((c) => c.size === e.size);
        problems.push({
          path: e.path,
          reason: sizeBad ? 'size' : 'hash',
          expectedSize: e.size,
          foundSize: c0.size,
          detail: sizeBad ? `inny rozmiar (jest ${c0.size} B, powinno być ${e.size} B)` : 'inna zawartość (suma SHA-256 się nie zgadza)',
        });
      }
    }
  }
  const ok = problems.length === 0;
  let message;
  if (ok) {
    message = rootIsFile
      ? `Oryginał zgodny – wskazany plik jest jednym z plików, do których zbudowano patch (${METHOD_LABEL[method]}).`
      : `Oryginał zgodny – sprawdzono ${verified} z ${total} plików (${METHOD_LABEL[method]}).`;
  } else {
    const first = problems
      .slice(0, 5)
      .map((p) => `• ${p.path} – ${p.detail}`)
      .join('\n');
    message =
      `Wskazany oryginał nie jest zgodny z tym, do którego zbudowano patch (${METHOD_LABEL[method]}): ` +
      `${problems.length} z ${checked} sprawdzanych ${rootIsFile ? 'plików' : 'wpisów'} nie pasuje.\n${first}` +
      (problems.length > 5 ? `\n… i ${problems.length - 5} kolejnych.` : '');
  }
  log(ok ? 'success' : 'error', message.split('\n')[0]);
  return { ok, method, methodLabel: METHOD_LABEL[method], total, checked, verified, problems: problems.slice(0, 200), problemCount: problems.length, rootIsFile, message };
}

module.exports = { KIND, METHODS, METHOD_LABEL, build, scan, normalize, describe, verify };
