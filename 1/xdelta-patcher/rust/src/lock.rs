//! Weryfikacja oryginału – 3. rodzaj patcha „ORYGINAŁ INNY + ZMODYFIKOWANE PLIKI” (odpowiednik `lock.cjs`).
//! Opis dowolnego oryginału (plik / wiele plików / folder) leży w manifeście patcha (`manifest.lock`, format v5).
//! Patch uruchomi się dopiero po wskazaniu zgodnego oryginału.
use crate::checksum;
use crate::ctx::Ctx;
use crate::error::{Error, Result};
use crate::util::{self, Ignore};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const KIND: &str = "xdp-original";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LockFile {
    pub path: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sha256: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lock {
    pub kind: String,
    #[serde(default)]
    pub version: u32,
    /// "sha256" | "size"
    #[serde(default)]
    pub method: String,
    /// "folder" | "file"
    #[serde(default)]
    pub root_type: String,
    #[serde(default)]
    pub root_name: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub created_with: String,
    #[serde(default)]
    pub files: Vec<LockFile>,
}

pub fn method_label(m: &str) -> &'static str {
    if m == "size" {
        "rozmiar plików (szybko)"
    } else {
        "suma kontrolna SHA-256"
    }
}

/// Wskazany oryginał: folder albo pojedynczy plik.
#[derive(Clone, Debug, Default)]
pub struct Root {
    pub dir: PathBuf,
    pub file: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct LockInfo {
    pub method: String,
    pub method_label: String,
    pub root_type: String,
    pub root_name: String,
    pub file_count: usize,
    pub total_size: u64,
}

pub fn describe(l: &Lock) -> LockInfo {
    LockInfo {
        method: l.method.clone(),
        method_label: method_label(&l.method).to_string(),
        root_type: l.root_type.clone(),
        root_name: l.root_name.clone(),
        file_count: l.files.len(),
        total_size: l.files.iter().map(|f| f.size).sum(),
    }
}

pub fn normalize(mut l: Lock) -> Result<Lock> {
    if l.kind != KIND {
        return Err(Error::msg("Opis oryginału w patchu jest nieprawidłowy (brak znacznika „xdp-original”)."));
    }
    if l.files.is_empty() {
        return Err(Error::msg("Opis oryginału w patchu jest pusty."));
    }
    if l.method != "size" {
        l.method = "sha256".into();
    }
    if l.root_type != "file" {
        l.root_type = "folder".into();
    }
    for f in &mut l.files {
        f.path = f.path.replace('\\', "/");
        f.sha256 = f.sha256.to_lowercase();
    }
    Ok(l)
}

/// Buduje opis z listy plików (sortowanie po ścieżce).
pub fn build(mut files: Vec<LockFile>, method: &str, root_type: &str, root_name: &str, created_with: &str) -> Result<Lock> {
    let m = if method == "size" { "size" } else { "sha256" };
    for f in &mut files {
        f.path = f.path.replace('\\', "/");
        f.sha256 = f.sha256.to_lowercase();
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    if files.is_empty() {
        return Err(Error::msg("Brak plików oryginału do zapisania w patchu."));
    }
    if m == "sha256" && files.iter().any(|f| f.sha256.is_empty()) {
        return Err(Error::msg("Brak sumy SHA-256 dla części plików oryginału."));
    }
    Ok(Lock {
        kind: KIND.into(),
        version: 1,
        method: m.into(),
        root_type: if root_type == "file" { "file" } else { "folder" }.into(),
        root_name: root_name.into(),
        created_at: util::now_iso(),
        created_with: created_with.into(),
        files,
    })
}

/// Skanuje DOWOLNY oryginał (folder ze strukturą albo plik): rozmiary i – przy `sha256` – sumy SHA-256.
pub fn scan(original: &Path, method: &str, ignore: &Ignore, exclude: &[PathBuf], ctx: &Ctx, created_with: &str) -> Result<Lock> {
    let md = std::fs::metadata(original).map_err(|_| Error::msg(format!("Nie istnieje: oryginał ({})", original.display())))?;
    let m = if method == "size" { "size" } else { "sha256" };
    let skip: Vec<String> = exclude.iter().map(|p| p.to_string_lossy().to_lowercase()).collect();
    let (files, root_type): (Vec<util::FileInfo>, &str) = if md.is_file() {
        (vec![util::FileInfo { rel: util::base_name(original), abs: original.to_path_buf(), size: md.len() }], "file")
    } else if md.is_dir() {
        ctx.stage("scan", "Skanowanie oryginału…", 0.0);
        let all = util::walk(original, ignore, ctx)?;
        (all.into_iter().filter(|f| !skip.contains(&f.abs.to_string_lossy().to_lowercase())).collect(), "folder")
    } else {
        return Err(Error::msg(format!("Nieobsługiwany typ ścieżki: oryginał ({})", original.display())));
    };
    if files.is_empty() {
        return Err(Error::msg("Wskazany oryginał nie zawiera żadnych plików – nie ma czego porównywać."));
    }
    let total: u64 = files.iter().map(|f| f.size).sum();
    let mut done = 0u64;
    let n = files.len();
    let mut list = vec![];
    for (i, f) in files.iter().enumerate() {
        ctx.check()?;
        let mut e = LockFile { path: f.rel.clone(), size: f.size, sha256: String::new() };
        if m == "sha256" {
            let h = checksum::hash_file(&f.abs, &[checksum::Algo::Sha256], ctx, &mut |b| {
                done += b;
                ctx.progress("hash", "Sumy kontrolne oryginału", &f.rel, i, n, 0.0, if total > 0 { (done as f64 / total as f64).min(1.0) } else { 1.0 });
            })?;
            e.sha256 = h.get("sha256").cloned().unwrap_or_default();
        }
        list.push(e);
    }
    let root_name = if root_type == "file" { util::base_name(original) } else { util::base_name(&std::fs::canonicalize(original).unwrap_or_else(|_| original.to_path_buf())) };
    build(list, m, root_type, &root_name, created_with)
}

#[derive(Clone, Debug)]
pub struct Problem {
    pub path: String,
    pub reason: String,
    pub expected_size: Option<u64>,
    pub found_size: Option<u64>,
    pub detail: String,
}

#[derive(Clone, Debug, Default)]
pub struct VerifyResult {
    pub ok: bool,
    pub method: String,
    pub total: usize,
    pub checked: usize,
    pub verified: usize,
    pub problems: Vec<Problem>,
    pub problem_count: usize,
    pub root_is_file: bool,
    pub message: String,
}

struct Cand {
    rel: String,
    abs: PathBuf,
    size: u64,
    lparts: Vec<String>,
}

fn lower_parts(rel: &str) -> Vec<String> {
    rel.split('/').map(|s| s.to_lowercase()).collect()
}

fn tail(a: &[String], b: &[String]) -> usize {
    let mut n = 0;
    while n < a.len() && n < b.len() && a[a.len() - 1 - n] == b[b.len() - 1 - n] {
        n += 1;
    }
    n
}

/// Porównuje oryginał z opisem. Zasady dopasowania – patrz nagłówek modułu / AGENTS.md §6c.
pub fn verify(lock: &Lock, root: &Root, ignore: &Ignore, ctx: &Ctx) -> Result<VerifyResult> {
    let use_hash = lock.method == "sha256";
    let root_is_file = root.file.is_some();
    let files: Vec<Cand> = if let Some(f) = &root.file {
        let md = std::fs::metadata(f)?;
        vec![Cand { rel: util::base_name(f), abs: f.clone(), size: md.len(), lparts: lower_parts(&util::base_name(f)) }]
    } else {
        ctx.stage("scan", "Sprawdzanie oryginału – skanowanie…", 0.0);
        util::walk(&root.dir, ignore, ctx)?.into_iter().map(|f| Cand { lparts: lower_parts(&f.rel), rel: f.rel, abs: f.abs, size: f.size }).collect()
    };
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, f) in files.iter().enumerate() {
        by_name.entry(f.lparts.last().cloned().unwrap_or_default()).or_default().push(i);
    }
    let mut cache: HashMap<PathBuf, String> = HashMap::new();
    let same = |f: &Cand, e: &LockFile, cache: &mut HashMap<PathBuf, String>| -> Result<bool> {
        if f.size != e.size {
            return Ok(false);
        }
        if !use_hash {
            return Ok(true);
        }
        if !cache.contains_key(&f.abs) {
            let h = checksum::sha256_file(&f.abs, ctx)?;
            cache.insert(f.abs.clone(), h);
        }
        Ok(cache[&f.abs] == e.sha256)
    };
    let total = lock.files.len();
    let mut problems: Vec<Problem> = vec![];
    let mut verified = 0usize;
    let mut checked = 0usize;
    if root_is_file {
        let f = &files[0];
        let fl = f.lparts.last().cloned().unwrap_or_default();
        let named: Vec<&LockFile> = lock.files.iter().filter(|e| lower_parts(&e.path).pop().unwrap_or_default() == fl).collect();
        let mut hit = false;
        for e in &named {
            if !hit && same(f, e, &mut cache)? {
                hit = true;
            }
        }
        if !hit && named.is_empty() {
            for e in &lock.files {
                if !hit && e.size == f.size && same(f, e, &mut cache)? {
                    hit = true;
                }
            }
        }
        checked = 1;
        if hit {
            verified = 1;
        } else {
            let e0 = named.first();
            problems.push(Problem {
                path: f.rel.clone(),
                reason: match e0 {
                    Some(e) => if e.size != f.size { "size" } else { "hash" }.into(),
                    None => "unknown".into(),
                },
                expected_size: e0.map(|e| e.size),
                found_size: Some(f.size),
                detail: if e0.is_some() { "ten plik nie jest tym, który wskazano przy budowie patcha" } else { "plik nie występuje na liście oryginału tego patcha" }.into(),
            });
        }
    } else {
        for (seen, e) in lock.files.iter().enumerate() {
            ctx.check()?;
            ctx.progress("verify", if use_hash { "Sprawdzanie sum kontrolnych oryginału" } else { "Sprawdzanie rozmiarów oryginału" }, &e.path, seen, total, 0.0, if total > 0 { seen as f64 / total as f64 } else { 1.0 });
            checked += 1;
            let el = lower_parts(&e.path);
            let cands = by_name.get(el.last().unwrap()).cloned().unwrap_or_default();
            if cands.is_empty() {
                problems.push(Problem { path: e.path.clone(), reason: "missing".into(), expected_size: Some(e.size), found_size: None, detail: "brak pliku w wskazanym oryginale".into() });
                continue;
            }
            let best = cands.iter().map(|&c| tail(&el, &files[c].lparts)).max().unwrap_or(0);
            let tier: Vec<usize> = cands.into_iter().filter(|&c| tail(&el, &files[c].lparts) == best).collect();
            let mut ok = false;
            for &c in &tier {
                if same(&files[c], e, &mut cache)? {
                    ok = true;
                    break;
                }
            }
            if ok {
                verified += 1;
            } else {
                let c0 = &files[tier[0]];
                let size_bad = !tier.iter().any(|&c| files[c].size == e.size);
                problems.push(Problem {
                    path: e.path.clone(),
                    reason: if size_bad { "size" } else { "hash" }.into(),
                    expected_size: Some(e.size),
                    found_size: Some(c0.size),
                    detail: if size_bad { format!("inny rozmiar (jest {} B, powinno być {} B)", c0.size, e.size) } else { "inna zawartość (suma SHA-256 się nie zgadza)".into() },
                });
            }
        }
    }
    let ok = problems.is_empty();
    let label = method_label(&lock.method);
    let message = if ok {
        if root_is_file {
            format!("Oryginał zgodny – wskazany plik jest jednym z plików, do których zbudowano patch ({label}).")
        } else {
            format!("Oryginał zgodny – sprawdzono {verified} z {total} plików ({label}).")
        }
    } else {
        let first: Vec<String> = problems.iter().take(5).map(|p| format!("• {} – {}", p.path, p.detail)).collect();
        format!(
            "Wskazany oryginał nie jest zgodny z tym, do którego zbudowano patch ({label}): {} z {} sprawdzanych {} nie pasuje.\n{}{}",
            problems.len(),
            checked,
            if root_is_file { "plików" } else { "wpisów" },
            first.join("\n"),
            if problems.len() > 5 { format!("\n… i {} kolejnych.", problems.len() - 5) } else { String::new() }
        )
    };
    let first_line = message.lines().next().unwrap_or("").to_string();
    if ok {
        ctx.success(first_line)
    } else {
        ctx.error(first_line)
    }
    let problem_count = problems.len();
    problems.truncate(200);
    Ok(VerifyResult { ok, method: lock.method.clone(), total, checked, verified, problems, problem_count, root_is_file, message })
}
