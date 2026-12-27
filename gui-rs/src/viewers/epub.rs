//! Native EPUB e-book reader with cover view, chapter navigation, clean HTML-to-block rendering,
//! single/double-chapter mode, and adjustable typography.

use std::sync::OnceLock;

use egui::{ColorImage, Context, RichText, ScrollArea, TextureHandle, TextureOptions, Ui};
use regex::Regex;

use crate::theme::Palette;
use crate::types::EpubBook;

#[derive(Clone, Debug)]
pub enum TextBlock {
    Heading(String),
    Paragraph(String),
    Quote(String),
    ListItem(String),
}

pub struct EpubViewer {
    pub path: String,
    pub book: Option<EpubBook>,
    pub cover: Option<TextureHandle>,
    pub loading: bool,
    pub error: Option<String>,
    pub chapter_idx: usize,
    pub font_size: f32,
    pub double_chapter: bool,
    pub show_cover: bool,
    parsed_chapters: Vec<Vec<TextBlock>>,
}

pub enum EpubAction {
    None,
    ToggleToc,
    OpenExternal,
}

impl EpubViewer {
    pub fn new(path: String) -> Self {
        Self {
            path,
            book: None,
            cover: None,
            loading: true,
            error: None,
            chapter_idx: 0,
            font_size: 16.0,
            double_chapter: false,
            show_cover: false,
            parsed_chapters: Vec::new(),
        }
    }

    pub fn set_book(&mut self, book: EpubBook) {
        self.parsed_chapters = book
            .chapters
            .iter()
            .map(|c| html_to_blocks(&c.content))
            .collect();
        self.book = Some(book);
        self.loading = false;
        self.error = None;
        self.chapter_idx = 0;
    }

    pub fn set_cover(&mut self, ctx: &Context, img: ColorImage) {
        self.cover = Some(ctx.load_texture(format!("epub-cover:{}", self.path), img, TextureOptions::LINEAR));
    }

    pub fn next_chapter(&mut self) {
        let len = self.book.as_ref().map(|b| b.chapters.len()).unwrap_or(0);
        if len == 0 {
            return;
        }
        let step = if self.double_chapter { 2 } else { 1 };
        self.chapter_idx = (self.chapter_idx + step).min(len - 1);
    }

    pub fn prev_chapter(&mut self) {
        let step = if self.double_chapter { 2 } else { 1 };
        self.chapter_idx = self.chapter_idx.saturating_sub(step);
    }

    pub fn show(&mut self, ui: &mut Ui, palette: &Palette) -> EpubAction {
        let mut action = EpubAction::None;

        if self.loading {
            ui.centered_and_justified(|ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Loading EPUB...");
                });
            });
            return action;
        }
        if let Some(err) = &self.error {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(format!("EPUB error: {}", err)).color(palette.danger));
            });
            return action;
        }

        let Some(book) = self.book.clone() else {
            return action;
        };
        let total = book.chapters.len();

        // Slim reading toolbar
        ui.horizontal_wrapped(|ui| {
            if ui.button("◀ Prev").clicked() {
                self.prev_chapter();
            }
            ui.label(format!(
                "Ch. {} / {}  —  {}",
                self.chapter_idx + 1,
                total,
                book.title
            ));
            if ui.button("Next ▶").clicked() {
                self.next_chapter();
            }
            ui.separator();
            if ui.button("A−").clicked() {
                self.font_size = (self.font_size - 1.5).max(11.0);
            }
            if ui.button("A+").clicked() {
                self.font_size = (self.font_size + 1.5).min(28.0);
            }
            if ui.selectable_label(self.double_chapter, "2-Col").clicked() {
                self.double_chapter = !self.double_chapter;
            }
            if self.cover.is_some() && ui.selectable_label(self.show_cover, "Cover").clicked() {
                self.show_cover = !self.show_cover;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("External").clicked() {
                    action = EpubAction::OpenExternal;
                }
                if ui.small_button("TOC (T)").clicked() {
                    action = EpubAction::ToggleToc;
                }
            });
        });
        ui.separator();

        if self.show_cover {
            if let Some(tex) = &self.cover {
                ui.vertical_centered(|ui| {
                    ui.add_space(12.0);
                    let max_h = (ui.available_height() - 80.0).max(200.0);
                    let sz = tex.size_vec2();
                    let scale = (max_h / sz.y.max(1.0)).min((ui.available_width() * 0.7) / sz.x.max(1.0));
                    ui.image((tex.id(), sz * scale));
                    ui.add_space(8.0);
                    ui.heading(&book.title);
                    if let Some(author) = &book.creator {
                        ui.label(RichText::new(author).color(palette.text_muted));
                    }
                });
                return action;
            }
        }

        if self.double_chapter && self.chapter_idx + 1 < total {
            ui.columns(2, |cols| {
                render_chapter_column(
                    &mut cols[0],
                    palette,
                    &book.chapters[self.chapter_idx].title,
                    &self.parsed_chapters[self.chapter_idx],
                    self.font_size,
                    "epub_col_l",
                );
                render_chapter_column(
                    &mut cols[1],
                    palette,
                    &book.chapters[self.chapter_idx + 1].title,
                    &self.parsed_chapters[self.chapter_idx + 1],
                    self.font_size,
                    "epub_col_r",
                );
            });
        } else if let Some(ch) = book.chapters.get(self.chapter_idx) {
            render_chapter_column(
                ui,
                palette,
                &ch.title,
                &self.parsed_chapters[self.chapter_idx],
                self.font_size,
                "epub_single",
            );
        }

        action
    }
}

