//! Sumy kontrolne: CRC-32, MD5, SHA-1, SHA-256, SHA-512 liczone w jednym przebiegu po pliku
//! (odpowiednik `electron/core/checksum.cjs`).
use crate::ctx::Ctx;
use crate::error::{Error, Result};
use crate::util::{self, Ignore};
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Mapa `algorytm → suma (hex małymi literami)`.
pub type Hashes = BTreeMap<String, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Algo {
    Crc32,
    Md5,
    Sha1,
    Sha256,
    Sha512,
}

pub const ALL: [Algo; 5] = [Algo::Crc32, Algo::Md5, Algo::Sha1, Algo::Sha256, Algo::Sha512];
/// Dodatkowe sumy zapisywane domyślnie w patchu (SHA-256 jest zawsze).
pub const DEFAULT_EXTRA: [Algo; 3] = [Algo::Crc32, Algo::Md5, Algo::Sha1];

impl Algo {
    pub fn key(self) -> &'static str {
        match self {
            Algo::Crc32 => "crc32",
            Algo::Md5 => "md5",
            Algo::Sha1 => "sha1",
            Algo::Sha256 => "sha256",
            Algo::Sha512 => "sha512",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Algo::Crc32 => "CRC-32",
            Algo::Md5 => "MD5",
            Algo::Sha1 => "SHA-1",
            Algo::Sha256 => "SHA-256",
            Algo::Sha512 => "SHA-512",
        }
    }
    pub fn hex_len(self) -> usize {
        match self {
            Algo::Crc32 => 8,
            Algo::Md5 => 32,
            Algo::Sha1 => 40,
            Algo::Sha256 => 64,
            Algo::Sha512 => 128,
        }
    }
    pub fn parse(s: &str) -> Option<Algo> {
        let t: String = s.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        ALL.iter().copied().find(|a| a.key() == t)
    }
}

pub fn label_of(key: &str) -> String {
    Algo::parse(key).map(|a| a.label().to_string()).unwrap_or_else(|| key.to_string())
}

pub fn hex(bytes: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(D[(b >> 4) as usize] as char);
        s.push(D[(b & 15) as usize] as char);
    }
    s
}

/// Filtruje listę algorytmów: bez duplikatów, w stałej kolejności; pusta → `fallback`.
pub fn norm_algos(list: &[Algo], fallback: &[Algo]) -> Vec<Algo> {
    let out: Vec<Algo> = ALL.iter().copied().filter(|a| list.contains(a)).collect();
    if out.is_empty() {
        fallback.to_vec()
    } else {
        out
    }
}

pub fn norm_algo_names(list: &[String], fallback: &[Algo]) -> Vec<Algo> {
    let v: Vec<Algo> = list.iter().filter_map(|s| Algo::parse(s)).collect();
    norm_algos(&v, fallback)
}

/// „Hasher” liczący wskazane algorytmy naraz.
pub struct Hasher {
    algos: Vec<Algo>,
    crc: Option<crc32fast::Hasher>,
    md5: Option<Md5>,
    sha1: Option<Sha1>,
    sha256: Option<Sha256>,
    sha512: Option<Sha512>,
}

impl Hasher {
    pub fn new(algos: &[Algo]) -> Self {
        let list = norm_algos(algos, &[Algo::Sha256]);
        Hasher {
            crc: list.contains(&Algo::Crc32).then(crc32fast::Hasher::new),
            md5: list.contains(&Algo::Md5).then(Md5::new),
            sha1: list.contains(&Algo::Sha1).then(Sha1::new),
            sha256: list.contains(&Algo::Sha256).then(Sha256::new),
            sha512: list.contains(&Algo::Sha512).then(Sha512::new),
            algos: list,
        }
    }
    pub fn algos(&self) -> &[Algo] {
        &self.algos
    }
    pub fn update(&mut self, buf: &[u8]) {
        if let Some(h) = &mut self.crc {
            h.update(buf);
        }
        if let Some(h) = &mut self.md5 {
            h.update(buf);
        }
        if let Some(h) = &mut self.sha1 {
            h.update(buf);
        }
        if let Some(h) = &mut self.sha256 {
            h.update(buf);
        }
        if let Some(h) = &mut self.sha512 {
            h.update(buf);
        }
    }
    pub fn finish(self) -> Hashes {
        let mut out = Hashes::new();
        if let Some(h) = self.crc {
            out.insert("crc32".into(), format!("{:08x}", h.finalize()));
        }
        if let Some(h) = self.md5 {
            out.insert("md5".into(), hex(&h.finalize()[..]));
        }
        if let Some(h) = self.sha1 {
            out.insert("sha1".into(), hex(&h.finalize()[..]));
        }
        if let Some(h) = self.sha256 {
            out.insert("sha256".into(), hex(&h.finalize()[..]));
        }
        if let Some(h) = self.sha512 {
            out.insert("sha512".into(), hex(&h.finalize()[..]));
        }
        out
    }
}

