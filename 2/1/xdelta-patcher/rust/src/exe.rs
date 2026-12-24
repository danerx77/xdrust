//! Samodzielny patcher `.exe` i stopka pliku wykonawczego (odpowiednik `electron/core/exe.cjs` i `Engine.*Footer` z Lite).
//!
//! Wspólna 16-bajtowa stopka: `[ program ][ payload ][ int64 LE: długość payloadu ][ 8 bajtów ASCII: znacznik ]`
//!  * `XDPEXE01` – samodzielny patcher (payload = plik `.xdp`),
//!  * `XDPEXE03` – (tylko zgodność wsteczna) patch + opis oryginału: `[ .xdp ][ lista JSON ][ int64 długość .xdp ]`,
//!  * `XDPEXE02` – dawny „klucz” (1.8–1.9) – rozpoznawany wyłącznie po to, by zgłosić czytelny błąd.
//! W wersji Rust „stubem” jest zwykle sam uruchomiony program (`std::env::current_exe`).
use crate::ctx::Ctx;
use crate::error::{Error, Result};
use crate::lock::{self, Lock};
use crate::util;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const MAGIC: &[u8; 8] = b"XDPEXE01";
pub const MAGIC_LOCK: &[u8; 8] = b"XDPEXE03";
pub const MAGIC_OLD: &[u8; 8] = b"XDPEXE02";
pub const FOOTER: u64 = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Patch,
    /// dawny format XDPEXE02 – nieobsługiwany
    Old,
}

#[derive(Clone, Debug)]
pub struct Footer {
    pub kind: Kind,
    pub stub_len: u64,
    /// ZAWSZE długość samego patcha `.xdp`
    pub payload_len: u64,
    pub lock_len: u64,
    pub locked: bool,
    pub magic: String,
}

pub fn read_footer(path: &Path) -> Result<Option<Footer>> {
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    if size < FOOTER + 4 {
        return Ok(None);
    }
    let mut b = [0u8; 16];
    f.seek(SeekFrom::Start(size - FOOTER))?;
    f.read_exact(&mut b)?;
    let magic = &b[8..16];
    let is = |m: &[u8; 8]| magic == m;
    if !(is(MAGIC) || is(MAGIC_LOCK) || is(MAGIC_OLD)) {
        return Ok(None);
    }
    let total = u64::from_le_bytes(b[0..8].try_into().unwrap());
    if total == 0 || total > size - FOOTER {
        return Ok(None);
    }
    let magic_s = String::from_utf8_lossy(magic).to_string();
    let stub_len = size - FOOTER - total;
    if is(MAGIC_OLD) {
        return Ok(Some(Footer { kind: Kind::Old, stub_len, payload_len: 0, lock_len: 0, locked: false, magic: magic_s }));
    }
    if is(MAGIC) {
        return Ok(Some(Footer { kind: Kind::Patch, stub_len, payload_len: total, lock_len: 0, locked: false, magic: magic_s }));
    }
    if total < 9 {
        return Ok(None);
    }
    let mut lb = [0u8; 8];
    f.seek(SeekFrom::Start(size - FOOTER - 8))?;
    f.read_exact(&mut lb)?;
    let xdp_len = u64::from_le_bytes(lb);
    if xdp_len == 0 || xdp_len > total - 8 {
        return Ok(None);
    }
    let lock_len = total - 8 - xdp_len;
    Ok(Some(Footer { kind: Kind::Patch, stub_len, payload_len: xdp_len, lock_len, locked: lock_len > 0, magic: magic_s }))
}

pub fn assert_supported(foot: &Option<Footer>, file: &Path) -> Result<()> {
    if let Some(f) = foot {
        if f.kind == Kind::Old {
            return Err(Error::msg(format!(
                "Plik „{}” pochodzi ze starszej wersji programu (1.8–1.9, format XDPEXE02) i nie zawiera patcha. Zbuduj patch ponownie (rodzaj „Oryginał inny + zmodyfikowane pliki”) albo użyj zwykłego pliku .xdp.",
                util::base_name(file)
            )));
        }
    }
    Ok(())
}

