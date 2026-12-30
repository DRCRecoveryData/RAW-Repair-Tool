# RAW Repair Tool

A cross-platform desktop application for repairing corrupted RAW image files using a valid reference file. Built with Rust and egui.

![Rust](https://img.shields.io/badge/Rust-1.70%2B-orange)
![egui](https://img.shields.io/badge/egui-0.29-blue)
![License](https://img.shields.io/badge/License-MIT-yellow)

---

## Overview

**RAW Repair Tool** reconstructs damaged or partially overwritten RAW files by splicing a valid file header from a reference image with the still-intact data body of the corrupted file. It supports the most common consumer RAW families:

| Family | Extension | Camera brands |
|--------|-----------|---------------|
| Canon RAW 2 | `.CR2` | Canon |
| Sony RAW | `.ARW` | Sony |
| Nikon RAW | `.NEF` | Nikon |
| Adobe DNG | `.DNG` | Various |
| Olympus RAW | `.ORF` | Olympus |
| Pentax RAW | `.PEF` | Pentax |
| Panasonic RAW | `.RW2` | Panasonic |
| Samsung RAW | `.SRW` | Samsung |
| Fujifilm RAW | `.RAF` | Fujifilm |

The tool auto-detects the target format from the reference file you select — no manual format switching required.

---

## Features

- **Automatic format detection** — reads the reference file extension to determine the repair algorithm.
- **Batch processing** — repairs every encrypted file found in the selected folder in one run.
- **Optional TIFF conversion** — repaired RAW files can be post-processed and exported as 16-bit TIFF via `dcraw` (camera white balance, high-quality interpolation).
- **Live progress bar** — tracks how many files have been processed.
- **Timestamped log console** — shows per-file success, failure, and TIFF conversion messages.
- **Cancel support** — abort a running batch at any time.
- **Cross-platform** — runs on Windows, macOS, and Linux.

---

## Requirements

- **Rust 1.70 or newer** (for building from source)
- A valid, uncorrupted RAW file to use as the reference (same camera model and format as the corrupted files).
- **dcraw** (optional, for TIFF conversion) — place `dcraw`/`dcraw.exe` in `PATH`, or install Magnet AXIOM (which ships `dcraw.exe`).

---

## Installation

### 1. Clone the repository

```bash
git clone https://github.com/DRCRecoveryData/RAW-Repair-Tool.git
cd RAW-Repair-Tool
git checkout rust-port
```

### 2. Build

```bash
cd rust
cargo build --release
```

The binary will be at `rust/target/release/raw-repair-tool.exe` (Windows) or `rust/target/release/raw-repair-tool`.

### 3. Run

```bash
cargo run --release
```

---

## Usage

1. **Select the reference file** — click **Browse** next to *Reference File* and pick a valid, uncorrupted RAW file. The extension determines which repair algorithm runs.
2. **Select the encrypted folder** — click **Browse** next to *Encrypted Folder* and pick the directory containing the corrupted files (named `*.ext.*`).
3. **Enable TIFF conversion** *(optional)* — tick *Convert repaired files to TIFF* and choose an output folder.
4. **Click Start Repair** — the worker thread begins processing every matching file in the folder.
5. **Monitor progress** — the progress bar shows overall completion, and the log console prints per-file status.
6. **Collect results** — repaired files are written to a `Repaired/` subfolder inside the encrypted folder. If TIFF conversion was enabled, TIFFs are saved to the folder you selected.

To abort a running job, click **Cancel**. The current file finishes, then the worker stops.

---

## How It Works

### CR2 repair

CR2 files are TIFF-based containers with a proprietary header block before the IFD0 table. The repair logic:

1. Reads the reference CR2 and locates the last JPEG-end marker sequence (`FF D8 FF C4`).
2. Takes the reference header up to that marker and zeroes bytes `0x62–0x65` (a Canon-specific field that must be blanked).
3. Reads the corrupted file, keeps everything from the same marker onward (the intact image body).
4. Concatenates: **reference header** + **corrupted body**.

### ARW / NEF / other TIFF-based repair

Sony ARW, Nikon NEF, and other TIFF-derived RAWs use a different trailer layout. The repair logic:

1. Scans the reference file for the last `FF D9 00 00` marker and records its offset.
2. Scans the corrupted file for the same marker and records its offset.
3. Writes the reference bytes up to the marker.
4. If the corrupted marker comes *before* the reference end, pads with zero bytes to align the two streams.
5. Appends the corrupted data from its marker to the end of the file.

### TIFF conversion

After a successful repair, `dcraw` decodes the reconstructed RAW into a 16-bit TIFF using camera white balance and high-quality interpolation:

```bash
dcraw -w -q 3 -6 -T -O output.tiff repaired.raw
```

---

## Project Structure

```
RAW-Repair-Tool/
├── Images/
├── rust/
│   ├── Cargo.toml
│   └── src/
│       └── main.rs       # Main application (egui GUI + repair logic)
├── README.md
└── LICENSE
```

---

## Technologies Used

- **Rust** — application language
- **egui / eframe** — immediate-mode GUI framework
- **rfd** — native file dialogs
- **walkdir** — recursive file traversal
- **dcraw** — RAW decoding and TIFF conversion

---

## Known Limitations

- Heavily truncated files (missing image body) may not be recoverable; only the header can be rebuilt.
- Marker-based splice assumes the reference and corrupted files share the same camera model/firmware and shooting settings.
- Batch processing uses a single reference file; all corrupted files must be the same format and from the same camera model.

---

## Contributing

Contributions, bug reports, and feature requests are welcome.

1. Fork the repository.
2. Create a feature branch (`git checkout -b feature/my-improvement`).
3. Commit your changes with a clear message.
4. Open a pull request describing what you changed and why.

---

## License

This project is provided as-is for personal and professional recovery use. See the repository for license details.

---

## Acknowledgements

- [LibRaw](https://www.libraw.org/) / `dcraw` — the underlying RAW decoding libraries
- [egui](https://github.com/emilk/egui) — immediate-mode GUI framework for Rust
