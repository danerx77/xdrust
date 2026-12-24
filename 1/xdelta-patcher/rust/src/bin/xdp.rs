//! `xdp` – wiersz poleceń (te same funkcje co okna Pełna/Lite/Mini): budowa, stosowanie, kontrola patchy, sumy.
use std::path::PathBuf;
use xdp::apply::{self, ApplyRequest, Mode};
use xdp::build::{self, BuildOptions, BuildRequest};
use xdp::{checksum, Ctx, Level};

const HELP: &str = "XDelta Folder Patcher (Rust) – wiersz poleceń

  xdp build   --mod <folder|plik> --out <plik.xdp> [--orig <folder|plik>] [--solo | --locked] [--locked-size]
              [--identical] [--exe] [--level 0-9] [--name N] [--desc D] [--root-folder] [--no-layout]
  xdp apply   <patch.xdp|.exe> [--root <folder|plik>] (--out <folder> | --inplace) [--no-backup] [--force]
              [--no-root-folder] [--no-layout]
  xdp inspect <patch>        informacje o patchu
  xdp verify  <patch>        integralność patcha (bez oryginałów)
  xdp check   <patch> <oryginał>   zgodność oryginału z patchem
  xdp sum     <ścieżki…>     sumy CRC-32 / MD5 / SHA-1 / SHA-256 (pliki i foldery)
  xdp --version";

fn ctx() -> Ctx {
    Ctx::with(
        None,
        Some(Box::new(|e| {
            let tag = match e.level {
                Level::Info => " ",
                Level::Success => "+",
                Level::Warn => "!",
                Level::Error => "x",
            };
            eprintln!("[{tag}] {}", e.message);
        })),
    )
}

struct Args(Vec<String>);
impl Args {
    fn flag(&mut self, name: &str) -> bool {
        if let Some(i) = self.0.iter().position(|a| a == name) {
            self.0.remove(i);
            true
        } else {
            false
        }
    }
    fn opt(&mut self, name: &str) -> Option<String> {
        let i = self.0.iter().position(|a| a == name)?;
        if i + 1 < self.0.len() {
            let v = self.0.remove(i + 1);
            self.0.remove(i);
            Some(v)
        } else {
            None
        }
    }
}

fn run() -> Result<i32, xdp::Error> {
    let mut raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.is_empty() || raw[0] == "-h" || raw[0] == "--help" {
        println!("{HELP}");
        return Ok(0);
    }
    if raw[0] == "--version" || raw[0] == "-V" {
        println!("{} {}", xdp::APP_NAME, xdp::APP_VERSION);
        return Ok(0);
    }
    let cmd = raw.remove(0);
    let mut a = Args(raw);
    let c = ctx();
    match cmd.as_str() {
        "build" => {
            let mut o = BuildOptions::default();
            o.standalone = a.flag("--solo");
            o.make_locked = a.flag("--locked");
            if a.flag("--locked-size") {
                o.make_locked = true;
                o.lock_method = "size".into();
            }
            o.include_identical = a.flag("--identical");
            o.make_exe = a.flag("--exe");
            o.include_root_folder = a.flag("--root-folder");
            if a.flag("--no-layout") {
                o.keep_layout = false;
            }
            if let Some(l) = a.opt("--level") {
                o.level = l.parse().unwrap_or(6);
            }
            let req = BuildRequest {
                modified: a.opt("--mod").map(PathBuf::from).ok_or_else(|| xdp::Error::msg("Brak --mod"))?,
                original: a.opt("--orig").map(PathBuf::from),
                out_file: a.opt("--out").map(PathBuf::from).ok_or_else(|| xdp::Error::msg("Brak --out"))?,
                name: a.opt("--name").unwrap_or_default(),
                description: a.opt("--desc").unwrap_or_default(),
                excluded: Default::default(),
                options: o,
            };
            let r = build::run(&req, &c)?;
            if !r.ok {
                eprintln!("{}", r.message.unwrap_or_default());
                return Ok(2);
            }
            println!("{}", r.out_file.display());
            Ok(0)
        }
        "apply" => {
            let patch = a.0.iter().find(|x| !x.starts_with("--")).cloned();
            let inplace = a.flag("--inplace");
            let mut req = ApplyRequest {
                root: a.opt("--root").map(PathBuf::from),
                out_dir: a.opt("--out").map(PathBuf::from),
                mode: if inplace { Mode::Inplace } else { Mode::Folder },
                backup: !a.flag("--no-backup"),
                force: a.flag("--force"),
                use_root_folder: !a.flag("--no-root-folder"),
                use_layout: !a.flag("--no-layout"),
                ..Default::default()
            };
            req.patch_file = PathBuf::from(patch.ok_or_else(|| xdp::Error::msg("Brak pliku patcha"))?);
            let r = apply::run(&req, &c)?;
            println!("{}", r.out_dir.display());
            Ok(if r.ok { 0 } else { 2 })
        }
        "inspect" => {
            let i = apply::inspect(&PathBuf::from(a.0.first().ok_or_else(|| xdp::Error::msg("Brak pliku patcha"))?))?;
            println!("Nazwa: {}\nOpis: {}\nUtworzono: {} ({})\nFormat: v{}\nPliki: {} (delty {}, nowe {}, bez zmian {})\nRozmiar patcha: {}\nWynik: {}\nWymaga oryginału: {} – {}",
                i.name, i.description, i.created_at, i.created_with, i.version, i.file_count, i.delta_count, i.added_count, i.identical_count,
                xdp::util::fmt_size(i.patch_size), xdp::util::fmt_size(i.target_total), i.requires_original, i.needs_reason);
            Ok(0)
        }
        "verify" => {
            let r = apply::verify_patch(&PathBuf::from(a.0.first().ok_or_else(|| xdp::Error::msg("Brak pliku patcha"))?), &c)?;
            Ok(if r.ok { 0 } else { 2 })
        }
        "check" => {
            if a.0.len() < 2 {
                return Err(xdp::Error::msg("Użycie: xdp check <patch> <oryginał>"));
            }
            let r = apply::verify_original(&PathBuf::from(&a.0[0]), &PathBuf::from(&a.0[1]), xdp::util::DEFAULT_IGNORE, true, &c)?;
            println!("{}", r.message);
            Ok(if r.ok { 0 } else { 2 })
        }
        "sum" => {
            let paths: Vec<PathBuf> = a.0.iter().map(PathBuf::from).collect();
            let rows = checksum::compute(&paths, &[], &c)?;
            for r in rows {
                for (k, v) in &r.hashes {
                    println!("{:<8} {}  {}", checksum::label_of(k), v, r.rel);
                }
            }
            Ok(0)
        }
        _ => {
            println!("{HELP}");
            Ok(1)
        }
    }
}

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("Błąd: {e}");
            std::process::exit(1);
        }
    }
}