pub fn hash_bytes(buf: &[u8], algos: &[Algo]) -> Hashes {
    let mut h = Hasher::new(algos);
    h.update(buf);
    h.finish()
}

/// Liczy sumy ze strumienia; `on_bytes(n)` – raport postępu.
pub fn hash_reader<R: Read + ?Sized>(r: &mut R, algos: &[Algo], ctx: &Ctx, on_bytes: &mut dyn FnMut(u64)) -> Result<Hashes> {
    let mut h = Hasher::new(algos);
    let mut buf = vec![0u8; 1 << 20];
    loop {
        ctx.check()?;
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        on_bytes(n as u64);
    }
    Ok(h.finish())
}

pub fn hash_file(path: &Path, algos: &[Algo], ctx: &Ctx, on_bytes: &mut dyn FnMut(u64)) -> Result<Hashes> {
    let mut f = File::open(path).map_err(|e| Error::msg(format!("Nie można otworzyć pliku {}: {e}", path.display())))?;
    hash_reader(&mut f, algos, ctx, on_bytes)
}

pub fn sha256_file(path: &Path, ctx: &Ctx) -> Result<String> {
    Ok(hash_file(path, &[Algo::Sha256], ctx, &mut |_| {})?.remove("sha256").unwrap_or_default())
}

/// Zakres pliku `[start, start+len)` – np. patch wbudowany w `.exe`.
pub fn hash_range(path: &Path, start: u64, len: u64, algos: &[Algo], ctx: &Ctx) -> Result<Hashes> {
    let mut f = File::open(path)?;
    f.seek(SeekFrom::Start(start))?;
    let mut lim = f.take(len);
    hash_reader(&mut lim, algos, ctx, &mut |_| {})
}

// ---- porównywanie ----

/// Czyści wpisaną sumę: spacje, „0x”, dwukropki/myślniki w zapisie „AA:BB:…”, wielkość liter.
pub fn norm_hex(s: &str) -> String {
    let mut t = s.trim().to_string();
    if t.len() > 2 && (t.starts_with("0x") || t.starts_with("0X")) {
        t = t[2..].to_string();
    }
    let sep = |c: char| c == ':' || c == '-' || c == ' ';
    if t.contains(sep) {
        let parts: Vec<&str> = t.split(sep).collect();
        if parts.len() > 1 && parts.iter().all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit())) {
            t = parts.concat();
        }
    }
    t.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase()
}

/// Zgaduje algorytm po długości sumy (8 = CRC-32, 32 = MD5, 40 = SHA-1, 64 = SHA-256, 128 = SHA-512).
pub fn detect_algo(h: &str) -> Option<Algo> {
    let h = norm_hex(h);
    if h.is_empty() || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    ALL.iter().copied().find(|a| a.hex_len() == h.len())
}

#[derive(Clone, Debug, Default)]
pub struct MatchInfo {
    pub valid: bool,
    pub matched: bool,
    pub algo: Option<Algo>,
    pub expected: String,
    pub actual: String,
    pub error: String,
}

pub fn match_hash(expected: &str, hashes: &Hashes) -> MatchInfo {
    let exp = norm_hex(expected);
    let Some(algo) = detect_algo(&exp) else {
        return MatchInfo { error: "Nie rozpoznano sumy (oczekiwano CRC-32, MD5, SHA-1, SHA-256 albo SHA-512 w zapisie szesnastkowym).".into(), ..Default::default() };
    };
    match hashes.get(algo.key()) {
        None => MatchInfo { valid: true, algo: Some(algo), error: format!("Suma {} nie została obliczona.", algo.label()), ..Default::default() },
        Some(a) => MatchInfo { valid: true, matched: *a == exp, algo: Some(algo), expected: exp, actual: a.clone(), error: String::new() },
    }
}

