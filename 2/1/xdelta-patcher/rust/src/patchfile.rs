//! Format pliku patcha `.xdp` – ZIP (manifest.json + d/*.xdelta + a/*.bin), odpowiednik `patchfile.cjs`.
//! Wersje: 1 bez nowych funkcji, 2 `rootFolder`/`identical`, 3 `outPath`, 4 sumy dodatkowe, 5 `lock` (opis oryginału).
use crate::checksum::Hashes;
use crate::ctx::Ctx;
use crate::error::{Error, Result};
use crate::exe;
use crate::lock::{self, Lock};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const FORMAT: &str = "xdelta-folder-patch";
pub const VERSION: u32 = 5;
pub const BASE_VERSION: u32 = 4;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ManifestOptions {
    #[serde(default)]
    pub level: u32,
    #[serde(default)]
    pub secondary: String,
    #[serde(default)]
    pub checksum: bool,
    #[serde(default, rename = "srcWindowMB")]
    pub src_window_mb: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChecksumsInfo {
    #[serde(default)]
    pub algorithms: Vec<String>,
    #[serde(default)]
    pub entry_hashes: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    #[serde(default)]
    pub id: u32,
    /// ścieżka ORYGINAŁU – tylko do znalezienia źródła
    pub path: String,
    /// (v3) ścieżka w folderze ZMODYFIKOWANYM
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out_path: Option<String>,
    /// "delta" | "add"
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub identical: bool,
    pub entry: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_hashes: Option<Hashes>,
    #[serde(default)]
    pub target_size: u64,
    #[serde(default)]
    pub target_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_hashes: Option<Hashes>,
    #[serde(default)]
    pub patch_size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_sha256: Option<String>,
}

impl FileEntry {
    pub fn is_delta(&self) -> bool {
        self.kind == "delta"
    }
    /// Znormalizowana `outPath` (struktura folderu zmodyfikowanego) albo pusty napis.
    pub fn layout(&self) -> String {
        let raw = self.out_path.clone().unwrap_or_default();
        let parts: Vec<&str> = raw.split(['/', '\\']).filter(|x| !x.is_empty() && *x != ".").collect();
        if parts.is_empty() || parts.iter().any(|x| *x == ".." || x.contains(':')) {
            return String::new();
        }
        parts.join("/")
    }
    pub fn want_source(&self) -> Hashes {
        let mut h = self.source_hashes.clone().unwrap_or_default();
        if let Some(s) = &self.source_sha256 {
            h.insert("sha256".into(), s.clone());
        }
        h
    }
    pub fn want_target(&self) -> Hashes {
        let mut h = self.target_hashes.clone().unwrap_or_default();
        h.insert("sha256".into(), self.target_sha256.clone());
        h
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub created_with: String,
    #[serde(default)]
    pub xdelta: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_folder: Option<String>,
    #[serde(default)]
    pub options: ManifestOptions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checksums: Option<ChecksumsInfo>,
    #[serde(default)]
    pub pair: bool,
    #[serde(default)]
    pub standalone: bool,
    #[serde(default)]
    pub requires_original: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock: Option<Lock>,
    #[serde(default)]
    pub files: Vec<FileEntry>,
}

/// Element do zapisania w ZIP: plik na dysku → wpis.
pub struct Item {
    pub file: PathBuf,
    pub entry: String,
    pub compress: bool,
}

pub fn write_patch(out_file: &Path, manifest: &Manifest, items: &[Item], ctx: &Ctx, on_bytes: &mut dyn FnMut(u64)) -> Result<()> {
    let tmp = PathBuf::from(format!("{}.tmp", out_file.display()));
    let r = (|| -> Result<()> {
        let f = BufWriter::with_capacity(4 << 20, File::create(&tmp)?);
        let mut zip = ZipWriter::new(f);
        let json = serde_json::to_vec_pretty(manifest)?;
        zip.start_file("manifest.json", SimpleFileOptions::default().compression_method(CompressionMethod::Deflated))?;
        zip.write_all(&json)?;
        let mut buf = vec![0u8; 1 << 20];
        for it in items {
            ctx.check()?;
            let size = std::fs::metadata(&it.file)?.len();
            let method = if it.compress { CompressionMethod::Deflated } else { CompressionMethod::Stored };
            let mut opt = SimpleFileOptions::default().compression_method(method);
            if size >= 0xF000_0000 {
                opt = opt.large_file(true);
            }
            zip.start_file(it.entry.as_str(), opt)?;
            let mut src = File::open(&it.file)?;
            loop {
                ctx.check()?;
                let n = src.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                zip.write_all(&buf[..n])?;
                on_bytes(n as u64);
            }
        }
        let mut f = zip.finish()?;
        f.flush()?;
        Ok(())
    })();
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if std::fs::rename(&tmp, out_file).is_err() {
        let _ = std::fs::remove_file(out_file);
        std::fs::rename(&tmp, out_file)?;
    }
    Ok(())
}

/// Czytnik „okna” w pliku – ZIP leży w środku `.exe` (stub + patch + stopka).
pub struct SubFile {
    f: File,
    start: u64,
    len: u64,
    pos: u64,
}

impl SubFile {
    pub fn new(path: &Path, start: u64, len: u64) -> Result<Self> {
        Ok(SubFile { f: File::open(path)?, start, len, pos: 0 })
    }
}

impl Read for SubFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.len {
            return Ok(0);
        }
        let n = (buf.len() as u64).min(self.len - self.pos) as usize;
        self.f.seek(SeekFrom::Start(self.start + self.pos))?;
        let got = self.f.read(&mut buf[..n])?;
        self.pos += got as u64;
        Ok(got)
    }
}

