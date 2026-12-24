'use strict';
/**
 * Wspólne narzędzia rdzenia: skanowanie folderów, hashowanie, ścieżki, anulowanie.
 * Plik nie zależy od Electrona – można go testować zwykłym Node (scripts/selftest.cjs).
 */
const fs = require('fs');
const fsp = fs.promises;
const path = require('path');
const os = require('os');
const crypto = require('crypto');

class CancelError extends Error {
  constructor() {
    super('Operacja została anulowana');
    this.name = 'CancelError';
    this.cancelled = true;
  }
}

/** Kontekst zadania: anulowanie + raportowanie postępu/logów (z ograniczaniem częstotliwości). */
function createContext({ onProgress, onLog } = {}) {
  let last = 0;
  const ctx = {
    cancelled: false,
    child: null,
    cancel() {
      ctx.cancelled = true;
      if (ctx.child) {
        try {
          ctx.child.kill();
        } catch {
          /* ignore */
        }
      }
    },
    check() {
      if (ctx.cancelled) throw new CancelError();
    },
    progress(data, force = false) {
      const now = Date.now();
      if (!force && now - last < 80) return;
      last = now;
      if (onProgress) onProgress(data);
    },
    log(level, message) {
      if (onLog) onLog({ level, message, time: Date.now() });
    },
  };
  return ctx;
}

const toPosix = (p) => p.split(path.sep).join('/');
const isAscii = (s) => /^[\x20-\x7e]*$/.test(s);

/** Zamiana prostego wzorca glob (* ** ?) na RegExp. */
function globToRegex(glob) {
  let re = '';
  for (let i = 0; i < glob.length; i++) {
    const c = glob[i];
    if (c === '*') {
      if (glob[i + 1] === '*') {
        re += '.*';
        i++;
      } else re += '[^/]*';
    } else if (c === '?') re += '[^/]';
    else re += c.replace(/[.+^${}()|[\]\\]/g, '\\$&');
  }
  return new RegExp('^' + re + '$', 'i');
}

