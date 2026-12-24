'use strict';
/**
 * Sumy kontrolne (od 1.5.0): CRC-32, MD5, SHA-1, SHA-256, SHA-512 liczone w jednym przebiegu po pliku.
 * Używane przez: budowę patcha (sumy źródła/wyniku w manifeście), stosowanie (weryfikacja przed i po zapisie),
 * weryfikację integralności patcha oraz zakładkę „Sumy kontrolne” (liczenie, porównywanie, listy sum).
 * Plik nie zależy od Electrona.
 */
const fs = require('fs');
const fsp = fs.promises;
const path = require('path');
const crypto = require('crypto');
const zlib = require('zlib');
const U = require('./util.cjs');

/** Obsługiwane algorytmy: długość zapisu szesnastkowego i etykieta. */
const ALGOS = {
  crc32: { label: 'CRC-32', hex: 8 },
  md5: { label: 'MD5', hex: 32 },
  sha1: { label: 'SHA-1', hex: 40 },
  sha256: { label: 'SHA-256', hex: 64 },
  sha512: { label: 'SHA-512', hex: 128 },
};
const ALL = Object.keys(ALGOS);
/** Dodatkowe sumy zapisywane domyślnie w patchu (SHA-256 jest zawsze). */
const DEFAULT_EXTRA = ['crc32', 'md5', 'sha1'];

/** Filtruje listę algorytmów: tylko znane, bez duplikatów, w stałej kolejności. */
function normAlgos(list, fallback = ['sha256']) {
  const set = new Set(Array.isArray(list) ? list.map((x) => String(x).toLowerCase().replace(/[^a-z0-9]/g, '')) : []);
  const out = ALL.filter((a) => set.has(a));
  return out.length ? out : fallback.slice();
}

