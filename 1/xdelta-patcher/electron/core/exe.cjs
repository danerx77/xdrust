'use strict';
/**
 * Samodzielny patcher .exe (od 1.4.0) oraz – tylko dla zgodności wstecznej – PLIK WYKONAWCZY Z OPISEM ORYGINAŁU (XDPEXE03, 1.10.0).
 * UWAGA: od 1.10.0 3. rodzaj patcha („Oryginał inny + zmodyfikowane pliki”) NIE tworzy już .exe – opis oryginału leży w manifeście .xdp
 * (`manifest.lock`, format v5). Stopka XDPEXE03 jest nadal czytana i można ją zapisać przez `makeExe({ lock })`, ale UI jej nie używa.
 *
 * Wszystkie warianty mają tę samą 16-bajtową stopkę:
 *
 *   [ bajty XDelta-Patcher-Lite.exe ][ payload ][ int64 LE: długość payloadu ][ 8 bajtów ASCII: znacznik ]
 *
 *   1. SAMODZIELNY PATCHER – znacznik "XDPEXE01", payload = plik .xdp (patch jest WEWNĄTRZ .exe):
 *        [ stub ][ bajty .xdp ][ len ][ "XDPEXE01" ]
 *   2. PLIK WYKONAWCZY Z WERYFIKACJĄ ORYGINAŁU – znacznik "XDPEXE03", payload = patch + lista plików oryginału:
 *        [ stub ][ bajty .xdp ][ lista oryginału (JSON) ][ int64 LE: długość .xdp ][ int64 LE: długość payloadu ][ "XDPEXE03" ]
 *      Do budowy patcha wskazano oryginał (plik, wiele plików albo folder ze strukturą). Jego opis – ścieżki względne,
 *      rozmiary i sumy SHA-256 (albo tylko rozmiary) – leży w .exe. Przy uruchomieniu użytkownik wskazuje „Oryginał”
 *      jak zawsze, a program PORÓWNUJE go z opisem (lock.cjs) i dopiero przy zgodności zezwala na zastosowanie patcha.
 *   (XDPEXE02 – „klucz” z wersji 1.8/1.9 – nie jest już obsługiwany; plik zgłasza czytelny błąd.)
 *
 * Dla czytników patcha plik XDPEXE03 wygląda jak XDPEXE01: `readFooter` zwraca okno patcha
 * ([stubLen, stubLen+payloadLen)), a dodatkowo `lockLen` (długość listy oryginału).
 * Format stopki jest zgodny z lite/XdpLite.cs (Engine.ReadFooter / MakeSelfExtractor / MakeLockedExe).
 * Zmiana = zmiana w obu miejscach (+ test --selfcheck w scripts/litetest).
 */
const fs = require('fs');
const fsp = fs.promises;
const path = require('path');
const L = require('./lock.cjs');

const MAGIC = 'XDPEXE01';
const MAGIC_LOCK = 'XDPEXE03';
const MAGIC_OLD = 'XDPEXE02'; // dawny „klucz” (1.8–1.9) – tylko rozpoznawany, by zgłosić błąd
const FOOTER = 16;

/**
 * Czyta stopkę pliku. Zwraca { stubLen, payloadLen, lockLen, locked, kind:'patch', magic } albo null.
 * `payloadLen` to ZAWSZE długość samego patcha .xdp (dla XDPEXE03 bez listy oryginału).
 * Dla XDPEXE02 zwraca { kind:'old' } (nieobsługiwany format).
 */
async function readFooter(file) {
  const fh = await fsp.open(file, 'r');
  try {
    const st = await fh.stat();
    if (st.size < FOOTER + 4) return null;
    const buf = Buffer.alloc(FOOTER);
    await fh.read(buf, 0, FOOTER, st.size - FOOTER);
    const magic = buf.toString('ascii', 8, 16);
    if (magic !== MAGIC && magic !== MAGIC_LOCK && magic !== MAGIC_OLD) return null;
    const total = Number(buf.readBigUInt64LE(0));
    if (total <= 0 || total > st.size - FOOTER) return null;
    if (magic === MAGIC_OLD) return { kind: 'old', magic, stubLen: st.size - FOOTER - total, payloadLen: 0, lockLen: 0, locked: false };
    if (magic === MAGIC) return { stubLen: st.size - FOOTER - total, payloadLen: total, lockLen: 0, locked: false, kind: 'patch', magic };
    // XDPEXE03: [xdp][lista][int64 długość xdp] – długość xdp leży tuż przed stopką
    if (total < 9) return null;
    const lb = Buffer.alloc(8);
    await fh.read(lb, 0, 8, st.size - FOOTER - 8);
    const xdpLen = Number(lb.readBigUInt64LE(0));
    if (xdpLen <= 0 || xdpLen > total - 8) return null;
    const lockLen = total - 8 - xdpLen;
    return { stubLen: st.size - FOOTER - total, payloadLen: xdpLen, lockLen, locked: lockLen > 0, kind: 'patch', magic };
  } finally {
    await fh.close();
  }
}

