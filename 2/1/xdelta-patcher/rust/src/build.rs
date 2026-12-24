//! Budowanie patcha: folder (albo plik) ze zmodyfikowanymi plikami + oryginał → plik `.xdp`
//! (odpowiednik `electron/core/build.cjs`). Trzy rodzaje patcha:
//!  1. delta – oryginał + zmodyfikowane pliki (wpisy `delta`),
//!  2. bez oryginału – same zmodyfikowane pliki (`standalone`, wpisy `add`),
//!  3. oryginał inny + zmodyfikowane pliki (`make_locked`) – pełne kopie + opis dowolnego oryginału w manifeście (v5).
use crate::checksum::{self, Algo, Hashes};
use crate::ctx::Ctx;
use crate::error::{Error, Result};
use crate::exe;
use crate::lock::{self, LockInfo};
use crate::matcher::{self, Offset, Status};
use crate::patchfile::{self, FileEntry, Item, Manifest, ManifestOptions};
use crate::util::{self, FileInfo, Ignore};
use crate::xdelta::{self, XOptions};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct BuildOptions {
    pub level: u32,
    /// default | none | lzma | djw | fgk (wbudowany silnik nie stosuje kompresji wtórnej – delty są deflate'owane w ZIP; `none` = bez)
    pub secondary: String,
    pub checksum: bool,
    pub src_window_mb: u64,
    pub allow_suffix: bool,
    pub include_identical: bool,
    pub include_root_folder: bool,
    pub keep_layout: bool,
    pub ignore: String,
    pub make_exe: bool,
    pub make_locked: bool,
    /// "sha256" | "size"
    pub lock_method: String,
    pub checksums: Vec<Algo>,
    pub write_checksum_file: bool,
    pub standalone: bool,
}

impl Default for BuildOptions {
    fn default() -> Self {
        BuildOptions {
            level: 6,
            secondary: "default".into(),
            checksum: true,
            src_window_mb: 64,
            allow_suffix: true,
            include_identical: false,
            include_root_folder: false,
            keep_layout: true,
            ignore: util::DEFAULT_IGNORE.into(),
            make_exe: false,
            make_locked: false,
            lock_method: "sha256".into(),
            checksums: checksum::DEFAULT_EXTRA.to_vec(),
            write_checksum_file: true,
            standalone: false,
        }
    }
}

