use std::fs;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;

use eframe::egui;
use rfd::FileDialog;
use walkdir::WalkDir;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    CR2,
    ARW,
    NEF,
}

fn detect_format(reference_path: &Path) -> Option<Format> {
    let ext = reference_path.extension()?.to_str()?.to_uppercase();
    match ext.as_str() {
        "CR2" | "CR3" => Some(Format::CR2),
        "ARW" | "NEF" | "DNG" | "ORF" | "PEF" | "RW2" | "SRW" | "RAF" | "RAW" => Some(Format::ARW),
        _ => None,
    }
}

fn rfind(data: &[u8], pattern: &[u8]) -> isize {
    if pattern.is_empty() || pattern.len() > data.len() {
        return -1;
    }
    data.windows(pattern.len())
        .rposition(|w| w == pattern)
        .map(|p| p as isize)
        .unwrap_or(-1)
}

fn find_dcraw() -> Option<PathBuf> {
    // Check PATH first
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            for name in ["dcraw.exe", "dcraw"] {
                let cand = dir.join(name);
                if cand.is_file() { return Some(cand); }
            }
        }
    }
    // Common install locations
    let candidates = [
        r"C:\Magnet AXIOM\AXIOM Process\dcraw.exe",
        r"C:\Program Files\dcraw\dcraw.exe",
        r"C:\Program Files (x86)\dcraw\dcraw.exe",
        r"C:\dcraw\dcraw.exe",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.is_file() { return Some(p); }
    }
    None
}

fn raw_bounds(path: &Path) -> Result<(u64, u64), String> {
    let data = fs::read(path).map_err(|e| e.to_string())?;
    let offset = rfind(&data, b"\xFF\xD9\x00\x00");
    let start = if offset != -1 { offset as u64 } else { 0 };
    Ok((start, data.len() as u64))
}

fn repair_cr2(reference: &Path, encrypted: &Path, output: &Path) -> Result<(), String> {
    let ref_buf = fs::read(reference).map_err(|e| e.to_string())?;
    let pos = rfind(&ref_buf, b"\xFF\xD8\xFF\xC4");
    let header_end = if pos != -1 { pos as usize } else { ref_buf.len() };
    let mut header = ref_buf[..header_end].to_vec();
    if header.len() > 0x65 {
        header[0x62..0x65].copy_from_slice(b"\0\0\0");
    }

    let enc_buf = fs::read(encrypted).map_err(|e| e.to_string())?;
    let pos = rfind(&enc_buf, b"\xFF\xD8\xFF\xC4");
    let body_start = if pos != -1 { pos as usize } else { 0 };
    let body = &enc_buf[body_start..];

    let mut out = Vec::with_capacity(header.len() + body.len());
    out.extend_from_slice(&header);
    out.extend_from_slice(body);

    fs::write(output, &out).map_err(|e| e.to_string())?;
    Ok(())
}

fn repair_arw_nef(reference: &Path, encrypted: &Path, output: &Path) -> Result<(), String> {
    let (ref_end, _ref_len) = raw_bounds(reference)?;
    let (corrupt_start, corrupt_end) = raw_bounds(encrypted)?;

    let mut ref_file = fs::File::open(reference).map_err(|e| e.to_string())?;
    let mut corrupt_file = fs::File::open(encrypted).map_err(|e| e.to_string())?;
    let mut output_file = fs::File::create(output).map_err(|e| e.to_string())?;

    let mut ref_prefix = vec![0u8; ref_end as usize];
    ref_file.read_exact(&mut ref_prefix).map_err(|e| e.to_string())?;
    output_file.write_all(&ref_prefix).map_err(|e| e.to_string())?;

    if corrupt_start < ref_end {
        let pad = ref_end - corrupt_start;
        output_file.write_all(&vec![0u8; pad as usize]).map_err(|e| e.to_string())?;
    }

    corrupt_file.seek(SeekFrom::Start(corrupt_start)).map_err(|e| e.to_string())?;
    let mut corrupt_tail = vec![0u8; (corrupt_end - corrupt_start) as usize];
    corrupt_file.read_exact(&mut corrupt_tail).map_err(|e| e.to_string())?;
    output_file.write_all(&corrupt_tail).map_err(|e| e.to_string())?;

    Ok(())
}

fn repair_file(fmt: Format, encrypted: &Path, reference: &Path, output: &Path) -> Result<(), String> {
    match fmt {
        Format::CR2 => repair_cr2(reference, encrypted, output),
        Format::ARW | Format::NEF => repair_arw_nef(reference, encrypted, output),
    }
}

