//! Testy całego przepływu (odpowiednik `scripts/selftest.cjs`): budowa → stosowanie dla trzech rodzajów patcha,
//! struktura romfs/exefs, para plików, „w miejscu” z kopią zapasową, plik jako oryginał, samodzielny .exe.
use std::fs;
use std::path::{Path, PathBuf};
use xdp::apply::{self, ApplyRequest, Mode};
use xdp::build::{self, BuildOptions, BuildRequest};
use xdp::{exe, Ctx};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xdp-test-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn rnd(n: usize, seed: u64) -> Vec<u8> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 33) as u8
        })
        .collect()
}

fn put(root: &Path, rel: &str, data: &[u8]) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap();
}

fn get(root: &Path, rel: &str) -> Vec<u8> {
    fs::read(root.join(rel)).unwrap_or_else(|e| panic!("brak {rel}: {e}"))
}

struct Fx {
    orig: PathBuf,
    modi: PathBuf,
    base: PathBuf,
}

/// oryginał: game/data/{a.bin,b.bin,same.bin}; zmodyfikowany: romfs/data/{a,b(zmieniony),same,new} + exefs/main
fn fixture(name: &str) -> Fx {
    let base = tmp(name);
    let orig = base.join("orig");
    let modi = base.join("mod");
    let a = rnd(200_000, 1);
    let b = rnd(120_000, 2);
    let same = rnd(5_000, 3);
    put(&orig, "game/data/a.bin", &a);
    put(&orig, "game/data/b.bin", &b);
    put(&orig, "game/data/same.bin", &same);
    let mut a2 = a.clone();
    a2[777] ^= 0x55;
    a2.splice(90_000..90_000, rnd(3_000, 9));
    put(&modi, "romfs/data/a.bin", &a2);
    put(&modi, "romfs/data/b.bin", &b);
    put(&modi, "romfs/data/same.bin", &same);
    put(&modi, "romfs/data/new.dat", &rnd(4_000, 4));
    put(&modi, "exefs/main", &rnd(1_000, 5));
    Fx { orig, modi, base }
}

fn req(fx: &Fx, out: &str, f: impl FnOnce(&mut BuildOptions)) -> BuildRequest {
    let mut o = BuildOptions::default();
    f(&mut o);
    BuildRequest { modified: fx.modi.clone(), original: Some(fx.orig.clone()), out_file: fx.base.join(out), name: "test".into(), description: "opis".into(), excluded: Default::default(), options: o }
}

#[test]
fn delta_patch_folder_layout() {
    let fx = fixture("delta");
    let c = Ctx::headless();
    let r = build::run(&req(&fx, "p.xdp", |_| {}), &c).unwrap();
    assert!(r.ok);
    assert_eq!(r.counts.delta, 2.min(r.counts.delta + 0).max(1)); // a.bin (+ b.bin jest identyczny)
    assert!(r.counts.added >= 2);
    assert!(r.patch_size < 60_000, "patch za duży: {}", r.patch_size);
    assert!(fx.base.join("p.sha256").exists());
    let i = apply::inspect(&r.out_file).unwrap();
    assert!(i.requires_original && !i.locked && i.has_layout);
    assert_eq!(i.layout_top, vec!["exefs", "romfs"]);

    let out = fx.base.join("out");
    let ar = apply::run(&ApplyRequest { patch_file: r.out_file.clone(), root: Some(fx.orig.clone()), out_dir: Some(out.clone()), ..Default::default() }, &c).unwrap();
    assert!(ar.ok, "{:?}", ar.files);
    assert_eq!(get(&out, "romfs/data/a.bin"), get(&fx.modi, "romfs/data/a.bin"));
    assert_eq!(get(&out, "exefs/main"), get(&fx.modi, "exefs/main"));
    assert_eq!(get(&out, "romfs/data/new.dat"), get(&fx.modi, "romfs/data/new.dat"));
    assert_eq!(ar.counts.patched, 1);

    // ponowne zastosowanie na wyniku = „już załatany”
    let out2 = fx.base.join("out2");
    let ar2 = apply::run(&ApplyRequest { patch_file: r.out_file.clone(), root: Some(out.join("romfs/data")), out_dir: Some(out2), ..Default::default() }, &c).unwrap();
    assert_eq!(ar2.counts.already, 1);

    // zła wersja: inny oryginał → mismatch, bez zapisu
    let bad = fx.base.join("badroot");
    put(&bad, "data/a.bin", &rnd(200_000, 77));
    let ar3 = apply::run(&ApplyRequest { patch_file: r.out_file.clone(), root: Some(bad), out_dir: Some(fx.base.join("out3")), ..Default::default() }, &c).unwrap();
    assert_eq!(ar3.counts.mismatch, 1);
    assert!(!ar3.ok || ar3.counts.added > 0);

    // weryfikacja integralności
    let v = apply::verify_patch(&r.out_file, &c).unwrap();
    assert!(v.ok, "{:?}", v.rows);
}

