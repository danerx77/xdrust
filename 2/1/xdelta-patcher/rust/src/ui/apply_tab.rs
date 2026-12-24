//! Zakładka „Zastosuj patch” (Pełna, Lite i Mini).
use super::*;
use crate::apply::{self, AnalyzeResult, ApplyRequest, ApplyResult, Inspect, Mode, OriginalState, PStatus, PatchHashes, VerifyPatchResult};
use crate::util::{fmt_duration, fmt_size};
use std::sync::mpsc::{channel, Receiver};

enum Msg {
    Inspect(String, crate::Result<Inspect>),
    Check(String, crate::Result<OriginalState>),
    Preview(crate::Result<AnalyzeResult>),
    Run(crate::Result<ApplyResult>),
    Verify(crate::Result<(VerifyPatchResult, PatchHashes)>),
    Exe(crate::Result<crate::exe::MakeExeResult>),
}

pub struct ApplyTab {
    patch: String,
    root: String,
    out: String,
    out_touched: bool,
    mode: Mode,
    backup: bool,
    force: bool,
    use_root_folder: bool,
    use_layout: bool,
    verify_written: bool,
    allow_suffix: bool,
    info: Option<Inspect>,
    info_err: Option<String>,
    inspected: String,
    orig_state: Option<OriginalState>,
    checked_key: String,
    preview: Option<AnalyzeResult>,
    result: Option<ApplyResult>,
    verify: Option<(VerifyPatchResult, PatchHashes)>,
    error: Option<String>,
    note: Option<(bool, String)>,
    show_all_rows: bool,
    tx: std::sync::mpsc::Sender<Msg>,
    rx: Receiver<Msg>,
}

impl ApplyTab {
    pub fn new(sh: &mut Shared) -> Self {
        let (tx, rx) = channel();
        let s = &sh.settings;
        ApplyTab {
            patch: sh.embedded.as_ref().map(|e| e.path.to_string_lossy().to_string()).unwrap_or_else(|| s.last_patch.clone()),
            root: s.last_root.clone(),
            out: s.last_out.clone(),
            out_touched: !s.last_out.is_empty(),
            mode: Mode::Folder,
            backup: true,
            force: false,
            use_root_folder: true,
            use_layout: true,
            verify_written: true,
            allow_suffix: true,
            info: None,
            info_err: None,
            inspected: String::new(),
            orig_state: None,
            checked_key: String::new(),
            preview: None,
            result: None,
            verify: None,
            error: None,
            note: None,
            show_all_rows: false,
            tx,
            rx,
        }
    }

    pub fn window_title(&self, sh: &Shared) -> String {
        match (&self.info, &sh.embedded) {
            (Some(i), Some(_)) if !i.name.is_empty() => format!("{} – {}", sh.variant.title(), i.name),
            _ => format!("{} {}", sh.variant.title(), crate::APP_VERSION),
        }
    }

    pub fn on_drop(&mut self, sh: &mut Shared, paths: Vec<PathBuf>) {
        for p in paths {
            let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let s = p.to_string_lossy().to_string();
            if sh.embedded.is_none() && (ext == "xdp" || ext == "exe") && (self.patch.is_empty() || ext == "xdp" || crate::exe::read_footer(&p).ok().flatten().is_some()) {
                self.patch = s;
            } else if self.root.trim().is_empty() {
                self.root = s;
            } else if self.mode == Mode::Folder && p.is_dir() {
                self.out = s;
                self.out_touched = true;
            }
        }
    }

    fn clear_all(&mut self, sh: &mut Shared) {
        sh.job.cancel();
        sh.job.reset();
        if sh.embedded.is_none() {
            self.patch.clear();
        }
        self.root.clear();
        self.out.clear();
        self.out_touched = false;
        self.info = None;
        self.info_err = None;
        self.inspected.clear();
        self.orig_state = None;
        self.checked_key.clear();
        self.preview = None;
        self.result = None;
        self.verify = None;
        self.error = None;
        self.note = None;
    }

