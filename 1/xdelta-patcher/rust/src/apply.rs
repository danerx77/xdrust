//! Stosowanie patcha: plik `.xdp` (albo `.exe`) + oryginał (folder LUB pojedynczy plik) → pliki zmodyfikowane
//! (odpowiednik `electron/core/apply.cjs`). Tryby zapisu: nowy folder albo „w miejscu” z kopią zapasową.
use crate::checksum::{self, Algo, Hashes};
use crate::ctx::Ctx;
use crate::error::{Error, Result};
use crate::lock::{self, LockInfo, Root};
use crate::matcher::{self, Offset, Status};
use crate::patchfile::{self, FileEntry, Manifest, OpenPatch};
use crate::util::{self, FileInfo, Ignore};
use crate::xdelta;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

pub const NEEDS_ORIGINAL: &str = "Ten patcher wymaga wskazania oryginału (folder albo plik) – jego zgodność jest sprawdzana przed zastosowaniem patcha.";

fn algos_of(h: &Option<Hashes>) -> Vec<Algo> {
    let mut v = vec![Algo::Sha256];
    if let Some(h) = h {
        for k in h.keys() {
            if let Some(a) = Algo::parse(k) {
                if a != Algo::Sha256 {
                    v.push(a);
                }
            }
        }
    }
    checksum::norm_algos(&v, &[Algo::Sha256])
}

/// Nazwa folderu głównego z manifestu (jeden bezpieczny segment) albo pusty napis.
fn safe_root_folder(name: &Option<String>) -> String {
    let n = name.clone().unwrap_or_default();
    let n = n.trim();
    if n.is_empty() || n == "." || n == ".." || n.chars().any(|c| "\\/:*?\"<>|".contains(c)) {
        String::new()
    } else {
        n.to_string()
    }
}

#[derive(Clone, Debug)]
pub struct Needs {
    pub requires_original: bool,
    pub standalone: bool,
    pub reason: String,
}

/// Czego patch potrzebuje do zastosowania (wyliczane z TYPÓW wpisów).
pub fn describe_needs(m: &Manifest) -> Needs {
    let delta = m.files.iter().filter(|f| f.is_delta()).count();
    let identical = m.files.iter().filter(|f| !f.is_delta() && f.identical).count();
    let requires_original = delta > 0;
    let reason = if requires_original {
        format!("{delta} plik(ów) to delty – wymagają oryginalnych plików w folderze głównym (zgodnych sumą SHA-256)")
    } else if identical > 0 {
        "brak delt – oryginał nie jest wymagany; pliki „bez zmian” są odtwarzane z patcha".into()
    } else {
        "patch zawiera pełne kopie plików – oryginał nie jest wymagany".into()
    };
    Needs { requires_original, standalone: m.standalone || !requires_original, reason }
}

