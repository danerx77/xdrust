'use strict';
/**
 * Pobiera oficjalny xdelta3.exe (jmacd/xdelta, v3.3.0, Windows x86_64) do folderu bin/.
 *   node scripts/get-xdelta.cjs          – pobiera, jeśli pliku brak
 *   node scripts/get-xdelta.cjs --force  – pobiera ponownie
 */
const fs = require('fs');
const path = require('path');
const https = require('https');
const yauzl = require('yauzl');

const VERSION = '3.3.0';
const URL_ZIP = `https://github.com/jmacd/xdelta/releases/download/v${VERSION}/xdelta3-${VERSION}-windows-x86_64.zip`;
const binDir = path.join(__dirname, '..', 'bin');
const target = path.join(binDir, 'xdelta3.exe');
const marker = path.join(binDir, 'xdelta3.version');

function download(url, redirects = 0) {
  return new Promise((resolve, reject) => {
    if (redirects > 8) return reject(new Error('Zbyt wiele przekierowań'));
    https
      .get(url, { headers: { 'User-Agent': 'xdelta-folder-patcher' } }, (res) => {
        if ([301, 302, 303, 307, 308].includes(res.statusCode) && res.headers.location) {
          res.resume();
          return resolve(download(new URL(res.headers.location, url).toString(), redirects + 1));
        }
        if (res.statusCode !== 200) {
          res.resume();
          return reject(new Error(`HTTP ${res.statusCode}`));
        }
        const chunks = [];
        res.on('data', (c) => chunks.push(c));
        res.on('end', () => resolve(Buffer.concat(chunks)));
        res.on('error', reject);
      })
      .on('error', reject);
  });
}

function unzipExe(buffer) {
  return new Promise((resolve, reject) => {
    yauzl.fromBuffer(buffer, { lazyEntries: true }, (err, zf) => {
      if (err) return reject(err);
      zf.on('entry', (e) => {
        if (/(^|\/)xdelta3\.exe$/i.test(e.fileName)) {
          zf.openReadStream(e, (er, rs) => {
            if (er) return reject(er);
            const chunks = [];
            rs.on('data', (c) => chunks.push(c));
            rs.on('end', () => resolve(Buffer.concat(chunks)));
            rs.on('error', reject);
          });
        } else zf.readEntry();
      });
      zf.on('end', () => reject(new Error('W archiwum nie znaleziono pliku .exe')));
      zf.readEntry();
    });
  });
}

(async () => {
  const have = fs.existsSync(marker) ? fs.readFileSync(marker, 'utf8').trim() : '';
  if (fs.existsSync(target) && fs.statSync(target).size > 100000 && have === VERSION && !process.argv.includes('--force')) {
    console.log(`[xdelta] bin/xdelta3.exe (${VERSION}) już istnieje – pomijam pobieranie.`);
    return;
  }
  console.log(`[xdelta] Pobieranie xdelta3 ${VERSION} (Windows x86_64)…`);
  const zip = await download(URL_ZIP);
  const exe = await unzipExe(zip);
  if (exe.length < 100000) throw new Error('Pobrany plik jest zbyt mały – coś poszło nie tak.');
  fs.mkdirSync(binDir, { recursive: true });
  fs.writeFileSync(target, exe);
  fs.writeFileSync(marker, VERSION);
  console.log(`[xdelta] Zapisano ${target} (${(exe.length / 1024).toFixed(0)} KB)`);
})().catch((e) => {
  console.error('[xdelta] BŁĄD: ' + e.message);
  console.error('Pobierz ręcznie: ' + URL_ZIP + '\nRozpakuj xdelta3.exe i zapisz jako bin\\xdelta3.exe');
  process.exit(1);
});
