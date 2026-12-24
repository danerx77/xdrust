//! Interfejs graficzny (egui/eframe) – jedna implementacja dla trzech wersji programu:
//!  * **Pełna** (`xdp-full`): zakładki „Zastosuj patch”, „Buduj patch”, „Sumy kontrolne”, podgląd dopasowania, filtry;
//!  * **Lite** (`xdp-lite`): stosuje i buduje patche (bez podglądu dopasowania i zakładki sum), motyw jasny/ciemny;
//!  * **Mini** (`xdp-mini`): tylko stosuje patche; krótkie napisy (bez opisów i podpowiedzi).
use crate::ctx::{Ctx, Level, LogEntry, Progress};
use crate::settings::{self, Settings};
use eframe::egui::{self, Color32, RichText};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

mod apply_tab;
mod build_tab;
mod checksum_tab;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Full,
    Lite,
    Mini,
}

impl Variant {
    pub fn title(self) -> &'static str {
        match self {
            Variant::Full => "XDelta Folder Patcher",
            Variant::Lite => "XDelta Patcher Lite",
            Variant::Mini => "XDelta Patcher Mini",
        }
    }
    pub fn can_build(self) -> bool {
        self != Variant::Mini
    }
    pub fn is_mini(self) -> bool {
        self == Variant::Mini
    }
    pub fn is_full(self) -> bool {
        self == Variant::Full
    }
}

/// Zadanie w tle (jedno naraz) + wspólny postęp i dziennik.
#[derive(Default)]
pub struct JobShared {
    pub running: bool,
    pub label: String,
    pub progress: Progress,
    pub log: Vec<LogEntry>,
}

#[derive(Clone)]
pub struct Job {
    pub shared: Arc<Mutex<JobShared>>,
    ctx: Arc<Mutex<Option<Ctx>>>,
    repaint: egui::Context,
}

impl Job {
    fn new(repaint: egui::Context) -> Self {
        Job { shared: Arc::new(Mutex::new(JobShared::default())), ctx: Arc::new(Mutex::new(None)), repaint }
    }
    pub fn running(&self) -> bool {
        self.shared.lock().unwrap().running
    }
    pub fn cancel(&self) {
        if let Some(c) = self.ctx.lock().unwrap().as_ref() {
            c.cancel();
        }
    }
    pub fn reset(&self) {
        let mut s = self.shared.lock().unwrap();
        s.log.clear();
        s.progress = Progress::default();
    }
    pub fn log(&self, level: Level, msg: impl Into<String>) {
        self.shared.lock().unwrap().log.push(LogEntry { level, message: msg.into(), time: chrono::Local::now() });
    }
    /// Uruchamia `f` w osobnym wątku; wynik trafia przez `tx`.
    pub fn start<M: Send + 'static>(&self, label: &str, tx: Sender<M>, f: impl FnOnce(&Ctx) -> M + Send + 'static) -> bool {
        {
            let mut s = self.shared.lock().unwrap();
            if s.running {
                return false;
            }
            s.running = true;
            s.label = label.to_string();
            s.progress = Progress { label: label.to_string(), ..Default::default() };
        }
        let sh1 = self.shared.clone();
        let sh2 = self.shared.clone();
        let rp1 = self.repaint.clone();
        let rp2 = self.repaint.clone();
        let ctx = Ctx::with(
            Some(Box::new(move |p| {
                sh1.lock().unwrap().progress = p.clone();
                rp1.request_repaint();
            })),
            Some(Box::new(move |e| {
                sh2.lock().unwrap().log.push(e.clone());
                rp2.request_repaint();
            })),
        );
        *self.ctx.lock().unwrap() = Some(ctx.clone());
        let shared = self.shared.clone();
        let repaint = self.repaint.clone();
        std::thread::spawn(move || {
            let m = f(&ctx);
            shared.lock().unwrap().running = false;
            let _ = tx.send(m);
            repaint.request_repaint();
        });
        true
    }
}

pub struct Embedded {
    pub path: PathBuf,
}

pub struct Shared {
    pub variant: Variant,
    pub job: Job,
    pub settings: Settings,
    pub embedded: Option<Embedded>,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Tab {
    Apply,
    Build,
    Checksums,
}

pub struct App {
    sh: Shared,
    tab: Tab,
    apply: apply_tab::ApplyTab,
    build: build_tab::BuildTab,
    sums: checksum_tab::ChecksumTab,
    dark: bool,
    show_log: bool,
    title_set: String,
}

// ------------------------------------------------------------ pomocnicze

pub const ACCENT: Color32 = Color32::from_rgb(59, 130, 246);
pub const OK: Color32 = Color32::from_rgb(34, 160, 90);
pub const WARN: Color32 = Color32::from_rgb(214, 150, 20);
pub const ERR: Color32 = Color32::from_rgb(215, 60, 60);

pub fn card(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if !title.is_empty() {
            ui.label(RichText::new(title).strong().size(15.0));
            ui.add_space(4.0);
        }
        add(ui);
    });
    ui.add_space(6.0);
}

