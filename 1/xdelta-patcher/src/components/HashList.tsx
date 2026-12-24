import { useState } from "react";
import { CheckCircle2, Copy } from "lucide-react";
import { CHECKSUM_LABEL, type ChecksumAlgo, type Hashes } from "@/lib/types";
import { cn } from "@/utils/cn";

/** Lista sum kontrolnych z przyciskiem „Kopiuj” przy każdej. */
export function HashList({ hashes, className }: { hashes: Hashes; className?: string }) {
  const [copied, setCopied] = useState("");
  const copy = (k: string, v: string) => {
    void navigator.clipboard?.writeText(v).then(() => {
      setCopied(k);
      setTimeout(() => setCopied(""), 1200);
    });
  };
  return (
    <div className={cn("space-y-1", className)}>
      {(Object.keys(CHECKSUM_LABEL) as ChecksumAlgo[])
        .filter((a) => hashes[a])
        .map((a) => (
          <div key={a} className="flex items-center gap-2 text-[11px]">
            <span className="w-14 shrink-0 text-slate-500">{CHECKSUM_LABEL[a]}</span>
            <span className="min-w-0 flex-1 break-all font-mono text-slate-300">{hashes[a]}</span>
            <button onClick={() => copy(a, hashes[a] ?? "")} title="Kopiuj" className="shrink-0 rounded p-1 text-slate-500 hover:bg-white/10 hover:text-white">
              {copied === a ? <CheckCircle2 className="h-3.5 w-3.5 text-emerald-300" /> : <Copy className="h-3.5 w-3.5" />}
            </button>
          </div>
        ))}
    </div>
  );
}