    fn needs_original(&self) -> bool {
        self.info.as_ref().map(|i| i.requires_original).unwrap_or(true)
    }

    fn request(&self, sh: &Shared) -> ApplyRequest {
        let root = self.root.trim();
        ApplyRequest {
            patch_file: PathBuf::from(self.patch.trim()),
            root: if root.is_empty() { None } else { Some(PathBuf::from(root)) },
            mode: self.mode,
            out_dir: if self.out.trim().is_empty() { None } else { Some(PathBuf::from(self.out.trim())) },
            backup: self.backup,
            force: self.force,
            use_root_folder: self.use_root_folder,
            use_layout: self.use_layout,
            verify_written: self.verify_written,
            allow_suffix: self.allow_suffix,
            ..{
                let _ = sh;
                Default::default()
            }
        }
    }

    fn poll(&mut self, sh: &mut Shared) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Inspect(path, r) => {
                    if path == self.patch.trim() {
                        match r {
                            Ok(i) => {
                                self.info = Some(i);
                                self.info_err = None;
                            }
                            Err(e) => {
                                self.info = None;
                                self.info_err = Some(e.to_string());
                            }
                        }
                    }
                }
                Msg::Check(key, r) => {
                    if key == format!("{}|{}", self.patch.trim(), self.root.trim()) {
                        self.orig_state = r.ok();
                    }
                }
                Msg::Preview(r) => match r {
                    Ok(a) => {
                        self.preview = Some(a);
                        self.error = None;
                    }
                    Err(e) => {
                        if !e.is_cancelled() {
                            self.error = Some(e.to_string());
                        }
                    }
                },
                Msg::Run(r) => match r {
                    Ok(res) => {
                        self.error = None;
                        sh.settings.last_patch = self.patch.clone();
                        sh.settings.last_root = self.root.clone();
                        sh.settings.last_out = self.out.clone();
                        settings::save(&sh.settings);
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
                Msg::Verify(r) => match r {
                    Ok(v) => {
                        self.verify = Some(v);
                        self.error = None;
                    }
                    Err(e) => {
                        if !e.is_cancelled() {
                            self.error = Some(e.to_string());
                        }
                    }
                },
                Msg::Exe(r) => match r {
                    Ok(x) => {
                        sh.job.log(Level::Success, format!("Samodzielny patcher: {} ({})", x.out_file.display(), fmt_size(x.size)));
                        self.note = Some((true, format!("Zapisano samodzielny plik: {}", x.out_file.display())));
                    }
                    Err(e) => self.note = Some((false, e.to_string())),
                },
            }
        }
        // automatyczna inspekcja patcha i sprawdzenie oryginału po zmianie pól
        if !sh.job.running() {
            let p = self.patch.trim().to_string();
            if p != self.inspected {
                self.inspected = p.clone();
                self.info = None;
                self.info_err = None;
                self.preview = None;
                self.result = None;
                self.verify = None;
                self.orig_state = None;
                self.checked_key.clear();
                if !p.is_empty() && Path::new(&p).is_file() {
                    let pp = PathBuf::from(&p);
                    sh.job.start("Odczyt patcha…", self.tx.clone(), move |_| Msg::Inspect(p, apply::inspect(&pp)));
                }
                return;
            }
            let key = format!("{}|{}", self.patch.trim(), self.root.trim());
            if key != self.checked_key && self.info.is_some() {
                self.checked_key = key.clone();
                self.orig_state = None;
                let root = self.root.trim().to_string();
                if !root.is_empty() && Path::new(&root).exists() {
                    let pp = PathBuf::from(self.patch.trim());
                    sh.job.start("Sprawdzanie oryginału…", self.tx.clone(), move |c| Msg::Check(key, apply::verify_original(&pp, Path::new(&root), crate::util::DEFAULT_IGNORE, true, c)));
                }
            }
        }
        // podpowiedź folderu wyjściowego
        if !self.out_touched && self.mode == Mode::Folder {
            let r = self.root.trim();
            if !r.is_empty() {
                let rp = PathBuf::from(r);
                let base = if rp.is_file() { rp.parent().map(|p| p.join(format!("{}_patched", crate::util::base_name(&rp).split('.').next().unwrap_or("out")))) } else { Some(PathBuf::from(format!("{}_patched", r.trim_end_matches(['/', '\\'])))) };
                if let Some(b) = base {
                    self.out = b.to_string_lossy().to_string();
                }
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, sh: &mut Shared) {
        self.poll(sh);
        let mini = sh.variant.is_mini();
        let running = sh.job.running();
        let embedded = sh.embedded.is_some();
        let t = |full: &'static str, short: &'static str| if mini { short } else { full };

        // 1. patch
        card(ui, if embedded { t("1. Patch (wbudowany w program)", "1. Patch (wbudowany)") } else { t("1. Plik patcha (.xdp albo samodzielny .exe)", "1. Plik patcha (.xdp)") }, |ui| {
            ui.horizontal(|ui| {
                path_edit(ui, &mut self.patch, "ścieżka do pliku .xdp / .exe (albo przeciągnij tutaj)", !embedded, 110.0);
                if ui.add_enabled(!embedded && !running, egui::Button::new("Wybierz…")).clicked() {
                    if let Some(p) = pick_file("Wybierz plik patcha", &self.patch, &[("Patch XDelta", &["xdp", "exe"]), ("Wszystkie pliki", &["*"])]) {
                        self.patch = p;
                    }
                }
            });
            if let Some(e) = &self.info_err {
                ui.colored_label(ERR, e);
            }
            if let Some(i) = &self.info {
                ui.add_space(2.0);
                if mini {
                    ui.label(format!("{} · {} plików · {}", i.name, i.file_count, fmt_size(i.target_total)));
                } else {
                    ui.label(RichText::new(&i.name).strong());
                    if !i.description.is_empty() {
                        ui.label(&i.description);
                    }
                    ui.label(format!("{} plików (delty: {}, nowe: {}, bez zmian: {}) · wynik {} · patch {} · format v{}", i.file_count, i.delta_count, i.added_count, i.identical_count, fmt_size(i.target_total), fmt_size(i.patch_size), i.version));
                    ui.horizontal_wrapped(|ui| {
                        let (txt, col) = if i.locked { ("oryginał-klucz wymagany", WARN) } else if i.requires_original { ("wymaga oryginału", ACCENT) } else { ("bez oryginału", OK) };
                        ui.colored_label(col, RichText::new(txt).strong());
                        if i.embedded {
                            ui.label("· samodzielny .exe");
                        }
                        if i.pair {
                            ui.label("· para plików");
                        }
                        if !i.root_folder.is_empty() {
                            ui.label(format!("· folder główny: {}", i.root_folder));
                        }
                        if i.has_layout {
                            ui.label(format!("· struktura: {}", i.layout_top.join(", ")));
                        }
                    });
                    hint(ui, &i.needs_reason);
                    if !i.has_layout && i.version < 3 {
                        ui.colored_label(WARN, "Patch w starszym formacie (< 1.2.0) – bez zapisanej struktury folderów (np. romfs/). Zbuduj go ponownie, aby ją odtworzyć.");
                    }
                }
            }
        });

        // 2. oryginał
        let needs = self.needs_original();
        let title = if let Some(i) = &self.info {
            if i.locked {
                t("2. Oryginał-klucz (wymagany – folder albo plik)", "2. Oryginał (wymagany)")
            } else if i.requires_original {
                t("2. Oryginał (folder główny albo pojedynczy plik)", "2. Folder główny (oryginał)")
            } else {
                t("2. Oryginał (opcjonalnie – ten patch go nie wymaga)", "2. Folder główny (opcjonalnie)")
            }
        } else {
            t("2. Oryginał (folder główny albo pojedynczy plik)", "2. Folder główny (oryginał)")
        };
        card(ui, title, |ui| {
            ui.horizontal(|ui| {
                path_edit(ui, &mut self.root, "folder z oryginalnymi plikami albo pojedynczy plik", true, 210.0);
                if ui.add_enabled(!running, egui::Button::new("Folder…")).clicked() {
                    if let Some(p) = pick_folder("Wybierz folder oryginału", &self.root) {
                        self.root = p;
                    }
                }
                if ui.add_enabled(!running, egui::Button::new("Plik…")).clicked() {
                    if let Some(p) = pick_file("Wybierz plik oryginału", &self.root, &[("Wszystkie pliki", &["*"])]) {
                        self.root = p;
                    }
                }
            });
            if let Some(s) = &self.orig_state {
                let col = match s.state {
                    "ok" | "already" | "none" => OK,
                    _ => ERR,
                };
                ui.colored_label(col, s.message.lines().next().unwrap_or(""));
                for p in s.problems.iter().take(3) {
                    ui.label(RichText::new(format!("• {} – {}", p.path, p.detail)).small().color(ERR));
                }
            } else if !needs && self.root.trim().is_empty() && !mini {
                hint(ui, "Pole można zostawić puste.");
            }
        });

        // 3. gdzie zapisać
        card(ui, t("3. Gdzie zapisać", "3. Gdzie zapisać"), |ui| {
            ui.horizontal(|ui| {
                ui.radio_value(&mut self.mode, Mode::Folder, "Nowy folder");
                ui.radio_value(&mut self.mode, Mode::Inplace, "W miejscu");
                if !mini {
                    hint(ui, if self.mode == Mode::Folder { "oryginał zostaje nietknięty" } else { "nadpisuje pliki oryginału (z kopią zapasową)" });
                }
            });
            if self.mode == Mode::Folder {
                ui.horizontal(|ui| {
                    if path_edit(ui, &mut self.out, "folder wyjściowy", true, 110.0) {
                        self.out_touched = true;
                    }
                    if ui.add_enabled(!running, egui::Button::new("Wybierz…")).clicked() {
                        if let Some(p) = pick_folder("Wybierz folder wyjściowy", &self.out) {
                            self.out = p;
                            self.out_touched = true;
                        }
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                let has_rf = self.info.as_ref().map(|i| !i.root_folder.is_empty()).unwrap_or(false);
                if self.mode == Mode::Folder && (has_rf || !mini) {
                    ui.add_enabled(has_rf, egui::Checkbox::new(&mut self.use_root_folder, if mini { "Folder główny z patcha" } else { "Odtwórz folder główny z patcha" }));
                }
                if self.mode == Mode::Folder {
                    ui.checkbox(&mut self.use_layout, if mini { "Odtwórz strukturę folderu z patcha" } else { "Odtwórz strukturę folderu z patcha" });
                }
                if self.mode == Mode::Inplace {
                    ui.checkbox(&mut self.backup, "Kopia zapasowa");
                }
                ui.checkbox(&mut self.force, if mini { "Ignoruj niezgodność wersji" } else { "Ignoruj niezgodność wersji pliku (wymuś)" });
                if !mini {
                    ui.checkbox(&mut self.verify_written, "Zweryfikuj zapisane pliki");
                    ui.checkbox(&mut self.allow_suffix, "Inteligentne dopasowanie po strukturze");
                }
            });
        });

        // akcje
        let patch_ok = Path::new(self.patch.trim()).is_file();
        let root_ok = !self.root.trim().is_empty();
        let can_run = patch_ok && !running && self.info.is_some() && (!needs || root_ok || self.mode == Mode::Inplace && root_ok) && (self.mode == Mode::Inplace || !self.out.trim().is_empty());
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(can_run, egui::Button::new(RichText::new("Zastosuj patch").strong()).fill(ACCENT)).clicked() {
                let req = self.request(sh);
                self.result = None;
                self.error = None;
                sh.job.start("Stosowanie patcha…", self.tx.clone(), move |c| Msg::Run(apply::run(&req, c)));
            }
            if sh.variant.is_full() && ui.add_enabled(patch_ok && !running, egui::Button::new("Podgląd dopasowania")).clicked() {
                let req = self.request(sh);
                self.preview = None;
                sh.job.start("Analiza dopasowania…", self.tx.clone(), move |c| Msg::Preview(apply::analyze(&req, c)));
            }
            if ui.add_enabled(patch_ok && !running, egui::Button::new(if mini { "Sprawdź patch" } else { "Sprawdź patch (integralność)" })).clicked() {
                let pp = PathBuf::from(self.patch.trim());
                self.verify = None;
                sh.job.start("Sprawdzanie patcha…", self.tx.clone(), move |c| Msg::Verify(apply::verify_patch(&pp, c).and_then(|v| apply::patch_hashes(&pp, c).map(|h| (v, h)))));
            }
            if !embedded && ui.add_enabled(patch_ok && !running, egui::Button::new("Zapisz jako .exe…")).clicked() {
                let pp = PathBuf::from(self.patch.trim());
                let stem = pp.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "patch".into());
                let dir = pp.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
                if let Some(out) = save_file("Zapisz samodzielny patcher", &dir, &format!("{stem}.exe"), &[("Program", &["exe"])]) {
                    sh.job.start("Tworzenie .exe…", self.tx.clone(), move |c| Msg::Exe(crate::exe::make_exe(&pp, Path::new(&out), None, None, c)));
                }
            }
            if ui.button("Wyczyść wszystko").clicked() {
                self.clear_all(sh);
            }
        });
        if !can_run && !running && patch_ok && self.info.is_some() {
            if needs && !root_ok {
                hint(ui, "Wskaż oryginał (folder albo plik), aby zastosować patch.");
            } else if self.mode == Mode::Folder && self.out.trim().is_empty() {
                hint(ui, "Wskaż folder wyjściowy.");
            }
        }
        ui.add_space(6.0);

        if let Some((ok, m)) = &self.note {
            ui.colored_label(if *ok { OK } else { ERR }, m);
        }
        if let Some(e) = &self.error {
            ui.colored_label(ERR, RichText::new(e).strong());
        }
        if let Some(r) = &self.result {
            self.show_result(ui, r);
        }
        if let Some((v, h)) = &self.verify {
            card(ui, "Integralność patcha", |ui| {
                if v.ok {
                    ui.colored_label(OK, format!("Patch jest nienaruszony ({} wpisów sprawdzono).", v.checked));
                } else {
                    ui.colored_label(ERR, format!("Patch jest USZKODZONY: {} z {} wpisów nie przeszło kontroli.", v.bad, v.checked));
                    for r in v.rows.iter().filter(|r| !r.ok).take(20) {
                        ui.label(RichText::new(format!("• {} – {}", r.path, r.error.clone().unwrap_or_default())).small().color(ERR));
                    }
                }
                let sum = |ui: &mut egui::Ui, title: &str, hs: &crate::checksum::Hashes| {
                    ui.label(RichText::new(title).strong());
                    for (k, val) in hs {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{:<8}", crate::checksum::label_of(k))).monospace());
                            ui.label(RichText::new(val).monospace());
                        });
                    }
                };
                sum(ui, "Sumy pliku", &h.file);
                if let Some(p) = &h.payload {
                    sum(ui, "Sumy wbudowanego patcha", p);
                }
            });
        }
        if let Some(p) = self.preview.take() {
            self.show_preview(ui, &p);
            self.preview = Some(p);
        }
    }

    fn show_result(&self, ui: &mut egui::Ui, r: &ApplyResult) {
        card(ui, "Wynik", |ui| {
            let c = &r.counts;
            let col = if r.ok { OK } else { WARN };
            ui.colored_label(col, RichText::new(format!("załatane {}, nowe {}, już załatane {}, brak źródła {}, zła wersja {}, błędy {}", c.patched, c.added, c.already, c.missing, c.mismatch, c.failed)).strong());
            ui.label(format!("Czas: {}{}", fmt_duration(r.duration_ms), if r.verified_written { " · zapisane pliki zweryfikowane sumami z patcha" } else { "" }));
            if let Some(oc) = &r.original_check {
                ui.label(RichText::new(oc.message.lines().next().unwrap_or("")).small().color(OK));
            }
            ui.horizontal(|ui| {
                ui.label(format!("Zapisano w: {}", r.out_dir.display()));
                if ui.small_button("Otwórz folder").clicked() {
                    open_in_shell(&r.out_dir);
                }
            });
            if let Some(b) = &r.backup_dir {
                ui.label(format!("Kopia zapasowa: {}", b.display()));
            }
            egui::CollapsingHeader::new(format!("Pliki ({})", r.files.len())).default_open(r.files.len() <= 12).show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(220.0).id_salt("res_files").show(ui, |ui| {
                    for f in r.files.iter().take(1000) {
                        let (txt, col) = match f.status {
                            "patched" => ("załatany", OK),
                            "added" => ("nowy", OK),
                            "already" => ("już załatany", Color32::GRAY),
                            "missing" => ("brak źródła", WARN),
                            "mismatch" => ("zła wersja", WARN),
                            _ => ("błąd", ERR),
                        };
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{txt:<14}")).monospace().color(col));
                            ui.label(&f.path);
                            if let Some(e) = &f.error {
                                ui.label(RichText::new(e).small().color(ERR));
                            }
                        });
                    }
                });
            });
        });
    }

    fn show_preview(&mut self, ui: &mut egui::Ui, a: &AnalyzeResult) {
        let show_all = &mut self.show_all_rows;
        card(ui, "Podgląd dopasowania", |ui| {
            let c = &a.counts;
            ui.label(format!("W oryginale przeskanowano {} plików · identyczna ścieżka {}, po strukturze {}, niejednoznaczne {}, brak źródła {}, nowe {}", a.root_count, c.exact, c.suffix, c.ambiguous, c.missing, c.add));
            if let Some(o) = &a.offset {
                ui.label(RichText::new(format!("Najczęstsze przesunięcie prefiksu: „{}” → „{}” ({}×)", o.from, o.to, o.n)).small());
            }
            let limit = if *show_all { usize::MAX } else { 300 };
            egui::ScrollArea::vertical().max_height(320.0).id_salt("prev").show(ui, |ui| {
                egui::Grid::new("prev_grid").striped(true).num_columns(4).show(ui, |ui| {
                    ui.label(RichText::new("Wpis patcha").strong());
                    ui.label(RichText::new("Plik w oryginale").strong());
                    ui.label(RichText::new("Dopasowanie").strong());
                    ui.label(RichText::new("Rozmiar wyniku").strong());
                    ui.end_row();
                    for r in a.rows.iter().take(limit) {
                        ui.label(&r.path);
                        ui.label(r.root_rel.clone().unwrap_or_else(|| "—".into()));
                        let col = match r.status {
                            PStatus::Exact => OK,
                            PStatus::Suffix => ACCENT,
                            PStatus::Ambiguous | PStatus::Missing => WARN,
                            PStatus::Add => Color32::GRAY,
                        };
                        ui.label(RichText::new(format!("{}{}", r.status.label(), if r.weak { " (słabe: tylko nazwa)" } else { "" })).color(col));
                        ui.label(fmt_size(r.target_size));
                        ui.end_row();
                    }
                });
            });
            if a.rows.len() > 300 && !*show_all && ui.button(format!("Pokaż wszystkie ({})", a.rows.len())).clicked() {
                *show_all = true;
            }
        });
    }
}