// ---- CRC-32 (zlib.crc32 jest w Node ≥ 20.15 / 22.2; poniżej – tablica) ----
let crcTable = null;
function crc32Update(prev, buf) {
  if (typeof zlib.crc32 === 'function') return zlib.crc32(buf, prev) >>> 0;
  if (!crcTable) {
    crcTable = new Uint32Array(256);
    for (let n = 0; n < 256; n++) {
      let c = n;
      for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
      crcTable[n] = c >>> 0;
    }
  }
  let c = ~prev >>> 0;
  for (let i = 0; i < buf.length; i++) c = crcTable[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return ~c >>> 0;
}

/** Tworzy „hasher” liczący wskazane algorytmy naraz. */
function createHasher(algos) {
  const list = normAlgos(algos);
  const hs = {};
  let crc = 0;
  for (const a of list) if (a !== 'crc32') hs[a] = crypto.createHash(a);
  return {
    algos: list,
    update(buf) {
      if (list.includes('crc32')) crc = crc32Update(crc, buf);
      for (const a in hs) hs[a].update(buf);
    },
    digest() {
      const out = {};
      for (const a of list) out[a] = a === 'crc32' ? crc.toString(16).padStart(8, '0') : hs[a].digest('hex');
      return out;
    },
  };
}

function hashBuffer(buf, algos) {
  const h = createHasher(algos);
  h.update(buf);
  return h.digest();
}

/** Liczy sumy pliku (wiele algorytmów w jednym przebiegu). Zwraca { algo: 'hex' }. */
async function hashFile(file, algos, { ctx, onBytes } = {}) {
  const h = createHasher(algos);
  const rs = fs.createReadStream(file, { highWaterMark: 4 * 1024 * 1024 });
  for await (const chunk of rs) {
    if (ctx && ctx.cancelled) {
      rs.destroy();
      throw new U.CancelError();
    }
    h.update(chunk);
    if (onBytes) onBytes(chunk.length);
  }
  return h.digest();
}

/** Zakres pliku [start, start+len) – np. patch wbudowany w .exe. */
async function hashRange(file, start, len, algos, { ctx, onBytes } = {}) {
  const h = createHasher(algos);
  if (len <= 0) return h.digest();
  const rs = fs.createReadStream(file, { start, end: start + len - 1, highWaterMark: 4 * 1024 * 1024 });
  for await (const chunk of rs) {
    if (ctx && ctx.cancelled) {
      rs.destroy();
      throw new U.CancelError();
    }
    h.update(chunk);
    if (onBytes) onBytes(chunk.length);
  }
  return h.digest();
}

// ---- porównywanie ----

/** Czyści wpisaną sumę: spacje, „0x”, dwukropki/myślniki w zapisie „AA:BB:…”, wielkość liter. */
function normHex(s) {
  let t = String(s || '').trim();
  t = t.replace(/^0x/i, '');
  if (/^[0-9a-f]{2}([:\- ][0-9a-f]{2})+$/i.test(t)) t = t.replace(/[:\- ]/g, '');
  return t.replace(/\s+/g, '').toLowerCase();
}

/** Zgaduje algorytm po długości sumy (8 = CRC-32, 32 = MD5, 40 = SHA-1, 64 = SHA-256, 128 = SHA-512). */
function detectAlgo(hex) {
  const h = normHex(hex);
  if (!/^[0-9a-f]+$/.test(h)) return null;
  for (const a of ALL) if (ALGOS[a].hex === h.length) return a;
  return null;
}

/** Porównuje wpisaną sumę ze zbiorem obliczonych sum. */
function matchHash(expected, hashes) {
  const exp = normHex(expected);
  const algo = detectAlgo(exp);
  if (!algo) return { valid: false, matched: false, algo: null, error: 'Nie rozpoznano sumy (oczekiwano CRC-32, MD5, SHA-1, SHA-256 albo SHA-512 w zapisie szesnastkowym).' };
  const actual = hashes[algo];
  if (!actual) return { valid: true, matched: false, algo, error: `Suma ${ALGOS[algo].label} nie została obliczona.` };
  return { valid: true, matched: actual === exp, algo, expected: exp, actual };
}

/**
 * Porównuje sumy z manifestu patcha (`want` = { sha256: '…', crc32: '…' }) z obliczonymi (`have`).
 * Zwraca listę niezgodności, np. ['crc32'].
 */
function diffHashes(want, have) {
  const bad = [];
  for (const a of ALL) {
    const w = want && want[a];
    if (w && have[a] && String(w).toLowerCase() !== have[a]) bad.push(a);
  }
  return bad;
}

// ---- listy sum (sha256sum / md5sum / SFV / BSD) ----

/** Parsuje plik z sumami. Zwraca [{ hash, file, algo }]. */
function parseList(text) {
  const out = [];
  const lines = String(text || '').replace(/^\uFEFF/, '').split(/\r?\n/);
  for (const raw of lines) {
    const line = raw.trim();
    if (!line || line.startsWith('#') || line.startsWith(';')) continue;
    let m = /^(?:MD5|SHA1|SHA-1|SHA256|SHA-256|SHA512|SHA-512|CRC32)\s*\((.+)\)\s*=\s*([0-9a-fA-F]+)$/i.exec(line); // BSD
    if (m) {
      out.push({ hash: normHex(m[2]), file: m[1], algo: detectAlgo(m[2]) });
      continue;
    }
    m = /^\\?([0-9a-fA-F]{32,128})\s+[* ]?(.+)$/.exec(line); // GNU coreutils
    if (m) {
      out.push({ hash: normHex(m[1]), file: m[2], algo: detectAlgo(m[1]) });
      continue;
    }
    m = /^(.+?)\s+([0-9a-fA-F]{8})$/.exec(line); // SFV
    if (m) out.push({ hash: normHex(m[2]), file: m[1], algo: 'crc32' });
  }
  return out;
}

/** Zapisuje listę sum: format 'gnu' (domyślny), 'bsd' albo 'sfv' (tylko CRC-32). */
function formatList(rows, algo, format = 'gnu') {
  const lines = [];
  if (format === 'sfv') lines.push('; Wygenerowano przez XDelta Folder Patcher');
  for (const r of rows) {
    const h = r.hashes && r.hashes[algo];
    if (!h) continue;
    const name = r.rel.replace(/\\/g, '/');
    if (format === 'bsd') lines.push(`${ALGOS[algo].label.replace('-', '')} (${name}) = ${h}`);
    else if (format === 'sfv') lines.push(`${name} ${h}`);
    else lines.push(`${h} *${name}`);
  }
  return lines.join('\r\n') + '\r\n';
}

// ---- operacje wysokiego poziomu ----

/**
 * Liczy sumy plików i/lub folderów (rekurencyjnie).
 * @returns {{ rows: {path:string, rel:string, size:number, hashes:Object}[], totalBytes:number, algos:string[] }}
 */
async function compute({ paths, algos }, ctx) {
  const list = normAlgos(algos, ['crc32', 'md5', 'sha1', 'sha256']);
  const items = [];
  for (const p of paths || []) {
    if (!p) continue;
    let st;
    try {
      st = await fsp.stat(p);
    } catch {
      throw new Error(`Nie istnieje: ${p}`);
    }
    if (st.isDirectory()) {
      ctx.progress({ stage: 'scan', label: 'Skanowanie folderu…', overall: 0 }, true);
      const files = await U.walk(p, { ctx });
      const base = path.basename(path.resolve(p));
      for (const f of files) items.push({ abs: f.abs, rel: `${base}/${f.rel}`, size: f.size });
    } else if (st.isFile()) {
      items.push({ abs: p, rel: path.basename(p), size: st.size });
    }
  }
  if (!items.length) throw new Error('Brak plików do obliczenia sum.');
  let total = 1;
  for (const it of items) total += it.size;
  let done = 0;
  const rows = [];
  for (let i = 0; i < items.length; i++) {
    ctx.check();
    const it = items[i];
    let seen = 0;
    const row = { path: it.abs, rel: it.rel, size: it.size };
    try {
      row.hashes = await hashFile(it.abs, list, {
        ctx,
        onBytes: (n) => {
          done += n;
          seen += n;
          ctx.progress({ stage: 'hash', label: 'Liczenie sum kontrolnych', file: it.rel, fileIndex: i, fileCount: items.length, fileFrac: it.size ? seen / it.size : 1, overall: Math.min(0.99, done / total) });
        },
      });
    } catch (e) {
      if (e.cancelled) throw e;
      row.hashes = {};
      row.error = e.message;
      ctx.log('error', `Błąd przy "${it.rel}": ${e.message}`);
    }
    rows.push(row);
  }
  ctx.progress({ stage: 'done', label: 'Gotowe', overall: 1 }, true);
  ctx.log('success', `Obliczono sumy: ${rows.filter((r) => !r.error).length} plik(ów), algorytmy: ${list.map((a) => ALGOS[a].label).join(', ')}`);
  return { rows, totalBytes: total - 1, algos: list };
}

/** Sprawdza jeden plik względem wpisanej sumy (algorytm wykrywany po długości). */
async function verifyOne({ file, expected }, ctx) {
  const algo = detectAlgo(expected);
  if (!algo) throw new Error('Nie rozpoznano sumy (oczekiwano CRC-32, MD5, SHA-1, SHA-256 albo SHA-512 w zapisie szesnastkowym).');
  const st = await fsp.stat(file).catch(() => null);
  if (!st || !st.isFile()) throw new Error(`Nie istnieje plik: ${file}`);
  let seen = 0;
  const hashes = await hashFile(file, ALL, {
    ctx,
    onBytes: (n) => {
      seen += n;
      ctx.progress({ stage: 'hash', label: 'Liczenie sum kontrolnych', file: path.basename(file), fileIndex: 0, fileCount: 1, fileFrac: st.size ? seen / st.size : 1, overall: Math.min(0.99, st.size ? seen / st.size : 1) });
    },
  });
  ctx.progress({ stage: 'done', label: 'Gotowe', overall: 1 }, true);
  const r = matchHash(expected, hashes);
  ctx.log(r.matched ? 'success' : 'warn', r.matched ? `✓ Suma ${ALGOS[algo].label} zgodna` : `✗ Suma ${ALGOS[algo].label} NIE zgadza się`);
  return { ...r, hashes, size: st.size };
}

/** Weryfikuje foldery/pliki względem listy sum (sha256sum, md5sum, SFV, BSD). */
async function verifyList({ listFile, baseDir }, ctx) {
  const text = await fsp.readFile(listFile, 'utf8');
  const entries = parseList(text);
  if (!entries.length) throw new Error('Nie rozpoznano żadnej sumy w pliku listy.');
  const base = baseDir || path.dirname(listFile);
  let total = 1;
  const stats = [];
  for (const e of entries) {
    let abs = null;
    let size = 0;
    try {
      abs = U.safeJoin(base, e.file.replace(/\\/g, '/'));
      size = (await fsp.stat(abs)).size;
    } catch {
      abs = null;
    }
    stats.push({ abs, size });
    total += size;
  }
  let done = 0;
  const rows = [];
  const counts = { ok: 0, mismatch: 0, missing: 0, unknown: 0 };
  for (let i = 0; i < entries.length; i++) {
    ctx.check();
    const e = entries[i];
    const s = stats[i];
    const row = { rel: e.file, algo: e.algo, expected: e.hash, size: s.size };
    if (!e.algo) {
      row.status = 'unknown';
      row.error = 'Nierozpoznany algorytm (zła długość sumy)';
    } else if (!s.abs) {
      row.status = 'missing';
    } else {
      let seen = 0;
      const h = await hashFile(s.abs, [e.algo], {
        ctx,
        onBytes: (n) => {
          done += n;
          seen += n;
          ctx.progress({ stage: 'hash', label: 'Weryfikacja listy sum', file: e.file, fileIndex: i, fileCount: entries.length, fileFrac: s.size ? seen / s.size : 1, overall: Math.min(0.99, done / total) });
        },
      });
      row.actual = h[e.algo];
      row.status = row.actual === e.hash ? 'ok' : 'mismatch';
    }
    counts[row.status]++;
    rows.push(row);
    if (row.status !== 'ok') ctx.log(row.status === 'missing' ? 'warn' : 'error', `${row.status === 'missing' ? '✗ brak pliku' : '✗ niezgodna suma'}: ${e.file}`);
  }
  ctx.progress({ stage: 'done', label: 'Gotowe', overall: 1 }, true);
  ctx.log(counts.mismatch || counts.missing || counts.unknown ? 'warn' : 'success', `Lista sum: zgodne ${counts.ok}, niezgodne ${counts.mismatch}, brak ${counts.missing}, nierozpoznane ${counts.unknown}`);
  return { rows, counts, baseDir: base, ok: !counts.mismatch && !counts.missing && !counts.unknown };
}

/** Zapisuje listę sum do pliku (format gnu/bsd/sfv). */
async function saveList({ rows, algo, format, outFile }) {
  const a = ALGOS[algo] ? algo : 'sha256';
  const fmt = format === 'sfv' ? 'sfv' : format === 'bsd' ? 'bsd' : 'gnu';
  if (!outFile) throw new Error('Nie wskazano pliku wyjściowego.');
  const useAlgo = fmt === 'sfv' ? 'crc32' : a;
  const text = formatList(rows, useAlgo, fmt);
  await fsp.mkdir(path.dirname(outFile), { recursive: true });
  await fsp.writeFile(outFile, text, 'utf8');
  return { outFile, lines: text.split(/\r?\n/).filter(Boolean).length };
}

module.exports = {
  ALGOS,
  ALL,
  DEFAULT_EXTRA,
  normAlgos,
  createHasher,
  hashBuffer,
  hashFile,
  hashRange,
  normHex,
  detectAlgo,
  matchHash,
  diffHashes,
  parseList,
  formatList,
  compute,
  verifyOne,
  verifyList,
  saveList,
};