/// Porównuje sumy z manifestu (`want`) z obliczonymi (`have`); zwraca klucze niezgodnych algorytmów.
pub fn diff_hashes(want: &Hashes, have: &Hashes) -> Vec<String> {
    let mut bad = vec![];
    for a in ALL {
        let k = a.key();
        if let (Some(w), Some(h)) = (want.get(k), have.get(k)) {
            if !w.is_empty() && w.to_lowercase() != *h {
                bad.push(k.to_string());
            }
        }
    }
    bad
}

pub fn labels(keys: &[String]) -> String {
    keys.iter().map(|k| label_of(k)).collect::<Vec<_>>().join(", ")
}

// ---- listy sum ----

#[derive(Clone, Debug)]
pub struct ListEntry {
    pub hash: String,
    pub file: String,
    pub algo: Option<Algo>,
}

fn is_hex(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Parsuje plik z sumami (sha256sum / md5sum / SFV / BSD).
pub fn parse_list(text: &str) -> Vec<ListEntry> {
    let mut out = vec![];
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        // BSD: ALGO (plik) = hex
        if let (Some(lp), Some(rp)) = (line.find(" ("), line.rfind(") = ")) {
            if rp > lp {
                let alg = line[..lp].to_uppercase().replace('-', "");
                if ["MD5", "SHA1", "SHA256", "SHA512", "CRC32"].contains(&alg.as_str()) {
                    let h = line[rp + 4..].trim();
                    if is_hex(h) {
                        out.push(ListEntry { hash: norm_hex(h), file: line[lp + 2..rp].to_string(), algo: detect_algo(h) });
                        continue;
                    }
                }
            }
        }
        // GNU: hex  *plik
        let l2 = line.trim_start_matches('\\');
        if let Some(sp) = l2.find(char::is_whitespace) {
            let (h, rest) = l2.split_at(sp);
            if is_hex(h) && (32..=128).contains(&h.len()) {
                let rest = rest.trim_start();
                let rest = rest.strip_prefix('*').unwrap_or(rest);
                if !rest.is_empty() {
                    out.push(ListEntry { hash: norm_hex(h), file: rest.to_string(), algo: detect_algo(h) });
                    continue;
                }
            }
        }
        // SFV: plik CRC32
        if let Some(sp) = line.rfind(char::is_whitespace) {
            let (name, h) = line.split_at(sp);
            let h = h.trim();
            if h.len() == 8 && is_hex(h) && !name.trim().is_empty() {
                out.push(ListEntry { hash: norm_hex(h), file: name.trim().to_string(), algo: Some(Algo::Crc32) });
            }
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListFormat {
    Gnu,
    Bsd,
    Sfv,
}

#[derive(Clone, Debug, Default)]
pub struct SumRow {
    pub path: PathBuf,
    pub rel: String,
    pub size: u64,
    pub hashes: Hashes,
    pub error: Option<String>,
}

pub fn format_list(rows: &[SumRow], algo: Algo, format: ListFormat) -> String {
    let mut lines: Vec<String> = vec![];
    if format == ListFormat::Sfv {
        lines.push("; Wygenerowano przez XDelta Folder Patcher".into());
    }
    for r in rows {
        let Some(h) = r.hashes.get(algo.key()) else { continue };
        let name = r.rel.replace('\\', "/");
        match format {
            ListFormat::Bsd => lines.push(format!("{} ({}) = {}", algo.label().replace('-', ""), name, h)),
            ListFormat::Sfv => lines.push(format!("{name} {h}")),
            ListFormat::Gnu => lines.push(format!("{h} *{name}")),
        }
    }
    lines.join("\r\n") + "\r\n"
}

pub fn save_list(rows: &[SumRow], algo: Algo, format: ListFormat, out: &Path) -> Result<()> {
    let a = if format == ListFormat::Sfv { Algo::Crc32 } else { algo };
    if let Some(d) = out.parent() {
        util::ensure_dir(d)?;
    }
    std::fs::write(out, format_list(rows, a, format))?;
    Ok(())
}

/// Liczy sumy plików i/lub folderów (rekurencyjnie).
pub fn compute(paths: &[PathBuf], algos: &[Algo], ctx: &Ctx) -> Result<Vec<SumRow>> {
    let list = norm_algos(algos, &[Algo::Crc32, Algo::Md5, Algo::Sha1, Algo::Sha256]);
    let mut items: Vec<(PathBuf, String, u64)> = vec![];
    for p in paths {
        if p.as_os_str().is_empty() {
            continue;
        }
        let md = std::fs::metadata(p).map_err(|_| Error::msg(format!("Nie istnieje: {}", p.display())))?;
        if md.is_dir() {
            ctx.stage("scan", "Skanowanie folderu…", 0.0);
            let files = util::walk(p, &Ignore::none(), ctx)?;
            let base = util::base_name(p);
            for f in files {
                items.push((f.abs, format!("{}/{}", base, f.rel), f.size));
            }
        } else if md.is_file() {
            items.push((p.clone(), util::base_name(p), md.len()));
        }
    }
    if items.is_empty() {
        return Err(Error::msg("Brak plików do obliczenia sum."));
    }
    let total: u64 = items.iter().map(|i| i.2).sum::<u64>() + 1;
    let mut done = 0u64;
    let mut rows = vec![];
    let n = items.len();
    for (i, (abs, rel, size)) in items.into_iter().enumerate() {
        ctx.check()?;
        let mut seen = 0u64;
        let mut row = SumRow { path: abs.clone(), rel: rel.clone(), size, ..Default::default() };
        let r = hash_file(&abs, &list, ctx, &mut |b| {
            done += b;
            seen += b;
            ctx.progress("hash", "Liczenie sum kontrolnych", &rel, i, n, if size > 0 { seen as f64 / size as f64 } else { 1.0 }, (done as f64 / total as f64).min(0.99));
        });
        match r {
            Ok(h) => row.hashes = h,
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(e) => {
                ctx.error(format!("Błąd przy \"{rel}\": {e}"));
                row.error = Some(e.to_string());
            }
        }
        rows.push(row);
    }
    ctx.stage("done", "Gotowe", 1.0);
    ctx.success(format!(
        "Obliczono sumy: {} plik(ów), algorytmy: {}",
        rows.iter().filter(|r| r.error.is_none()).count(),
        list.iter().map(|a| a.label()).collect::<Vec<_>>().join(", ")
    ));
    Ok(rows)
}

#[derive(Clone, Debug)]
pub struct VerifyOne {
    pub info: MatchInfo,
    pub hashes: Hashes,
    pub size: u64,
}

/// Sprawdza jeden plik względem wpisanej sumy (algorytm wykrywany po długości).
pub fn verify_one(file: &Path, expected: &str, ctx: &Ctx) -> Result<VerifyOne> {
    let algo = detect_algo(expected).ok_or_else(|| Error::msg("Nie rozpoznano sumy (oczekiwano CRC-32, MD5, SHA-1, SHA-256 albo SHA-512 w zapisie szesnastkowym)."))?;
    let md = std::fs::metadata(file).map_err(|_| Error::msg(format!("Nie istnieje plik: {}", file.display())))?;
    if !md.is_file() {
        return Err(Error::msg(format!("Nie istnieje plik: {}", file.display())));
    }
    let mut seen = 0u64;
    let name = util::base_name(file);
    let size = md.len();
    let hashes = hash_file(file, &ALL, ctx, &mut |n| {
        seen += n;
        let f = if size > 0 { seen as f64 / size as f64 } else { 1.0 };
        ctx.progress("hash", "Liczenie sum kontrolnych", &name, 0, 1, f, f.min(0.99));
    })?;
    ctx.stage("done", "Gotowe", 1.0);
    let info = match_hash(expected, &hashes);
    if info.matched {
        ctx.success(format!("✓ Suma {} zgodna", algo.label()));
    } else {
        ctx.warn(format!("✗ Suma {} NIE zgadza się", algo.label()));
    }
    Ok(VerifyOne { info, hashes, size })
}

#[derive(Clone, Debug)]
pub struct ListRow {
    pub rel: String,
    pub algo: Option<Algo>,
    pub expected: String,
    pub actual: String,
    pub size: u64,
    /// ok | mismatch | missing | unknown
    pub status: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct VerifyListResult {
    pub rows: Vec<ListRow>,
    pub ok_count: usize,
    pub mismatch: usize,
    pub missing: usize,
    pub unknown: usize,
    pub ok: bool,
}

/// Weryfikuje foldery/pliki względem listy sum (sha256sum, md5sum, SFV, BSD).
pub fn verify_list(list_file: &Path, base_dir: Option<&Path>, ctx: &Ctx) -> Result<VerifyListResult> {
    let text = String::from_utf8_lossy(&std::fs::read(list_file)?).to_string();
    let entries = parse_list(&text);
    if entries.is_empty() {
        return Err(Error::msg("Nie rozpoznano żadnej sumy w pliku listy."));
    }
    let base = base_dir.map(|p| p.to_path_buf()).unwrap_or_else(|| list_file.parent().map(|p| p.to_path_buf()).unwrap_or_default());
    let mut stats = vec![];
    let mut total = 1u64;
    for e in &entries {
        let abs = util::safe_join(&base, &e.file.replace('\\', "/")).ok();
        let size = abs.as_ref().and_then(|a| std::fs::metadata(a).ok()).map(|m| m.len());
        let abs = if size.is_some() { abs } else { None };
        total += size.unwrap_or(0);
        stats.push((abs, size.unwrap_or(0)));
    }
    let mut res = VerifyListResult::default();
    let mut done = 0u64;
    let n = entries.len();
    for (i, e) in entries.iter().enumerate() {
        ctx.check()?;
        let (abs, size) = &stats[i];
        let mut row = ListRow { rel: e.file.clone(), algo: e.algo, expected: e.hash.clone(), actual: String::new(), size: *size, status: "ok" };
        match (e.algo, abs) {
            (None, _) => {
                row.status = "unknown";
                res.unknown += 1;
            }
            (Some(_), None) => {
                row.status = "missing";
                res.missing += 1;
            }
            (Some(a), Some(p)) => {
                let mut seen = 0u64;
                let h = hash_file(p, &[a], ctx, &mut |b| {
                    done += b;
                    seen += b;
                    ctx.progress("hash", "Weryfikacja listy sum", &e.file, i, n, if *size > 0 { seen as f64 / *size as f64 } else { 1.0 }, (done as f64 / total as f64).min(0.99));
                })?;
                row.actual = h.get(a.key()).cloned().unwrap_or_default();
                if row.actual == e.hash {
                    res.ok_count += 1;
                } else {
                    row.status = "mismatch";
                    res.mismatch += 1;
                }
            }
        }
        if row.status != "ok" {
            ctx.log(
                if row.status == "missing" { crate::Level::Warn } else { crate::Level::Error },
                format!("{}: {}", if row.status == "missing" { "✗ brak pliku" } else { "✗ niezgodna suma" }, e.file),
            );
        }
        res.rows.push(row);
    }
    ctx.stage("done", "Gotowe", 1.0);
    res.ok = res.mismatch == 0 && res.missing == 0 && res.unknown == 0;
    let msg = format!("Lista sum: zgodne {}, niezgodne {}, brak {}, nierozpoznane {}", res.ok_count, res.mismatch, res.missing, res.unknown);
    if res.ok {
        ctx.success(msg)
    } else {
        ctx.warn(msg)
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_sums() {
        let h = hash_bytes(b"abc", &ALL);
        assert_eq!(h["crc32"], "352441c2");
        assert_eq!(h["md5"], "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(h["sha1"], "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(h["sha256"], "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(h["sha512"].len(), 128);
    }
    #[test]
    fn lists() {
        let e = parse_list("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad *a.txt\nSHA1 (b.txt) = a9993e364706816aba3e25717850c26c9cd0d89d\nc.txt 352441C2\n");
        assert_eq!(e.len(), 3);
        assert_eq!(e[0].algo, Some(Algo::Sha256));
        assert_eq!(e[1].file, "b.txt");
        assert_eq!(e[2].algo, Some(Algo::Crc32));
        assert_eq!(norm_hex("0xAA:BB"), "aabb");
    }
}
