import { CHECKSUM_ALL, type ChecksumAlgo, type Hashes } from "./types";

/** Długość zapisu szesnastkowego sumy dla każdego algorytmu. */
export const HEX_LEN: Record<ChecksumAlgo, number> = { crc32: 8, md5: 32, sha1: 40, sha256: 64, sha512: 128 };

/** Czyści wpisaną sumę: spacje, „0x”, zapis „AA:BB:…”, wielkość liter. */
export function normHex(s: string): string {
  let t = s.trim().replace(/^0x/i, "");
  if (/^[0-9a-f]{2}([:\- ][0-9a-f]{2})+$/i.test(t)) t = t.replace(/[:\- ]/g, "");
  return t.replace(/\s+/g, "").toLowerCase();
}

/** Zgaduje algorytm po długości sumy. */
export function detectAlgo(s: string): ChecksumAlgo | null {
  const h = normHex(s);
  if (!h || !/^[0-9a-f]+$/.test(h)) return null;
  return CHECKSUM_ALL.find((a) => HEX_LEN[a] === h.length) ?? null;
}

/** Algorytm, którego suma pasuje do wpisanej wartości (albo null). */
export function matchedAlgo(expected: string, hashes: Hashes): ChecksumAlgo | null {
  const h = normHex(expected);
  if (!h) return null;
  for (const a of CHECKSUM_ALL) if (hashes[a] === h) return a;
  return null;
}
