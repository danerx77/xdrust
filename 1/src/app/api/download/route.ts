import { zipSync } from "fflate";
import { listProjectFiles, projectVersion, readProjectFile } from "@/lib/project";

export const dynamic = "force-dynamic";
export const runtime = "nodejs";

/** ZIP całego projektu (bez node_modules, dist, release, rust/target, lite/obj i pobieranych .exe). */
export async function GET() {
  const files = listProjectFiles();
  const entries: Record<string, Uint8Array> = {};
  for (const f of files) entries[`xdelta-patcher/${f.path}`] = readProjectFile(f.path);
  const zipped = zipSync(entries, { level: 6 });
  const body = new Blob([zipped as BlobPart], { type: "application/zip" });
  return new Response(body, {
    headers: {
      "Content-Type": "application/zip",
      "Content-Disposition": `attachment; filename="xdelta-folder-patcher-${projectVersion()}.zip"`,
      "Cache-Control": "no-store",
    },
  });
}