/** Kompiluje listę wzorców ignorowania (po jednym w linii). */
function compileIgnore(text) {
  const rules = [];
  for (let line of String(text || '').split(/\r?\n/)) {
    line = line.trim();
    if (!line || line.startsWith('#')) continue;
    let dirOnly = false;
    if (line.endsWith('/')) {
      dirOnly = true;
      line = line.slice(0, -1);
    }
    line = line.replace(/^\.?\//, '');
    rules.push({ re: globToRegex(line), full: line.includes('/'), dirOnly });
  }
  return (rel, name, isDir) => {
    for (const r of rules) {
      if (r.dirOnly && !isDir) continue;
      if (r.re.test(r.full ? rel : name)) return true;
    }
    return false;
  };
}

/**
 * Rekurencyjnie skanuje folder. Zwraca pliki posortowane po ścieżce względnej (separator "/").
 * Symlinki do plików są traktowane jak pliki, symlinki do folderów są pomijane (ochrona przed pętlami).
 */
async function walk(root, { ignore, ctx } = {}) {
  const isIgnored = ignore || (() => false);
  const out = [];
  const stack = [''];
  while (stack.length) {
    const relDir = stack.pop();
    const absDir = relDir ? path.join(root, ...relDir.split('/')) : root;
    let entries;
    try {
      entries = await fsp.readdir(absDir, { withFileTypes: true });
    } catch (e) {
      if (ctx) ctx.log('warn', `Nie można odczytać folderu: ${absDir} (${e.code || e.message})`);
      continue;
    }
    if (ctx) ctx.check();
    for (const d of entries) {
      const rel = relDir ? `${relDir}/${d.name}` : d.name;
      const abs = path.join(absDir, d.name);
      if (d.isDirectory()) {
        if (!isIgnored(rel, d.name, true)) stack.push(rel);
      } else if (d.isFile() || d.isSymbolicLink()) {
        if (isIgnored(rel, d.name, false)) continue;
        try {
          const st = await fsp.stat(abs);
          if (!st.isFile()) continue;
          out.push({ rel, abs, size: st.size, mtimeMs: st.mtimeMs });
        } catch {
          /* uszkodzony symlink itp. */
        }
      }
    }
  }
  out.sort((a, b) => (a.rel < b.rel ? -1 : a.rel > b.rel ? 1 : 0));
  return out;
}

/** SHA-256 pliku (strumieniowo). onBytes(n) – raport postępu. */
function hashFile(file, { ctx, onBytes } = {}) {
  return new Promise((resolve, reject) => {
    const h = crypto.createHash('sha256');
    const rs = fs.createReadStream(file, { highWaterMark: 4 * 1024 * 1024 });
    rs.on('data', (chunk) => {
      if (ctx && ctx.cancelled) {
        rs.destroy();
        return reject(new CancelError());
      }
      h.update(chunk);
      if (onBytes) onBytes(chunk.length);
    });
    rs.on('error', reject);
    rs.on('end', () => resolve(h.digest('hex')));
  });
}

async function exists(p) {
  try {
    await fsp.access(p);
    return true;
  } catch {
    return false;
  }
}

async function ensureDir(dir) {
  await fsp.mkdir(dir, { recursive: true });
}

/** Przenosi plik (rename, a przy EXDEV kopiuje + usuwa). */
async function moveFile(src, dst) {
  await ensureDir(path.dirname(dst));
  try {
    await fsp.rename(src, dst);
  } catch (e) {
    if (e.code === 'EXDEV' || e.code === 'EPERM' || e.code === 'EBUSY') {
      await fsp.copyFile(src, dst);
      await fsp.unlink(src);
    } else throw e;
  }
}

/** Bezpieczne łączenie ścieżki bazowej z relatywną (blokuje "..", ścieżki absolutne, dyski). */
function safeJoin(base, rel) {
  const parts = String(rel).split(/[\\/]+/).filter((p) => p !== '' && p !== '.');
  if (!parts.length) throw new Error(`Pusta ścieżka w patchu: "${rel}"`);
  for (const p of parts) {
    if (p === '..' || /^[a-zA-Z]:$/.test(p) || p.includes(':')) {
      throw new Error(`Niebezpieczna ścieżka w patchu: "${rel}"`);
    }
  }
  const full = path.join(base, ...parts);
  const baseResolved = path.resolve(base);
  const rr = path.resolve(full);
  if (rr !== baseResolved && !rr.startsWith(baseResolved + path.sep)) {
    throw new Error(`Ścieżka wychodzi poza folder docelowy: "${rel}"`);
  }
  return full;
}

async function makeWorkDir(baseDir, prefix = '.xdp-work-') {
  await ensureDir(baseDir);
  return fsp.mkdtemp(path.join(baseDir, prefix));
}

async function removeDir(dir) {
  if (!dir) return;
  try {
    await fsp.rm(dir, { recursive: true, force: true });
  } catch {
    /* ignore */
  }
}

/**
 * xdelta3.exe (kompilacja MinGW) otwiera pliki przez WinAPI w wersji ANSI, więc ścieżki ze znakami
 * spoza ASCII mogą nie działać. Plik źródłowy (-s) musi być podany jako ścieżka, więc dla takich
 * ścieżek tworzymy twardy link (lub kopię) w folderze o nazwie ASCII. Pozostałe pliki idą strumieniami.
 */
let asciiDirCache = null;
async function getAsciiWorkDir(hintPath) {
  if (asciiDirCache && (await exists(asciiDirCache))) return asciiDirCache;
  const cands = [];
  if (hintPath) cands.push(path.join(path.parse(path.resolve(hintPath)).root, '.xdp-ascii'));
  cands.push(path.join(os.tmpdir(), 'xdp-ascii'));
  if (process.env.ProgramData) cands.push(path.join(process.env.ProgramData, 'xdp-ascii'));
  if (process.env.SystemDrive) cands.push(path.join(process.env.SystemDrive + '\\', 'xdp-ascii'));
  for (const c of cands) {
    if (!isAscii(c)) continue;
    try {
      await ensureDir(c);
      asciiDirCache = c;
      return c;
    } catch {
      /* próbuj następny */
    }
  }
  throw new Error('Nie można utworzyć folderu roboczego o nazwie ASCII (potrzebnego dla xdelta3).');
}

let linkCounter = 0;
async function prepareSource(file, ctx) {
  const needs = process.env.XDP_FORCE_ASCII === '1' || (process.platform === 'win32' && !isAscii(file));
  if (!needs) return { path: file, cleanup: async () => {} };
  const dir = await getAsciiWorkDir(file);
  const dst = path.join(dir, `src-${process.pid}-${Date.now()}-${linkCounter++}.bin`);
  try {
    await fsp.link(file, dst);
  } catch {
    if (ctx) ctx.log('info', `Kopiuję plik źródłowy do ścieżki ASCII (nazwa zawiera znaki specjalne): ${path.basename(file)}`);
    await fsp.copyFile(file, dst);
  }
  return {
    path: dst,
    cleanup: async () => {
      try {
        await fsp.unlink(dst);
      } catch {
        /* ignore */
      }
    },
  };
}

module.exports = {
  CancelError,
  createContext,
  toPosix,
  isAscii,
  compileIgnore,
  walk,
  hashFile,
  exists,
  ensureDir,
  moveFile,
  safeJoin,
  makeWorkDir,
  removeDir,
  prepareSource,
};