fn render_chapter_column(
    ui: &mut Ui,
    palette: &Palette,
    title: &str,
    blocks: &[TextBlock],
    font_size: f32,
    id: &str,
) {
    ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(8.0);
            let max_w = ui.available_width().min(760.0);
            ui.set_max_width(max_w);
            ui.label(RichText::new(title).size(font_size + 6.0).strong().color(palette.accent));
            ui.add_space(10.0);

            for block in blocks {
                match block {
                    TextBlock::Heading(t) => {
                        ui.add_space(10.0);
                        ui.label(RichText::new(t).size(font_size + 3.0).strong().color(palette.text_primary));
                        ui.add_space(4.0);
                    }
                    TextBlock::Paragraph(t) => {
                        ui.label(RichText::new(t).size(font_size).color(palette.text_primary));
                        ui.add_space(8.0);
                    }
                    TextBlock::Quote(t) => {
                        ui.indent("quote", |ui| {
                            ui.label(RichText::new(t).size(font_size - 0.5).italics().color(palette.text_muted));
                        });
                        ui.add_space(6.0);
                    }
                    TextBlock::ListItem(t) => {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("•").size(font_size).color(palette.accent));
                            ui.label(RichText::new(t).size(font_size).color(palette.text_primary));
                        });
                        ui.add_space(4.0);
                    }
                }
            }
            ui.add_space(24.0);
        });
}

/// Convert cleaned chapter HTML into structured readable blocks.
pub fn html_to_blocks(html: &str) -> Vec<TextBlock> {
    static BLOCK_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    static WS_RE: OnceLock<Regex> = OnceLock::new();

    let block_re = BLOCK_RE.get_or_init(|| {
        Regex::new(r"(?is)<(h[1-6]|p|blockquote|li|div)[^>]*>(.*?)</(?:h[1-6]|p|blockquote|li|div)>").unwrap()
    });
    let tag_re = TAG_RE.get_or_init(|| Regex::new(r"(?s)<[^>]+>").unwrap());
    let ws_re = WS_RE.get_or_init(|| Regex::new(r"\s+").unwrap());

    let clean = |raw: &str| -> String {
        let no_tags = tag_re.replace_all(raw, " ");
        ws_re.replace_all(no_tags.trim(), " ").into_owned()
    };

    let mut out = Vec::new();
    for cap in block_re.captures_iter(html) {
        let tag = cap[1].to_ascii_lowercase();
        let text = clean(&cap[2]);
        if text.is_empty() {
            continue;
        }
        if tag.starts_with('h') {
            out.push(TextBlock::Heading(text));
        } else if tag == "blockquote" {
            out.push(TextBlock::Quote(text));
        } else if tag == "li" {
            out.push(TextBlock::ListItem(text));
        } else {
            out.push(TextBlock::Paragraph(text));
        }
    }
    if out.is_empty() {
        let fallback = clean(html);
        if !fallback.is_empty() {
            out.push(TextBlock::Paragraph(fallback));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_html_blocks() {
        let blocks = html_to_blocks("<h1>Intro</h1><p>Hello <b>world</b>.</p><blockquote>Note</blockquote>");
        assert_eq!(blocks.len(), 3);
        assert!(matches!(&blocks[0], TextBlock::Heading(s) if s == "Intro"));
        assert!(matches!(&blocks[1], TextBlock::Paragraph(s) if s == "Hello world ."));
        assert!(matches!(&blocks[2], TextBlock::Quote(s) if s == "Note"));
    }
}