fn list_encrypted_files(folder: &Path, ext: &str) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let needle = format!(".{}.", ext.to_lowercase());
    for entry in WalkDir::new(folder)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
    {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.contains(&needle) {
            out.push(entry.path().to_path_buf());
        }
    }
    out.sort();
    Ok(out)
}

enum Msg {
    Log(String),
    Progress(f32),
    Finished(Result<String, String>),
}

struct App {
    reference_path: Option<PathBuf>,
    encrypted_folder: Option<PathBuf>,
    convert_to_tiff: bool,
    tiff_folder: Option<PathBuf>,
    format: Option<Format>,
    log: Vec<String>,
    progress: f32,
    status: String,
    running: bool,
    tx: Option<mpsc::Sender<Msg>>,
    rx: Option<mpsc::Receiver<Msg>>,
}

impl Default for App {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            reference_path: None,
            encrypted_folder: None,
            convert_to_tiff: false,
            tiff_folder: None,
            format: None,
            log: Vec::new(),
            progress: 0.0,
            status: "Ready.".to_string(),
            running: false,
            tx: Some(tx),
            rx: Some(rx),
        }
    }
}

impl App {
    fn log(&mut self, msg: impl Into<String>) {
        self.log.push(msg.into());
    }

    fn start_repair(&mut self) {
        let reference = self.reference_path.clone().expect("reference set");
        let folder = self.encrypted_folder.clone().expect("folder set");
        let fmt = self.format.expect("format detected");
        let convert = self.convert_to_tiff;
        let tiff_folder = self.tiff_folder.clone();
        let tx = self.tx.take().expect("channel tx");

        self.running = true;
        self.progress = 0.0;
        self.status = "Processing…".to_string();
        self.log.clear();

        thread::spawn(move || {
            let _ = tx.send(Msg::Log(format!("Detected format: {:?}", fmt)));

            let repaired_folder = folder.join("Repaired");
            if let Err(e) = std::fs::create_dir_all(&repaired_folder) {
                let _ = tx.send(Msg::Finished(Err(format!("Cannot create Repaired folder: {}", e))));
                return;
            }
            if convert {
                if let Some(tf) = &tiff_folder {
                    let _ = std::fs::create_dir_all(tf);
                }
            }

            let ext = reference
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("raw")
                .to_lowercase();

            let files = match list_encrypted_files(&folder, &ext) {
                Ok(f) => f,
                Err(e) => {
                    let _ = tx.send(Msg::Finished(Err(e)));
                    return;
                }
            };
            if files.is_empty() {
                let _ = tx.send(Msg::Finished(Ok(format!("No {}-encrypted files found.", ext.to_uppercase()))));
                return;
            }

            let total = files.len();
            let _ = tx.send(Msg::Log(format!("Found {} {} file(s) to process.", total, ext.to_uppercase())));

            for (i, enc) in files.iter().enumerate() {
                let base = enc.file_name().unwrap().to_string_lossy().to_string();
                let file_name = base
                    .rsplit_once(&format!(".{}", ext.to_lowercase()))
                    .map(|(h, _)| h.to_string())
                    .unwrap_or(base.clone());

                let progress = ((i + 1) as f32 / total as f32) * 100.0;
                let _ = tx.send(Msg::Progress(progress));
                let _ = tx.send(Msg::Log(format!("[{}/{}] Processing {}...", i + 1, total, file_name)));

                let out_path = repaired_folder.join(format!("{}.{}", file_name, ext));
                let res = repair_file(fmt, enc, &reference, &out_path);
                if let Err(e) = res {
                    let _ = tx.send(Msg::Log(format!("  ✗ Repair failed for {}: {}", file_name, e)));
                    continue;
                }
                let _ = tx.send(Msg::Log(format!("  ✓ Repaired → {}", out_path.display())));

                if convert {
                    if let Some(tf) = &tiff_folder {
                        let tiff_path = tf.join(format!("{}.TIFF", file_name));
                        match convert_to_tiff(&out_path, &tiff_path) {
                            Ok(()) => {
                                let _ = tx.send(Msg::Log(format!("  ✓ TIFF saved → {}", tiff_path.display())));
                            }
                            Err(e) => {
                                let _ = tx.send(Msg::Log(format!("  ✗ TIFF conversion failed: {}", e)));
                            }
                        }
                    }
                }
            }

            let mut msg = format!("Repaired files saved to:\n{}", repaired_folder.display());
            if convert {
                if let Some(tf) = &tiff_folder {
                    msg.push_str(&format!("\n\nTIFF files saved to:\n{}", tf.display()));
                }
            }
            let _ = tx.send(Msg::Finished(Ok(msg)));
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let messages: Vec<Msg> = if let Some(rx) = &self.rx {
            rx.try_iter().collect()
        } else {
            Vec::new()
        };
        for msg in messages {
            match msg {
                Msg::Log(line) => self.log(line),
                Msg::Progress(p) => self.progress = p,
                Msg::Finished(res) => {
                    self.running = false;
                    match res {
                        Ok(msg) => { self.status = "Done.".to_string(); self.log(msg); }
                        Err(e) => { self.status = "Finished with issues.".to_string(); self.log(format!("ERROR: {}", e)); }
                    }
                }
            }
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical_centered(|ui| { ui.heading("RAW File Repair Tool"); });
            ui.label("Repair corrupted RAW files (CR2 · ARW · NEF) using a valid reference file.");
            ui.separator();

            egui::Grid::new("inputs").num_columns(3).spacing([20.0, 10.0]).show(ui, |ui| {
                ui.label("Reference File:");
                if ui.add_enabled(!self.running, egui::Button::new("Browse…")).clicked() {
                    if let Some(path) = FileDialog::new().add_filter("RAW files", &["cr2", "arw", "nef"]).pick_file() {
                        self.reference_path = Some(path.clone());
                        self.format = detect_format(&path);
                    }
                }
                ui.end_row();

                ui.label("Encrypted Folder:");
                if ui.add_enabled(!self.running, egui::Button::new("Browse…")).clicked() {
                    if let Some(folder) = FileDialog::new().pick_folder() {
                        self.encrypted_folder = Some(folder);
                    }
                }
                ui.end_row();

                ui.label("TIFF Output Folder:");
                ui.add_enabled(!self.running, egui::Checkbox::new(&mut self.convert_to_tiff, "Convert repaired files to TIFF"));
                if self.convert_to_tiff && self.tiff_folder.is_none() {
                    if ui.add_enabled(!self.running, egui::Button::new("Browse…")).clicked() {
                        if let Some(folder) = FileDialog::new().pick_folder() {
                            self.tiff_folder = Some(folder);
                        }
                    }
                }
                ui.end_row();
            });

            if self.convert_to_tiff && self.tiff_folder.is_none() {
                ui.colored_label(egui::Color32::from_rgb(255, 160, 120), "TIFF folder not selected.");
            }

            ui.separator();

            egui::Grid::new("actions").num_columns(3).spacing([10.0, 0.0]).show(ui, |ui| {
                let repair_clicked = ui.add_enabled(
                    !self.running && self.reference_path.is_some() && self.encrypted_folder.is_some(),
                    egui::Button::new("Start Repair").min_size(egui::vec2(120.0, 36.0)),
                ).clicked();
                let cancel_clicked = ui.add_enabled(self.running, egui::Button::new("Cancel").min_size(egui::vec2(80.0, 36.0))).clicked();
                let clear_clicked = ui.add_enabled(!self.running, egui::Button::new("Clear Log").min_size(egui::vec2(100.0, 36.0))).clicked();

                if clear_clicked {
                    self.log.clear();
                    self.progress = 0.0;
                    self.status = "Ready.".to_string();
                }
                if repair_clicked { self.start_repair(); }
                if cancel_clicked { self.status = "Cancelling…".to_string(); }
                ui.end_row();
            });

            ui.add_space(8.0);
            ui.add(egui::ProgressBar::new(self.progress));
            ui.label(&self.status);

            ui.separator();
            ui.label("Log:");
            egui::ScrollArea::vertical().auto_shrink([false; 2]).max_height(260.0).show(ui, |ui| {
                for line in &self.log { ui.monospace(line); }
            });

            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        });
    }
}

fn convert_to_tiff(input: &Path, output: &Path) -> Result<(), String> {
    let dcraw = find_dcraw().ok_or_else(|| r"dcraw not found. Install dcraw or place it in PATH / C:\Magnet AXIOM\AXIOM Process.".to_string())?;
    let out = std::process::Command::new(&dcraw)
        .arg("-w")
        .arg("-q")
        .arg("3")
        .arg("-6")
        .arg("-T")
        .arg("-O")
        .arg(output)
        .arg(input)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("dcraw failed: {}", stderr.trim()));
    }
    if !output.is_file() {
        return Err("dcraw did not produce output file.".to_string());
    }
    Ok(())
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([700.0, 720.0])
            .with_min_inner_size([640.0, 620.0])
            .with_title("RAW Repair Tool"),
        ..Default::default()
    };
    eframe::run_native("RAW Repair Tool", options, Box::new(|_cc| Ok(Box::<App>::default())))
}
