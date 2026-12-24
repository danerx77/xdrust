'use strict';
/**
 * Proces główny Electrona: okno, dialogi, IPC, uruchamianie zadań rdzenia.
 * Cała logika patchowania jest w electron/core/*.cjs.
 */
const { app, BrowserWindow, ipcMain, dialog, shell, Menu } = require('electron');
const path = require('path');
const fs = require('fs');
const core = require('./core/index.cjs');

let win = null;
let currentJob = null; // { ctx }

const settingsFile = () => path.join(app.getPath('userData'), 'settings.json');
function readSettings() {
  try {
    return JSON.parse(fs.readFileSync(settingsFile(), 'utf8'));
  } catch {
    return {};
  }
}
function writeSettings(s) {
  try {
    fs.mkdirSync(path.dirname(settingsFile()), { recursive: true });
    fs.writeFileSync(settingsFile(), JSON.stringify(s, null, 2));
  } catch {
    /* ignore */
  }
}

function createWindow() {
  win = new BrowserWindow({
    width: 1240,
    height: 820,
    minWidth: 980,
    minHeight: 640,
    backgroundColor: '#070b17',
    title: 'XDelta Folder Patcher',
    autoHideMenuBar: true,
    show: false,
    webPreferences: {
      preload: path.join(__dirname, 'preload.cjs'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
    },
  });
  win.once('ready-to-show', () => win.show());
  // upuszczenie pliku na okno nie może nawigować poza aplikację
  win.webContents.on('will-navigate', (e) => e.preventDefault());
  win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));

  if (process.env.XDP_DEV_URL) win.loadURL(process.env.XDP_DEV_URL);
  else win.loadFile(path.join(__dirname, '..', 'dist', 'index.html'));
  win.on('closed', () => (win = null));
}

const send = (channel, data) => {
  if (win && !win.isDestroyed()) win.webContents.send(channel, data);
};

/** Rejestruje handler zwracający kopertę { ok, data | error }. */
function handle(channel, fn) {
  ipcMain.handle(channel, async (_e, payload) => {
    try {
      return { ok: true, data: await fn(payload || {}) };
    } catch (err) {
      return { ok: false, error: err && err.message ? err.message : String(err), cancelled: !!(err && err.cancelled) };
    }
  });
}

/**
 * Patch może być zwykłym .xdp albo samodzielnym .exe (program + dopisany patch). Rdzeń czyta patch z .exe bezpośrednio
 * (okno w pliku) – NIC nie jest wypakowywane do %TEMP%. Funkcja zostaje jako punkt rozszerzeń (zwraca żądanie bez zmian).
 */
async function resolvePatch(req) {
  return req;
}

/** Uruchamia zadanie (tylko jedno naraz) z raportowaniem postępu do okna. */
async function runJob(fn) {
  if (currentJob) throw new Error('Inne zadanie jest jeszcze w toku.');
  const ctx = core.createContext({
    onProgress: (p) => send('job:progress', p),
    onLog: (l) => send('job:log', l),
  });
  currentJob = { ctx };
  try {
    return await fn(ctx);
  } finally {
    currentJob = null;
  }
}

