//! Silnik delt. Domyślnie – wbudowany, własny koder/dekoder VCDIFF (`vcdiff.rs`, bez zewnętrznych programów).
//! Opcjonalnie (tylko dekodowanie delt z kompresją wtórną `-S djw|lzma|fgk`, jakie robiły poprzednie wersje
//! programu) używany jest zewnętrzny `xdelta3[.exe]`, jeśli leży w `bin/`, obok programu, w PATH albo pod `XDELTA3_PATH`.
use crate::checksum::hex;
use crate::ctx::Ctx;
use crate::error::{Error, Result};
use crate::vcdiff::{self, EncodeOptions, ReadSeek};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct XOptions {
    pub level: u32,
    pub secondary: String,
    pub checksum: bool,
    pub src_window_mb: u64,
}

impl Default for XOptions {
    fn default() -> Self {
        XOptions { level: 6, secondary: "default".into(), checksum: true, src_window_mb: 64 }
    }
}

#[derive(Clone, Debug)]
pub struct External {
    pub path: PathBuf,
    pub version: String,
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "xdelta3.exe"
    } else {
        "xdelta3"
    }
}

fn candidates() -> Vec<PathBuf> {
    let mut v = vec![];
    if let Ok(p) = std::env::var("XDELTA3_PATH") {
        v.push(PathBuf::from(p));
    }
    if let Ok(me) = std::env::current_exe() {
        if let Some(d) = me.parent() {
            v.push(d.join(exe_name()));
            v.push(d.join("bin").join(exe_name()));
            v.push(d.join("..").join("bin").join(exe_name()));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        v.push(cwd.join("bin").join(exe_name()));
        v.push(cwd.join("..").join("bin").join(exe_name()));
    }
    v
}

fn exec_version(bin: &Path) -> Option<String> {
    let out = Command::new(bin).arg("-V").stdin(Stdio::null()).output().ok()?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    for line in text.lines() {
        let l = line.to_lowercase();
        if let Some(i) = l.find("xdelta version ").or_else(|| l.find("xdelta3 ")) {
            let rest = &line[i..];
            if let Some(v) = rest.split_whitespace().find(|w| w.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)) {
                return Some(v.trim_matches(|c: char| !c.is_ascii_digit() && c != '.').to_string());
            }
        }
    }
    None
}

/// Szuka zewnętrznego `xdelta3` (wynik zapamiętany).
pub fn external() -> Option<&'static External> {
    static CELL: OnceLock<Option<External>> = OnceLock::new();
    CELL.get_or_init(|| {
        for c in candidates() {
            if c.is_file() {
                if let Some(v) = exec_version(&c) {
                    return Some(External { path: c, version: v });
                }
            }
        }
        let p = PathBuf::from(exe_name());
        exec_version(&p).map(|v| External { path: p, version: v })
    })
    .as_ref()
}

/// xdelta ≥ 3.3.0 domyślnie włącza „armor”, które wymaga plików seekable – dodajemy `-a`.
pub fn supports_no_armor(version: &str) -> bool {
    let mut it = version.split('.');
    let maj: u32 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    let min: u32 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    maj > 3 || (maj == 3 && min >= 3)
}

/// Opis silnika do interfejsu i logu.
pub fn engine_label() -> String {
    match external() {
        Some(x) => format!("wbudowany silnik VCDIFF (Rust) · xdelta3 {} dostępny jako zapas", x.version),
        None => "wbudowany silnik VCDIFF (Rust)".to_string(),
    }
}

struct HashWriter<W: Write> {
    inner: W,
    hasher: Sha256,
}
impl<W: Write> Write for HashWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Koduje deltę pliku `input` względem `source` do pliku `output`.
pub fn encode(source: Option<&Path>, input: &Path, output: &Path, opt: &XOptions, ctx: &Ctx, on_in: &mut dyn FnMut(u64)) -> Result<u64> {
    ctx.check()?;
    let r = (|| -> Result<u64> {
        let tgt_len = std::fs::metadata(input)?.len();
        let mut tf = BufReader::with_capacity(1 << 20, File::open(input)?);
        let mut src_file = match source {
            Some(p) => Some(File::open(p).map_err(|e| Error::msg(format!("Nie można otworzyć źródła {}: {e}", p.display())))?),
            None => None,
        };
        let src_len = match &src_file {
            Some(f) => f.metadata()?.len(),
            None => 0,
        };
        let mut w = BufWriter::with_capacity(1 << 20, File::create(output)?);
        let eo = EncodeOptions {
            level: opt.level.min(9),
            src_window: (opt.src_window_mb.max(1) as usize) << 20,
            window: 8 << 20,
            adler: opt.checksum,
        };
        let src_ref: Option<&mut dyn ReadSeek> = src_file.as_mut().map(|f| f as &mut dyn ReadSeek);
        let n = vcdiff::encode(src_ref, src_len, &mut tf, tgt_len, &mut w, &eo, ctx, on_in)?;
        w.flush()?;
        Ok(n)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(output);
    }
    r
}

struct Rec<'a> {
    inner: &'a mut dyn Read,
    buf: Vec<u8>,
    overflow: bool,
}
const REC_CAP: usize = 4 << 20;
impl Read for Rec<'_> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(b)?;
        let room = REC_CAP - self.buf.len();
        if n > room {
            self.overflow = true;
        }
        self.buf.extend_from_slice(&b[..n.min(room)]);
        Ok(n)
    }
}

