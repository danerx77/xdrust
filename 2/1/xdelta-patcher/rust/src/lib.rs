//! XDelta Folder Patcher – rdzeń w Rust (wersje Pełna, Lite i Mini używają tego samego kodu).
//!
//! Odpowiedniki dawnych modułów: `electron/core/*.cjs` (Node) i `Engine` z `lite/XdpLite.cs` (C#).
//! Format patcha `.xdp` (ZIP + manifest.json v1–v5) i stopki `.exe` (`XDPEXE01`/`XDPEXE03`) są ze sobą zgodne.

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const APP_NAME: &str = "XDelta Folder Patcher";

pub mod apply;
pub mod build;
pub mod checksum;
pub mod ctx;
pub mod error;
pub mod exe;
pub mod lock;
pub mod matcher;
pub mod patchfile;
pub mod settings;
pub mod util;
pub mod vcdiff;
pub mod xdelta;

#[cfg(feature = "gui")]
pub mod ui;

pub use ctx::{Ctx, Level, LogEntry, Progress};
pub use error::{Error, Result};