#[derive(Clone, Debug)]
pub struct InspectFile {
    pub path: String,
    pub out_path: Option<String>,
    pub kind: String,
    pub identical: bool,
    pub target_size: u64,
    pub patch_size: u64,
    pub source_size: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Inspect {
    pub name: String,
    pub description: String,
    pub created_at: String,
    pub created_with: String,
    pub xdelta: String,
    pub version: u32,
    pub patch_size: u64,
    pub file_count: usize,
    pub delta_count: usize,
    pub added_count: usize,
    pub identical_count: usize,
    pub root_folder: String,
    pub embedded: bool,
    pub locked: bool,
    pub original: Option<LockInfo>,
    pub requires_original: bool,
    pub standalone: bool,
    pub needs_reason: String,
    pub pair: bool,
    pub checksums: Vec<String>,
    pub has_layout: bool,
    pub layout_top: Vec<String>,
    pub target_total: u64,
    pub files: Vec<InspectFile>,
}

pub fn inspect(patch_file: &Path) -> Result<Inspect> {
    if patch_file.as_os_str().is_empty() {
        return Err(Error::msg("Nie wskazano pliku patcha."));
    }
    let p = patchfile::open_patch(patch_file)?;
    let m = &p.manifest;
    let size = std::fs::metadata(patch_file)?.len();
    let (mut target, mut delta, mut added, mut identical, mut layout) = (0u64, 0, 0, 0, 0);
    let mut top = std::collections::BTreeSet::new();
    for f in &m.files {
        target += f.target_size;
        let l = f.layout();
        if !l.is_empty() {
            layout += 1;
            if l.contains('/') {
                top.insert(l.split('/').next().unwrap().to_string());
            }
        }
        if f.is_delta() {
            delta += 1;
        } else if f.identical {
            identical += 1;
        } else {
            added += 1;
        }
    }
    let needs = describe_needs(m);
    let mut sums = std::collections::BTreeSet::new();
    sums.insert("sha256".to_string());
    if let Some(c) = &m.checksums {
        for a in &c.algorithms {
            if let Some(x) = Algo::parse(a) {
                sums.insert(x.key().to_string());
            }
        }
    }
    for f in &m.files {
        for h in [&f.source_hashes, &f.target_hashes].into_iter().flatten() {
            for k in h.keys() {
                if let Some(x) = Algo::parse(k) {
                    sums.insert(x.key().to_string());
                }
            }
        }
    }
    let checksums: Vec<String> = checksum::ALL.iter().map(|a| a.key().to_string()).filter(|k| sums.contains(k)).collect();
    let original = p.lock.as_ref().map(lock::describe);
    Ok(Inspect {
        name: m.name.clone(),
        description: m.description.clone(),
        created_at: m.created_at.clone(),
        created_with: m.created_with.clone(),
        xdelta: m.xdelta.clone(),
        version: m.version,
        patch_size: size,
        file_count: m.files.len(),
        delta_count: delta,
        added_count: added,
        identical_count: identical,
        root_folder: safe_root_folder(&m.root_folder),
        embedded: p.embedded,
        locked: p.lock.is_some(),
        needs_reason: match &original {
            Some(o) => format!("patch zawiera pełne kopie plików, ale uruchomi się tylko z wskazanym oryginałem ({} plik(ów), {}) – bez niego nie ruszy", o.file_count, o.method_label),
            None => needs.reason.clone(),
        },
        requires_original: needs.requires_original || p.lock.is_some(),
        standalone: needs.standalone && p.lock.is_none(),
        original,
        pair: m.pair || (m.files.len() == 1 && !m.files[0].layout().is_empty() && m.files[0].layout() != m.files[0].path),
        checksums,
        has_layout: layout > 0,
        layout_top: top.into_iter().collect(),
        target_total: target,
        files: m
            .files
            .iter()
            .map(|f| InspectFile {
                path: f.path.clone(),
                out_path: Some(f.layout()).filter(|s| !s.is_empty()),
                kind: f.kind.clone(),
                identical: f.identical,
                target_size: f.target_size,
                patch_size: f.patch_size,
                source_size: f.source_size,
            })
            .collect(),
    })
}

/// „Oryginał” może być FOLDEREM albo POJEDYNCZYM PLIKIEM (1.9.0).
pub fn resolve_root(p: &Path, label: &str) -> Result<Root> {
    if p.as_os_str().is_empty() {
        return Err(Error::msg(format!("Nie wskazano folderu ani pliku: {label}")));
    }
    let md = std::fs::metadata(p).map_err(|_| Error::msg(format!("Ścieżka nie istnieje: {label} ({})", p.display())))?;
    if md.is_dir() {
        Ok(Root { dir: p.to_path_buf(), file: None })
    } else if md.is_file() {
        Ok(Root { dir: p.parent().map(|d| d.to_path_buf()).unwrap_or_default(), file: Some(p.to_path_buf()) })
    } else {
        Err(Error::msg(format!("To nie jest ani plik, ani folder: {label} ({})", p.display())))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PStatus {
    Exact,
    Suffix,
    Ambiguous,
    Missing,
    Add,
}

impl PStatus {
    pub fn label(self) -> &'static str {
        match self {
            PStatus::Exact => "identyczna ścieżka",
            PStatus::Suffix => "po strukturze",
            PStatus::Ambiguous => "niejednoznaczne",
            PStatus::Missing => "brak źródła",
            PStatus::Add => "nowy plik",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PlanRow {
    pub path: String,
    /// "add" | "delta"
    pub kind: &'static str,
    pub identical: bool,
    pub status: PStatus,
    pub weak: bool,
    pub target_size: u64,
    pub patch_size: u64,
    pub source_size: Option<u64>,
    pub root_rel: Option<String>,
    pub root_abs: Option<PathBuf>,
    pub root_size: u64,
    pub size_ok: bool,
    pub out_rel: String,
    pub layout_rel: String,
    pub final_rel: String,
    pub entry: FileEntry,
    pub candidates: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub rows: Vec<PlanRow>,
    pub offset: Option<Offset>,
    pub root_count: usize,
}

/// Dopasowanie wpisów patcha do JEDNEGO pliku wskazanego jako oryginał (nazwa → suma SHA-256 → jedyny wpis).
fn match_single_file(items: &[String], entries: &[&FileEntry], file: &FileInfo, ctx: &Ctx) -> Result<(Vec<matcher::MatchResult>, Option<Offset>)> {
    let lname = file.rel.to_lowercase();
    let base_of = |rel: &str| rel.rsplit('/').next().unwrap_or("").to_lowercase();
    let mut cached: Option<String> = None;
    let mut sha = |ctx: &Ctx| -> Result<String> {
        if cached.is_none() {
            cached = Some(checksum::sha256_file(&file.abs, ctx)?);
        }
        Ok(cached.clone().unwrap())
    };
    let all: Vec<usize> = (0..items.len()).collect();
    let mut chosen: Vec<usize> = all.iter().copied().filter(|&i| base_of(&items[i]) == lname).collect();
    let mut how = "nazwa";
    if chosen.len() > 1 {
        let h = sha(ctx)?;
        let by: Vec<usize> = chosen.iter().copied().filter(|&i| entries[i].source_sha256.as_deref() == Some(&h) || entries[i].target_sha256 == h).collect();
        if !by.is_empty() {
            chosen = by;
        }
    } else if chosen.is_empty() {
        let h = sha(ctx)?;
        chosen = all.iter().copied().filter(|&i| entries[i].source_sha256.as_deref() == Some(&h) || entries[i].target_sha256 == h).collect();
        how = "suma SHA-256";
        if chosen.is_empty() && items.len() == 1 {
            chosen = all.clone();
            how = "jedyny wpis patcha";
        }
    }
    let pick = chosen.first().copied();
    match pick {
        Some(p) => ctx.info(format!("Oryginał to pojedynczy plik „{}” – dopasowano do wpisu „{}” ({how})", file.rel, items[p])),
        None if !items.is_empty() => ctx.warn(format!("Plik „{}” nie pasuje do żadnego wpisu patcha (ani nazwą, ani sumą SHA-256).", file.rel)),
        None => {}
    }
    let results = (0..items.len())
        .map(|i| {
            if Some(i) != pick {
                return matcher::MatchResult { status: Status::None, weak: false, common: 0, file: None, candidates: vec![] };
            }
            let st = if base_of(&items[i]) == lname && items[i].to_lowercase() == lname { Status::Exact } else { Status::Suffix };
            matcher::MatchResult { status: st, weak: false, common: 1, file: Some(0), candidates: vec![] }
        })
        .collect();
    Ok((results, None))
}

pub fn plan(manifest: &Manifest, root_dir: &Path, root_file: Option<&Path>, ignore_text: &str, allow_suffix: bool, ctx: &Ctx) -> Result<Plan> {
    let ignore = Ignore::compile(ignore_text);
    let mut root_files: Vec<FileInfo> = vec![];
    if let Some(rf) = root_file {
        root_files.push(FileInfo { rel: util::base_name(rf), abs: rf.to_path_buf(), size: std::fs::metadata(rf)?.len() });
    } else if !root_dir.as_os_str().is_empty() {
        ctx.stage("scan", "Skanowanie folderu głównego…", 0.0);
        root_files = util::walk(root_dir, &ignore, ctx)?;
    }
    ctx.check()?;
    let entries: Vec<&FileEntry> = manifest.files.iter().filter(|e| e.is_delta() || e.identical).collect();
    let items: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
    let (results, offset) = if root_file.is_some() { match_single_file(&items, &entries, &root_files[0], ctx)? } else { matcher::match_all(&items, &root_files, allow_suffix) };
    let by_path: std::collections::HashMap<&str, &matcher::MatchResult> = entries.iter().zip(results.iter()).map(|(e, r)| (e.path.as_str(), r)).collect();
    let mut rows = vec![];
    for e in &manifest.files {
        let layout = e.layout();
        let base = |kind: &'static str, status: PStatus| PlanRow {
            path: e.path.clone(),
            kind,
            identical: e.identical,
            status,
            weak: false,
            target_size: e.target_size,
            patch_size: e.patch_size,
            source_size: e.source_size,
            root_rel: None,
            root_abs: None,
            root_size: 0,
            size_ok: true,
            out_rel: matcher::map_path(&e.path, &offset),
            layout_rel: layout.clone(),
            final_rel: String::new(),
            entry: e.clone(),
            candidates: vec![],
        };
        if !e.is_delta() && !e.identical {
            rows.push(base("add", PStatus::Add));
            continue;
        }
        let r = by_path.get(e.path.as_str()).copied();
        let file = r.and_then(|r| r.file).map(|i| &root_files[i]);
        match (r, file) {
            (_, None) if e.identical => rows.push(base("add", PStatus::Add)),
            (_, None) => rows.push(base("delta", PStatus::Missing)),
            (Some(r), Some(f)) => {
                let mut row = base(if e.is_delta() { "delta" } else { "add" }, match r.status {
                    Status::Exact => PStatus::Exact,
                    Status::Suffix => PStatus::Suffix,
                    _ => PStatus::Ambiguous,
                });
                row.weak = r.weak;
                row.root_rel = Some(f.rel.clone());
                row.root_abs = Some(f.abs.clone());
                row.root_size = f.size;
                row.size_ok = f.size == if e.identical { e.target_size } else { e.source_size.unwrap_or(0) };
                row.out_rel = f.rel.clone();
                row.candidates = r.candidates.clone();
                rows.push(row);
            }
            _ => rows.push(base("delta", PStatus::Missing)),
        }
    }
    Ok(Plan { rows, offset: offset.filter(|o| !o.from.is_empty() || !o.to.is_empty()), root_count: root_files.len() })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Folder,
    Inplace,
}

#[derive(Clone, Debug)]
pub struct ApplyRequest {
    pub patch_file: PathBuf,
    pub root: Option<PathBuf>,
    pub mode: Mode,
    pub out_dir: Option<PathBuf>,
    pub backup: bool,
    pub force: bool,
    pub use_root_folder: bool,
    pub use_layout: bool,
    pub verify_written: bool,
    pub ignore: String,
    pub allow_suffix: bool,
}

impl Default for ApplyRequest {
    fn default() -> Self {
        ApplyRequest {
            patch_file: PathBuf::new(),
            root: None,
            mode: Mode::Folder,
            out_dir: None,
            backup: true,
            force: false,
            use_root_folder: true,
            use_layout: true,
            verify_written: true,
            ignore: util::DEFAULT_IGNORE.into(),
            allow_suffix: true,
        }
    }
}

fn check_original(p: &OpenPatch, root: &Root, ignore: &str, ctx: &Ctx) -> Result<Option<lock::VerifyResult>> {
    let Some(l) = &p.lock else { return Ok(None) };
    ctx.info(format!("Sprawdzam oryginał ({}): {} plik(ów) na liście", lock::method_label(&l.method), l.files.len()));
    Ok(Some(lock::verify(l, root, &Ignore::compile(ignore), ctx)?))
}

fn non_empty(p: &Option<PathBuf>) -> Option<&PathBuf> {
    p.as_ref().filter(|x| !x.as_os_str().is_empty())
}

#[derive(Clone, Debug, Default)]
pub struct Counts {
    pub exact: usize,
    pub suffix: usize,
    pub ambiguous: usize,
    pub missing: usize,
    pub add: usize,
}

#[derive(Clone, Debug)]
pub struct AnalyzeResult {
    pub rows: Vec<PlanRow>,
    pub root_folder: String,
    pub root_is_file: bool,
    pub original_check: Option<lock::VerifyResult>,
    pub counts: Counts,
    pub root_count: usize,
    pub offset: Option<Offset>,
}

pub fn analyze(req: &ApplyRequest, ctx: &Ctx) -> Result<AnalyzeResult> {
    let p = patchfile::open_patch(&req.patch_file)?;
    let needs = describe_needs(&p.manifest);
    let mut root = Root::default();
    if p.lock.is_some() && non_empty(&req.root).is_none() {
        return Err(Error::msg(NEEDS_ORIGINAL));
    }
    if needs.requires_original || non_empty(&req.root).is_some() || p.lock.is_some() {
        root = resolve_root(req.root.as_deref().unwrap_or(Path::new("")), "folder główny (oryginał – folder lub plik)")?;
    }
    let original_check = check_original(&p, &root, &req.ignore, ctx)?;
    let pl = plan(&p.manifest, &root.dir, root.file.as_deref(), &req.ignore, req.allow_suffix, ctx)?;
    let mut counts = Counts::default();
    for r in &pl.rows {
        match r.status {
            PStatus::Exact => counts.exact += 1,
            PStatus::Suffix => counts.suffix += 1,
            PStatus::Ambiguous => counts.ambiguous += 1,
            PStatus::Missing => counts.missing += 1,
            PStatus::Add => counts.add += 1,
        }
    }
    Ok(AnalyzeResult { rows: pl.rows, root_folder: safe_root_folder(&p.manifest.root_folder), root_is_file: root.file.is_some(), original_check, counts, root_count: pl.root_count, offset: pl.offset })
}

#[derive(Clone, Debug)]
pub struct OriginalState {
    /// "lock" | "none" | "delta"
    pub kind: &'static str,
    pub ok: bool,
    /// ok | bad | none | already | none-matched
    pub state: &'static str,
    pub message: String,
    pub total: usize,
    pub checked: usize,
    pub verified: usize,
    pub already: usize,
    pub wrong: usize,
    pub missing: usize,
    pub root_is_file: bool,
    pub problems: Vec<lock::Problem>,
}

/// Zgodność wskazanego oryginału z patchem – pokazywana POD polem „Oryginał” (bez zastosowania patcha).
pub fn verify_original(patch_file: &Path, root_path: &Path, ignore: &str, allow_suffix: bool, ctx: &Ctx) -> Result<OriginalState> {
    let p = patchfile::open_patch(patch_file)?;
    let needs = describe_needs(&p.manifest);
    if root_path.as_os_str().is_empty() {
        return Err(Error::msg("Nie wskazano oryginału (folderu ani pliku)."));
    }
    let root = resolve_root(root_path, "oryginał (folder lub plik)")?;
    let mk = |kind, ok, state, message: String, total, checked, verified, already, wrong, missing, problems| OriginalState {
        kind,
        ok,
        state,
        message,
        total,
        checked,
        verified,
        already,
        wrong,
        missing,
        root_is_file: root.file.is_some(),
        problems,
    };
    if p.lock.is_some() {
        let r = check_original(&p, &root, ignore, ctx)?.unwrap();
        return Ok(mk("lock", r.ok, if r.ok { "ok" } else { "bad" }, r.message, r.total, r.checked, r.verified, 0, r.problem_count, 0, r.problems));
    }
    if !needs.requires_original && !p.manifest.files.iter().any(|e| e.identical) {
        return Ok(mk("none", true, "none", "Ten patch nie wymaga oryginału – możesz zostawić to pole puste.".into(), 0, 0, 0, 0, 0, 0, vec![]));
    }
    let pl = plan(&p.manifest, &root.dir, root.file.as_deref(), ignore, allow_suffix, ctx)?;
    let need_rows: Vec<&PlanRow> = pl.rows.iter().filter(|r| (r.kind == "delta" || r.identical) && !(r.identical && r.root_abs.is_none())).collect();
    let single = root.file.is_some();
    let (mut verified, mut already, mut wrong, mut missing, mut checked) = (0, 0, 0, 0, 0);
    let mut problems = vec![];
    for (i, r) in need_rows.iter().enumerate() {
        ctx.check()?;
        let e = &r.entry;
        let Some(abs) = &r.root_abs else {
            if single {
                continue;
            }
            missing += 1;
            checked += 1;
            problems.push(lock::Problem { path: r.path.clone(), reason: "missing".into(), expected_size: None, found_size: None, detail: "brak pliku w wskazanym oryginale".into() });
            continue;
        };
        checked += 1;
        let want = if e.identical { e.target_size } else { e.source_size.unwrap_or(0) };
        let state;
        if r.root_size != want && r.root_size != e.target_size {
            state = "size";
        } else {
            ctx.progress("verify", "Sprawdzanie sum SHA-256 oryginału", r.root_rel.as_deref().unwrap_or(""), i, need_rows.len(), 0.0, i as f64 / need_rows.len().max(1) as f64);
            let found = checksum::sha256_file(abs, ctx)?;
            let src = e.source_sha256.clone().unwrap_or_else(|| e.target_sha256.clone());
            state = if found == src {
                "ok"
            } else if found == e.target_sha256 {
                "already"
            } else {
                "hash"
            };
        }
        match state {
            "ok" => verified += 1,
            "already" => already += 1,
            _ => {
                wrong += 1;
                problems.push(lock::Problem {
                    path: r.path.clone(),
                    reason: state.into(),
                    expected_size: Some(want),
                    found_size: Some(r.root_size),
                    detail: if state == "size" { format!("inny rozmiar (jest {} B, powinno być {} B)", r.root_size, want) } else { "inna wersja pliku (suma SHA-256 się nie zgadza)".into() },
                });
            }
        }
    }
    let ok = checked > 0 && wrong == 0 && missing == 0;
    let message = if checked == 0 {
        "Wskazany oryginał nie pasuje do żadnego pliku z tego patcha (brak dopasowania po nazwie ani sumie SHA-256).".to_string()
    } else if ok && already == checked {
        format!("Pliki są już załatane ({already} z {checked}) – suma SHA-256 zgadza się z wynikiem patcha.")
    } else if ok {
        format!("Zgodny z patchem – suma SHA-256 zgadza się dla {} z {} plików{}.", verified + already, checked, if already > 0 { format!(" (w tym {already} już załatanych)") } else { String::new() })
    } else {
        let mut parts = vec![];
        if wrong > 0 {
            parts.push(format!("{wrong} z inną wersją"));
        }
        if missing > 0 {
            parts.push(format!("{missing} brakujących"));
        }
        format!("Niezgodny z patchem – {} (sprawdzono {} plików, zgodnych {}).", parts.join(", "), checked, verified + already)
    };
    if ok {
        ctx.success(message.clone())
    } else {
        ctx.warn(message.clone())
    }
    let state = if checked == 0 {
        "none-matched"
    } else if ok {
        if already == checked {
            "already"
        } else {
            "ok"
        }
    } else {
        "bad"
    };
    problems.truncate(200);
    Ok(mk("delta", ok, state, message, need_rows.len(), checked, verified, already, wrong, missing, problems))
}

#[derive(Clone, Debug, Default)]
pub struct ApplyCounts {
    pub patched: usize,
    pub added: usize,
    pub already: usize,
    pub missing: usize,
    pub mismatch: usize,
    pub failed: usize,
}

#[derive(Clone, Debug)]
pub struct ApplyFile {
    pub path: String,
    /// patched | added | already | missing | mismatch | error
    pub status: &'static str,
    pub error: Option<String>,
    pub hashes: Option<Hashes>,
}

#[derive(Clone, Debug)]
pub struct ApplyResult {
    pub ok: bool,
    pub mode: Mode,
    pub out_dir: PathBuf,
    pub backup_dir: Option<PathBuf>,
    pub verified_written: bool,
    pub root_is_file: bool,
    pub original_check: Option<lock::VerifyResult>,
    pub counts: ApplyCounts,
    pub files: Vec<ApplyFile>,
    pub duration_ms: u128,
}

struct Prog<'a> {
    ctx: &'a Ctx,
    total: f64,
    done: f64,
    n: usize,
}
impl Prog<'_> {
    fn report(&self, label: &str, file: &str, idx: usize, frac: f64) {
        self.ctx.progress("apply", label, file, idx, self.n, frac, (self.done / self.total).min(0.99));
    }
}

struct Dest<'a> {
    base: &'a Path,
    mode: Mode,
    root_file: Option<&'a Path>,
    backup: bool,
    backup_root: PathBuf,
    backup_used: bool,
}

impl Dest<'_> {
    fn is_root_file(&self, dest: &Path) -> bool {
        self.root_file.map(|rf| util::same_path(dest, rf)).unwrap_or(false)
    }
    fn copy_unless_same(&self, src: &Path, dest: &Path) -> Result<()> {
        if self.is_root_file(dest) || util::same_path(src, dest) {
            return Ok(());
        }
        if let Some(d) = dest.parent() {
            util::ensure_dir(d)?;
        }
        std::fs::copy(src, dest)?;
        Ok(())
    }
    fn finalize(&mut self, tmp: &Path, out_rel: &str) -> Result<PathBuf> {
        let dest = util::safe_join(self.base, out_rel)?;
        if self.mode == Mode::Folder && self.is_root_file(&dest) {
            return Err(Error::msg("Plik wynikowy nadpisałby wskazany oryginał – wybierz inny folder wyjściowy albo tryb „w miejscu”."));
        }
        if self.mode == Mode::Inplace && dest.exists() {
            if self.backup {
                let bpath = util::safe_join(&self.backup_root, out_rel)?;
                util::move_file(&dest, &bpath)?;
                self.backup_used = true;
                if let Err(e) = util::move_file(tmp, &dest) {
                    let _ = util::move_file(&bpath, &dest);
                    return Err(e);
                }
                return Ok(dest);
            }
            std::fs::remove_file(&dest)?;
        }
        util::move_file(tmp, &dest)?;
        Ok(dest)
    }
}

