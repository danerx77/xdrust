'use strict';
/**
 * Wrapper na xdelta3 (https://github.com/jmacd/xdelta).
 * - szuka binarki (zasoby aplikacji, folder bin/, zmienna XDELTA3_PATH, PATH),
 * - encode: xdelta3 -e -s <źródło> < nowy > patch
 * - decode: xdelta3 -d -s <źródło> < patch > wynik
 * - od wersji 3.3.0 dodajemy -a (wyłączenie „armor”, które wymaga plików seekable – my używamy strumieni)
 * Pliki wejściowe/wyjściowe idą strumieniami (stdin/stdout), dzięki czemu mamy postęp w bajtach
 * i unikamy problemów ze znakami narodowymi w ścieżkach na Windows.
 */
const fs = require('fs');
const path = require('path');
const crypto = require('crypto');
const { spawn } = require('child_process');
const { Transform } = require('stream');
const { CancelError } = require('./util.cjs');

const EXE = process.platform === 'win32' ? 'xdelta3.exe' : 'xdelta3';
let cached = null;

function candidatePaths() {
  const list = [];
  if (process.env.XDELTA3_PATH) list.push(process.env.XDELTA3_PATH);
  if (process.resourcesPath) list.push(path.join(process.resourcesPath, 'bin', EXE));
  list.push(path.join(__dirname, '..', '..', 'bin', EXE));
  list.push(path.join(process.cwd(), 'bin', EXE));
  return list;
}

function execVersion(bin) {
  return new Promise((resolve) => {
    let out = '';
    let child;
    try {
      child = spawn(bin, ['-V'], { windowsHide: true });
    } catch {
      return resolve(null);
    }
    child.stdout.on('data', (d) => (out += d));
    child.stderr.on('data', (d) => (out += d));
    child.on('error', () => resolve(null));
    child.on('close', () => {
      const m = /Xdelta version ([\d.]+)/i.exec(out) || /xdelta3?\s+([\d.]+)/i.exec(out);
      resolve(m ? m[1] : out.trim() ? out.trim().split(/\r?\n/)[0] : null);
    });
  });
}

/** Zwraca { path, version } albo rzuca błąd z instrukcją. */
async function locate(force = false) {
  if (cached && !force) return cached;
  const tried = [];
  for (const p of candidatePaths()) {
    if (!fs.existsSync(p)) continue;
    const v = await execVersion(p);
    tried.push(p);
    if (v) {
      cached = { path: p, version: v };
      return cached;
    }
  }
  const v = await execVersion(EXE);
  if (v) {
    cached = { path: EXE, version: v };
    return cached;
  }
  throw new Error(
    `Nie znaleziono xdelta3 (${EXE}). Uruchom "node scripts/get-xdelta.cjs" (pobierze plik do folderu bin/) ` +
      `albo ustaw zmienną XDELTA3_PATH.`
  );
}

/** xdelta >= 3.3.0 domyślnie włącza „armor” (BLAKE3 całego pliku), które wymaga plików, a nie potoków stdin/stdout. */
function supportsNoArmor(version) {
  const m = /^(\d+)\.(\d+)/.exec(String(version || ''));
  if (!m) return false;
  const maj = Number(m[1]);
  const min = Number(m[2]);
  return maj > 3 || (maj === 3 && min >= 3);
}

function buildArgs(mode, source, opts = {}) {
  const a = [mode === 'encode' ? '-e' : '-d', '-c', '-f'];
  if (opts.noArmor) a.push('-a');
  if (mode === 'encode') {
    const level = Number.isInteger(opts.level) ? Math.min(9, Math.max(0, opts.level)) : 6;
    a.push(`-${level}`);
    if (opts.checksum === false) a.push('-n');
  }
  if (opts.secondary && opts.secondary !== 'default') a.push('-S', opts.secondary);
  if (opts.srcWindowMB && Number(opts.srcWindowMB) > 0) {
    a.push('-B', String(Math.floor(Number(opts.srcWindowMB) * 1024 * 1024)));
  }
  if (source) a.push('-s', source);
  return a;
}

/**
 * Uruchamia xdelta3.
 * @param {object} o
 * @param {'encode'|'decode'} o.mode
 * @param {string|null} o.source  ścieżka źródła (ASCII-safe) lub null
 * @param {string|import('stream').Readable} o.input  plik albo strumień na stdin
 * @param {string} o.output  plik wyjściowy
 * @param {function} o.onIn   (bajty) odczytane z wejścia
 * @param {function} o.onOut  (bajty) zapisane na wyjściu
 * @returns {Promise<{sha256:string, bytes:number}>} hash i rozmiar wyniku
 */
async function run(o) {
  const x = await locate();
  const ctx = o.ctx;
  if (ctx) ctx.check();
  const args = buildArgs(o.mode, o.source, { ...(o.options || {}), noArmor: supportsNoArmor(x.version) });
  return new Promise((resolve, reject) => {
    const child = spawn(x.path, args, { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] });
    if (ctx) ctx.child = child;
    let stderr = '';
    let settled = false;
    let outBytes = 0;
    const hash = crypto.createHash('sha256');
    const input = typeof o.input === 'string' ? fs.createReadStream(o.input, { highWaterMark: 4 * 1024 * 1024 }) : o.input;
    const ws = fs.createWriteStream(o.output, { highWaterMark: 4 * 1024 * 1024 });

    let exitCode = null;
    let wsDone = false;

    const fail = (err) => {
      if (settled) return;
      settled = true;
      try {
        child.kill();
      } catch {
        /* ignore */
      }
      try {
        input.destroy();
      } catch {
        /* ignore */
      }
      ws.destroy();
      if (ctx) ctx.child = null;
      fs.unlink(o.output, () => reject(err));
    };
    const maybeDone = () => {
      if (settled || exitCode === null || !wsDone) return;
      settled = true;
      if (ctx) ctx.child = null;
      if (ctx && ctx.cancelled) return fs.unlink(o.output, () => reject(new CancelError()));
      if (exitCode !== 0) {
        const msg = stderr.trim().split(/\r?\n/).slice(-4).join(' | ') || `kod wyjścia ${exitCode}`;
        return fs.unlink(o.output, () => reject(new Error(`xdelta3: ${msg}`)));
      }
      resolve({ sha256: hash.digest('hex'), bytes: outBytes });
    };

    child.on('error', (e) => fail(new Error(`Nie można uruchomić xdelta3: ${e.message}`)));
    child.stderr.on('data', (d) => {
      if (stderr.length < 8000) stderr += d.toString('utf8');
    });
    child.on('close', (code) => {
      exitCode = code === null ? -1 : code;
      maybeDone();
    });

    input.on('error', (e) => fail(e));
    child.stdin.on('error', () => {
      /* EPIPE gdy xdelta zakończy wcześniej – błąd zgłosi kod wyjścia */
    });
    input.on('data', (c) => {
      if (ctx && ctx.cancelled) return fail(new CancelError());
      if (o.onIn) o.onIn(c.length);
    });
    input.pipe(child.stdin);

    const counter = new Transform({
      transform(chunk, _enc, cb) {
        hash.update(chunk);
        outBytes += chunk.length;
        if (o.onOut) o.onOut(chunk.length);
        cb(null, chunk);
      },
    });
    child.stdout.pipe(counter).pipe(ws);
    ws.on('error', (e) => fail(e));
    ws.on('finish', () => {
      wsDone = true;
      maybeDone();
    });
  });
}

const encode = (o) => run({ ...o, mode: 'encode' });
const decode = (o) => run({ ...o, mode: 'decode' });

module.exports = { locate, encode, decode, buildArgs, supportsNoArmor };
