//! `fb`: Native Rust desktop GUI for File Browser (egui + fbcore).
//!
//! Usage:
//!   fb [FOLDER]
//!   fb --help
//!   fb --version

mod app;
mod backend;
mod monitors;
mod office;
mod panels;
mod theme;
mod thumbs;
mod types;
mod update;
mod viewers;

const ICON_ICO: &[u8] = include_bytes!("../../installer/filebrowser.ico");

const HELP: &str = "File Browser (Native Rust GUI)

Usage: fb [FOLDER]

Opens a native desktop window (egui + fbcore) for FOLDER (defaults to Z:\\ if
available, else test-files, else the current directory). No web browser or
WebView2 required.

Shortcuts:
  Z                Full-screen full-page Zen mode (hides panels & toolbars)
  PgDn / PgUp      Next / Previous image or page (stays full-screen in Z mode)
  P / . / , / 0    Discovered panels: toggle / next / prev / first (Comic & PDF)
  Left / Right     Previous / Next panel (in panel mode) or page / image
  1 / D / C        Single-page / Double-page / Cover mode
  L / R / T        Toggle Explorer / Inspector / Table of Contents panels
  F                Toggle fullscreen
  + / -            Zoom in / out
  Ctrl+O           Switch root folder

At startup fb installs a newer release from GitHub if there is one (set FB_NO_UPDATE to skip).
";

fn load_window_icon() -> Option<egui::IconData> {
    // Extract the embedded 256px PNG frame from the multi-size ICO
    let count = u16::from_le_bytes([*ICON_ICO.get(4)?, *ICON_ICO.get(5)?]) as usize;
    let png_bytes = (0..count)
        .filter_map(|i| {
            let e = ICON_ICO.get(6 + 16 * i..22 + 16 * i)?;
            let size = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
            let offset = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
            let data = ICON_ICO.get(offset..offset + size)?;
            let width = if e[0] == 0 { 256 } else { e[0] as u32 };
            data.starts_with(b"\x89PNG").then_some((width, data))
        })
        .max_by_key(|(w, _)| *w)
        .map(|(_, d)| d)?;

    let img = image::load_from_memory(png_bytes).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{}", HELP);
        return Ok(());
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("fb {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    update::clean_up();

    let initial_folder = args.into_iter().find(|a| !a.starts_with('-'));

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("File Browser")
        .with_inner_size([1380.0, 860.0])
        .with_min_inner_size([760.0, 500.0])
        .with_maximized(true);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "File Browser",
        options,
        Box::new(move |_cc| Ok(Box::new(app::FileBrowserApp::new(initial_folder)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_embedded_window_icon() {
        let icon = load_window_icon().expect("embedded icon should decode");
        assert!(icon.width >= 64 && icon.height >= 64);
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
    }
}
