'use strict';
// Generuje fixture dla testu Lite: <T>/orig, <T>/mod/MojaGra (romfs + exefs), <T>/patch.xdp (budowa rdzeniem Node).
const fs = require('fs');
const path = require('path');
const core = require('../../electron/core/index.cjs');
const T = process.argv[2];
const rnd = (n, seed) => { const b = Buffer.alloc(n); let s = seed; for (let i = 0; i < n; i++) { s = (s * 1103515245 + 12345) & 0x7fffffff; b[i] = s >> 16; } return b; };
const w = (p, b) => (fs.mkdirSync(path.dirname(p), { recursive: true }), fs.writeFileSync(p, b));
(async () => {
  fs.rmSync(T, { recursive: true, force: true });
  const orig = path.join(T, 'orig');
  const mod = path.join(T, 'mod', 'MojaGra');
  const a = rnd(400000, 1);
  w(path.join(orig, 'bin', 'appli', 'x.arc'), a);
  w(path.join(orig, 'bin', 'same.bin'), rnd(3000, 3));
  w(path.join(orig, 'bin', 'zażółć.dat'), rnd(50000, 4)); // nazwa spoza ASCII
  const a2 = Buffer.from(a); a2.fill(9, 5000, 6000);
  w(path.join(mod, 'romfs', 'bin', 'appli', 'x.arc'), a2);
  w(path.join(mod, 'romfs', 'bin', 'same.bin'), rnd(3000, 3));
  const z = rnd(50000, 4); z.fill(1, 10, 40);
  w(path.join(mod, 'romfs', 'bin', 'zażółć.dat'), z);
  w(path.join(mod, 'exefs', 'main.npdm'), rnd(900, 7));
  const ctx = core.createContext({ onLog: () => {}, onProgress: () => {} });
  const r = await core.build.run({
    modifiedDir: mod, originalDir: orig, outFile: path.join(T, 'patch.xdp'), name: 'test', description: 'opis',
    options: { includeIdentical: true, includeRootFolder: true, keepLayout: true },
  }, ctx);
  console.log('patch zbudowany:', JSON.stringify(r.counts));
})().catch((e) => { console.error(e); process.exit(1); });
