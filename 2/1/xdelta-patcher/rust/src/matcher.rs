//! Dopasowywanie plików po strukturze folderów (odpowiednik `electron/core/match.cjs`).
//!
//! Plik „A” (zmodyfikowany albo wpis z patcha) dopasowujemy do pliku w drugim drzewie o tej samej nazwie
//! (bez wielkości liter) i NAJDŁUŻSZYM wspólnym „ogonie” ścieżki. Niejednoznaczności rozstrzyga „głosowanie”
//! – najczęstsze przesunięcie prefiksów wygrywa.
use crate::util::FileInfo;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Exact,
    Suffix,
    Ambiguous,
    None,
}

#[derive(Clone, Debug)]
pub struct MatchResult {
    pub status: Status,
    pub weak: bool,
    pub common: usize,
    /// indeks pliku z drzewa docelowego
    pub file: Option<usize>,
    pub candidates: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offset {
    pub from: String,
    pub to: String,
    pub n: usize,
}

struct Indexed {
    parts: Vec<String>,
    lparts: Vec<String>,
}

struct Found {
    parts: Vec<String>,
    common: usize,
    cands: Vec<usize>,
    exact: bool,
}

type VoteKey = (String, String);

#[derive(Default)]
struct Votes {
    order: Vec<VoteKey>,
    map: HashMap<VoteKey, usize>,
}

impl Votes {
    fn add(&mut self, k: VoteKey) {
        if let Some(n) = self.map.get_mut(&k) {
            *n += 1;
        } else {
            self.order.push(k.clone());
            self.map.insert(k, 1);
        }
    }
    fn get(&self, k: &VoteKey) -> usize {
        self.map.get(k).copied().unwrap_or(0)
    }
    fn top(&self) -> Option<Offset> {
        let mut best: Option<Offset> = None;
        for k in &self.order {
            let n = self.map[k];
            if best.as_ref().map(|b| n > b.n).unwrap_or(true) {
                best = Some(Offset { from: k.0.clone(), to: k.1.clone(), n });
            }
        }
        best
    }
}

fn key_of(parts: &[String], f: &Indexed, common: usize) -> VoteKey {
    (parts[..parts.len() - common].join("/"), f.parts[..f.parts.len() - common].join("/"))
}

/// Dopasowuje listę ścieżek względnych `items` do plików z drzewa `targets`.
pub fn match_all(items: &[String], targets: &[FileInfo], allow_suffix: bool) -> (Vec<MatchResult>, Option<Offset>) {
    let idx: Vec<Indexed> = targets
        .iter()
        .map(|f| {
            let parts: Vec<String> = f.rel.split('/').map(|s| s.to_string()).collect();
            let lparts = parts.iter().map(|s| s.to_lowercase()).collect();
            Indexed { parts, lparts }
        })
        .collect();
    let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, f) in idx.iter().enumerate() {
        by_name.entry(f.lparts.last().map(|s| s.as_str()).unwrap_or("")).or_default().push(i);
    }
    let found: Vec<Found> = items
        .iter()
        .map(|rel| {
            let parts: Vec<String> = rel.split('/').map(|s| s.to_string()).collect();
            let lower: Vec<String> = parts.iter().map(|s| s.to_lowercase()).collect();
            let cands = by_name.get(lower.last().map(|s| s.as_str()).unwrap_or("")).cloned().unwrap_or_default();
            let mut best = 0;
            let mut winners: Vec<usize> = vec![];
            for ci in cands {
                let fp = &idx[ci].lparts;
                let mut n = 0;
                while n < lower.len() && n < fp.len() && lower[lower.len() - 1 - n] == fp[fp.len() - 1 - n] {
                    n += 1;
                }
                if n > best {
                    best = n;
                    winners = vec![ci];
                } else if n == best && n > 0 {
                    winners.push(ci);
                }
            }
            let exact_one = if best == lower.len() { winners.iter().copied().find(|&w| idx[w].lparts.len() == lower.len()) } else { None };
            Found { parts, common: best, exact: exact_one.is_some(), cands: exact_one.map(|e| vec![e]).unwrap_or(winners) }
        })
        .collect();

    let mut votes = Votes::default();
    for f in &found {
        if f.cands.len() == 1 && f.common > 0 && (f.exact || allow_suffix) {
            votes.add(key_of(&f.parts, &idx[f.cands[0]], f.common));
        }
    }
    let results = found
        .iter()
        .map(|f| {
            if f.cands.is_empty() || f.common == 0 || (!f.exact && !allow_suffix) {
                return MatchResult { status: Status::None, weak: false, common: 0, file: None, candidates: vec![] };
            }
            let mut pick = f.cands[0];
            let mut status = if f.exact { Status::Exact } else { Status::Suffix };
            if f.cands.len() > 1 {
                let mut best_v: i64 = -1;
                let mut tie = false;
                for &c in &f.cands {
                    let v = votes.get(&key_of(&f.parts, &idx[c], f.common)) as i64;
                    if v > best_v {
                        best_v = v;
                        pick = c;
                        tie = false;
                    } else if v == best_v {
                        tie = true;
                    }
                }
                if tie {
                    status = Status::Ambiguous;
                }
            }
            MatchResult {
                status,
                weak: !f.exact && f.common == 1,
                common: f.common,
                file: Some(pick),
                candidates: if f.cands.len() > 1 { f.cands.iter().map(|&c| targets[c].rel.clone()).collect() } else { vec![] },
            }
        })
        .collect();
    (results, votes.top())
}

/// Przenosi ścieżkę zgodnie z najczęstszym przesunięciem prefiksu (dla plików bez odpowiednika).
pub fn map_path(rel: &str, offset: &Option<Offset>) -> String {
    let Some(o) = offset else { return rel.to_string() };
    if o.from.is_empty() {
        return if o.to.is_empty() { rel.to_string() } else { format!("{}/{}", o.to, rel) };
    }
    let prefix = format!("{}/", o.from.to_lowercase());
    if rel.to_lowercase().starts_with(&prefix) {
        let rest = &rel[o.from.len() + 1..];
        return if o.to.is_empty() { rest.to_string() } else { format!("{}/{}", o.to, rest) };
    }
    rel.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    fn fi(rel: &str) -> FileInfo {
        FileInfo { rel: rel.into(), abs: PathBuf::from(rel), size: 1 }
    }
    #[test]
    fn suffix_and_vote() {
        let orig = vec![fi("data/maps/level1.bin"), fi("data/a.bin"), fi("other/a.bin")];
        let items: Vec<String> = ["Mod/Game/data/maps/level1.bin", "Mod/Game/data/a.bin"].iter().map(|s| s.to_string()).collect();
        let (r, off) = match_all(&items, &orig, true);
        assert_eq!(r[0].status, Status::Suffix);
        assert_eq!(r[0].common, 3);
        assert_eq!(r[1].file, Some(1));
        assert_eq!(off.unwrap().from, "Mod/Game");
        let (r2, _) = match_all(&items, &orig, false);
        assert_eq!(r2[0].status, Status::None);
    }
    #[test]
    fn exact_and_map_path() {
        let orig = vec![fi("x/y.bin")];
        let (r, _) = match_all(&["x/y.bin".to_string()], &orig, true);
        assert_eq!(r[0].status, Status::Exact);
        let o = Some(Offset { from: "Mod/Game".into(), to: "".into(), n: 2 });
        assert_eq!(map_path("Mod/Game/new/f.dat", &o), "new/f.dat");
    }
}