pub fn run(req: &ApplyRequest, ctx: &Ctx) -> Result<ApplyResult> {
    let started = std::time::Instant::now();
    if req.patch_file.as_os_str().is_empty() {
        return Err(Error::msg("Nie wskazano pliku patcha."));
    }
    let mut patch = patchfile::open_patch(&req.patch_file)?;
    let needs = describe_needs(&patch.manifest);
    let mut root_dir = PathBuf::new();
    let mut root_file: Option<PathBuf> = None;
    let mut original_check = None;
    if patch.lock.is_some() && non_empty(&req.root).is_none() {
        return Err(Error::msg(NEEDS_ORIGINAL));
    }
    if needs.requires_original || req.mode == Mode::Inplace || non_empty(&req.root).is_some() || patch.lock.is_some() {
        let root = resolve_root(req.root.as_deref().unwrap_or(Path::new("")), "folder główny (oryginał – folder lub plik)")?;
        root_dir = root.dir.clone();
        root_file = root.file.clone();
        if let Some(f) = &root_file {
            ctx.info(format!("Oryginał: pojedynczy plik {}", f.display()));
        }
        // bramka: patch z opisem oryginału nie ruszy żadnego pliku, dopóki oryginał nie jest zgodny
        original_check = check_original(&patch, &root, &req.ignore, ctx)?;
        if let Some(c) = &original_check {
            if !c.ok {
                return Err(Error::msg(c.message.clone()));
            }
        }
    }
    if !needs.requires_original {
        ctx.info(format!("Ten patch nie wymaga oryginału: {}", needs.reason));
    }
    let mut dest_base: PathBuf;
    if req.mode == Mode::Folder {
        let od = non_empty(&req.out_dir).ok_or_else(|| Error::msg("Nie wskazano folderu wyjściowego."))?;
        if !root_dir.as_os_str().is_empty() && root_file.is_none() && util::same_path(od, &root_dir) {
            return Err(Error::msg("Folder wyjściowy jest taki sam jak folder główny. Wybierz inny albo użyj trybu „w miejscu”."));
        }
        dest_base = od.clone();
    } else {
        dest_base = root_dir.clone();
    }
    ctx.info(format!("Silnik delt: {}", xdelta::engine_label()));
    let root_folder = safe_root_folder(&patch.manifest.root_folder);
    if req.mode == Mode::Folder && !root_folder.is_empty() && req.use_root_folder {
        dest_base = util::safe_join(&dest_base, &root_folder)?;
        ctx.info(format!("Folder główny z patcha: {root_folder}"));
    }
    let manifest = patch.manifest.clone();
    let pl = plan(&manifest, &root_dir, root_file.as_deref(), &req.ignore, req.allow_suffix, ctx)?;
    let mut rows = pl.rows;
    let use_layout = req.mode == Mode::Folder && req.use_layout;
    let mut layout_n = 0;
    for r in &mut rows {
        r.final_rel = if use_layout && !r.layout_rel.is_empty() { r.layout_rel.clone() } else { r.out_rel.clone() };
        if use_layout && !r.layout_rel.is_empty() {
            layout_n += 1;
        }
    }
    if layout_n > 0 {
        ctx.info(format!("Struktura folderu zmodyfikowanego z patcha: {layout_n} plik(ów) trafi do ścieżek zgodnych z folderem źródłowym patcha"));
    } else if req.mode == Mode::Folder && req.use_layout {
        ctx.info("Patch bez zapisanej struktury (starszy format) – ścieżki wynikowe wg folderu głównego.");
    }
    util::ensure_dir(&dest_base)?;
    let work = util::make_work_dir(&dest_base, ".xdp-work-")?;
    let res = run_rows(req, ctx, &mut patch, &rows, &dest_base, &root_dir, root_file.as_deref(), &work, original_check, started);
    util::remove_dir(&work);
    res
}

