// Wersja Full – patrz AGENTS.md (§1) i rust/src/ui/mod.rs.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> Result<(), Box<dyn std::error::Error>> {
    xdp::ui::run(xdp::ui::Variant::Full)?;
    Ok(())
}
