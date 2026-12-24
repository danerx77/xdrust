//! Zakładka „Sumy kontrolne” (tylko Pełna): CRC-32, MD5, SHA-1, SHA-256, SHA-512 dla plików i folderów,
//! porównanie z podaną sumą, zapis i weryfikacja list (sha256sum / BSD / SFV).
use super::*;
use crate::checksum::{self, Algo, ListFormat, SumRow, VerifyListResult};
use crate::util::fmt_size;
use std::sync::mpsc::{channel, Receiver};

enum Msg {
    Compute(crate::Result<Vec<SumRow>>),
    List(crate::Result<VerifyListResult>),
}

pub struct ChecksumTab {
    paths: Vec<String>,
    algos: Vec<Algo>,
    rows: Vec<SumRow>,
    expected: String,
    list_algo: Algo,
    list_fmt: ListFormat,
    list_res: Option<VerifyListResult>,
    error: Option<String>,
    note: Option<String>,
    tx: std::sync::mpsc::Sender<Msg>,
    rx: Receiver<Msg>,
}

impl ChecksumTab {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        ChecksumTab {
            paths: vec![],
            algos: vec![Algo::Crc32, Algo::Md5, Algo::Sha1, Algo::Sha256],
            rows: vec![],
            expected: String::new(),
            list_algo: Algo::Sha256,
            list_fmt: ListFormat::Gnu,
            list_res: None,
            error: None,
            note: None,
            tx,
            rx,
        }
    }

    pub fn on_drop(&mut self, paths: Vec<PathBuf>) {
        for p in paths {
            self.paths.push(p.to_string_lossy().to_string());
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, sh: &mut Shared) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Compute(r) => match r {
                    Ok(rows) => {
                        self.rows = rows;
                        self.error = None;
                    }
                    Err(e) => {
                        if !e.is_cancelled() {
                            self.error = Some(e.to_string());
                        }
                    }
                },
                Msg::List(r) => match r {
                    Ok(v) => {
                        self.list_res = Some(v);
                        self.error = None;
                    }
                    Err(e) => {
                        if !e.is_cancelled() {
                            self.error = Some(e.to_string());
                        }
                    }
                },
            }
        }
        let running = sh.job.running();
        card(ui, "Pliki i foldery", |ui| {
            let mut remove = None;
            for (i, p) in self.paths.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    path_edit(ui, p, "ścieżka", true, 40.0);
                    if ui.small_button("✕").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                self.paths.remove(i);
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(!running, egui::Button::new("Dodaj pliki…")).clicked() {
                    if let Some(fs) = rfd::FileDialog::new().set_title("Wybierz pliki").pick_files() {
                        for f in fs {
                            self.paths.push(f.to_string_lossy().to_string());
                        }
                    }
                }
                if ui.add_enabled(!running, egui::Button::new("Dodaj folder…")).clicked() {
                    if let Some(p) = pick_folder("Wybierz folder", "") {
                        self.paths.push(p);
                    }
                }
                if ui.button("Wyczyść").clicked() {
                    self.paths.clear();
                    self.rows.clear();
                    self.list_res = None;
                    self.error = None;
                    sh.job.reset();
                }
            });
            ui.horizontal(|ui| {
                ui.label("Algorytmy:");
                for a in checksum::ALL {
                    let mut on = self.algos.contains(&a);
                    if ui.checkbox(&mut on, a.label()).changed() {
                        if on {
                            self.algos.push(a);
                        } else {
                            self.algos.retain(|x| *x != a);
                        }
                    }
                }
            });
            if ui.add_enabled(!running && !self.paths.is_empty(), egui::Button::new(RichText::new("Oblicz sumy").strong()).fill(ACCENT)).clicked() {
                let paths: Vec<PathBuf> = self.paths.iter().filter(|p| !p.trim().is_empty()).map(PathBuf::from).collect();
                let algos = self.algos.clone();
                self.rows.clear();
                sh.job.start("Liczenie sum…", self.tx.clone(), move |c| Msg::Compute(checksum::compute(&paths, &algos, c)));
            }
        });
        if let Some(e) = &self.error {
            ui.colored_label(ERR, e);
        }
        if !self.rows.is_empty() {
            card(ui, "Wyniki", |ui| {
                ui.horizontal(|ui| {
                    ui.label("Porównaj z sumą:");
                    path_edit(ui, &mut self.expected, "wklej sumę (CRC-32 / MD5 / SHA-1 / SHA-256 / SHA-512)", true, 0.0);
                });
                let det = checksum::detect_algo(&self.expected);
                if !self.expected.trim().is_empty() {
                    match det {
                        Some(a) => hint(ui, &format!("Rozpoznano: {}", a.label())),
                        None => {
                            ui.colored_label(WARN, "Nie rozpoznano sumy.");
                        }
                    }
                }
                egui::ScrollArea::vertical().max_height(360.0).id_salt("sums").show(ui, |ui| {
                    for r in &self.rows {
                        let m = if self.expected.trim().is_empty() { None } else { Some(checksum::match_hash(&self.expected, &r.hashes)) };
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&r.rel).strong());
                            ui.label(RichText::new(fmt_size(r.size)).weak());
                            if let Some(m) = &m {
                                if m.matched {
                                    ui.colored_label(OK, "ZGODNA");
                                } else if m.valid && m.error.is_empty() {
                                    ui.colored_label(ERR, "inna");
                                }
                            }
                        });
                        if let Some(e) = &r.error {
                            ui.colored_label(ERR, e);
                        }
                        for (k, v) in &r.hashes {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("   {:<8}", checksum::label_of(k))).monospace());
                                ui.add(egui::Label::new(RichText::new(v).monospace()).selectable(true));
                            });
                        }
                        ui.separator();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Zapisz listę:");
                    egui::ComboBox::from_id_salt("lalgo").selected_text(self.list_algo.label()).show_ui(ui, |ui| {
                        for a in checksum::ALL {
                            ui.selectable_value(&mut self.list_algo, a, a.label());
                        }
                    });
                    egui::ComboBox::from_id_salt("lfmt").selected_text(match self.list_fmt { ListFormat::Gnu => "sha256sum", ListFormat::Bsd => "BSD", ListFormat::Sfv => "SFV (CRC-32)" }).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.list_fmt, ListFormat::Gnu, "sha256sum");
                        ui.selectable_value(&mut self.list_fmt, ListFormat::Bsd, "BSD");
                        ui.selectable_value(&mut self.list_fmt, ListFormat::Sfv, "SFV (CRC-32)");
                    });
                    if ui.button("Zapisz…").clicked() {
                        let ext = match self.list_fmt { ListFormat::Sfv => "sfv", _ => "txt" };
                        if let Some(p) = save_file("Zapisz listę sum", "", &format!("sumy.{ext}"), &[("Lista sum", &["txt", "sha256", "md5", "sfv"])]) {
                            self.note = Some(match checksum::save_list(&self.rows, self.list_algo, self.list_fmt, Path::new(&p)) {
                                Ok(_) => format!("Zapisano: {p}"),
                                Err(e) => e.to_string(),
                            });
                        }
                    }
                });
                if let Some(n) = &self.note {
                    hint(ui, n);
                }
            });
        }
        card(ui, "Weryfikacja listy sum", |ui| {
            if ui.add_enabled(!running, egui::Button::new("Wybierz listę sum i sprawdź…")).clicked() {
                if let Some(p) = pick_file("Plik z listą sum", "", &[("Listy sum", &["txt", "sha256", "md5", "sha1", "sha512", "sfv"]), ("Wszystkie", &["*"])]) {
                    let lf = PathBuf::from(p);
                    self.list_res = None;
                    sh.job.start("Weryfikacja listy sum…", self.tx.clone(), move |c| Msg::List(checksum::verify_list(&lf, None, c)));
                }
            }
            if let Some(v) = &self.list_res {
                ui.colored_label(if v.ok { OK } else { WARN }, format!("zgodne {}, niezgodne {}, brak plików {}, nierozpoznane {}", v.ok_count, v.mismatch, v.missing, v.unknown));
                egui::ScrollArea::vertical().max_height(260.0).id_salt("lres").show(ui, |ui| {
                    for r in v.rows.iter().filter(|r| r.status != "ok").take(500) {
                        ui.label(RichText::new(format!("{} – {}", r.rel, match r.status { "mismatch" => "niezgodna suma", "missing" => "brak pliku", _ => "nierozpoznany algorytm" })).color(ERR));
                    }
                });
            }
        });
    }
}