impl BuildOptions {
    /// Reguły współzależności (jak `normOptions` w Node).
    pub fn normalized(&self) -> Self {
        let mut o = self.clone();
        o.level = o.level.min(9);
        if o.src_window_mb == 0 {
            o.src_window_mb = 64;
        }
        o.standalone = o.standalone || o.make_locked;
        o.keep_layout = o.keep_layout || o.standalone || o.make_locked;
        o.make_exe = o.make_exe && !o.make_locked;
        if o.lock_method != "size" {
            o.lock_method = "sha256".into();
        }
        o.checksums.retain(|a| *a != Algo::Sha256);
        o
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowStatus {
    Exact,
    Suffix,
    Ambiguous,
    New,
}

impl RowStatus {
    pub fn label(self) -> &'static str {
        match self {
            RowStatus::Exact => "identyczna ścieżka",
            RowStatus::Suffix => "po strukturze",
            RowStatus::Ambiguous => "niejednoznaczne",
            RowStatus::New => "nowy plik",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    pub rel: String,
    pub abs: PathBuf,
    pub size: u64,
    pub status: RowStatus,
    pub weak: bool,
    pub orig_rel: Option<String>,
    pub orig_abs: Option<PathBuf>,
    pub orig_size: u64,
    /// ścieżka zapisywana w patchu (`path`)
    pub store_path: String,
    pub renamed: bool,
    pub identical: bool,
    pub candidates: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Analysis {
    pub rows: Vec<Row>,
    pub offset: Option<Offset>,
    pub mod_count: usize,
    pub orig_count: usize,
    pub pair: bool,
    pub standalone: bool,
    pub identical_count: usize,
    pub options: BuildOptions,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Kind {
    Dir,
    File,
}

fn input_kind(p: &Path, label: &str) -> Result<Kind> {
    if p.as_os_str().is_empty() {
        return Err(Error::msg(format!("Nie wskazano: {label}")));
    }
    let md = std::fs::metadata(p).map_err(|_| Error::msg(format!("Nie istnieje: {label} ({})", p.display())))?;
    if md.is_dir() {
        Ok(Kind::Dir)
    } else if md.is_file() {
        Ok(Kind::File)
    } else {
        Err(Error::msg(format!("Nieobsługiwany typ ścieżki: {label} ({})", p.display())))
    }
}

fn single_file(p: &Path) -> Result<FileInfo> {
    Ok(FileInfo { rel: util::base_name(p), abs: p.to_path_buf(), size: std::fs::metadata(p)?.len() })
}

fn new_row(m: &FileInfo, store: String) -> Row {
    Row { rel: m.rel.clone(), abs: m.abs.clone(), size: m.size, status: RowStatus::New, weak: false, orig_rel: None, orig_abs: None, orig_size: 0, store_path: store, renamed: false, identical: false, candidates: vec![] }
}

/// Analiza: tryb FOLDERÓW (dopasowanie po strukturze) albo PARY PLIKÓW (oba wejścia to pliki), albo „bez oryginału”.
pub fn analyze(modified: &Path, original: Option<&Path>, options: &BuildOptions, ctx: &Ctx, detect_identical: bool) -> Result<Analysis> {
    let opt = options.normalized();
    if opt.standalone {
        return analyze_standalone(modified, opt, ctx);
    }
    let mk = input_kind(modified, "zmodyfikowane pliki")?;
    let original = original.ok_or_else(|| Error::msg("Nie wskazano: oryginał"))?;
    let ok = input_kind(original, "oryginał")?;
    if mk != ok {
        return Err(Error::msg("Wskaż albo dwa foldery, albo dwa pliki (tryb pary plików) – nie można mieszać pliku z folderem."));
    }
    if util::same_path(modified, original) {
        return Err(Error::msg("Zmodyfikowany i oryginalny element to ta sama ścieżka."));
    }
    if mk == Kind::File {
        let m = single_file(modified)?;
        let o = single_file(original)?;
        let mut row = new_row(&m, o.rel.clone());
        row.status = RowStatus::Exact;
        row.orig_rel = Some(o.rel.clone());
        row.orig_abs = Some(o.abs.clone());
        row.orig_size = o.size;
        row.renamed = m.rel.to_lowercase() != o.rel.to_lowercase();
        let mut rows = vec![row];
        if detect_identical {
            mark_identical(&mut rows, ctx)?;
        }
        let identical_count = rows.iter().filter(|r| r.identical).count();
        return Ok(Analysis { rows, offset: None, mod_count: 1, orig_count: 1, pair: true, standalone: false, identical_count, options: opt });
    }
    let ignore = Ignore::compile(&opt.ignore);
    ctx.stage("scan", "Skanowanie folderu ze zmodyfikowanymi plikami…", 0.0);
    let mods = util::walk(modified, &ignore, ctx)?;
    ctx.stage("scan", "Skanowanie folderu oryginalnego…", 0.0);
    let origs = util::walk(original, &ignore, ctx)?;
    ctx.check()?;
    let rels: Vec<String> = mods.iter().map(|m| m.rel.clone()).collect();
    let (results, offset) = matcher::match_all(&rels, &origs, opt.allow_suffix);
    let mut rows: Vec<Row> = mods
        .iter()
        .zip(results)
        .map(|(m, r)| match r.file {
            None => new_row(m, matcher::map_path(&m.rel, &offset)),
            Some(fi) => {
                let o = &origs[fi];
                let mut row = new_row(m, o.rel.clone());
                row.status = match r.status {
                    Status::Exact => RowStatus::Exact,
                    Status::Suffix => RowStatus::Suffix,
                    _ => RowStatus::Ambiguous,
                };
                row.weak = r.weak;
                row.orig_rel = Some(o.rel.clone());
                row.orig_abs = Some(o.abs.clone());
                row.orig_size = o.size;
                row.candidates = r.candidates;
                row
            }
        })
        .collect();
    if detect_identical {
        mark_identical(&mut rows, ctx)?;
    }
    let identical_count = rows.iter().filter(|r| r.identical).count();
    let offset = offset.filter(|o| !o.from.is_empty() || !o.to.is_empty());
    Ok(Analysis { rows, offset, mod_count: mods.len(), orig_count: origs.len(), pair: false, standalone: false, identical_count, options: opt })
}

fn analyze_standalone(modified: &Path, opt: BuildOptions, ctx: &Ctx) -> Result<Analysis> {
    let mk = input_kind(modified, "zmodyfikowane pliki")?;
    let mods = if mk == Kind::File {
        vec![single_file(modified)?]
    } else {
        let ignore = Ignore::compile(&opt.ignore);
        ctx.stage("scan", "Skanowanie folderu ze zmodyfikowanymi plikami…", 0.0);
        util::walk(modified, &ignore, ctx)?
    };
    ctx.check()?;
    let rows: Vec<Row> = mods.iter().map(|m| new_row(m, m.rel.clone())).collect();
    Ok(Analysis { mod_count: rows.len(), rows, offset: None, orig_count: 0, pair: false, standalone: true, identical_count: 0, options: opt })
}

/// Oznacza wiersze identyczne z oryginałem (SHA-256 liczone tylko dla par o równym rozmiarze).
fn mark_identical(rows: &mut [Row], ctx: &Ctx) -> Result<()> {
    let cand: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.status != RowStatus::New && r.orig_abs.is_some() && r.size == r.orig_size && r.size > 0).map(|(i, _)| i).collect();
    let total: u64 = cand.iter().map(|&i| rows[i].size * 2).sum();
    let mut done = 0u64;
    let n = cand.len();
    for (k, &i) in cand.iter().enumerate() {
        ctx.check()?;
        let (abs, oabs, rel) = (rows[i].abs.clone(), rows[i].orig_abs.clone().unwrap(), rows[i].rel.clone());
        let mut tick = |b: u64| {
            done += b;
            ctx.progress("scan", "Wykrywanie plików bez zmian…", &rel, k, n, 0.0, if total > 0 { (done as f64 / total as f64).min(1.0) } else { 1.0 });
        };
        let a = checksum::hash_file(&abs, &[Algo::Sha256], ctx, &mut tick)?;
        let b = checksum::hash_file(&oabs, &[Algo::Sha256], ctx, &mut tick)?;
        rows[i].identical = a["sha256"] == b["sha256"];
    }
    Ok(())
}

/// Nazwa wskazanego folderu bez znaków niedozwolonych w nazwach plików.
fn root_folder_name(dir: &Path) -> String {
    let p = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let name = util::base_name(&p);
    let s: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) || (c as u32) < 32 { '_' } else { c }).collect();
    s.trim_end_matches(['.', ' ']).to_string()
}

#[derive(Clone, Debug)]
pub struct BuildRequest {
    pub modified: PathBuf,
    pub original: Option<PathBuf>,
    pub out_file: PathBuf,
    pub name: String,
    pub description: String,
    pub excluded: HashSet<String>,
    pub options: BuildOptions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FStatus {
    Delta,
    Added,
    Identical,
    Error,
}

#[derive(Clone, Debug)]
pub struct FileResult {
    pub rel: String,
    pub store_path: String,
    pub orig_rel: Option<String>,
    pub status: FStatus,
    pub included: bool,
    pub target_size: u64,
    pub patch_size: u64,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Counts {
    pub delta: usize,
    pub added: usize,
    pub identical: usize,
    pub identical_included: usize,
}

#[derive(Clone, Debug, Default)]
pub struct BuildResult {
    pub ok: bool,
    pub message: Option<String>,
    pub out_file: PathBuf,
    pub patch_size: u64,
    pub patch_hashes: Hashes,
    pub exe_hashes: Option<Hashes>,
    pub checksum_file: Option<PathBuf>,
    pub counts: Counts,
    pub root_folder: String,
    pub keep_layout: bool,
    pub pair: bool,
    pub exe_file: Option<PathBuf>,
    pub exe_error: Option<String>,
    pub locked: bool,
    pub original: Option<LockInfo>,
    pub files: Vec<FileResult>,
    pub duration_ms: u128,
}

fn extras(h: &Hashes, algos: &[Algo]) -> Option<Hashes> {
    let mut o = Hashes::new();
    for a in algos {
        if *a != Algo::Sha256 {
            if let Some(v) = h.get(a.key()) {
                o.insert(a.key().into(), v.clone());
            }
        }
    }
    if o.is_empty() {
        None
    } else {
        Some(o)
    }
}

pub fn run(req: &BuildRequest, ctx: &Ctx) -> Result<BuildResult> {
    let started = std::time::Instant::now();
    if req.out_file.as_os_str().is_empty() {
        return Err(Error::msg("Nie wskazano pliku wyjściowego patcha."));
    }
    ctx.info(format!("Silnik delt: {}", xdelta::engine_label()));
    let a = analyze(&req.modified, req.original.as_deref(), &req.options, ctx, false)?;
    let opt = a.options.clone();
    let created_with = format!("{} {}", crate::APP_NAME, crate::APP_VERSION);

    // 3. rodzaj patcha – opis DOWOLNEGO oryginału trafia do manifestu
    let mut lock_v = None;
    if opt.make_locked {
        let orig = req.original.as_ref().ok_or_else(|| Error::msg("Wskaż oryginał (dowolny plik albo folder) – patch „oryginał inny + zmodyfikowane pliki” uruchomi się tylko z nim."))?;
        ctx.info(format!("Oryginał-klucz: {} (porównanie: {})", orig.display(), lock::method_label(&opt.lock_method)));
        let l = lock::scan(orig, &opt.lock_method, &Ignore::compile(&opt.ignore), &[req.out_file.clone()], ctx, &created_with)?;
        ctx.info(format!("Oryginał-klucz: {} plik(ów) w opisie ({})", l.files.len(), if l.root_type == "file" { "pojedynczy plik" } else { "folder" }));
        lock_v = Some(l);
    }
    let mut algos = vec![Algo::Sha256];
    algos.extend(opt.checksums.iter().copied());
    let algos = checksum::norm_algos(&algos, &[Algo::Sha256]);

    let rows: Vec<&Row> = a.rows.iter().filter(|r| !req.excluded.contains(&r.rel)).collect();
    if rows.is_empty() {
        return Err(Error::msg("Brak plików do spakowania w patchu."));
    }
    ctx.info(format!("Plików do przetworzenia: {} (zmodyfikowane: {}, w oryginale: {})", rows.len(), a.mod_count, a.orig_count));
    let out_dir = req.out_file.parent().map(|p| p.to_path_buf()).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| PathBuf::from("."));
    util::ensure_dir(&out_dir)?;
    let work = util::make_work_dir(&out_dir, ".xdp-work-")?;
    let r = run_inner(req, ctx, &a, &opt, &rows, &algos, lock_v, &work, started, &created_with);
    util::remove_dir(&work);
    r
}

#[allow(clippy::too_many_arguments)]
fn run_inner(req: &BuildRequest, ctx: &Ctx, a: &Analysis, opt: &BuildOptions, rows: &[&Row], algos: &[Algo], lock_v: Option<lock::Lock>, work: &Path, started: std::time::Instant, created_with: &str) -> Result<BuildResult> {
    let total: f64 = rows.iter().map(|r| (r.orig_size + r.size * 2 + 1) as f64).sum::<f64>().max(1.0);
    let mut done = 0f64;
    let n = rows.len();
    let mut manifest_files: Vec<FileEntry> = vec![];
    let mut items: Vec<Item> = vec![];
    let mut report_files: Vec<FileResult> = vec![];
    let mut failures: Vec<String> = vec![];
    let xopt = XOptions { level: opt.level, secondary: opt.secondary.clone(), checksum: opt.checksum, src_window_mb: opt.src_window_mb };
    let compress_delta = opt.secondary != "none" && opt.level > 0;
    for (i, r) in rows.iter().enumerate() {
        ctx.check()?;
        let id = (i + 1) as u32;
        let ids = format!("{id:06}");
        let layout = if opt.keep_layout { Some(r.rel.clone()) } else { None };
        let base = |status, included, patch_size, error: Option<String>| FileResult { rel: r.rel.clone(), store_path: r.store_path.clone(), orig_rel: r.orig_rel.clone(), status, included, target_size: r.size, patch_size, error };
        let res: Result<()> = (|| {
            if r.status == RowStatus::New || r.orig_size == 0 || r.orig_abs.is_none() {
                let hh = checksum::hash_file(&r.abs, algos, ctx, &mut |b| {
                    done += b as f64;
                    ctx.progress("build", "Hashowanie nowego pliku", &r.rel, i, n, 0.0, (done / total * 0.9).min(0.9));
                })?;
                done += (r.size + r.orig_size) as f64;
                manifest_files.push(FileEntry {
                    id,
                    path: r.store_path.clone(),
                    out_path: layout.clone(),
                    kind: "add".into(),
                    entry: format!("a/{ids}.bin"),
                    target_size: r.size,
                    target_sha256: hh["sha256"].clone(),
                    target_hashes: extras(&hh, algos),
                    patch_size: r.size,
                    ..Default::default()
                });
                items.push(Item { file: r.abs.clone(), entry: format!("a/{ids}.bin"), compress: opt.level > 0 });
                report_files.push(base(FStatus::Added, false, r.size, None));
                ctx.info(format!("+ nowy plik: {}", r.store_path));
                return Ok(());
            }
            let oabs = r.orig_abs.clone().unwrap();
            let denom = (r.orig_size + r.size * 2 + 1) as f64;
            let mut local = 0f64;
            let src_h = checksum::hash_file(&oabs, algos, ctx, &mut |b| {
                done += b as f64;
                local += b as f64;
                ctx.progress("build", "Hashowanie oryginału", &r.rel, i, n, local / denom, (done / total * 0.9).min(0.9));
            })?;
            let tgt_h = checksum::hash_file(&r.abs, algos, ctx, &mut |b| {
                done += b as f64;
                local += b as f64;
                ctx.progress("build", "Hashowanie pliku zmodyfikowanego", &r.rel, i, n, local / denom, (done / total * 0.9).min(0.9));
            })?;
            let (src_sha, tgt_sha) = (src_h["sha256"].clone(), tgt_h["sha256"].clone());
            if src_sha == tgt_sha {
                done += r.size as f64;
                if opt.include_identical {
                    manifest_files.push(FileEntry {
                        id,
                        path: r.store_path.clone(),
                        out_path: layout.clone(),
                        kind: "add".into(),
                        identical: true,
                        entry: format!("a/{ids}.bin"),
                        source_sha256: Some(src_sha),
                        source_hashes: extras(&src_h, algos),
                        target_size: r.size,
                        target_sha256: tgt_sha,
                        target_hashes: extras(&tgt_h, algos),
                        patch_size: r.size,
                        ..Default::default()
                    });
                    items.push(Item { file: r.abs.clone(), entry: format!("a/{ids}.bin"), compress: opt.level > 0 });
                    report_files.push(base(FStatus::Identical, true, r.size, None));
                    ctx.info(format!("= bez zmian (dołączono do patcha): {}", r.rel));
                } else {
                    report_files.push(base(FStatus::Identical, false, 0, None));
                    ctx.info(format!("= bez zmian (pominięto): {}", r.rel));
                }
                return Ok(());
            }
            let out = work.join(format!("d-{ids}.xdelta"));
            xdelta::encode(Some(&oabs), &r.abs, &out, &xopt, ctx, &mut |b| {
                done += b as f64;
                local += b as f64;
                ctx.progress("build", "Tworzenie delty", &r.rel, i, n, local / denom, (done / total * 0.9).min(0.9));
            })?;
            let psize = std::fs::metadata(&out)?.len();
            let delta_sha = checksum::sha256_file(&out, ctx)?;
            manifest_files.push(FileEntry {
                id,
                path: r.store_path.clone(),
                out_path: layout.clone(),
                kind: "delta".into(),
                entry: format!("d/{ids}.xdelta"),
                source_size: Some(r.orig_size),
                source_sha256: Some(src_sha),
                source_hashes: extras(&src_h, algos),
                target_size: r.size,
                target_sha256: tgt_sha,
                target_hashes: extras(&tgt_h, algos),
                patch_size: psize,
                entry_sha256: Some(delta_sha),
                ..Default::default()
            });
            items.push(Item { file: out, entry: format!("d/{ids}.xdelta"), compress: compress_delta });
            report_files.push(base(FStatus::Delta, false, psize, None));
            let pct = if r.size > 0 { (psize as f64 / r.size as f64 * 1000.0).round() / 10.0 } else { 0.0 };
            ctx.info(format!("Δ {}  ({} B, {}% rozmiaru pliku)", r.store_path, psize, pct));
            Ok(())
        })();
        if let Err(e) = res {
            if e.is_cancelled() {
                return Err(e);
            }
            failures.push(r.rel.clone());
            report_files.push(base(FStatus::Error, false, 0, Some(e.to_string())));
            ctx.error(format!("Błąd przy \"{}\": {e}", r.rel));
        }
    }
    if !failures.is_empty() {
        return Err(Error::msg(format!("Nie udało się przetworzyć {} plik(ów) – patch nie został zapisany. Szczegóły w logu.", failures.len())));
    }
    if items.is_empty() {
        return Ok(BuildResult {
            ok: false,
            message: Some("Wszystkie pliki są identyczne z oryginałem – nie ma czego patchować. Włącz opcję „Dołącz pliki bez zmian”, aby mimo to je spakować.".into()),
            files: report_files,
            duration_ms: started.elapsed().as_millis(),
            ..Default::default()
        });
    }
    manifest_files.sort_by(|p, q| p.path.cmp(&q.path));
    let root_folder = if opt.include_root_folder && !a.pair { root_folder_name(&req.modified) } else { String::new() };
    let uses_v3 = manifest_files.iter().any(|f| f.out_path.is_some());
    let name = if req.name.trim().is_empty() { req.out_file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default() } else { req.name.clone() };
    let requires_original = manifest_files.iter().any(|f| f.is_delta()) || lock_v.is_some();
    let manifest = Manifest {
        format: patchfile::FORMAT.into(),
        version: if lock_v.is_some() { patchfile::VERSION } else { patchfile::BASE_VERSION },
        name,
        description: req.description.clone(),
        created_at: util::now_iso(),
        created_with: created_with.into(),
        xdelta: format!("xdp-vcdiff-rust {}", crate::APP_VERSION),
        root_folder: if root_folder.is_empty() { None } else { Some(root_folder.clone()) },
        options: ManifestOptions { level: opt.level, secondary: opt.secondary.clone(), checksum: opt.checksum, src_window_mb: opt.src_window_mb },
        checksums: Some(patchfile::ChecksumsInfo { algorithms: algos.iter().map(|a| a.key().to_string()).collect(), entry_hashes: true }),
        pair: a.pair,
        standalone: a.standalone && lock_v.is_none(),
        requires_original,
        lock: lock_v.clone(),
        files: manifest_files,
    };
    let expected: f64 = 1.0 + items.iter().filter_map(|it| manifest.files.iter().find(|m| m.entry == it.entry)).map(|f| f.patch_size as f64).sum::<f64>();
    let mut packed = 0f64;
    ctx.info("Pakowanie patcha…");
    patchfile::write_patch(&req.out_file, &manifest, &items, ctx, &mut |b| {
        packed += b as f64;
        ctx.progress("pack", "Pakowanie patcha", "", 0, 0, 0.0, 0.9 + (packed / expected).min(1.0) * 0.07);
    })?;
    let st_size = std::fs::metadata(&req.out_file)?.len();
    ctx.stage("done", "Gotowe", 1.0);
    let mut counts = Counts::default();
    for f in &report_files {
        match f.status {
            FStatus::Delta => counts.delta += 1,
            FStatus::Added => counts.added += 1,
            FStatus::Identical => {
                counts.identical += 1;
                if f.included {
                    counts.identical_included += 1;
                }
            }
            FStatus::Error => {}
        }
    }
    ctx.success(format!("Patch zapisany: {} ({} B)", req.out_file.display(), st_size));
    let mut exe_file = None;
    let mut exe_error = None;
    if opt.make_exe && lock_v.is_none() {
        let target = PathBuf::from(format!("{}.exe", req.out_file.with_extension("").display()));
        ctx.stage("pack", "Tworzenie samodzielnego pliku .exe…", 0.97);
        match exe::make_exe(&req.out_file, &target, None, None, ctx) {
            Ok(r) => {
                ctx.success(format!("Samodzielny patcher: {} ({} B)", target.display(), r.size));
                exe_file = Some(target);
            }
            Err(e) if e.is_cancelled() => return Err(e),
            Err(e) => {
                exe_error = Some(e.to_string());
                ctx.warn(format!("Nie utworzono pliku .exe: {e}"));
            }
        }
    }
    let sum_algos = [Algo::Crc32, Algo::Md5, Algo::Sha1, Algo::Sha256];
    let mut patch_hashes = Hashes::new();
    let mut exe_hashes = None;
    let mut checksum_file = None;
    ctx.stage("hash", "Liczenie sum kontrolnych patcha…", 0.99);
    match checksum::hash_file(&req.out_file, &sum_algos, ctx, &mut |_| {}) {
        Ok(h) => {
            ctx.info(format!("Suma SHA-256 patcha: {}", h["sha256"]));
            let mut lines = vec![checksum::SumRow { rel: util::base_name(&req.out_file), hashes: h.clone(), ..Default::default() }];
            if let Some(ef) = &exe_file {
                if let Ok(eh) = checksum::hash_file(ef, &sum_algos, ctx, &mut |_| {}) {
                    lines.push(checksum::SumRow { rel: util::base_name(ef), hashes: eh.clone(), ..Default::default() });
                    exe_hashes = Some(eh);
                }
            }
            if opt.write_checksum_file {
                let p = PathBuf::from(format!("{}.sha256", req.out_file.with_extension("").display()));
                match std::fs::write(&p, checksum::format_list(&lines, Algo::Sha256, checksum::ListFormat::Gnu)) {
                    Ok(_) => {
                        ctx.info(format!("Plik z sumami: {}", p.display()));
                        checksum_file = Some(p);
                    }
                    Err(e) => ctx.warn(format!("Nie zapisano pliku z sumami: {e}")),
                }
            }
            patch_hashes = h;
        }
        Err(e) if e.is_cancelled() => return Err(e),
        Err(e) => ctx.warn(format!("Nie obliczono sum patcha: {e}")),
    }
    Ok(BuildResult {
        ok: true,
        message: None,
        out_file: req.out_file.clone(),
        patch_size: st_size,
        patch_hashes,
        exe_hashes,
        checksum_file,
        counts,
        root_folder,
        keep_layout: uses_v3,
        pair: a.pair,
        exe_file,
        exe_error,
        locked: lock_v.is_some(),
        original: lock_v.as_ref().map(lock::describe),
        files: report_files,
        duration_ms: started.elapsed().as_millis(),
    })
}
