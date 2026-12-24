'use strict';
/** Most między renderem (React) a procesem głównym. Tylko wąska, jawna lista kanałów. */
const { contextBridge, ipcRenderer, webUtils } = require('electron');

const CHANNELS = new Set([
  'app:info',
  'xdelta:info',
  'settings:get',
  'settings:set',
  'dialog:folder',
  'dialog:openPatch',
  'dialog:savePatch',
  'dialog:file',
  'dialog:saveExe',
  'exe:stub',
  'patch:makeExe',
  'fs:stat',
  'shell:open',
  'shell:show',
  'build:analyze',
  'build:run',
  'apply:inspect',
  'apply:analyze',
  'apply:run',
  'apply:verifyOriginal',
  'checksum:compute',
  'checksum:verify',
  'checksum:verifyList',
  'checksum:saveList',
  'checksum:detect',
  'patch:verify',
  'patch:hashes',
  'patch:extract',
  'dialog:saveXdp',
  'dialog:saveList',
  'dialog:openList',
  'job:cancel',
]);

contextBridge.exposeInMainWorld('xdp', {
  isElectron: true,
  call: (channel, payload) => {
    if (!CHANNELS.has(channel)) return Promise.reject(new Error(`Nieznany kanał: ${channel}`));
    return ipcRenderer.invoke(channel, payload);
  },
  getPathForFile: (file) => {
    try {
      return webUtils.getPathForFile(file);
    } catch {
      return '';
    }
  },
  on: (event, cb) => {
    if (event !== 'job:progress' && event !== 'job:log') return () => {};
    const h = (_e, data) => cb(data);
    ipcRenderer.on(event, h);
    return () => ipcRenderer.removeListener(event, h);
  },
});