impl Seek for SubFile {
    fn seek(&mut self, p: SeekFrom) -> std::io::Result<u64> {
        let np: i128 = match p {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(d) => self.len as i128 + d as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
        };
        if np < 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "seek przed początkiem"));
        }
        self.pos = np as u64;
        Ok(self.pos)
    }
}

pub struct OpenPatch {
    pub manifest: Manifest,
    /// patch czytany z `.exe` (samodzielny patcher)
    pub embedded: bool,
    pub lock: Option<Lock>,
    pub file: PathBuf,
    zip: ZipArchive<SubFile>,
}

impl OpenPatch {
    /// Wywołuje `f` ze strumieniem (zdekompresowanej) zawartości wpisu.
    pub fn with_entry<T>(&mut self, name: &str, f: impl FnOnce(&mut dyn Read) -> Result<T>) -> Result<T> {
        let mut e = self.zip.by_name(name).map_err(|_| Error::msg(format!("Brak wpisu \"{name}\" w patchu (uszkodzony plik?)")))?;
        f(&mut e)
    }
    /// (CRC-32 z nagłówka ZIP, rozmiar po rozpakowaniu)
    pub fn entry_info(&mut self, name: &str) -> Option<(u32, u64)> {
        self.zip.by_name(name).ok().map(|e| (e.crc32(), e.size()))
    }
}

pub fn open_patch(file: &Path) -> Result<OpenPatch> {
    let mut footer = None;
    let mut lock = None;
    if exe::looks_executable(file) {
        let f = exe::read_footer(file).ok().flatten();
        exe::assert_supported(&f, file)?;
        if let Some(ft) = f {
            if ft.kind == exe::Kind::Patch {
                if ft.locked {
                    lock = exe::read_lock(file)?;
                }
                footer = Some(ft);
            }
        }
    }
    let (start, len) = match &footer {
        Some(f) => (f.stub_len, f.payload_len),
        None => (0, std::fs::metadata(file).map_err(|_| Error::msg(format!("Nie można otworzyć patcha: {}", file.display())))?.len()),
    };
    let sub = SubFile::new(file, start, len)?;
    let mut zip = ZipArchive::new(sub).map_err(|e| Error::msg(format!("Nie można otworzyć patcha (to nie jest poprawny plik .xdp): {e}")))?;
    let manifest: Manifest = {
        let mut e = zip.by_name("manifest.json").map_err(|_| Error::msg("Brak manifest.json w patchu – to nie jest patch XDelta Folder Patcher."))?;
        let mut s = String::new();
        e.read_to_string(&mut s).map_err(|e| Error::msg(format!("Uszkodzony manifest patcha: {e}")))?;
        serde_json::from_str(&s).map_err(|e| Error::msg(format!("Uszkodzony manifest patcha: {e}")))?
    };
    if manifest.format != FORMAT {
        return Err(Error::msg("To nie jest patch w formacie XDelta Folder Patcher."));
    }
    if manifest.version > VERSION {
        return Err(Error::msg(format!("Patch utworzono nowszą wersją programu (format v{}). Zaktualizuj program.", manifest.version)));
    }
    if lock.is_none() {
        if let Some(l) = &manifest.lock {
            lock = Some(lock::normalize(l.clone()).map_err(|e| Error::msg(format!("Uszkodzony opis oryginału w patchu: {e}")))?);
        }
    }
    Ok(OpenPatch { manifest, embedded: footer.is_some(), lock, file: file.to_path_buf(), zip })
}
