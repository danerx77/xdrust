//! Pomocnik testów zgodności z xdelta3: `vcd enc <src> <tgt> <out>` / `vcd dec <src> <delta> <out>`.
use std::path::Path;
use xdp::{xdelta, Ctx};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let c = Ctx::headless();
    match a[1].as_str() {
        "enc" => {
            xdelta::encode(Some(Path::new(&a[2])), Path::new(&a[3]), Path::new(&a[4]), &xdelta::XOptions::default(), &c, &mut |_| {}).unwrap();
        }
        _ => {
            let mut f = std::fs::File::open(&a[3]).unwrap();
            let h = xdelta::decode(Some(Path::new(&a[2])), &mut f, Path::new(&a[4]), &c, &mut |_| {}).unwrap();
            println!("{h}");
        }
    }
}