/** Zgłasza czytelny błąd dla nieobsługiwanego, dawnego formatu (stopka XDPEXE02). */
function assertSupported(foot, file) {
  if (foot && foot.kind === 'old') {
    throw new Error(
      `Plik „${path.basename(file)}” pochodzi ze starszej wersji programu (1.8–1.9, format XDPEXE02) i nie zawiera patcha. ` +
        'Zbuduj patch ponownie (rodzaj „Oryginał inny + zmodyfikowane pliki”) albo użyj zwykłego pliku .xdp.'
    );
  }
}

/**
 * Czyta listę plików oryginału z pliku wykonawczego (XDPEXE03). Zwraca obiekt listy albo null
 * (zwykły samodzielny patcher / brak weryfikacji).
 */
async function readLock(file) {
  const foot = await readFooter(file);
  if (!foot) return null;
  assertSupported(foot, file);
  if (!foot.locked) return null;
  const fh = await fsp.open(file, 'r');
  try {
    const buf = Buffer.alloc(foot.lockLen);
    await fh.read(buf, 0, foot.lockLen, foot.stubLen + foot.payloadLen);
    let lock;
    try {
      lock = JSON.parse(buf.toString('utf8'));
    } catch (e) {
      throw new Error(`Opis oryginału w pliku .exe jest uszkodzony (niepoprawny JSON): ${e.message}`);
    }
    return L.normalize(lock);
  } finally {
    await fh.close();
  }
}

/**
 * Kandydaci na plik „stub” (program z dopisanym patchem). Preferowany jest najmniejszy: LITE MINI „tylko stosowanie”
 * (bin\\XdpApply.exe / release\\XDelta-Patcher-Mini-*.exe), dopiero potem LITE „budowa + stosowanie” (bin\\XdpLite.exe).
 */
function stubCandidates() {
  const list = [];
  if (process.env.XDP_LITE_STUB) list.push(process.env.XDP_LITE_STUB);
  const names = ['XdpApply.exe', 'XdpLite.exe'];
  const bases = [];
  if (process.resourcesPath) bases.push(path.join(process.resourcesPath, 'bin'));
  const root = path.join(__dirname, '..', '..');
  bases.push(path.join(root, 'bin'), path.join(process.cwd(), 'bin'));
  for (const b of bases) for (const n of names) list.push(path.join(b, n));
  try {
    const rel = path.join(root, 'release');
    const all = fs.readdirSync(rel);
    for (const re of [/^XDelta-Patcher-Mini-\d.*\.exe$/i, /^XDelta-Patcher-LiteApply-.*\.exe$/i, /^XDelta-Patcher-Lite-\d.*\.exe$/i]) {
      for (const n of all.filter((x) => re.test(x)).sort().reverse()) list.push(path.join(rel, n));
    }
  } catch {
    /* brak folderu release */
  }
  return list;
}

/** Zwraca ścieżkę stuba albo rzuca czytelny błąd. */
function findStub() {
  for (const p of stubCandidates()) {
    try {
      if (fs.statSync(p).isFile()) return p;
    } catch {
      /* próbuj dalej */
    }
  }
  throw new Error(
    'Nie znaleziono wzorca samodzielnego patchera. Zbuduj wersję Lite (build-lite.bat, opcja 2 „LITE MINI” albo 3 „obie”) – plik zostanie skopiowany do bin\\\\XdpApply.exe (Mini) i bin\\\\XdpLite.exe (Lite) – ' +
      'albo ustaw zmienną XDP_LITE_STUB.'
  );
}

function copyRange(ws, file, start, endExclusive, ctx, onBytes) {
  return new Promise((resolve, reject) => {
    if (endExclusive <= start) return resolve();
    const rs = fs.createReadStream(file, { start, end: endExclusive - 1, highWaterMark: 4 * 1024 * 1024 });
    rs.on('data', (c) => {
      if (onBytes) onBytes(c.length);
      if (ctx && ctx.cancelled) rs.destroy(Object.assign(new Error('Anulowano'), { cancelled: true }));
    });
    rs.on('error', reject);
    rs.on('end', resolve);
    rs.pipe(ws, { end: false });
  });
}