#[allow(clippy::too_many_arguments)]
fn run_rows(
    req: &ApplyRequest,
    ctx: &Ctx,
    patch: &mut OpenPatch,
    rows: &[PlanRow],
    dest_base: &Path,
    root_dir: &Path,
    root_file: Option<&Path>,
    work: &Path,
    original_check: Option<lock::VerifyResult>,
    started: std::time::Instant,
) -> Result<ApplyResult> {
    let mode = req.mode;
    let verify_written = req.verify_written;
    let mut total = 1f64;
    for r in rows {
        total += if r.kind == "delta" { (r.source_size.unwrap_or(0) + r.target_size) as f64 } else { (r.target_size * if r.root_abs.is_some() { 2 } else { 1 }) as f64 };
        if verify_written {
            total += r.target_size as f64;
        }
    }
    let mut prog = Prog { ctx, total, done: 0.0, n: rows.len() };
    let mut dest = Dest { base: dest_base, mode, root_file, backup: req.backup, backup_root: root_dir.join("_xdp_backup").join(util::stamp()), backup_used: false };
    let mut counts = ApplyCounts::default();
    let mut files: Vec<ApplyFile> = vec![];
    let src_win_mb = patch.manifest.options.src_window_mb.max(64);
    let _ = src_win_mb;

    for (i, r) in rows.iter().enumerate() {
        ctx.check()?;
        let e = &r.entry;
        let tmp = work.join(format!("o-{i}.tmp"));
        let res: Result<()> = (|| {
            if r.status == PStatus::Missing {
                counts.missing += 1;
                files.push(ApplyFile { path: r.path.clone(), status: "missing", error: Some("Nie znaleziono pliku źródłowego w folderze głównym".into()), hashes: None });
                ctx.warn(format!("✗ brak pliku źródłowego: {}", r.path));
                prog.done += (r.source_size.unwrap_or(0) + r.target_size) as f64;
                return Ok(());
            }
            if r.kind == "add" {
                if let Some(ra) = &r.root_abs {
                    let same = checksum::sha256_file(ra, ctx)?;
                    prog.done += r.target_size as f64;
                    if same == e.target_sha256 {
                        counts.already += 1;
                        files.push(ApplyFile { path: r.final_rel.clone(), status: "already", error: None, hashes: None });
                        ctx.info(format!("= bez zmian: {}", r.final_rel));
                        if mode == Mode::Folder {
                            dest.copy_unless_same(ra, &util::safe_join(dest_base, &r.final_rel)?)?;
                        }
                        return Ok(());
                    }
                    ctx.warn(format!("! plik w folderze głównym różni się od wersji z patcha – zostanie zastąpiony: {}", r.final_rel));
                }
                prog.report("Zapisywanie nowego pliku", &r.path, i, 0.0);
                let mut hasher = checksum::Hasher::new(&algos_of(&e.target_hashes));
                patch.with_entry(&e.entry, |rd| {
                    let mut w = BufWriter::with_capacity(1 << 20, File::create(&tmp)?);
                    let mut buf = vec![0u8; 1 << 20];
                    let mut n = 0u64;
                    loop {
                        ctx.check()?;
                        let k = rd.read(&mut buf)?;
                        if k == 0 {
                            break;
                        }
                        hasher.update(&buf[..k]);
                        w.write_all(&buf[..k])?;
                        n += k as u64;
                        prog.done += k as f64;
                        prog.report("Zapisywanie nowego pliku", &r.path, i, if r.target_size > 0 { n as f64 / r.target_size as f64 } else { 1.0 });
                    }
                    w.flush()?;
                    Ok(())
                })?;
                let got = hasher.finish();
                let bad = checksum::diff_hashes(&e.want_target(), &got);
                if !bad.is_empty() {
                    return Err(Error::msg(format!("Suma kontrolna nowego pliku się nie zgadza ({}) – patch uszkodzony?", checksum::labels(&bad))));
                }
                let dst = dest.finalize(&tmp, &r.final_rel)?;
                let hashes = if verify_written { verify_disk(&dst, e, &r.final_rel, i, &mut prog, dest.backup_used)? } else { got };
                counts.added += 1;
                files.push(ApplyFile { path: r.final_rel.clone(), status: "added", error: None, hashes: Some(hashes) });
                ctx.info(format!("+ {}", r.final_rel));
                return Ok(());
            }

            // delta
            let root_abs = r.root_abs.clone().ok_or_else(|| Error::msg("Brak pliku źródłowego"))?;
            let root_rel = r.root_rel.clone().unwrap_or_default();
            let total1 = (r.source_size.unwrap_or(0) + r.target_size).max(1) as f64;
            let mut seen = 0f64;
            prog.report("Weryfikacja pliku źródłowego", &root_rel, i, 0.0);
            let src_h = checksum::hash_file(&root_abs, &algos_of(&e.source_hashes), ctx, &mut |b| {
                prog.done += b as f64;
                seen += b as f64;
                prog.report("Weryfikacja pliku źródłowego", &root_rel, i, seen / total1);
            })?;
            prog.done += (r.source_size.unwrap_or(0) as f64 - seen).max(0.0);
            let src_sha = src_h["sha256"].clone();
            let src_bad: Vec<String> = if Some(&src_sha) == e.source_sha256.as_ref() { checksum::diff_hashes(&e.want_source(), &src_h) } else { vec!["sha256".into()] };
            if src_sha == e.target_sha256 {
                counts.already += 1;
                files.push(ApplyFile { path: r.final_rel.clone(), status: "already", error: None, hashes: None });
                ctx.info(format!("✓ już załatany: {}", r.final_rel));
                if mode == Mode::Folder {
                    dest.copy_unless_same(&root_abs, &util::safe_join(dest_base, &r.final_rel)?)?;
                }
                prog.done += r.target_size as f64;
                return Ok(());
            }
            if !src_bad.is_empty() && !req.force {
                counts.mismatch += 1;
                let l = checksum::labels(&src_bad);
                files.push(ApplyFile {
                    path: r.final_rel.clone(),
                    status: "mismatch",
                    error: Some(format!("Plik źródłowy różni się od oryginału użytego do zbudowania patcha (inna wersja?) – niezgodne sumy: {l}")),
                    hashes: Some(src_h),
                });
                ctx.warn(format!("✗ zła wersja pliku źródłowego (niezgodne sumy: {l}): {root_rel}"));
                prog.done += r.target_size as f64;
                return Ok(());
            }
            if !src_bad.is_empty() {
                ctx.warn(format!("! wymuszono patchowanie mimo niezgodnej sumy: {root_rel}"));
            }
            let mut out_n = 0f64;
            let sha = patch.with_entry(&e.entry, |rd| {
                xdelta::decode(Some(&root_abs), rd, &tmp, ctx, &mut |b| {
                    prog.done += b as f64;
                    out_n += b as f64;
                    prog.report("Stosowanie delty", &root_rel, i, (r.source_size.unwrap_or(0) as f64 + out_n) / total1);
                })
            })?;
            if sha != e.target_sha256 {
                let _ = std::fs::remove_file(&tmp);
                return Err(Error::msg("Weryfikacja wyniku nie powiodła się (SHA-256 różni się od oczekiwanego)"));
            }
            let dst = dest.finalize(&tmp, &r.final_rel)?;
            let hashes = if verify_written {
                verify_disk(&dst, e, &r.final_rel, i, &mut prog, dest.backup_used)?
            } else {
                let mut h = Hashes::new();
                h.insert("sha256".into(), sha);
                h
            };
            counts.patched += 1;
            files.push(ApplyFile { path: r.final_rel.clone(), status: "patched", error: None, hashes: Some(hashes) });
            ctx.info(format!("✓ {}", r.final_rel));
            Ok(())
        })();
        if let Err(err) = res {
            if err.is_cancelled() {
                return Err(err);
            }
            counts.failed += 1;
            files.push(ApplyFile { path: if r.final_rel.is_empty() { r.path.clone() } else { r.final_rel.clone() }, status: "error", error: Some(err.to_string()), hashes: None });
            ctx.error(format!("Błąd przy \"{}\": {err}", r.path));
            let _ = std::fs::remove_file(&tmp);
        }
    }
    ctx.stage("done", "Gotowe", 1.0);
    let ok_count = counts.patched + counts.added + counts.already;
    let ok = counts.failed == 0 && ok_count > 0;
    let msg = format!(
        "Zakończono: załatane {}, nowe {}, już załatane {}, brak {}, zła wersja {}, błędy {}",
        counts.patched, counts.added, counts.already, counts.missing, counts.mismatch, counts.failed
    );
    if ok {
        ctx.success(msg)
    } else {
        ctx.warn(msg)
    }
    Ok(ApplyResult {
        ok,
        mode,
        out_dir: dest_base.to_path_buf(),
        backup_dir: if dest.backup_used { Some(dest.backup_root.clone()) } else { None },
        verified_written: verify_written,
        root_is_file: root_file.is_some(),
        original_check,
        counts,
        files,
        duration_ms: started.elapsed().as_millis(),
    })
}