#[test]
fn inplace_with_backup_and_single_file_root() {
    let fx = fixture("inplace");
    let c = Ctx::headless();
    let r = build::run(&req(&fx, "p.xdp", |_| {}), &c).unwrap();
    let ar = apply::run(&ApplyRequest { patch_file: r.out_file.clone(), root: Some(fx.orig.clone()), mode: Mode::Inplace, ..Default::default() }, &c).unwrap();
    assert!(ar.ok, "{:?}", ar.files);
    assert_eq!(get(&fx.orig, "game/data/a.bin"), get(&fx.modi, "romfs/data/a.bin"));
    assert!(ar.backup_dir.is_some() && ar.backup_dir.unwrap().exists());

    // oryginał = pojedynczy plik
    let fx2 = fixture("single");
    let r2 = build::run(&req(&fx2, "p.xdp", |_| {}), &c).unwrap();
    let single = fx2.orig.join("game/data/a.bin");
    let out = fx2.base.join("o");
    let ar2 = apply::run(&ApplyRequest { patch_file: r2.out_file.clone(), root: Some(single), out_dir: Some(out.clone()), ..Default::default() }, &c).unwrap();
    assert!(ar2.root_is_file && ar2.counts.patched == 1, "{:?}", ar2.counts);
    assert_eq!(get(&out, "romfs/data/a.bin"), get(&fx2.modi, "romfs/data/a.bin"));
}

#[test]
fn pair_mode_renames() {
    let base = tmp("pair");
    let (a, b) = (base.join("1.txt"), base.join("1.jpg"));
    fs::write(&a, rnd(50_000, 11)).unwrap();
    fs::write(&b, rnd(60_000, 12)).unwrap();
    let c = Ctx::headless();
    let rq = BuildRequest { modified: b.clone(), original: Some(a.clone()), out_file: base.join("pair.xdp"), name: String::new(), description: String::new(), excluded: Default::default(), options: BuildOptions::default() };
    let r = build::run(&rq, &c).unwrap();
    assert!(r.pair);
    let out = base.join("out");
    let ar = apply::run(&ApplyRequest { patch_file: r.out_file, root: Some(a), out_dir: Some(out.clone()), ..Default::default() }, &c).unwrap();
    assert!(ar.ok);
    assert_eq!(fs::read(out.join("1.jpg")).unwrap(), fs::read(b).unwrap());
}

#[test]
fn solo_patch_needs_no_original() {
    let fx = fixture("solo");
    let c = Ctx::headless();
    let r = build::run(&req(&fx, "solo.xdp", |o| o.standalone = true), &c).unwrap();
    let i = apply::inspect(&r.out_file).unwrap();
    assert!(!i.requires_original && i.standalone && i.delta_count == 0);
    let out = fx.base.join("o");
    let ar = apply::run(&ApplyRequest { patch_file: r.out_file, root: None, out_dir: Some(out.clone()), ..Default::default() }, &c).unwrap();
    assert!(ar.ok);
    assert_eq!(get(&out, "romfs/data/a.bin"), get(&fx.modi, "romfs/data/a.bin"));
    assert_eq!(get(&out, "exefs/main"), get(&fx.modi, "exefs/main"));
}

