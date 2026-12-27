//! Toggleable Table of Contents panel (`T` shortcut) for EPUB chapters, PDF pages, Comic pages,
//! Markdown headings, and Video chapters.

use egui::{RichText, ScrollArea, Ui};

use crate::theme::Palette;

#[derive(Clone, Debug)]
pub struct TocEntry {
    pub label: String,
    pub indent: usize,
    pub active: bool,
    pub target: TocTarget,
}

#[derive(Clone, Debug)]
pub enum TocTarget {
    ComicPage(usize),
    PdfPage(usize),
    EpubChapter(usize),
    TextLine(usize),
    VideoTime(f64),
}

pub fn show_toc_panel(ui: &mut Ui, palette: &Palette, title: &str, items: &[TocEntry]) -> Option<TocTarget> {
    let mut picked = None;

    ui.horizontal(|ui| {
        ui.label(RichText::new(title).strong().color(palette.accent));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(format!("{}", items.len())).small().color(palette.text_muted));
        });
    });
    ui.separator();

    if items.is_empty() {
        ui.label(RichText::new("No Table of Contents for this item.").color(palette.text_muted));
        return None;
    }

    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for item in items {
            let pad = (item.indent as f32) * 10.0;
            ui.horizontal(|ui| {
                if pad > 0.0 {
                    ui.add_space(pad);
                }
                if ui.selectable_label(item.active, &item.label).clicked() {
                    picked = Some(item.target.clone());
                }
            });
        }
    });

    picked
}
