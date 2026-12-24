//! Skrypt budowania (Rust). Robi dwie rzeczy i **nigdy nie przerywa kompilacji z powodu braku ikony**:
//!
//! 1. Kopiuje ikonę okna (PNG 128×128) do `OUT_DIR/icon-128.png`, skąd wczytuje ją `src/ui/mod.rs`
//!    (`include_bytes!(concat!(env!("OUT_DIR"), "/icon-128.png"))`). Szukane w kolejności:
//!    `rust/assets/icon-128.png` → `../build/icon-128.png` → `../build/icon.png`.
//!    Gdy nie ma żadnego pliku, powstaje plik pusty – program działa wtedy po prostu bez ikony okna.
//! 2. Na Windows osadza w plikach .exe ikonę (`rust/assets/icon.ico` → `../lite/icon.ico`) i informacje
//!    o wersji (szablon `app.rc`; wersja z `Cargo.toml`). Gdy brak `.ico`, osadzane są same informacje o wersji.
//!
//! Dawny błąd „couldn't read `../../../build/icon-128.png`” (brak pliku poza repozytorium) jest tym samym wykluczony.
use std::fs;
use std::path::{Path, PathBuf};

fn first_existing(cands: &[&str]) -> Option<PathBuf> {
    cands.iter().map(PathBuf::from).find(|p| p.is_file())
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=app.rc");
    for p in ["assets/icon-128.png", "assets/icon.ico", "../build/icon-128.png", "../build/icon.png", "../lite/icon.ico"] {
        println!("cargo:rerun-if-changed={p}");
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));

    // --- 1. ikona okna (PNG) ---
    let png_dst = out.join("icon-128.png");
    match first_existing(&["assets/icon-128.png", "../build/icon-128.png", "../build/icon.png"]) {
        Some(src) => {
            if fs::copy(&src, &png_dst).is_err() {
                let _ = fs::write(&png_dst, b"");
            }
        }
        None => {
            println!("cargo:warning=brak ikony okna (rust/assets/icon-128.png) - program zostanie zbudowany bez ikony okna");
            let _ = fs::write(&png_dst, b"");
        }
    }

    // --- 2. zasoby Windows (ikona .exe + wersja) ---
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let ico_line = match first_existing(&["assets/icon.ico", "../lite/icon.ico"]) {
            Some(ico) => {
                let abs = fs::canonicalize(&ico).unwrap_or(ico);
                let s = abs.to_string_lossy().replace("\\\\?\\", "").replace('\\', "/");
                format!("1 ICON \"{s}\"")
            }
            None => {
                println!("cargo:warning=brak rust/assets/icon.ico - plik .exe bedzie bez ikony");
                String::new()
            }
        };
        let tpl = fs::read_to_string("app.rc").unwrap_or_default();
        let ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "1.0.0".into());
        let parts: Vec<&str> = ver.split('.').collect();
        let num = |i: usize| parts.get(i).and_then(|x| x.parse::<u32>().ok()).unwrap_or(0);
        let rc = tpl
            .replace("@ICON_LINE@", &ico_line)
            .replace("@VER_COMMA@", &format!("{},{},{},0", num(0), num(1), num(2)))
            .replace("@VER_DOT@", &ver);
        let rc_path: &Path = &out.join("app_gen.rc");
        if fs::write(rc_path, rc).is_ok() {
            // błąd osadzania zasobów nie powinien blokować budowy programu
            let _ = embed_resource::compile(rc_path, embed_resource::NONE);
        }
    }
}
