import { mockXdp } from "./mock";
import type {
  AppInfo,
  ApplyAnalysis,
  ApplyResult,
  BuildAnalysis,
  BuildOptions,
  BuildResult,
  ChecksumAlgo,
  ChecksumComputeResult,
  ChecksumListResult,
  ChecksumRow,
  ChecksumVerifyOne,
  ExeResult,
  OriginalCompat,
  LogEvent,
  PatchHashesResult,
  PatchInfo,
  ProgressEvent,
  Settings,
  StubInfo,
  VerifyPatchResult,
  XdeltaInfo,
} from "./types";

const raw = window.xdp ?? mockXdp;

export class BridgeError extends Error {
  cancelled: boolean;
  constructor(message: string, cancelled = false) {
    super(message);
    this.cancelled = cancelled;
  }
}

async function call<T>(channel: string, payload?: unknown): Promise<T> {
  const r = await raw.call(channel, payload);
  if (!r.ok) throw new BridgeError(r.error ?? "Nieznany błąd", !!r.cancelled);
  return r.data as T;
}

export interface PathStat {
  exists: boolean;
  isDir: boolean;
  isFile: boolean;
  size: number;
}

export interface BuildReq {
  modifiedDir: string;
  originalDir: string;
  options: BuildOptions;
}

export interface ApplyReq {
  patchFile: string;
  rootDir: string;
  options?: { allowSuffix?: boolean };
}

export const bridge = {
  isElectron: raw.isElectron,
  appInfo: () => call<AppInfo>("app:info"),
  xdeltaInfo: () => call<XdeltaInfo>("xdelta:info"),
  getSettings: () => call<Settings>("settings:get"),
  setSettings: (s: Settings) => call<Settings>("settings:set", s),
  pickFolder: (title: string, defaultPath?: string, createOk = false) =>
    call<string | null>("dialog:folder", { title, defaultPath, createOk }),
  pickPatch: (defaultPath?: string) => call<string | null>("dialog:openPatch", { defaultPath }),
  pickFile: (title: string, defaultPath?: string) => call<string | null>("dialog:file", { title, defaultPath }),
  pickSaveExe: (defaultPath?: string) => call<string | null>("dialog:saveExe", { defaultPath }),
  stubInfo: () => call<StubInfo>("exe:stub"),
  makeExe: (patchFile: string, outFile: string) => call<ExeResult>("patch:makeExe", { patchFile, outFile }),
  pickSavePatch: (defaultPath?: string) => call<string | null>("dialog:savePatch", { defaultPath }),
  stat: (path: string) => call<PathStat>("fs:stat", { path }),
  getPathForFile: (f: File) => raw.getPathForFile(f),
  openPath: (path: string) => call<boolean>("shell:open", { path }),
  showItem: (path: string) => call<boolean>("shell:show", { path }),
  buildAnalyze: (req: BuildReq) => call<BuildAnalysis>("build:analyze", req),
  buildRun: (req: BuildReq & { outFile: string; name: string; description: string; excluded: string[] }) =>
    call<BuildResult>("build:run", req),
  applyInspect: (patchFile: string) => call<PatchInfo>("apply:inspect", { patchFile }),
  applyAnalyze: (req: ApplyReq) => call<ApplyAnalysis>("apply:analyze", req),
  applyVerifyOriginal: (req: ApplyReq) => call<OriginalCompat>("apply:verifyOriginal", req),
  applyRun: (
    req: ApplyReq & {
      mode: "folder" | "inplace";
      outDir?: string;
      backup: boolean;
      force: boolean;
      useRootFolder: boolean;
      useLayout: boolean;
      verifyWritten: boolean;
    }
  ) => call<ApplyResult>("apply:run", req),
  // samodzielny .exe: jawne wypakowanie patcha do wskazanego miejsca (podczas pracy nic nie trafia do %TEMP%)
  pickSaveXdp: (defaultPath?: string) => call<string | null>("dialog:saveXdp", { defaultPath }),
  extractPatch: (patchFile: string, outFile: string) => call<{ outFile: string; size: number }>("patch:extract", { patchFile, outFile }),
  // sumy kontrolne i integralność (1.5.0)
  verifyPatch: (patchFile: string) => call<VerifyPatchResult>("patch:verify", { patchFile }),
  patchHashes: (patchFile: string) => call<PatchHashesResult>("patch:hashes", { patchFile }),
  checksumCompute: (paths: string[], algos: ChecksumAlgo[]) => call<ChecksumComputeResult>("checksum:compute", { paths, algos }),
  checksumVerify: (file: string, expected: string) => call<ChecksumVerifyOne>("checksum:verify", { file, expected }),
  checksumVerifyList: (listFile: string, baseDir?: string) => call<ChecksumListResult>("checksum:verifyList", { listFile, baseDir }),
  checksumSaveList: (rows: Pick<ChecksumRow, "rel" | "hashes">[], algo: ChecksumAlgo, format: "gnu" | "bsd" | "sfv", outFile: string) =>
    call<{ outFile: string; lines: number }>("checksum:saveList", { rows, algo, format, outFile }),
  pickSaveList: (format: "gnu" | "bsd" | "sfv", defaultPath?: string) => call<string | null>("dialog:saveList", { format, defaultPath }),
  pickOpenList: (defaultPath?: string) => call<string | null>("dialog:openList", { defaultPath }),
  cancel: () => call<boolean>("job:cancel"),
  onProgress: (cb: (p: ProgressEvent) => void) => raw.on("job:progress", (d) => cb(d as ProgressEvent)),
  onLog: (cb: (l: LogEvent) => void) => raw.on("job:log", (d) => cb(d as LogEvent)),
};
