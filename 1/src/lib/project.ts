import fs from "node:fs";
import path from "node:path";

/** Cały program (Electron + React, Lite/Mini w C#, wersje Rust, skrypty .bat) leży w podfolderze xdelta-patcher/. */
export const PROJECT_DIR = path.join(process.cwd(), "xdelta-patcher");

const SKIP_DIRS = new Set(["node_modules", "dist", "release", "target", ".git", "obj"]);

export interface ProjectFile {
  path: string;
  size: number;
}

function walk(dir: string, rel: string, out: ProjectFile[]) {
  let entries: fs.Dirent[] = [];
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return;
  }
  for (const e of entries) {
    const r = rel ? `${rel}/${e.name}` : e.name;
    if (e.isDirectory()) {
      if (SKIP_DIRS.has(e.name)) continue;
      walk(path.join(dir, e.name), r, out);
    } else if (e.isFile()) {
      if (r.startsWith("bin/") && /\.exe$/i.test(e.name)) continue; // pobierane / budowane lokalnie
      if (e.name === ".gitkeep") continue;
      out.push({ path: r, size: fs.statSync(path.join(dir, e.name)).size });
    }
  }
}

export function listProjectFiles(): ProjectFile[] {
  const out: ProjectFile[] = [];
  walk(PROJECT_DIR, "", out);
  return out.sort((a, b) => (a.path < b.path ? -1 : 1));
}

export function readProjectText(rel: string): string {
  try {
    return fs.readFileSync(path.join(PROJECT_DIR, rel), "utf8");
  } catch {
    return "";
  }
}

export function readProjectFile(rel: string): Uint8Array {
  return new Uint8Array(fs.readFileSync(path.join(PROJECT_DIR, rel)));
}

export function formatSize(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(2)} MB`;
}

/** Wersja programu z package.json (jedno źródło prawdy, jak w build.bat). */
export function projectVersion(): string {
  try {
    return JSON.parse(readProjectText("package.json")).version ?? "?";
  } catch {
    return "?";
  }
}
