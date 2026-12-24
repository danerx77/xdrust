'use strict';
/** Publiczne API rdzenia (używane przez main.cjs oraz scripts/selftest.cjs). */
const U = require('./util.cjs');
const xdelta = require('./xdelta.cjs');
const build = require('./build.cjs');
const apply = require('./apply.cjs');
const exe = require('./exe.cjs');
const checksum = require('./checksum.cjs');

module.exports = {
  createContext: U.createContext,
  CancelError: U.CancelError,
  xdelta,
  exe,
  checksum,
  build: { analyze: build.analyzeForUi, run: build.run, DEFAULT_IGNORE: build.DEFAULT_IGNORE },
  apply: { inspect: apply.inspect, analyze: apply.analyze, run: apply.run, verifyPatch: apply.verifyPatch, verifyOriginal: apply.verifyOriginal, patchHashes: apply.patchHashes },
};