/**
 * Tworzy samodzielny .exe: kopiuje stub (bez ewentualnego wcześniejszego patcha), dopisuje patch i stopkę.
 *  - bez `lock`  → XDPEXE01: [stub][.xdp][len][magic]
 *  - z `lock`    → XDPEXE03: [stub][.xdp][lista oryginału JSON][int64 długość .xdp][len][magic]
 * `lock` to obiekt z `lock.cjs → build`. Zapis idzie do pliku *.tmp, potem zmiana nazwy.
 */
async function makeExe({ patchFile, outFile, stub, lock, ctx, onBytes }) {
  const stubPath = stub || findStub();
  const pst0 = await fsp.stat(patchFile);
  if (!pst0.isFile() || pst0.size === 0) throw new Error(`Plik patcha jest pusty lub nie istnieje: ${patchFile}`);
  // źródłem patcha może być też inny samodzielny .exe – wtedy bierzemy tylko jego wbudowany patch
  const pfoot = /\.exe$/i.test(patchFile) ? await readFooter(patchFile) : null;
  assertSupported(pfoot, patchFile);
  const pStart = pfoot ? pfoot.stubLen : 0;
  const pst = { size: pfoot ? pfoot.payloadLen : pst0.size };
  if (path.resolve(stubPath).toLowerCase() === path.resolve(outFile).toLowerCase()) throw new Error('Plik wyjściowy nie może być wzorcem (stubem).');
  const lockBuf = lock ? Buffer.from(JSON.stringify(lock), 'utf8') : null;
  const sLen = await stubLength(stubPath);
  await fsp.mkdir(path.dirname(outFile), { recursive: true });
  const tmp = `${outFile}.tmp`;
  const ws = fs.createWriteStream(tmp);
  const done = new Promise((resolve, reject) => {
    ws.on('finish', resolve);
    ws.on('error', reject);
  });
  try {
    await copyRange(ws, stubPath, 0, sLen, ctx, onBytes);
    await copyRange(ws, patchFile, pStart, pStart + pst.size, ctx, onBytes);
    const footer = Buffer.alloc(FOOTER);
    if (lockBuf) {
      if (onBytes) onBytes(lockBuf.length);
      ws.write(lockBuf);
      const xl = Buffer.alloc(8);
      xl.writeBigUInt64LE(BigInt(pst.size), 0);
      ws.write(xl);
      footer.writeBigUInt64LE(BigInt(pst.size + lockBuf.length + 8), 0);
      footer.write(MAGIC_LOCK, 8, 'ascii');
    } else {
      footer.writeBigUInt64LE(BigInt(pst.size), 0);
      footer.write(MAGIC, 8, 'ascii');
    }
    ws.end(footer);
    await done;
    await fsp.rm(outFile, { force: true });
    await fsp.rename(tmp, outFile);
  } catch (e) {
    ws.destroy();
    await fsp.rm(tmp, { force: true }).catch(() => {});
    throw e;
  }
  const size = sLen + pst.size + (lockBuf ? lockBuf.length + 8 : 0) + FOOTER;
  return { outFile, size, stub: stubPath, stubSize: sLen, patchSize: pst.size, lockSize: lockBuf ? lockBuf.length : 0, locked: !!lockBuf };
}

async function stubLength(stubPath) {
  const foot = await readFooter(stubPath);
  if (foot) return foot.stubLen;
  const st = await fsp.stat(stubPath);
  return st.size;
}

/** Wypakowuje dopisany patch z .exe do zwykłego pliku .xdp (odwrotność makeExe). Lista oryginału nie jest kopiowana. */
async function extractPayload(exeFile, outFile) {
  const foot = await readFooter(exeFile);
  if (!foot) throw new Error('Ten plik nie zawiera wbudowanego patcha.');
  assertSupported(foot, exeFile);
  await fsp.mkdir(path.dirname(outFile), { recursive: true });
  const ws = fs.createWriteStream(outFile);
  const done = new Promise((resolve, reject) => {
    ws.on('finish', resolve);
    ws.on('error', reject);
  });
  await copyRange(ws, exeFile, foot.stubLen, foot.stubLen + foot.payloadLen);
  ws.end();
  await done;
  return { outFile, size: foot.payloadLen };
}

module.exports = { MAGIC, MAGIC_LOCK, MAGIC_OLD, FOOTER, readFooter, readLock, assertSupported, findStub, stubCandidates, makeExe, extractPayload };
