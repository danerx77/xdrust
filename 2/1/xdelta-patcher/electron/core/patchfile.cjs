'use strict';
/**
 * Format pliku patcha (*.xdp):
 *   to zwykły ZIP (bez kompresji danych – xdelta już kompresuje), zawierający:
 *     manifest.json          – opis patcha (lista plików, sumy SHA-256, opcje xdelta)
 *     d/<id>.xdelta          – delta VCDIFF dla pliku zmodyfikowanego
 *     a/<id>.bin             – pełna kopia pliku (nowego albo – z flagą identical – bez zmian względem oryginału)
 * ZIP64 jest włączany automatycznie przy >4 GB.
 */
const fs = require('fs');
const yazl = require('yazl');
const yauzl = require('yauzl');
const { Transform } = require('stream');
const { pipeline } = require('stream/promises');
const { CancelError } = require('./util.cjs');
const exe = require('./exe.cjs');
const L = require('./lock.cjs');

const FORMAT = 'xdelta-folder-patch';
const VERSION = 5; // 5 (1.10.0): manifest.lock – opis oryginału wymaganego do uruchomienia patcha (zapisywany tylko przez 3. rodzaj; zwykłe patche nadal są v4). // // 1.6.0: dodatkowe pola manifestu `standalone` / `requiresOriginal` (bez zmiany wersji – starsze czytniki je ignorują); 4: sumy dodatkowe (sourceHashes/targetHashes), entrySha256, blok `checksums`; 2: wpisy `identical` (pliki bez zmian jako pełne kopie) oraz `rootFolder`; 3: `outPath` (struktura folderu zmodyfikowanego)

function writePatch({ outFile, manifest, items, ctx, onBytes }) {
  return new Promise((resolve, reject) => {
    const zip = new yazl.ZipFile();
    zip.addBuffer(Buffer.from(JSON.stringify(manifest, null, 2), 'utf8'), 'manifest.json', { compress: true });
    for (const it of items) zip.addFile(it.file, it.entry, { compress: it.compress === true }); // delty xdelta są już skompresowane; pełne kopie z patcha „bez oryginału” – deflate
    zip.end();
    const tmp = outFile + '.tmp';
    const ws = fs.createWriteStream(tmp, { highWaterMark: 4 * 1024 * 1024 });
    let done = false;
    const fail = (e) => {
      if (done) return;
      done = true;
      ws.destroy();
      fs.unlink(tmp, () => reject(e));
    };
    zip.outputStream.on('data', (c) => {
      if (ctx && ctx.cancelled) return fail(new CancelError());
      if (onBytes) onBytes(c.length);
    });
    zip.outputStream.on('error', fail);
    ws.on('error', fail);
    ws.on('finish', () => {
      if (done) return;
      done = true;
      fs.rename(tmp, outFile, (err) => {
        if (err) {
          // rename może paść na istniejącym pliku w Windows – spróbuj usunąć i powtórzyć
          fs.unlink(outFile, () => fs.rename(tmp, outFile, (e2) => (e2 ? reject(e2) : resolve())));
        } else resolve();
      });
    });
    zip.outputStream.pipe(ws);
  });
}

/**
 * Czytnik „okna” w pliku: ZIP leży w środku .exe (stub + patch + stopka). Dzięki temu patch jest czytany
 * bezpośrednio z pliku .exe – bez wypakowywania do %TEMP% i bez kopiowania.
 */
class WindowReader extends yauzl.RandomAccessReader {
  constructor(file, start) {
    super();
    this.file = file;
    this.start = start;
  }
  _readStreamForRange(start, end) {
    return fs.createReadStream(this.file, { start: this.start + start, end: this.start + end - 1 });
  }
}