function registerIpc() {
  handle('app:info', () => ({
    version: app.getVersion(),
    platform: process.platform,
    userData: app.getPath('userData'),
  }));
  handle('xdelta:info', async () => {
    try {
      const x = await core.xdelta.locate(true);
      return { ok: true, path: x.path, version: x.version };
    } catch (e) {
      return { ok: false, error: e.message };
    }
  });

  handle('settings:get', () => readSettings());
  handle('settings:set', (s) => {
    const merged = { ...readSettings(), ...s };
    writeSettings(merged);
    return merged;
  });

  handle('dialog:folder', async ({ title, defaultPath, createOk }) => {
    const r = await dialog.showOpenDialog(win, {
      title: title || 'Wybierz folder',
      defaultPath: defaultPath || undefined,
      properties: ['openDirectory', ...(createOk ? ['createDirectory'] : [])],
    });
    return r.canceled ? null : r.filePaths[0];
  });
  handle('dialog:openPatch', async ({ defaultPath }) => {
    const r = await dialog.showOpenDialog(win, {
      title: 'Wybierz plik patcha',
      defaultPath: defaultPath || undefined,
      properties: ['openFile'],
      filters: [
        { name: 'Patch XDelta (*.xdp) lub samodzielny patcher (*.exe)', extensions: ['xdp', 'exe'] },
        { name: 'Wszystkie pliki', extensions: ['*'] },
      ],
    });
    return r.canceled ? null : r.filePaths[0];
  });
  // dowolny plik (tryb pary plików: np. 1.txt → 1.jpg)
  handle('dialog:file', async ({ title, defaultPath }) => {
    const r = await dialog.showOpenDialog(win, {
      title: title || 'Wybierz plik',
      defaultPath: defaultPath || undefined,
      properties: ['openFile'],
      filters: [{ name: 'Wszystkie pliki', extensions: ['*'] }],
    });
    return r.canceled ? null : r.filePaths[0];
  });
  handle('dialog:saveExe', async ({ defaultPath }) => {
    const r = await dialog.showSaveDialog(win, {
      title: 'Zapisz samodzielny patcher jako…',
      defaultPath: defaultPath || 'patcher.exe',
      filters: [{ name: 'Program (*.exe)', extensions: ['exe'] }],
    });
    return r.canceled ? null : r.filePath;
  });
  handle('dialog:savePatch', async ({ defaultPath }) => {
    const r = await dialog.showSaveDialog(win, {
      title: 'Zapisz patch jako…',
      defaultPath: defaultPath || 'patch.xdp',
      filters: [{ name: 'Patch XDelta (*.xdp)', extensions: ['xdp'] }],
    });
    return r.canceled ? null : r.filePath;
  });

  handle('fs:stat', async ({ path: p }) => {
    try {
      const st = await fs.promises.stat(p);
      return { exists: true, isDir: st.isDirectory(), isFile: st.isFile(), size: st.size };
    } catch {
      return { exists: false, isDir: false, isFile: false, size: 0 };
    }
  });
  handle('shell:open', async ({ path: p }) => {
    const err = await shell.openPath(p);
    if (err) throw new Error(err);
    return true;
  });
  handle('shell:show', ({ path: p }) => {
    shell.showItemInFolder(p);
    return true;
  });

  handle('build:analyze', (req) => runJob((ctx) => core.build.analyze(req, ctx)));
  handle('build:run', (req) =>
    runJob((ctx) => core.build.run({ ...req, appVersion: app.getVersion() }, ctx))
  );
  handle('apply:inspect', async (req) => core.apply.inspect((await resolvePatch(req)).patchFile));
  handle('apply:analyze', async (req) => {
    const r = await resolvePatch(req);
    return runJob((ctx) => core.apply.analyze(r, ctx));
  });
  handle('apply:run', async (req) => {
    const r = await resolvePatch(req);
    return runJob((ctx) => core.apply.run(r, ctx));
  });
  // (1.10.0) zgodność wskazanego oryginału z patchem – pokazywana pod polem „Oryginał” (opis oryginału z patcha albo sumy SHA-256 delt)
  handle('apply:verifyOriginal', async (req) => {
    const r = await resolvePatch(req);
    return runJob((ctx) => core.apply.verifyOriginal(r, ctx));
  });
  // samodzielny patcher .exe (Lite + wbudowany patch)
  handle('exe:stub', () => {
    try {
      return { ok: true, path: core.exe.findStub() };
    } catch (e) {
      return { ok: false, error: e.message };
    }
  });
  handle('patch:makeExe', async ({ patchFile, outFile }) => {
    if (!patchFile || !outFile) throw new Error('Wskaż plik patcha i miejsce zapisu .exe.');
    const r = await resolvePatch({ patchFile });
    return core.exe.makeExe({ patchFile: r.patchFile, outFile });
  });
  // sumy kontrolne (od 1.5.0)
  handle('checksum:compute', (req) => runJob((ctx) => core.checksum.compute(req, ctx)));
  handle('checksum:verify', (req) => runJob((ctx) => core.checksum.verifyOne(req, ctx)));
  handle('checksum:verifyList', (req) => runJob((ctx) => core.checksum.verifyList(req, ctx)));
  handle('checksum:saveList', (req) => core.checksum.saveList(req));
  handle('checksum:detect', ({ value }) => ({ algo: core.checksum.detectAlgo(value), hex: core.checksum.normHex(value) }));
  handle('patch:verify', (req) => runJob((ctx) => core.apply.verifyPatch(req, ctx)));
  handle('patch:hashes', (req) => runJob((ctx) => core.apply.patchHashes(req, ctx)));
  handle('patch:extract', async ({ patchFile, outFile }) => {
    if (!patchFile || !outFile) throw new Error('Wskaż samodzielny .exe oraz miejsce zapisu patcha .xdp.');
    return core.exe.extractPayload(patchFile, outFile);
  });
  handle('dialog:saveXdp', async ({ defaultPath }) => {
    const r = await dialog.showSaveDialog(win, {
      title: 'Wypakuj patch do…',
      defaultPath: defaultPath || 'patch.xdp',
      filters: [{ name: 'Patch XDelta (*.xdp)', extensions: ['xdp'] }],
    });
    return r.canceled ? null : r.filePath;
  });
  handle('dialog:saveList', async ({ defaultPath, format }) => {
    const ext = format === 'sfv' ? 'sfv' : format === 'bsd' ? 'txt' : 'sha256';
    const r = await dialog.showSaveDialog(win, {
      title: 'Zapisz listę sum jako…',
      defaultPath: defaultPath || `sumy.${ext}`,
      filters: [{ name: 'Lista sum', extensions: [ext, 'txt', 'md5', 'sha1', 'sha256', 'sfv'] }, { name: 'Wszystkie pliki', extensions: ['*'] }],
    });
    return r.canceled ? null : r.filePath;
  });
  handle('dialog:openList', async ({ defaultPath }) => {
    const r = await dialog.showOpenDialog(win, {
      title: 'Wybierz plik z listą sum',
      defaultPath: defaultPath || undefined,
      properties: ['openFile'],
      filters: [{ name: 'Lista sum (*.sha256, *.md5, *.sha1, *.sfv, *.txt)', extensions: ['sha256', 'sha512', 'sha1', 'md5', 'sfv', 'txt'] }, { name: 'Wszystkie pliki', extensions: ['*'] }],
    });
    return r.canceled ? null : r.filePaths[0];
  });
  handle('job:cancel', () => {
    if (currentJob) currentJob.ctx.cancel();
    return true;
  });
}

const gotLock = app.requestSingleInstanceLock();
if (!gotLock) {
  app.quit();
} else {
  app.on('second-instance', () => {
    if (win) {
      if (win.isMinimized()) win.restore();
      win.focus();
    }
  });
  app.whenReady().then(() => {
    Menu.setApplicationMenu(null);
    registerIpc();
    createWindow();
    app.on('activate', () => {
      if (BrowserWindow.getAllWindows().length === 0) createWindow();
    });
  });
  app.on('window-all-closed', () => {
    if (currentJob) currentJob.ctx.cancel();
    if (process.platform !== 'darwin') app.quit();
  });
}