pub fn hint(ui: &mut egui::Ui, s: &str) {
    ui.label(RichText::new(s).small().weak());
}

pub fn nearest_dir(text: &str) -> Option<PathBuf> {
    let mut p = PathBuf::from(text.trim());
    if text.trim().is_empty() {
        return None;
    }
    loop {
        if p.is_dir() {
            return Some(p);
        }
        if !p.pop() {
            return None;
        }
    }
}

pub fn pick_folder(title: &str, start: &str) -> Option<String> {
    let mut d = rfd::FileDialog::new().set_title(title);
    if let Some(s) = nearest_dir(start) {
        d = d.set_directory(s);
    }
    d.pick_folder().map(|p| p.to_string_lossy().to_string())
}

pub fn pick_file(title: &str, start: &str, filters: &[(&str, &[&str])]) -> Option<String> {
    let mut d = rfd::FileDialog::new().set_title(title);
    for (n, e) in filters {
        d = d.add_filter(*n, e);
    }
    let sp = PathBuf::from(start.trim());
    if let Some(s) = if sp.is_file() { sp.parent().map(|p| p.to_path_buf()) } else { nearest_dir(start) } {
        d = d.set_directory(s);
    }
    d.pick_file().map(|p| p.to_string_lossy().to_string())
}

pub fn save_file(title: &str, start_dir: &str, name: &str, filters: &[(&str, &[&str])]) -> Option<String> {
    let mut d = rfd::FileDialog::new().set_title(title).set_file_name(name);
    for (n, e) in filters {
        d = d.add_filter(*n, e);
    }
    if let Some(s) = nearest_dir(start_dir) {
        d = d.set_directory(s);
    }
    d.save_file().map(|p| p.to_string_lossy().to_string())
}

pub fn open_in_shell(p: &Path) {
    let target = if p.is_file() { p.parent().unwrap_or(p).to_path_buf() } else { p.to_path_buf() };
    let (cmd, arg) = if cfg!(windows) {
        ("explorer", target)
    } else if cfg!(target_os = "macos") {
        ("open", target)
    } else {
        ("xdg-open", target)
    };
    let _ = std::process::Command::new(cmd).arg(arg).spawn();
}

pub fn path_edit(ui: &mut egui::Ui, text: &mut String, hint_text: &str, enabled: bool, reserve: f32) -> bool {
    let w = (ui.available_width() - reserve).max(120.0);
    ui.add_enabled(enabled, egui::TextEdit::singleline(text).desired_width(w).hint_text(hint_text)).changed()
}

pub fn level_color(l: Level) -> Color32 {
    match l {
        Level::Info => Color32::GRAY,
        Level::Success => OK,
        Level::Warn => WARN,
        Level::Error => ERR,
    }
}

fn setup_fonts(ctx: &egui::Context) {
    // symbole (✓ ✗ Δ …) – na Windows dołączamy czcionki systemowe jako zapasowe
    let mut fonts = egui::FontDefinitions::default();
    let mut added = vec![];
    for (name, file) in [("segoe-ui", "segoeui.ttf"), ("segoe-sym", "seguisym.ttf")] {
        let p = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into())).join("Fonts").join(file);
        if let Ok(bytes) = std::fs::read(&p) {
            fonts.font_data.insert(name.to_string(), Arc::new(egui::FontData::from_owned(bytes)));
            added.push(name.to_string());
        }
    }
    if !added.is_empty() {
        let fam = fonts.families.entry(egui::FontFamily::Proportional).or_default();
        for a in added {
            fam.push(a);
        }
        ctx.set_fonts(fonts);
    }
}

fn apply_theme(ctx: &egui::Context, dark: bool) {
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.selection.bg_fill = ACCENT;
    v.hyperlink_color = ACCENT;
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
    });
}

fn load_icon() -> Option<egui::IconData> {
    // ikona kopiowana przez build.rs do OUT_DIR (brak pliku PNG nie psuje kompilacji - wtedy bajtów jest 0)
    let bytes: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icon-128.png"));
    if bytes.is_empty() {
        return None;
    }
    eframe::icon_data::from_png_bytes(bytes).ok()
}