function openZip(file, footer) {
  return new Promise((resolve, reject) => {
    const cb = (err, zf) => {
      if (err) return reject(new Error(`Nie można otworzyć patcha (to nie jest poprawny plik .xdp): ${err.message}`));
      const entries = new Map();
      zf.on('entry', (e) => {
        entries.set(e.fileName, e);
        zf.readEntry();
      });
      zf.on('end', () => resolve({ zf, entries }));
      zf.on('error', reject);
      zf.readEntry();
    };
    const opts = { lazyEntries: true, autoClose: false, validateEntrySizes: true };
    if (footer) yauzl.fromRandomAccessReader(new WindowReader(file, footer.stubLen), footer.payloadLen, opts, cb);
    else yauzl.open(file, opts, cb);
  });
}

async function openPatch(file) {
  // .exe z dopisanym patchem (stopka XDPEXE01 albo XDPEXE03) jest czytany w miejscu; zwykły .xdp – jak dotąd.
  // XDPEXE03 (1.10.0) niesie dodatkowo opis oryginału (`lock`) – apply.cjs porównuje z nim wskazany oryginał.
  let footer = null;
  let lock = null;
  if (/\.exe$/i.test(file)) {
    const f = await exe.readFooter(file).catch(() => null);
    exe.assertSupported(f, file);
    footer = f && f.kind === 'patch' ? f : null;
    if (footer && footer.locked) lock = await exe.readLock(file);
  }
  const { zf, entries } = await openZip(file, footer);

  const openStream = (name) =>
    new Promise((resolve, reject) => {
      const e = entries.get(name);
      if (!e) return reject(new Error(`Brak wpisu "${name}" w patchu (uszkodzony plik?)`));
      zf.openReadStream(e, (err, rs) => (err ? reject(err) : resolve(rs)));
    });

  const readBuffer = async (name) => {
    const rs = await openStream(name);
    const chunks = [];
    for await (const c of rs) chunks.push(c);
    return Buffer.concat(chunks);
  };

  let manifest;
  try {
    manifest = JSON.parse((await readBuffer('manifest.json')).toString('utf8'));
  } catch (e) {
    zf.close();
    throw new Error(`Uszkodzony manifest patcha: ${e.message}`);
  }
  if (manifest.format !== FORMAT) {
    zf.close();
    throw new Error('To nie jest patch w formacie XDelta Folder Patcher.');
  }
  if (manifest.version > VERSION) {
    zf.close();
    throw new Error(`Patch utworzono nowszą wersją programu (format v${manifest.version}). Zaktualizuj program.`);
  }

  // (1.10.0) 3. rodzaj patcha „oryginał inny + zmodyfikowane pliki”: opis wymaganego oryginału leży w manifeście (format v5).
  // Stary sposób (opis w pliku .exe, stopka XDPEXE03) nadal działa – ma pierwszeństwo.
  if (!lock && manifest.lock) {
    try {
      lock = L.normalize(manifest.lock);
    } catch (e) {
      zf.close();
      throw new Error(`Uszkodzony opis oryginału w patchu: ${e.message}`);
    }
  }

  return {
    manifest,
    embedded: !!footer,
    lock,
    openStream,
    /** Suma CRC-32 wpisu zapisana w nagłówku ZIP (do weryfikacji integralności). */
    entryInfo(name) {
      const e = entries.get(name);
      return e ? { crc32: e.crc32, size: e.uncompressedSize } : null;
    },
    /** Zapisuje wpis do pliku, licząc bajty. */
    async extractTo(name, dest, onBytes, ctx) {
      const rs = await openStream(name);
      const counter = new Transform({
        transform(chunk, _e, cb) {
          if (ctx && ctx.cancelled) return cb(new CancelError());
          if (onBytes) onBytes(chunk.length);
          cb(null, chunk);
        },
      });
      await pipeline(rs, counter, fs.createWriteStream(dest));
    },
    close() {
      try {
        zf.close();
      } catch {
        /* ignore */
      }
    },
  };
}

module.exports = { FORMAT, VERSION, BASE_VERSION: 4, writePatch, openPatch };
