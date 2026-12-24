//! Wspólne narzędzia: skan folderów, ignorowanie (glob), safe_join, przenoszenie plików, formatowanie.
use crate::ctx::Ctx;
use crate::error::{Error, Result};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_IGNORE: &str = "Thumbs.db\ndesktop.ini\n.DS_Store\n.xdp-work-*/\n.xdp-ascii/\n_xdp_backup/";

#[derive(Clone, Debug)]
pub struct FileInfo {
    /// ścieżka względna z separatorem `/`
    pub rel: String,
    pub abs: PathBuf,
    pub size: u64,
}

struct Rule {
    pat: Vec<char>,
    full: bool,
    dir_only: bool,
}

/// Lista wzorców ignorowania (po jednym w linii; `*`, `**`, `?`, `#` = komentarz, `/` na końcu = tylko foldery).
pub struct Ignore {
    rules: Vec<Rule>,
}

fn glob_match(p: &[char], s: &[char]) -> bool {
    if p.is_empty() {
        return s.is_empty();
    }
    match p[0] {
        '*' => {
            if p.len() > 1 && p[1] == '*' {
                let rest = &p[2..];
                (0..=s.len()).any(|i| glob_match(rest, &s[i..]))
            } else {
                let rest = &p[1..];
                let mut i = 0;
                loop {
                    if glob_match(rest, &s[i..]) {
                        return true;
                    }
                    if i >= s.len() || s[i] == '/' {
                        return false;
                    }
                    i += 1;
                }
            }
        }
        '?' => !s.is_empty() && s[0] != '/' && glob_match(&p[1..], &s[1..]),
        c => !s.is_empty() && s[0] == c && glob_match(&p[1..], &s[1..]),
    }
}

impl Ignore {
    pub fn none() -> Self {
        Ignore { rules: vec![] }
    }
    pub fn compile(text: &str) -> Self {
        let mut rules = vec![];
        for line in text.lines() {
            let mut line = line.trim().to_string();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut dir_only = false;
            if line.ends_with('/') {
                dir_only = true;
                line.pop();
            }
            let line = line.trim_start_matches("./").trim_start_matches('/').to_lowercase();
            rules.push(Rule { full: line.contains('/'), pat: line.chars().collect(), dir_only });
        }
        Ignore { rules }
    }
    pub fn is_ignored(&self, rel: &str, name: &str, is_dir: bool) -> bool {
        for r in &self.rules {
            if r.dir_only && !is_dir {
                continue;
            }
            let subject: Vec<char> = if r.full { rel.to_lowercase().chars().collect() } else { name.to_lowercase().chars().collect() };
            if glob_match(&r.pat, &subject) {
                return true;
            }
        }
        false
    }
}

/// Rekurencyjnie skanuje folder; wynik posortowany po ścieżce względnej. Symlinki do folderów są pomijane.
pub fn walk(root: &Path, ignore: &Ignore, ctx: &Ctx) -> Result<Vec<FileInfo>> {
    let mut out = vec![];
    let mut stack: Vec<String> = vec![String::new()];
    while let Some(rel_dir) = stack.pop() {
        let abs_dir = if rel_dir.is_empty() { root.to_path_buf() } else { root.join(rel_dir.replace('/', std::path::MAIN_SEPARATOR_STR)) };
        let rd = match fs::read_dir(&abs_dir) {
            Ok(r) => r,
            Err(e) => {
                ctx.warn(format!("Nie można odczytać folderu: {} ({e})", abs_dir.display()));
                continue;
            }
        };
        ctx.check()?;
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            let rel = if rel_dir.is_empty() { name.clone() } else { format!("{rel_dir}/{name}") };
            let abs = ent.path();
            let ft = match ent.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };
            if ft.is_dir() {
                if !ignore.is_ignored(&rel, &name, true) {
                    stack.push(rel);
                }
            } else if ft.is_file() || ft.is_symlink() {
                if ignore.is_ignored(&rel, &name, false) {
                    continue;
                }
                if let Ok(md) = fs::metadata(&abs) {
                    if md.is_file() {
                        out.push(FileInfo { rel, abs, size: md.len() });
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

/// Bezpieczne łączenie ścieżki bazowej z względną (blokuje `..`, dyski, ścieżki absolutne).
pub fn safe_join(base: &Path, rel: &str) -> Result<PathBuf> {
    let parts: Vec<&str> = rel.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".").collect();
    if parts.is_empty() {
        return Err(Error::msg(format!("Pusta ścieżka w patchu: \"{rel}\"")));
    }
    for p in &parts {
        if *p == ".." || p.contains(':') {
            return Err(Error::msg(format!("Niebezpieczna ścieżka w patchu: \"{rel}\"")));
        }
    }
    let mut full = base.to_path_buf();
    for p in parts {
        full.push(p);
    }
    Ok(full)
}

pub fn ensure_dir(p: &Path) -> Result<()> {
    fs::create_dir_all(p)?;
    Ok(())
}

/// Przenosi plik (rename, a przy błędzie – kopiuje i usuwa).
pub fn move_file(src: &Path, dst: &Path) -> Result<()> {
    if let Some(d) = dst.parent() {
        ensure_dir(d)?;
    }
    if fs::rename(src, dst).is_err() {
        fs::copy(src, dst)?;
        fs::remove_file(src)?;
    }
    Ok(())
}

pub fn make_work_dir(base: &Path, prefix: &str) -> Result<PathBuf> {
    ensure_dir(base)?;
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    for n in 0..1000u32 {
        let dir = base.join(format!("{prefix}{pid:x}-{nanos:x}-{n}"));
        if fs::create_dir(&dir).is_ok() {
            return Ok(dir);
        }
    }
    Err(Error::msg("Nie można utworzyć katalogu roboczego."))
}

pub fn remove_dir(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| {
        fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().to_lowercase()
    };
    n(a) == n(b)
}

/// Nazwa pliku/folderu jako String.
pub fn base_name(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

pub fn fmt_size(n: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", units[i])
    }
}

pub fn fmt_duration(ms: u128) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{:.1} s", ms as f64 / 1000.0)
    } else {
        format!("{} min {} s", ms / 60_000, (ms % 60_000) / 1000)
    }
}

/// Czas w formacie RRRRMMDD-GGMMSS (nazwa kopii zapasowej).
pub fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

pub fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Pomocnik: czy ścieżka kończy się `.exe` (bez względu na wielkość liter).
pub fn is_exe_name(p: &Path) -> bool {
    p.extension().map(|e| e.to_string_lossy().eq_ignore_ascii_case("exe")).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ignore_rules() {
        let ig = Ignore::compile(DEFAULT_IGNORE);
        assert!(ig.is_ignored("a/Thumbs.db", "Thumbs.db", false));
        assert!(ig.is_ignored(".xdp-work-abc", ".xdp-work-abc", true));
        assert!(ig.is_ignored("_xdp_backup", "_xdp_backup", true));
        assert!(!ig.is_ignored("a/b.txt", "b.txt", false));
    }
    #[test]
    fn safe_join_blocks() {
        let b = Path::new("/tmp/x");
        assert!(safe_join(b, "../a").is_err());
        assert!(safe_join(b, "C:/a").is_err());
        assert!(safe_join(b, "a/b/c.txt").is_ok());
        assert!(safe_join(b, "").is_err());
    }
}