/// Czyta opis oryginału z pliku wykonawczego (XDPEXE03) albo `None`.
pub fn read_lock(path: &Path) -> Result<Option<Lock>> {
    let foot = read_footer(path)?;
    let Some(foot) = foot else { return Ok(None) };
    assert_supported(&Some(foot.clone()), path)?;
    if !foot.locked {
        return Ok(None);
    }
    let mut f = File::open(path)?;
    f.seek(SeekFrom::Start(foot.stub_len + foot.payload_len))?;
    let mut buf = vec![0u8; foot.lock_len as usize];
    f.read_exact(&mut buf)?;
    let l: Lock = serde_json::from_slice(&buf).map_err(|e| Error::msg(format!("Opis oryginału w pliku .exe jest uszkodzony (niepoprawny JSON): {e}")))?;
    Ok(Some(lock::normalize(l)?))
}

/// Czy ścieżka wygląda na plik wykonawczy z możliwą stopką.
pub fn looks_executable(p: &Path) -> bool {
    util::is_exe_name(p) || cfg!(not(windows))
}

/// Kandydaci na plik „stub”: najpierw najmniejszy (Mini), potem Lite, na końcu sam uruchomiony program.
pub fn stub_candidates() -> Vec<PathBuf> {
    let mut list = vec![];
    if let Ok(p) = std::env::var("XDP_LITE_STUB") {
        list.push(PathBuf::from(p));
    }
    let ext = if cfg!(windows) { ".exe" } else { "" };
    let names = [format!("xdp-mini{ext}"), format!("xdp-lite{ext}"), "XdpApply.exe".to_string(), "XdpLite.exe".to_string()];
    let mut bases: Vec<PathBuf> = vec![];
    if let Ok(me) = std::env::current_exe() {
        if let Some(d) = me.parent() {
            bases.push(d.to_path_buf());
            bases.push(d.join("bin"));
            bases.push(d.join("..").join("bin"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        bases.push(cwd.join("bin"));
        bases.push(cwd.join("..").join("bin"));
    }
    for b in &bases {
        for n in &names {
            list.push(b.join(n));
        }
    }
    list
}

/// Ścieżka stuba: istniejący plik z listy kandydatów (ale nie plik z patchem) albo bieżący program.
pub fn find_stub() -> Result<PathBuf> {
    for p in stub_candidates() {
        if p.is_file() {
            return Ok(p);
        }
    }
    std::env::current_exe().map_err(|e| Error::msg(format!("Nie można ustalić ścieżki programu (stub): {e}")))
}

/// Długość programu bez ewentualnego dopisanego patcha.
pub fn stub_length(path: &Path) -> Result<u64> {
    if let Some(f) = read_footer(path)? {
        return Ok(f.stub_len);
    }
    Ok(std::fs::metadata(path)?.len())
}

fn copy_range(w: &mut dyn Write, file: &Path, start: u64, len: u64, ctx: &Ctx) -> Result<()> {
    let mut f = File::open(file)?;
    f.seek(SeekFrom::Start(start))?;
    let mut left = len;
    let mut buf = vec![0u8; 1 << 20];
    while left > 0 {
        ctx.check()?;
        let n = (buf.len() as u64).min(left) as usize;
        f.read_exact(&mut buf[..n])?;
        w.write_all(&buf[..n])?;
        left -= n as u64;
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct MakeExeResult {
    pub out_file: PathBuf,
    pub size: u64,
    pub stub: PathBuf,
    pub stub_size: u64,
    pub patch_size: u64,
    pub lock_size: u64,
    pub locked: bool,
}

/// Tworzy samodzielny `.exe`: kopiuje stub (bez wcześniejszego patcha), dopisuje patch i stopkę.
/// Źródłem patcha może być też inny samodzielny `.exe` – wtedy brany jest tylko jego wbudowany patch.
pub fn make_exe(patch_file: &Path, out_file: &Path, stub: Option<&Path>, lock: Option<&Lock>, ctx: &Ctx) -> Result<MakeExeResult> {
    let stub_path = match stub {
        Some(s) => s.to_path_buf(),
        None => find_stub()?,
    };
    let pmd = std::fs::metadata(patch_file).map_err(|_| Error::msg(format!("Plik patcha jest pusty lub nie istnieje: {}", patch_file.display())))?;
    if !pmd.is_file() || pmd.len() == 0 {
        return Err(Error::msg(format!("Plik patcha jest pusty lub nie istnieje: {}", patch_file.display())));
    }
    let pfoot = if looks_executable(patch_file) { read_footer(patch_file)? } else { None };
    assert_supported(&pfoot, patch_file)?;
    let (p_start, p_len) = match &pfoot {
        Some(f) => (f.stub_len, f.payload_len),
        None => (0, pmd.len()),
    };
    if util::same_path(&stub_path, out_file) {
        return Err(Error::msg("Plik wyjściowy nie może być wzorcem (stubem)."));
    }
    let lock_buf = match lock {
        Some(l) => Some(serde_json::to_vec(l)?),
        None => None,
    };
    let s_len = stub_length(&stub_path)?;
    if let Some(d) = out_file.parent() {
        util::ensure_dir(d)?;
    }
    let tmp = PathBuf::from(format!("{}.tmp", out_file.display()));
    let r = (|| -> Result<()> {
        let mut w = std::io::BufWriter::new(File::create(&tmp)?);
        copy_range(&mut w, &stub_path, 0, s_len, ctx)?;
        copy_range(&mut w, patch_file, p_start, p_len, ctx)?;
        let mut footer = [0u8; 16];
        if let Some(lb) = &lock_buf {
            w.write_all(lb)?;
            w.write_all(&p_len.to_le_bytes())?;
            footer[0..8].copy_from_slice(&(p_len + lb.len() as u64 + 8).to_le_bytes());
            footer[8..16].copy_from_slice(MAGIC_LOCK);
        } else {
            footer[0..8].copy_from_slice(&p_len.to_le_bytes());
            footer[8..16].copy_from_slice(MAGIC);
        }
        w.write_all(&footer)?;
        w.flush()?;
        Ok(())
    })();
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    let _ = std::fs::remove_file(out_file);
    std::fs::rename(&tmp, out_file)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(out_file, std::fs::Permissions::from_mode(0o755));
    }
    let lock_size = lock_buf.as_ref().map(|b| b.len() as u64).unwrap_or(0);
    Ok(MakeExeResult {
        out_file: out_file.to_path_buf(),
        size: s_len + p_len + if lock_buf.is_some() { lock_size + 8 } else { 0 } + FOOTER,
        stub: stub_path,
        stub_size: s_len,
        patch_size: p_len,
        lock_size,
        locked: lock_buf.is_some(),
    })
}

/// Wypakowuje dopisany patch z `.exe` do zwykłego pliku `.xdp` (odwrotność `make_exe`).
pub fn extract_payload(exe_file: &Path, out_file: &Path, ctx: &Ctx) -> Result<u64> {
    let foot = read_footer(exe_file)?.ok_or_else(|| Error::msg("Ten plik nie zawiera wbudowanego patcha."))?;
    assert_supported(&Some(foot.clone()), exe_file)?;
    if let Some(d) = out_file.parent() {
        util::ensure_dir(d)?;
    }
    let mut w = std::io::BufWriter::new(File::create(out_file)?);
    copy_range(&mut w, exe_file, foot.stub_len, foot.payload_len, ctx)?;
    w.flush()?;
    Ok(foot.payload_len)
}
