//! Zakładka „Buduj patch” (Pełna: z podglądem dopasowania i filtrami; Lite: bez podglądu).
use super::*;
use crate::build::{self, Analysis, BuildOptions, BuildRequest, BuildResult, FStatus, RowStatus};
use crate::checksum::Algo;
use crate::util::{fmt_duration, fmt_size};
use std::collections::HashSet;
use std::sync::mpsc::{channel, Receiver};

enum Msg {
    Preview(crate::Result<Analysis>),
    Run(crate::Result<BuildResult>),
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Kind {
    Delta,
    Solo,
    Locked,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum BMode {
    Folders,
    Pair,
}

pub struct BuildTab {
    kind: Kind,
    bmode: BMode,
    modified: String,
    original: String,
    out_dir: String,
    out_name: String,
    name_touched: bool,
    name: String,
    description: String,
    opts: BuildOptions,
    advanced: bool,
    preview: Option<Analysis>,
    excluded: HashSet<String>,
    search: String,
    filter: usize,
    show_n: usize,
    result: Option<BuildResult>,
    error: Option<String>,
    tx: std::sync::mpsc::Sender<Msg>,
    rx: Receiver<Msg>,
}

const FILTERS: [&str; 6] = ["Wszystkie", "Identyczna ścieżka", "Po strukturze", "Niejednoznaczne", "Nowe", "Bez zmian"];

impl BuildTab {
    pub fn new(sh: &Shared) -> Self {
        let (tx, rx) = channel();
        let s = &sh.settings;
        BuildTab {
            kind: Kind::Delta,
            bmode: BMode::Folders,
            modified: s.last_modified.clone(),
            original: s.last_original.clone(),
            out_dir: s.last_build_out.clone(),
            out_name: String::new(),
            name_touched: false,
            name: String::new(),
            description: String::new(),
            opts: BuildOptions::default(),
            advanced: false,
            preview: None,
            excluded: HashSet::new(),
            search: String::new(),
            filter: 0,
            show_n: 300,
            result: None,
            error: None,
            tx,
            rx,
        }
    }

    pub fn on_drop(&mut self, paths: Vec<PathBuf>) {
        for p in paths {
            let s = p.to_string_lossy().to_string();
            if self.modified.trim().is_empty() {
                self.modified = s;
            } else if self.original.trim().is_empty() && self.kind != Kind::Solo {
                self.original = s;
            } else {
                self.modified = s;
            }
        }
    }

    fn sync_opts(&mut self) {
        self.opts.standalone = self.kind == Kind::Solo;
        self.opts.make_locked = self.kind == Kind::Locked;
        if self.kind == Kind::Locked {
            self.opts.make_exe = false;
            self.opts.keep_layout = true;
        }
    }

    fn file_name(&self) -> String {
        let n = self.out_name.trim();
        let n = if n.is_empty() {
            let m = PathBuf::from(self.modified.trim());
            let b = if m.is_file() { m.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default() } else { crate::util::base_name(&m) };
            if b.is_empty() { "patch".to_string() } else { b }
        } else {
            n.to_string()
        };
        if n.to_lowercase().ends_with(".xdp") {
            n
        } else {
            format!("{n}.xdp")
        }
    }

    fn out_file(&self) -> PathBuf {
        let d = if self.out_dir.trim().is_empty() { PathBuf::from(self.modified.trim()).parent().map(|p| p.to_path_buf()).unwrap_or_default() } else { PathBuf::from(self.out_dir.trim()) };
        d.join(self.file_name())
    }

    fn request(&self) -> BuildRequest {
        let mut o = self.opts.clone();
        o.standalone = self.kind == Kind::Solo;
        o.make_locked = self.kind == Kind::Locked;
        let orig = self.original.trim();
        BuildRequest {
            modified: PathBuf::from(self.modified.trim()),
            original: if orig.is_empty() { None } else { Some(PathBuf::from(orig)) },
            out_file: self.out_file(),
            name: self.name.clone(),
            description: self.description.clone(),
            excluded: self.excluded.clone(),
            options: o,
        }
    }

    fn poll(&mut self, sh: &mut Shared) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Preview(r) => match r {
                    Ok(a) => {
                        self.preview = Some(a);
                        self.error = None;
                        self.show_n = 300;
                    }
                    Err(e) => {
                        if !e.is_cancelled() {
                            self.error = Some(e.to_string());
                        }
                    }
                },
                Msg::Run(r) => match r {
                    Ok(res) => {
                        if !res.ok {
                            self.error = res.message.clone();
                        } else {
                            self.error = None;
                            sh.settings.last_modified = self.modified.clone();
                            sh.settings.last_original = self.original.clone();
                            sh.settings.last_build_out = self.out_dir.clone();
                            settings::save(&sh.settings);
                        }
                        self.result = Some(res);
                    }
                    Err(e) => {
                        if e.is_cancelled() {
                            sh.job.log(Level::Warn, "Anulowano.");
                        } else {
                            sh.job.log(Level::Error, e.to_string());
                            self.error = Some(e.to_string());
                        }
                    }
                },
            }
        }
    }

    fn clear_all(&mut self, sh: &mut Shared) {
        sh.job.cancel();
        sh.job.reset();
        self.modified.clear();
        self.original.clear();
        self.out_dir.clear();
        self.out_name.clear();
        self.name_touched = false;
        self.name.clear();
        self.description.clear();
        self.preview = None;
        self.excluded.clear();
        self.result = None;
        self.error = None;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, sh: &mut Shared) {
        self.poll(sh);
        self.sync_opts();
        let running = sh.job.running();
        let full = sh.variant.is_full();

        card(ui, "Rodzaj patcha", |ui| {
            ui.radio_value(&mut self.kind, Kind::Delta, "Delta – oryginał + zmodyfikowane pliki");
            hint(ui, "   Mały patch z różnicami (xdelta); do zastosowania potrzebny jest oryginał.");
            ui.radio_value(&mut self.kind, Kind::Solo, "Bez oryginału – same zmodyfikowane pliki");
            hint(ui, "   Pełne kopie plików; ani przy budowie, ani przy stosowaniu oryginał nie jest potrzebny.");
            ui.radio_value(&mut self.kind, Kind::Locked, "Oryginał inny + zmodyfikowane pliki (tylko .xdp)");
            hint(ui, "   Pełne kopie plików + opis DOWOLNEGO oryginału (plik/pliki/folder) – patch uruchomi się tylko z nim.");
        });

        if self.kind == Kind::Delta {
            card(ui, "Tryb", |ui| {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.bmode, BMode::Folders, "Foldery");
                    ui.radio_value(&mut self.bmode, BMode::Pair, "Para plików (np. 1.txt → 1.jpg)");
                });
            });
        }

        card(ui, "Pliki", |ui| {
            let pair = self.kind == Kind::Delta && self.bmode == BMode::Pair;
            ui.label(RichText::new(if pair { "Plik zmodyfikowany (wynik)" } else { "Folder (lub plik) ze zmodyfikowanymi plikami" }).strong());
            ui.horizontal(|ui| {
                path_edit(ui, &mut self.modified, "zmodyfikowane pliki", true, 210.0);
                if !pair && ui.add_enabled(!running, egui::Button::new("Folder…")).clicked() {
                    if let Some(p) = pick_folder("Folder ze zmodyfikowanymi plikami", &self.modified) {
                        self.modified = p;
                    }
                }
                if ui.add_enabled(!running, egui::Button::new("Plik…")).clicked() {
                    if let Some(p) = pick_file("Zmodyfikowany plik", &self.modified, &[("Wszystkie pliki", &["*"])]) {
                        self.modified = p;
                    }
                }
            });
            if self.kind != Kind::Solo {
                ui.label(RichText::new(match (self.kind, pair) {
                    (Kind::Locked, _) => "Oryginał-klucz (dowolny plik albo folder)",
                    (_, true) => "Plik oryginalny",
                    _ => "Folder oryginalny",
                }).strong());
                ui.horizontal(|ui| {
                    path_edit(ui, &mut self.original, "oryginał", true, 210.0);
                    if !pair && ui.add_enabled(!running, egui::Button::new("Folder…")).clicked() {
                        if let Some(p) = pick_folder("Oryginał", &self.original) {
                            self.original = p;
                        }
                    }
                    if ui.add_enabled(!running, egui::Button::new("Plik…")).clicked() {
                        if let Some(p) = pick_file("Oryginał", &self.original, &[("Wszystkie pliki", &["*"])]) {
                            self.original = p;
                        }
                    }
                });
            }
            if self.kind == Kind::Locked {
                ui.horizontal(|ui| {
                    ui.label("Porównywanie oryginału:");
                    ui.radio_value(&mut self.opts.lock_method, "sha256".to_string(), "suma SHA-256 (dokładnie)");
                    ui.radio_value(&mut self.opts.lock_method, "size".to_string(), "sam rozmiar (szybko)");
                });
            }
        });

        card(ui, "Plik wyjściowy patcha", |ui| {
            ui.horizontal(|ui| {
                ui.label("Folder:");
                path_edit(ui, &mut self.out_dir, "folder wyjściowy (puste = obok zmodyfikowanych plików)", true, 120.0);
                if ui.add_enabled(!running, egui::Button::new("Wybierz…")).clicked() {
                    if let Some(p) = pick_folder("Folder wyjściowy patcha", &self.out_dir) {
                        self.out_dir = p;
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Nazwa pliku:");
                let ph = self.file_name();
                if path_edit(ui, &mut self.out_name, &ph, true, 200.0) {
                    self.name_touched = true;
                }
                ui.label(".xdp");
                if ui.add_enabled(!running, egui::Button::new("Zapisz jako…")).clicked() {
                    let start = self.out_file();
                    if let Some(p) = save_file("Zapisz patch jako", &self.out_dir, &self.file_name(), &[("Patch XDelta", &["xdp"])]) {
                        let pb = PathBuf::from(&p);
                        self.out_dir = pb.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
                        self.out_name = pb.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                        let _ = start;
                    }
                }
            });
            hint(ui, &format!("Zapis: {}", self.out_file().display()));
        });

        card(ui, "Opis patcha", |ui| {
            ui.horizontal(|ui| {
                ui.label("Nazwa:");
                path_edit(ui, &mut self.name, "nazwa patcha (puste = nazwa pliku)", true, 0.0);
            });
            ui.add(egui::TextEdit::multiline(&mut self.description).desired_rows(2).desired_width(f32::INFINITY).hint_text("opis (opcjonalnie)"));
        });

        card(ui, "Zawartość patcha i opcje", |ui| {
            ui.horizontal_wrapped(|ui| {
                if self.kind == Kind::Delta {
                    ui.checkbox(&mut self.opts.include_identical, "Dołącz pliki bez zmian");
                    ui.checkbox(&mut self.opts.allow_suffix, "Inteligentne dopasowanie po strukturze");
                }
                if !(self.kind == Kind::Delta && self.bmode == BMode::Pair) {
                    ui.checkbox(&mut self.opts.include_root_folder, "Dołącz wskazany folder główny");
                }
                ui.checkbox(&mut self.opts.keep_layout, "Zachowaj strukturę folderu zmodyfikowanego");
                ui.add_enabled(self.kind != Kind::Locked, egui::Checkbox::new(&mut self.opts.make_exe, "Utwórz też samodzielny plik .exe"));
                ui.checkbox(&mut self.opts.write_checksum_file, "Zapisz plik z sumami (.sha256)");
            });
            ui.horizontal(|ui| {
                ui.label("Sumy dodatkowe w patchu (SHA-256 jest zawsze):");
                for a in [Algo::Crc32, Algo::Md5, Algo::Sha1, Algo::Sha512] {
                    let mut on = self.opts.checksums.contains(&a);
                    if ui.checkbox(&mut on, a.label()).changed() {
                        if on {
                            self.opts.checksums.push(a);
                        } else {
                            self.opts.checksums.retain(|x| *x != a);
                        }
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Poziom kompresji:");
                egui::ComboBox::from_id_salt("lvl").selected_text(match self.opts.level { 0 => "0 – bez kompresji".to_string(), 6 => "6 – domyślny".to_string(), 9 => "9 – maksymalny".to_string(), n => n.to_string() }).show_ui(ui, |ui| {
                    for l in 0..=9u32 {
                        ui.selectable_value(&mut self.opts.level, l, match l { 0 => "0 – bez kompresji".to_string(), 6 => "6 – domyślny".to_string(), 9 => "9 – maksymalny".to_string(), n => n.to_string() });
                    }
                });
                ui.label("Kompresja wtórna:");
                egui::ComboBox::from_id_salt("sec").selected_text(self.opts.secondary.clone()).show_ui(ui, |ui| {
                    for s in ["default", "none", "lzma", "djw", "fgk"] {
                        ui.selectable_value(&mut self.opts.secondary, s.to_string(), s);
                    }
                });
                hint(ui, "(wbudowany silnik pakuje delty deflate; „none” = bez)");
            });
            ui.horizontal(|ui| {
                ui.label("Okno źródła (-B), MB:");
                ui.add(egui::DragValue::new(&mut self.opts.src_window_mb).range(1..=2048));
                ui.checkbox(&mut self.opts.checksum, "Adler-32 okien delty");
            });
            ui.collapsing("Ignorowane pliki (wzorce, po jednym w linii)", |ui| {
                ui.add(egui::TextEdit::multiline(&mut self.opts.ignore).desired_rows(4).desired_width(f32::INFINITY).code_editor());
                if ui.button("Przywróć domyślne").clicked() {
                    self.opts.ignore = crate::util::DEFAULT_IGNORE.into();
                }
            });
            let _ = &mut self.advanced;
        });

        // akcje
        let mod_ok = Path::new(self.modified.trim()).exists();
        let orig_ok = self.kind == Kind::Solo || Path::new(self.original.trim()).exists();
        let can = mod_ok && orig_ok && !running;
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(can, egui::Button::new(RichText::new("Buduj patch").strong()).fill(ACCENT)).clicked() {
                let req = self.request();
                self.result = None;
                self.error = None;
                sh.job.start("Budowanie patcha…", self.tx.clone(), move |c| Msg::Run(build::run(&req, c)));
            }
            if full && ui.add_enabled(can && self.kind != Kind::Locked || (full && mod_ok && !running && self.kind == Kind::Locked), egui::Button::new("Podgląd dopasowania")).clicked() {
                let req = self.request();
                self.preview = None;
                self.error = None;
                sh.job.start("Analiza…", self.tx.clone(), move |c| Msg::Preview(build::analyze(&req.modified, req.original.as_deref().filter(|_| !req.options.make_locked && !req.options.standalone), &req.options, c, true)));
            }
            if ui.button("Wyczyść wszystko").clicked() {
                self.clear_all(sh);
            }
        });
        if !can && !running {
            hint(ui, if !mod_ok { "Wskaż folder (albo plik) ze zmodyfikowanymi plikami." } else { "Wskaż oryginał." });
        }
        ui.add_space(6.0);
        if let Some(e) = &self.error {
            ui.colored_label(ERR, RichText::new(e).strong());
        }
        if let Some(r) = self.result.clone() {
            self.show_result(ui, sh, &r);
        }
        if full {
            if let Some(a) = self.preview.take() {
                self.show_preview(ui, &a);
                self.preview = Some(a);
            }
        }
    }

    fn show_result(&mut self, ui: &mut egui::Ui, sh: &mut Shared, r: &BuildResult) {
        if !r.ok {
            return;
        }
        card(ui, "Patch zbudowany", |ui| {
            ui.colored_label(OK, RichText::new(format!("{} · {}", r.out_file.display(), fmt_size(r.patch_size))).strong());
            ui.label(format!("delty: {}, nowe pliki: {}, bez zmian: {} (w patchu: {}) · czas {}", r.counts.delta, r.counts.added, r.counts.identical, r.counts.identical_included, fmt_duration(r.duration_ms)));
            if let Some(o) = &r.original {
                ui.label(format!("Oryginał-klucz: {} plik(ów), porównanie: {}", o.file_count, o.method_label));
            }
            if !r.root_folder.is_empty() {
                ui.label(format!("Folder główny w patchu: {}", r.root_folder));
            }
            if let Some(e) = &r.exe_file {
                ui.label(format!("Samodzielny .exe: {}", e.display()));
            }
            if let Some(e) = &r.exe_error {
                ui.colored_label(WARN, format!("Nie utworzono .exe: {e}"));
            }
            for (k, v) in &r.patch_hashes {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{:<8}", crate::checksum::label_of(k))).monospace());
                    ui.label(RichText::new(v).monospace());
                });
            }
            if let Some(c) = &r.checksum_file {
                ui.label(format!("Plik z sumami: {}", c.display()));
            }
            ui.horizontal(|ui| {
                if ui.button("Otwórz folder").clicked() {
                    open_in_shell(&r.out_file);
                }
                if r.counts.identical > r.counts.identical_included && ui.add_enabled(!sh.job.running(), egui::Button::new("Zbuduj ponownie z plikami bez zmian")).clicked() {
                    self.opts.include_identical = true;
                    let req = self.request();
                    self.result = None;
                    sh.job.start("Budowanie patcha…", self.tx.clone(), move |c| Msg::Run(build::run(&req, c)));
                }
            });
            let idn: Vec<_> = r.files.iter().filter(|f| f.status == FStatus::Identical).collect();
            if !idn.is_empty() {
                egui::CollapsingHeader::new(format!("Pliki bez zmian ({})", idn.len())).show(ui, |ui| {
                    for f in idn.iter().take(500) {
                        ui.label(format!("{} – {}", f.rel, if f.included { "dołączony do patcha" } else { "pominięty" }));
                    }
                });
            }
            let errs: Vec<_> = r.files.iter().filter(|f| f.status == FStatus::Error).collect();
            for f in errs {
                ui.colored_label(ERR, format!("{}: {}", f.rel, f.error.clone().unwrap_or_default()));
            }
        });
    }

    fn show_preview(&mut self, ui: &mut egui::Ui, a: &Analysis) {
        card(ui, "Podgląd dopasowania", |ui| {
            let (mut exact, mut suffix, mut amb, mut new) = (0, 0, 0, 0);
            for r in &a.rows {
                match r.status {
                    RowStatus::Exact => exact += 1,
                    RowStatus::Suffix => suffix += 1,
                    RowStatus::Ambiguous => amb += 1,
                    RowStatus::New => new += 1,
                }
            }
            ui.label(format!(
                "Zmodyfikowane: {} · w oryginale: {} · identyczna ścieżka {}, po strukturze {}, niejednoznaczne {}, nowe {}, bez zmian {}",
                a.mod_count, a.orig_count, exact, suffix, amb, new, a.identical_count
            ));
            if a.pair {
                ui.label("Tryb pary plików – dopasowanie wprost, bez względu na nazwę.");
            }
            if let Some(o) = &a.offset {
                ui.label(RichText::new(format!("Najczęstsze przesunięcie prefiksu: „{}” → „{}” ({}×)", o.from, o.to, o.n)).small());
            }
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("szukaj…").desired_width(200.0));
                egui::ComboBox::from_id_salt("flt").selected_text(FILTERS[self.filter]).show_ui(ui, |ui| {
                    for (i, f) in FILTERS.iter().enumerate() {
                        ui.selectable_value(&mut self.filter, i, *f);
                    }
                });
                let sel = a.rows.iter().filter(|r| !self.excluded.contains(&r.rel)).count();
                ui.label(format!("zaznaczone: {sel}/{}", a.rows.len()));
                if ui.small_button("Zaznacz wszystko").clicked() {
                    self.excluded.clear();
                }
                if ui.small_button("Odznacz wszystko").clicked() {
                    self.excluded = a.rows.iter().map(|r| r.rel.clone()).collect();
                }
            });
            let q = self.search.to_lowercase();
            let rows: Vec<_> = a
                .rows
                .iter()
                .filter(|r| q.is_empty() || r.rel.to_lowercase().contains(&q) || r.orig_rel.clone().unwrap_or_default().to_lowercase().contains(&q))
                .filter(|r| match self.filter {
                    1 => r.status == RowStatus::Exact,
                    2 => r.status == RowStatus::Suffix,
                    3 => r.status == RowStatus::Ambiguous,
                    4 => r.status == RowStatus::New,
                    5 => r.identical,
                    _ => true,
                })
                .collect();
            egui::ScrollArea::vertical().max_height(340.0).id_salt("bprev").show(ui, |ui| {
                egui::Grid::new("bprev_grid").striped(true).num_columns(5).show(ui, |ui| {
                    for h in ["", "Plik zmodyfikowany", "Oryginał", "Dopasowanie", "Rozmiar"] {
                        ui.label(RichText::new(h).strong());
                    }
                    ui.end_row();
                    for r in rows.iter().take(self.show_n) {
                        let mut on = !self.excluded.contains(&r.rel);
                        if ui.checkbox(&mut on, "").changed() {
                            if on {
                                self.excluded.remove(&r.rel);
                            } else {
                                self.excluded.insert(r.rel.clone());
                            }
                        }
                        ui.label(&r.rel);
                        ui.label(r.orig_rel.clone().unwrap_or_else(|| "—".into()));
                        let col = match r.status {
                            RowStatus::Exact => OK,
                            RowStatus::Suffix => ACCENT,
                            RowStatus::Ambiguous => WARN,
                            RowStatus::New => Color32::GRAY,
                        };
                        let mut txt = r.status.label().to_string();
                        if r.weak {
                            txt += " (słabe: tylko nazwa)";
                        }
                        if r.identical {
                            txt += " · bez zmian";
                        }
                        if r.renamed {
                            txt += " · zmiana nazwy";
                        }
                        ui.label(RichText::new(txt).color(col));
                        ui.label(fmt_size(r.size));
                        ui.end_row();
                    }
                });
            });
            if rows.len() > self.show_n && ui.button(format!("Pokaż więcej ({} z {})", self.show_n, rows.len())).clicked() {
                self.show_n += 500;
            }
        });
    }
}