/// Dekoduje deltę ze strumienia `delta` względem `source` do pliku `output`. Zwraca SHA-256 wyniku.
pub fn decode(source: Option<&Path>, delta: &mut dyn Read, output: &Path, ctx: &Ctx, on_out: &mut dyn FnMut(u64)) -> Result<String> {
    ctx.check()?;
    let mut src_file = match source {
        Some(p) => Some(File::open(p).map_err(|e| Error::msg(format!("Nie można otworzyć źródła {}: {e}", p.display())))?),
        None => None,
    };
    let mut rec = Rec { inner: delta, buf: vec![], overflow: false };
    let res = (|| -> Result<String> {
        let mut hw = HashWriter { inner: BufWriter::with_capacity(1 << 20, File::create(output)?), hasher: Sha256::new() };
        let src_ref: Option<&mut dyn ReadSeek> = src_file.as_mut().map(|f| f as &mut dyn ReadSeek);
        vcdiff::decode(&mut rec, src_ref, &mut hw, on_out, ctx)?;
        hw.flush()?;
        Ok(hex(&hw.hasher.finalize()[..]))
    })();
    match res {
        Ok(h) => Ok(h),
        Err(Error::Msg(m)) if m == vcdiff::SECONDARY_MSG => {
            let _ = std::fs::remove_file(output);
            if rec.overflow {
                return Err(Error::msg(format!("{m} Delta jest zbyt duża, by użyć zewnętrznego xdelta3.")));
            }
            let Some(x) = external() else {
                return Err(Error::msg(format!(
                    "{m} Umieść xdelta3{} w folderze bin\\ obok programu (albo ustaw XDELTA3_PATH) albo zbuduj patch ponownie wersją Rust.",
                    if cfg!(windows) { ".exe" } else { "" }
                )));
            };
            ctx.info(format!("Delta z kompresją wtórną – używam zewnętrznego xdelta3 {} ({})", x.version, x.path.display()));
            let mut all = std::mem::take(&mut rec.buf);
            rec.inner.read_to_end(&mut all)?;
            decode_external(x, source, &all, output, ctx, on_out)
        }
        Err(e) => {
            let _ = std::fs::remove_file(output);
            Err(e)
        }
    }
}

fn decode_external(x: &External, source: Option<&Path>, delta: &[u8], output: &Path, ctx: &Ctx, on_out: &mut dyn FnMut(u64)) -> Result<String> {
    let tmp = output.with_extension("delta.tmp");
    std::fs::write(&tmp, delta)?;
    let mut cmd = Command::new(&x.path);
    cmd.arg("-d").arg("-c").arg("-f");
    if supports_no_armor(&x.version) {
        cmd.arg("-a");
    }
    cmd.arg("-B").arg((1u64 << 30).to_string());
    if let Some(s) = source {
        cmd.arg("-s").arg(s);
    }
    cmd.arg(&tmp).stdin(Stdio::null()).stdout(Stdio::from(File::create(output)?)).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output();
    let _ = std::fs::remove_file(&tmp);
    let out = out.map_err(|e| Error::msg(format!("Nie można uruchomić xdelta3: {e}")))?;
    ctx.check()?;
    if !out.status.success() {
        let _ = std::fs::remove_file(output);
        let err = String::from_utf8_lossy(&out.stderr);
        let last: Vec<&str> = err.lines().rev().take(4).collect();
        return Err(Error::msg(format!("xdelta3 zakończył się błędem: {}", last.into_iter().rev().collect::<Vec<_>>().join(" | "))));
    }
    let mut f = File::open(output)?;
    let h = crate::checksum::hash_reader(&mut f, &[crate::checksum::Algo::Sha256], ctx, &mut |n| on_out(n))?;
    Ok(h.get("sha256").cloned().unwrap_or_default())
}
