'use strict';
/**
 * Dopasowywanie plików po strukturze folderów.
 *
 * Idea: plik "A" (zmodyfikowany lub wpis z patcha) dopasowujemy do pliku w drugim drzewie,
 * szukając pliku o takiej samej nazwie i NAJDŁUŻSZYM wspólnym "ogonie" ścieżki:
 *
 *   zmodyfikowany:  Mod/Game/data/maps/level1.bin
 *   oryginał:       Game/data/maps/level1.bin          -> wspólny ogon: data/maps/level1.bin (3 segmenty)
 *
 * Dzięki temu użytkownik może wskazać folder o innym poziomie zagnieżdżenia niż oryginał.
 * Niejednoznaczności rozstrzygamy "głosowaniem" – najczęstsze przesunięcie prefiksów wygrywa.
 */

function indexFiles(files) {
  const byName = new Map();
  for (const f of files) {
    const parts = f.rel.split('/');
    const lparts = parts.map((s) => s.toLowerCase());
    f.parts = parts;
    f.lparts = lparts;
    const key = lparts[lparts.length - 1];
    let arr = byName.get(key);
    if (!arr) byName.set(key, (arr = []));
    arr.push(f);
  }
  return { byName };
}

/** Szuka najlepszych kandydatów dla ścieżki rel w indeksie. */
function findBest(rel, index) {
  const parts = rel.split('/');
  const lower = parts.map((s) => s.toLowerCase());
  const cands = index.byName.get(lower[lower.length - 1]) || [];
  let best = 0;
  let winners = [];
  for (const f of cands) {
    const fp = f.lparts;
    let n = 0;
    while (n < lower.length && n < fp.length && lower[lower.length - 1 - n] === fp[fp.length - 1 - n]) n++;
    if (n > best) {
      best = n;
      winners = [f];
    } else if (n === best && n > 0) winners.push(f);
  }
  const exactOne = winners.find((f) => best === lower.length && f.lparts.length === lower.length);
  return {
    parts,
    common: best,
    cands: exactOne ? [exactOne] : winners,
    exact: !!exactOne,
  };
}

const keyOf = (from, to) => `${from}\u0000${to}`;

function voteFor(votes, parts, f, common) {
  const from = parts.slice(0, parts.length - common).join('/');
  const to = f.parts.slice(0, f.parts.length - common).join('/');
  const k = keyOf(from, to);
  votes.set(k, (votes.get(k) || 0) + 1);
}

function voteOf(votes, parts, f, common) {
  const from = parts.slice(0, parts.length - common).join('/');
  const to = f.parts.slice(0, f.parts.length - common).join('/');
  return votes.get(keyOf(from, to)) || 0;
}

function topOffset(votes) {
  let best = null;
  for (const [k, n] of votes) {
    if (!best || n > best.n) {
      const [from, to] = k.split('\u0000');
      best = { from, to, n };
    }
  }
  return best;
}

/** Przenosi ścieżkę zgodnie z najczęstszym przesunięciem prefiksu (dla plików bez odpowiednika). */
function mapPath(rel, offset) {
  if (!offset) return rel;
  const { from, to } = offset;
  if (from === '') return to ? `${to}/${rel}` : rel;
  if (rel.toLowerCase().startsWith(from.toLowerCase() + '/')) {
    const rest = rel.slice(from.length + 1);
    return to ? `${to}/${rest}` : rest;
  }
  return rel;
}

/**
 * Dopasowuje listę "źródłowych ścieżek" do plików z drzewa target.
 * @param {{rel:string}[]} items
 * @param {{rel:string,abs:string,size:number}[]} targetFiles
 * @param {{allowSuffix?:boolean}} opts
 * @returns {{results: object[], offset: {from:string,to:string,n:number}|null}}
 */
function matchAll(items, targetFiles, opts = {}) {
  const allowSuffix = opts.allowSuffix !== false;
  const index = indexFiles(targetFiles);
  const votes = new Map();
  const found = items.map((it) => {
    const r = findBest(it.rel, index);
    return { it, r };
  });

  // 1) głosy tylko z jednoznacznych dopasowań
  for (const { it, r } of found) {
    if (r.cands.length === 1 && r.common > 0 && (r.exact || allowSuffix)) {
      voteFor(votes, r.parts, r.cands[0], r.common);
    }
  }

  const results = found.map(({ it, r }) => {
    if (!r.cands.length || r.common === 0 || (!r.exact && !allowSuffix)) {
      return { item: it, status: 'none', file: null, candidates: [] };
    }
    let pick = r.cands[0];
    let status = r.exact ? 'exact' : 'suffix';
    if (r.cands.length > 1) {
      let bestV = -1;
      let tie = false;
      for (const c of r.cands) {
        const v = voteOf(votes, r.parts, c, r.common);
        if (v > bestV) {
          bestV = v;
          pick = c;
          tie = false;
        } else if (v === bestV) tie = true;
      }
      if (tie) status = 'ambiguous';
    }
    const weak = !r.exact && r.common === 1;
    return {
      item: it,
      status,
      weak,
      common: r.common,
      file: pick,
      candidates: r.cands.length > 1 ? r.cands.map((c) => c.rel) : [],
    };
  });

  return { results, offset: topOffset(votes) };
}

module.exports = { matchAll, mapPath };