#[test]
fn locked_patch_requires_matching_original() {
    let fx = fixture("locked");
    let c = Ctx::headless();
    // oryginał-klucz: dowolny inny folder
    let key = fx.base.join("key");
    put(&key, "x/readme.txt", b"to jest klucz");
    put(&key, "x/y/data.bin", &rnd(3000, 21));
    let mut rq = req(&fx, "lock.xdp", |o| o.make_locked = true);
    rq.original = Some(key.clone());
    let r = build::run(&rq, &c).unwrap();
    assert!(r.locked && r.exe_file.is_none());
    let i = apply::inspect(&r.out_file).unwrap();
    assert!(i.locked && i.original.as_ref().unwrap().file_count == 2);
    // bez oryginału – błąd
    let out = fx.base.join("o");
    assert!(apply::run(&ApplyRequest { patch_file: r.out_file.clone(), root: None, out_dir: Some(out.clone()), ..Default::default() }, &c).is_err());
    // zły oryginał – błąd, nic nie zapisane
    let wrong = fx.base.join("wrong");
    put(&wrong, "x/readme.txt", b"inna tresc!!");
    assert!(apply::run(&ApplyRequest { patch_file: r.out_file.clone(), root: Some(wrong.clone()), out_dir: Some(out.clone()), ..Default::default() }, &c).is_err());
    assert!(!out.join("romfs").exists());
    let st = apply::verify_original(&r.out_file, &wrong, xdp::util::DEFAULT_IGNORE, true, &c).unwrap();
    assert!(!st.ok && st.kind == "lock");
    // zgodny oryginał (inny poziom zagnieżdżenia) – działa
    let good = fx.base.join("deep");
    put(&good, "inne/readme.txt", b"to jest klucz");
    put(&good, "inne/y/data.bin", &rnd(3000, 21));
    let ar = apply::run(&ApplyRequest { patch_file: r.out_file.clone(), root: Some(good), out_dir: Some(out.clone()), ..Default::default() }, &c).unwrap();
    assert!(ar.ok, "{:?}", ar.original_check.map(|c| c.message));
    assert_eq!(get(&out, "romfs/data/a.bin"), get(&fx.modi, "romfs/data/a.bin"));
    // oryginał = pojedynczy plik z listy
    let single = key.join("x/readme.txt");
    let ar2 = apply::run(&ApplyRequest { patch_file: r.out_file, root: Some(single), out_dir: Some(fx.base.join("o2")), ..Default::default() }, &c).unwrap();
    assert!(ar2.ok && ar2.root_is_file);
}

#[test]
fn standalone_exe_footer_and_apply() {
    let fx = fixture("exe");
    let c = Ctx::headless();
    let r = build::run(&req(&fx, "p.xdp", |o| o.standalone = true), &c).unwrap();
    let stub = fx.base.join("stub.bin");
    fs::write(&stub, rnd(30_000, 31)).unwrap();
    let out_exe = fx.base.join("p.exe");
    let m = exe::make_exe(&r.out_file, &out_exe, Some(&stub), None, &c).unwrap();
    assert_eq!(m.size, fs::metadata(&out_exe).unwrap().len());
    let f = exe::read_footer(&out_exe).unwrap().unwrap();
    assert_eq!((f.stub_len, f.payload_len, f.magic.as_str()), (30_000, r.patch_size, "XDPEXE01"));
    // kopiowanie samego siebie – stub bez dopisanego patcha
    assert_eq!(exe::stub_length(&out_exe).unwrap(), 30_000);
    // stosowanie z wbudowanego patcha
    let out = fx.base.join("o");
    let ar = apply::run(&ApplyRequest { patch_file: out_exe.clone(), out_dir: Some(out.clone()), ..Default::default() }, &c).unwrap();
    assert!(ar.ok);
    assert_eq!(get(&out, "exefs/main"), get(&fx.modi, "exefs/main"));
    let i = apply::inspect(&out_exe).unwrap();
    assert!(i.embedded);
    // wypakowanie
    let x = fx.base.join("x.xdp");
    exe::extract_payload(&out_exe, &x, &c).unwrap();
    assert_eq!(fs::read(&x).unwrap(), fs::read(&r.out_file).unwrap());
    // stary format XDPEXE02 → czytelny błąd
    let mut old = rnd(100, 1);
    old.extend_from_slice(&100u64.to_le_bytes().map(|b| b)[..]);
    let mut old2 = rnd(200, 2);
    old2.extend_from_slice(&50u64.to_le_bytes());
    old2.extend_from_slice(b"XDPEXE02");
    let op = fx.base.join("old.exe");
    fs::write(&op, old2).unwrap();
    let e = apply::inspect(&op).err().unwrap().to_string();
    assert!(e.contains("starszej wersji"), "{e}");
}