/// Weryfikacja zapisanego pliku (z dysku) wszystkimi sumami z patcha.
fn verify_disk(dest: &Path, e: &FileEntry, label: &str, i: usize, prog: &mut Prog, backup_used: bool) -> Result<Hashes> {
    let mut seen = 0f64;
    let ctx = prog.ctx;
    let h = checksum::hash_file(dest, &algos_of(&e.target_hashes), ctx, &mut |b| {
        prog.done += b as f64;
        seen += b as f64;
        prog.report("Weryfikacja zapisanego pliku", label, i, if e.target_size > 0 { seen / e.target_size as f64 } else { 1.0 });
    })?;
    let bad = checksum::diff_hashes(&e.want_target(), &h);
    if !bad.is_empty() {
        return Err(Error::msg(format!(
            "Weryfikacja zapisanego pliku nie powiodła się (niezgodne sumy: {}){}",
            checksum::labels(&bad),
            if backup_used { " – oryginał jest w kopii zapasowej" } else { "" }
        )));
    }
    Ok(h)
}

#[derive(Clone, Debug)]
pub struct VerifyRow {
    pub path: String,
    pub entry: String,
    pub size: u64,
    pub ok: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct VerifyPatchResult {
    pub ok: bool,
    pub checked: usize,
    pub bad: usize,
    pub legacy: usize,
    pub embedded: bool,
    pub locked: bool,
    pub rows: Vec<VerifyRow>,
}

/// Sprawdza integralność patcha BEZ oryginałów: CRC-32 z nagłówka ZIP + SHA-256 z manifestu.
pub fn verify_patch(patch_file: &Path, ctx: &Ctx) -> Result<VerifyPatchResult> {
    if patch_file.as_os_str().is_empty() {
        return Err(Error::msg("Nie wskazano pliku patcha."));
    }
    let mut patch = patchfile::open_patch(patch_file)?;
    let files = patch.manifest.files.clone();
    let total: f64 = 1.0 + files.iter().map(|f| f.patch_size as f64).sum::<f64>();
    let mut done = 0f64;
    let mut rows = vec![];
    let mut bad = 0;
    for (i, f) in files.iter().enumerate() {
        ctx.check()?;
        let info = patch.entry_info(&f.entry);
        let mut row = VerifyRow { path: f.path.clone(), entry: f.entry.clone(), size: f.patch_size, ok: true, error: None };
        match info {
            None => {
                row.ok = false;
                row.error = Some("Brak wpisu w archiwum patcha".into());
            }
            Some((crc, _)) => {
                let mut seen = 0u64;
                let h = patch.with_entry(&f.entry, |rd| {
                    checksum::hash_reader(rd, &[Algo::Crc32, Algo::Sha256], ctx, &mut |b| {
                        done += b as f64;
                        seen += b;
                        ctx.progress("hash", "Sprawdzanie integralności patcha", &f.path, i, files.len(), if f.patch_size > 0 { seen as f64 / f.patch_size as f64 } else { 1.0 }, (done / total).min(0.99));
                    })
                })?;
                let mut errs: Vec<String> = vec![];
                if u32::from_str_radix(&h["crc32"], 16).unwrap_or(0) != crc {
                    errs.push("CRC-32 wpisu ZIP nie zgadza się (uszkodzony plik patcha)".into());
                }
                let want = if f.is_delta() { f.entry_sha256.clone() } else { Some(f.target_sha256.clone()) };
                if let Some(w) = want.filter(|w| !w.is_empty()) {
                    if h["sha256"] != w {
                        errs.push("SHA-256 wpisu nie zgadza się z manifestem".into());
                    }
                }
                if f.patch_size > 0 && seen != f.patch_size {
                    errs.push(format!("rozmiar wpisu {seen} ≠ {}", f.patch_size));
                }
                if !errs.is_empty() {
                    row.ok = false;
                    row.error = Some(errs.join("; "));
                }
            }
        }
        if !row.ok {
            bad += 1;
            ctx.error(format!("✗ {}: {}", f.path, row.error.clone().unwrap_or_default()));
        }
        rows.push(row);
    }
    ctx.stage("done", "Gotowe", 1.0);
    let legacy = files.iter().filter(|f| f.is_delta() && f.entry_sha256.is_none()).count();
    if bad > 0 {
        ctx.error(format!("Patch jest USZKODZONY: {bad} z {} wpisów nie przeszło kontroli", files.len()));
    } else {
        ctx.success(format!("Patch jest nienaruszony ({} wpisów sprawdzono)", files.len()));
    }
    if legacy > 0 {
        ctx.info(format!("{legacy} wpisów delta z patcha w starszym formacie – sprawdzono tylko CRC-32 archiwum ZIP."));
    }
    Ok(VerifyPatchResult { ok: bad == 0, checked: files.len(), bad, legacy, embedded: patch.embedded, locked: patch.lock.is_some(), rows })
}

#[derive(Clone, Debug)]
pub struct PatchHashes {
    pub file: Hashes,
    /// sumy wbudowanego patcha (tylko dla `.exe`)
    pub payload: Option<Hashes>,
}

/// Sumy kontrolne samego pliku patcha (`.xdp` albo całego `.exe` oraz – dla `.exe` – wbudowanego patcha osobno).
pub fn patch_hashes(patch_file: &Path, ctx: &Ctx) -> Result<PatchHashes> {
    let algos = [Algo::Crc32, Algo::Md5, Algo::Sha1, Algo::Sha256];
    let file = checksum::hash_file(patch_file, &algos, ctx, &mut |_| {})?;
    let mut payload = None;
    if crate::exe::looks_executable(patch_file) {
        if let Some(f) = crate::exe::read_footer(patch_file)? {
            crate::exe::assert_supported(&Some(f.clone()), patch_file)?;
            payload = Some(checksum::hash_range(patch_file, f.stub_len, f.payload_len, &algos, ctx)?);
        }
    }
    Ok(PatchHashes { file, payload })
}