/// Uruchamia okno wybranej wersji.
pub fn run(variant: Variant) -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default().with_inner_size([940.0, 780.0]).with_min_inner_size([720.0, 520.0]).with_drag_and_drop(true).with_title(variant.title());
    if let Some(icon) = load_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    let opts = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(
        variant.title(),
        opts,
        Box::new(move |cc| {
            setup_fonts(&cc.egui_ctx);
            Ok(Box::new(App::new(cc, variant)))
        }),
    )
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, variant: Variant) -> Self {
        let settings = settings::load();
        let dark = settings.theme != "light";
        apply_theme(&cc.egui_ctx, dark);
        // tryb „wbudowany”: program ma dopisany patch (samodzielny patcher .exe)
        let embedded = std::env::current_exe().ok().and_then(|p| crate::exe::read_footer(&p).ok().flatten().filter(|f| f.kind == crate::exe::Kind::Patch).map(|_| Embedded { path: p }));
        let job = Job::new(cc.egui_ctx.clone());
        job.log(Level::Info, format!("{} {} – {}", variant.title(), crate::APP_VERSION, crate::xdelta::engine_label()));
        let mut sh = Shared { variant, job, settings, embedded };
        let apply = apply_tab::ApplyTab::new(&mut sh);
        let build = build_tab::BuildTab::new(&sh);
        App { sh, tab: Tab::Apply, apply, build, sums: checksum_tab::ChecksumTab::new(), dark, show_log: true, title_set: String::new() }
    }

    fn route_drop(&mut self, paths: Vec<PathBuf>) {
        match self.tab {
            Tab::Apply => self.apply.on_drop(&mut self.sh, paths),
            Tab::Build => self.build.on_drop(paths),
            Tab::Checksums => self.sums.on_drop(paths),
        }
    }

    fn bottom(&mut self, ui: &mut egui::Ui) {
        let (running, prog, label, count) = {
            let s = self.sh.job.shared.lock().unwrap();
            (s.running, s.progress.clone(), s.label.clone(), s.log.len())
        };
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let frac = prog.overall as f32;
            let mut text = if prog.label.is_empty() { label } else { prog.label.clone() };
            if !prog.file.is_empty() {
                text = format!("{text} · {}", prog.file);
            }
            if prog.file_count > 0 {
                text = format!("{text} ({}/{})", prog.file_index + 1, prog.file_count);
            }
            ui.add(egui::ProgressBar::new(if running || frac > 0.0 { frac } else { 0.0 }).text(text).desired_width((ui.available_width() - 110.0).max(100.0)).animate(running));
            if ui.add_enabled(running, egui::Button::new("Anuluj")).clicked() {
                self.sh.job.cancel();
            }
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.show_log, if self.sh.variant.is_mini() { "Dziennik" } else { "Dziennik zdarzeń" });
            ui.label(RichText::new(format!("{count} wpisów")).small().weak());
            if ui.small_button("Kopiuj").clicked() {
                let text: String = self.sh.job.shared.lock().unwrap().log.iter().map(|e| format!("[{}] {}\n", e.time.format("%H:%M:%S"), e.message)).collect();
                ui.ctx().copy_text(text);
            }
        });
        if self.show_log {
            egui::ScrollArea::vertical().max_height(150.0).stick_to_bottom(true).auto_shrink([false, true]).show(ui, |ui| {
                let s = self.sh.job.shared.lock().unwrap();
                for e in s.log.iter() {
                    ui.label(RichText::new(format!("{}  {}", e.time.format("%H:%M:%S"), e.message)).monospace().size(12.0).color(level_color(e.level)));
                }
            });
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() {
            self.route_drop(dropped);
        }
        let running = self.sh.job.running();
        if running {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.sh.variant.title()).size(20.0).strong());
                ui.label(RichText::new(format!("v{}", crate::APP_VERSION)).weak());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if self.dark { "Motyw: ciemny" } else { "Motyw: jasny" };
                    if ui.button(label).clicked() {
                        self.dark = !self.dark;
                        apply_theme(ctx, self.dark);
                        self.sh.settings.theme = if self.dark { "dark".into() } else { "light".into() };
                        settings::save(&self.sh.settings);
                    }
                });
            });
            if !self.sh.variant.is_mini() {
                hint(ui, if self.sh.embedded.is_some() { "Samodzielny patcher – patch jest wbudowany w ten program." } else { "Masowe tworzenie i stosowanie patchy xdelta dla całych folderów." });
            }
            if self.sh.variant != Variant::Mini {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.tab, Tab::Apply, "Zastosuj patch");
                    if self.sh.variant.can_build() && self.sh.embedded.is_none() {
                        ui.selectable_value(&mut self.tab, Tab::Build, "Buduj patch");
                    }
                    if self.sh.variant.is_full() {
                        ui.selectable_value(&mut self.tab, Tab::Checksums, "Sumy kontrolne");
                    }
                });
            }
            ui.add_space(4.0);
        });
        egui::TopBottomPanel::bottom("bottom").resizable(false).show(ctx, |ui| self.bottom(ui));
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
                Tab::Apply => self.apply.show(ui, &mut self.sh),
                Tab::Build => self.build.show(ui, &mut self.sh),
                Tab::Checksums => self.sums.show(ui, &mut self.sh),
            });
        });
        // tytuł okna: wersja + nazwa wbudowanego patcha
        let want = self.apply.window_title(&self.sh);
        if want != self.title_set {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(want.clone()));
            self.title_set = want;
        }
    }
}