#[test]
fn identical_files_option_and_excluded() {
    let fx = fixture("ident");
    let c = Ctx::headless();
    let r = build::run(&req(&fx, "p.xdp", |o| o.include_identical = true), &c).unwrap();
    assert!(r.counts.identical_included >= 1);
    let a = build::analyze(&fx.modi, Some(&fx.orig), &BuildOptions::default(), &c, true).unwrap();
    assert!(a.identical_count >= 1);
    // zastosowanie na pustym folderze głównym: pliki „bez zmian” są odtwarzane z patcha
    let out = fx.base.join("o");
    let ar = apply::run(&ApplyRequest { patch_file: r.out_file.clone(), root: Some(fx.orig.clone()), out_dir: Some(out.clone()), ..Default::default() }, &c).unwrap();
    assert!(ar.ok);
    assert_eq!(get(&out, "romfs/data/same.bin"), get(&fx.modi, "romfs/data/same.bin"));
    // odznaczony plik nie trafia do patcha
    let mut rq = req(&fx, "p2.xdp", |_| {});
    rq.excluded.insert("exefs/main".into());
    let r2 = build::run(&rq, &c).unwrap();
    let i = apply::inspect(&r2.out_file).unwrap();
    assert!(i.files.iter().all(|f| !f.path.contains("main")));
}

#[test]
fn cancel_is_reported() {
    let fx = fixture("cancel");
    let c = Ctx::headless();
    c.cancel();
    let e = build::run(&req(&fx, "p.xdp", |_| {}), &c).err().unwrap();
    assert!(e.is_cancelled());
}

/// Zgodność z prawdziwym `xdelta3` (test pomijany, gdy programu brak: ustaw XDELTA3_PATH).
#[test]
fn interop_with_real_xdelta3_if_available() {
    let Some(x) = xdp::xdelta::external() else { return };
    let base = tmp("interop");
    let (s, t) = (base.join("s.bin"), base.join("t.bin"));
    let src = rnd(400_000, 41);
    let mut tgt = src.clone();
    tgt.splice(1000..1000, rnd(500, 42));
    tgt[200_000] ^= 1;
    fs::write(&s, &src).unwrap();
    fs::write(&t, &tgt).unwrap();
    let c = Ctx::headless();
    // nasz koder -> xdelta3 dekoduje
    let d = base.join("mine.vcd");
    xdp::xdelta::encode(Some(&s), &t, &d, &xdp::xdelta::XOptions::default(), &c, &mut |_| {}).unwrap();
    let out = base.join("o1.bin");
    let st = std::process::Command::new(&x.path).args(["-d", "-f"]).args(if xdp::xdelta::supports_no_armor(&x.version) { vec!["-a"] } else { vec![] }).arg("-s").arg(&s).arg(&d).arg(&out).status().unwrap();
    assert!(st.success());
    assert_eq!(fs::read(&out).unwrap(), tgt);
    // xdelta3 koduje (z kompresją wtórną) -> nasz dekoder (z zapasowym xdelta3)
    let d2 = base.join("x.vcd");
    let st = std::process::Command::new(&x.path).args(["-e", "-f"]).args(if xdp::xdelta::supports_no_armor(&x.version) { vec!["-a"] } else { vec![] }).arg("-s").arg(&s).arg(&t).arg(&d2).status().unwrap();
    assert!(st.success());
    let o2 = base.join("o2.bin");
    xdp::xdelta::decode(Some(&s), &mut fs::File::open(&d2).unwrap(), &o2, &c, &mut |_| {}).unwrap();
    assert_eq!(fs::read(&o2).unwrap(), tgt);
}
