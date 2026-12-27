//! PDF document viewer backed by `fbcore::media::pdf` (Poppler `pdftoppm` / Ghostscript).
//! Supports double-page & cover mode, high-DPI rendering, and discovered-panel zoom navigation
//! (`Z`, `.`, `,`, `0`) via `fbcore::panels`.

use std::collections::{HashMap, HashSet, VecDeque};

use egui::{ColorImage, Context, Pos2, Rect, RichText, Sense, TextureHandle, TextureOptions, Ui, Vec2};

use crate::theme::Palette;
use crate::types::PanelDetection;
use crate::viewers::archive::ArchiveViewer;
use crate::viewers::comic::{draw_panel_crop, draw_panel_hud, draw_panel_overlay};
use crate::viewers::image::{draw_fitted_texture, FitMode};

const MAX_PDF_CACHE: usize = 12;

/// Extracted copy of a PDF stored in an archive, deleted when its viewer closes.
pub struct TempPdf(pub std::path::PathBuf);

impl Drop for TempPdf {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Where a PDF opened from inside an archive came from, to step between entries and go back.
pub struct ArchiveOrigin {
    pub viewer: Box<ArchiveViewer>,
    pub entry_path: String,
    pub _file: TempPdf,
}

pub struct PdfViewer {
    pub origin: Option<ArchiveOrigin>,
    pub path: String,
    pub total_pages: usize,
    pub loading_info: bool,
    pub error: Option<String>,
    pub current_page: usize,
    pub page_input: String,
    pub double_page: bool,
    pub cover_mode: bool,
    pub zoom: f32,
    pub fit: FitMode,
    pub pan: Vec2,
    pub dpi: u32,
    /// Guided panel-by-panel reading (`Z` toggles full-page <-> panel zoom)
    pub panel_mode: bool,
    pub panel_index: usize,
    pub land_on_last_panel: bool,
    pub show_panel_boxes: bool,
    pub panels: HashMap<usize, PanelDetection>,
    pub panel_loading: HashSet<usize>,
    pub textures: HashMap<usize, TextureHandle>,
    pub raw_pages: HashMap<usize, Vec<u8>>,
    pub tex_order: VecDeque<usize>,
    pub inflight: HashSet<usize>,
}

pub enum PdfAction {
    None,
    RequestPage { page: usize, dpi: u32 },
    DetectPanels { page: usize, raw: Vec<u8> },
    ToggleToc,
    OpenExternal,
    BackToArchive,
    /// Previous (-1) or next (+1) PDF in the folder or archive
    Sibling(isize),
}

impl PdfViewer {
    pub fn new(path: String) -> Self {
        Self {
            origin: None,
            path,
            total_pages: 0,
            loading_info: true,
            error: None,
            current_page: 1,
            page_input: "1".into(),
            double_page: true,
            cover_mode: true,
            zoom: 1.0,
            fit: FitMode::FitPage,
            pan: Vec2::ZERO,
            dpi: 150,
            panel_mode: false,
            panel_index: 0,
            land_on_last_panel: false,
            show_panel_boxes: false,
            panels: HashMap::new(),
            panel_loading: HashSet::new(),
            textures: HashMap::new(),
            raw_pages: HashMap::new(),
            tex_order: VecDeque::new(),
            inflight: HashSet::new(),
        }
    }

    pub fn set_total_pages(&mut self, pages: usize) {
        self.loading_info = false;
        self.error = None;
        self.total_pages = pages.max(1);
        self.current_page = 1;
        self.page_input = "1".into();
    }

    pub fn insert_page(&mut self, ctx: &Context, page: usize, img: ColorImage, raw: Vec<u8>) {
        self.inflight.remove(&page);
        let tex = ctx.load_texture(format!("pdf:{}:{}", self.path, page), img, TextureOptions::LINEAR);
        self.textures.insert(page, tex);
        self.raw_pages.insert(page, raw);
        self.tex_order.retain(|&p| p != page);
        self.tex_order.push_back(page);
        while self.tex_order.len() > MAX_PDF_CACHE {
            if let Some(old) = self.tex_order.pop_front() {
                self.textures.remove(&old);
                self.raw_pages.remove(&old);
            }
        }
    }

    pub fn set_panels(&mut self, page: usize, det: PanelDetection) {
        self.panel_loading.remove(&page);
        let count = det.panels.len();
        self.panels.insert(page, det);
        if page == self.current_page {
            if self.land_on_last_panel {
                self.panel_index = count.saturating_sub(1);
                self.land_on_last_panel = false;
            } else if count > 0 {
                self.panel_index = self.panel_index.min(count - 1);
            }
        }
    }

    /// `Z`: toggle between full-page view and zoomed panel mode (starts at panel 1).
    pub fn toggle_zoom(&mut self) {
        if self.panel_mode {
            self.exit_panel_mode();
        } else {
            self.enter_panel_mode(0);
        }
    }

    pub fn enter_panel_mode(&mut self, index: usize) {
        self.panel_mode = true;
        self.panel_index = index;
        self.land_on_last_panel = false;
        self.fit = FitMode::FitPage;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
    }

    pub fn exit_panel_mode(&mut self) {
        self.panel_mode = false;
        self.land_on_last_panel = false;
        self.fit = FitMode::FitPage;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
    }

    pub fn next_panel(&mut self) {
        if self.total_pages == 0 {
            return;
        }
        if !self.panel_mode {
            self.enter_panel_mode(0);
            return;
        }
        if let Some(det) = self.panels.get(&self.current_page) {
            if self.panel_index + 1 < det.panels.len() {
                self.panel_index += 1;
                self.pan = Vec2::ZERO;
                return;
            }
        }
        if self.current_page < self.total_pages {
            self.current_page += 1;
            self.panel_index = 0;
            self.land_on_last_panel = false;
            self.page_input = self.current_page.to_string();
            self.pan = Vec2::ZERO;
        }
    }

    pub fn prev_panel(&mut self) {
        if self.total_pages == 0 {
            return;
        }
        if !self.panel_mode {
            self.enter_panel_mode(0);
            return;
        }
        if self.panel_index > 0 {
            self.panel_index -= 1;
            self.pan = Vec2::ZERO;
            return;
        }
        if self.current_page > 1 {
            self.current_page -= 1;
            self.page_input = self.current_page.to_string();
            self.pan = Vec2::ZERO;
            if let Some(det) = self.panels.get(&self.current_page) {
                self.panel_index = det.panels.len().saturating_sub(1);
                self.land_on_last_panel = false;
            } else {
                self.panel_index = 0;
                self.land_on_last_panel = true;
            }
        }
    }

    pub fn first_panel(&mut self) {
        if self.total_pages == 0 {
            return;
        }
        self.enter_panel_mode(0);
    }

    pub fn visible_pages(&self) -> Vec<usize> {
        if self.total_pages == 0 {
            return Vec::new();
        }
        let p = self.current_page.clamp(1, self.total_pages);
        if self.panel_mode || !self.double_page || (self.cover_mode && p == 1) {
            return vec![p];
        }
        if p < self.total_pages {
            vec![p, p + 1]
        } else {
            vec![p]
        }
    }

    pub fn next_page(&mut self) {
        if self.panel_mode {
            self.next_panel();
            return;
        }
        self.next_whole_page();
    }

    pub fn prev_page(&mut self) {
        if self.panel_mode {
            self.prev_panel();
            return;
        }
        self.prev_whole_page();
    }

    /// Always advance a whole page (PgDn), even while in panel mode.
    pub fn next_whole_page(&mut self) {
        if self.total_pages == 0 {
            return;
        }
        let step = if self.double_page && !self.panel_mode {
            if self.cover_mode && self.current_page == 1 { 1 } else { 2 }
        } else {
            1
        };
        self.current_page = (self.current_page + step).min(self.total_pages);
        self.panel_index = 0;
        self.land_on_last_panel = false;
        self.page_input = self.current_page.to_string();
        self.pan = Vec2::ZERO;
    }

    /// Always retreat a whole page (PgUp), even while in panel mode.
    pub fn prev_whole_page(&mut self) {
        if self.total_pages == 0 {
            return;
        }
        let step = if self.double_page && !self.panel_mode {
            if self.cover_mode && self.current_page <= 2 { 1 } else { 2 }
        } else {
            1
        };
        self.current_page = self.current_page.saturating_sub(step).max(1);
        self.panel_index = 0;
        self.land_on_last_panel = false;
        self.page_input = self.current_page.to_string();
        self.pan = Vec2::ZERO;
    }

    pub fn go_to_page(&mut self, page: usize) {
        let total = self.total_pages.max(1);
        self.current_page = page.clamp(1, total);
        self.panel_index = 0;
        self.land_on_last_panel = false;
        self.page_input = self.current_page.to_string();
        self.pan = Vec2::ZERO;
    }

    fn next_needed_page(&self) -> Option<usize> {
        if self.total_pages == 0 {
            return None;
        }
        let mut wanted = self.visible_pages();
        for delta in 1..=2 {
            let p = self.current_page + delta;
            if p <= self.total_pages && !wanted.contains(&p) {
                wanted.push(p);
            }
        }
        wanted
            .into_iter()
            .find(|p| !self.textures.contains_key(p) && !self.inflight.contains(p))
    }

    pub fn show(&mut self, ui: &mut Ui, palette: &Palette, hide_toolbar: bool) -> PdfAction {
        let mut action = PdfAction::None;

        if !hide_toolbar {
            ui.horizontal_wrapped(|ui| {
                if self.origin.is_some() && ui.button("◀ Back to Archive").on_hover_text("Esc").clicked() {
                    action = PdfAction::BackToArchive;
                }
                if ui.small_button("Prev PDF (P)").clicked() {
                    action = PdfAction::Sibling(-1);
                }
                if ui.small_button("Next PDF (N)").clicked() {
                    action = PdfAction::Sibling(1);
                }
                ui.separator();
                if ui.button("◀").clicked() {
                    self.prev_page();
                }
                ui.label(format!("Page {} / {}", self.current_page, self.total_pages));
                if ui.button("▶").clicked() {
                    self.next_page();
                }
                let resp = ui.add(egui::TextEdit::singleline(&mut self.page_input).desired_width(44.0));
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    if let Ok(p) = self.page_input.trim().parse::<usize>() {
                        self.go_to_page(p);
                    }
                }
                ui.separator();
                if ui.selectable_label(self.double_page && !self.panel_mode, "2-Page").clicked() {
                    self.double_page = !self.double_page;
                    self.panel_mode = false;
                }
                if ui.selectable_label(self.cover_mode, "Cover").clicked() {
                    self.cover_mode = !self.cover_mode;
                }
                if ui
                    .selectable_label(self.panel_mode, if self.panel_mode { "Full Page (Esc)" } else { "Panels (.)" })
                    .on_hover_text("Discovered-panel zoom (. / , , Esc to leave)")
                    .clicked()
                {
                    self.toggle_zoom();
                }
                if self.panel_mode {
                    if ui.small_button("◀ Panel").on_hover_text("Previous panel (,)").clicked() {
                        self.prev_panel();
                    }
                    if let Some(det) = self.panels.get(&self.current_page) {
                        if !det.panels.is_empty() {
                            ui.label(
                                RichText::new(format!("{}/{}", self.panel_index + 1, det.panels.len()))
                                    .strong()
                                    .color(palette.accent),
                            );
                        }
                    }
                    if ui.small_button("Panel ▶").on_hover_text("Next panel (.)").clicked() {
                        self.next_panel();
                    }
                } else if ui
                    .selectable_label(self.show_panel_boxes, "Boxes")
                    .on_hover_text("Highlight discovered panels (click any box to zoom in)")
                    .clicked()
                {
                    self.show_panel_boxes = !self.show_panel_boxes;
                }
                ui.separator();
                if ui.button("−").clicked() {
                    self.fit = FitMode::Actual;
                    self.zoom = (self.zoom * 0.85).clamp(0.25, 4.0);
                }
                ui.label(format!("{:.0}%", self.zoom * 100.0));
                if ui.button("+").clicked() {
                    self.fit = FitMode::Actual;
                    self.zoom = (self.zoom * 1.18).clamp(0.25, 4.0);
                }
                if ui.button("Fit").clicked() {
                    self.fit = FitMode::FitPage;
                    self.zoom = 1.0;
                    self.pan = Vec2::ZERO;
                }
                if ui.button("170%").on_hover_text("Reading zoom").clicked() {
                    self.fit = FitMode::FitWidth;
                    self.zoom = 1.7;
                    self.pan = Vec2::ZERO;
                }
                ui.separator();
                egui::ComboBox::from_id_salt("pdf_dpi")
                    .width(74.0)
                    .selected_text(format!("{} DPI", self.dpi))
                    .show_ui(ui, |ui| {
                        for d in [110u32, 150, 200, 260] {
                            if ui.selectable_value(&mut self.dpi, d, format!("{} DPI", d)).changed() {
                                self.textures.clear();
                                self.raw_pages.clear();
                                self.tex_order.clear();
                                self.inflight.clear();
                            }
                        }
                    });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("External").clicked() {
                        action = PdfAction::OpenExternal;
                    }
                    if ui.small_button("Pages (T)").clicked() {
                        action = PdfAction::ToggleToc;
                    }
                });
            });
            ui.separator();
        }

        if self.loading_info {
            ui.centered_and_justified(|ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Inspecting PDF...");
                });
            });
            return action;
        }
        if let Some(err) = &self.error {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(format!("PDF rendering error: {}", err)).color(palette.danger));
                    ui.label(
                        RichText::new("Ensure Poppler (pdftoppm / pdfinfo) or Ghostscript (gs) is installed.")
                            .small()
                            .color(palette.text_muted),
                    );
                });
            });
            return action;
        }

        // A clicked button wins over fetching the next page
        if let Some(p) = self.next_needed_page().filter(|_| matches!(action, PdfAction::None)) {
            self.inflight.insert(p);
            action = PdfAction::RequestPage { page: p, dpi: self.dpi };
        }

        // Trigger panel detection when panel mode or box overlay is active
        if matches!(action, PdfAction::None) && (self.panel_mode || self.show_panel_boxes) {
            let mut pages = vec![self.current_page];
            if self.panel_mode && self.current_page < self.total_pages {
                pages.push(self.current_page + 1);
            }
            if let Some(p) = pages.into_iter().find(|p| {
                !self.panels.contains_key(p)
                    && !self.panel_loading.contains(p)
                    && self.raw_pages.contains_key(p)
            }) {
                if let Some(raw) = self.raw_pages.get(&p).cloned() {
                    self.panel_loading.insert(p);
                    action = PdfAction::DetectPanels { page: p, raw };
                }
            }
        }

        let avail = ui.available_size();
        let (rect, resp) = ui.allocate_exact_size(avail, Sense::click_and_drag());
        ui.painter().rect_filled(rect, 0.0, palette.bg_base);
        if resp.dragged() {
            self.pan += resp.drag_delta();
        }
        if resp.hovered() {
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            if dy.abs() > 0.1 {
                if ui.input(|i| i.modifiers.ctrl) {
                    self.fit = FitMode::Actual;
                    self.zoom = (self.zoom * if dy > 0.0 { 1.1 } else { 0.9 }).clamp(0.25, 4.0);
                } else {
                    self.pan.y += dy;
                }
            }
        }
        let painter = ui.painter_at(rect);

        if self.panel_mode {
            let p = self.current_page;
            if let Some(tex) = self.textures.get(&p) {
                if let Some(det) = self.panels.get(&p) {
                    if let Some(panel) = det.panels.get(self.panel_index) {
                        draw_panel_crop(&painter, tex, rect, panel, self.zoom, self.pan);
                        draw_panel_hud(
                            &painter,
                            rect,
                            palette,
                            self.panel_index,
                            det.panels.len(),
                            &det.source,
                        );
                        if resp.double_clicked() {
                            self.exit_panel_mode();
                        }
                        return action;
                    }
                }
                draw_fitted_texture(&painter, tex, rect, self.fit, self.zoom, self.pan, 0);
                let status = if self.panel_loading.contains(&p) {
                    "Detecting panels..."
                } else {
                    "Full page (no sub-panels detected) • Z to exit"
                };
                painter.text(
                    Pos2::new(rect.min.x + 12.0, rect.max.y - 12.0),
                    egui::Align2::LEFT_BOTTOM,
                    status,
                    egui::FontId::proportional(12.0),
                    palette.accent,
                );
            } else {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("Rendering page {}...", p),
                    egui::FontId::proportional(15.0),
                    palette.text_muted,
                );
            }
            return action;
        }

        let visible = self.visible_pages();
        if visible.len() == 2 {
            let gap = 10.0;
            let half_w = (rect.width() - gap) * 0.5;
            let boxes = [
                Rect::from_min_size(rect.min, Vec2::new(half_w, rect.height())),
                Rect::from_min_size(Pos2::new(rect.min.x + half_w + gap, rect.min.y), Vec2::new(half_w, rect.height())),
            ];
            for (p, b) in visible.iter().zip(boxes.iter()) {
                if let Some(tex) = self.textures.get(p) {
                    draw_fitted_texture(&painter, tex, *b, self.fit, self.zoom, self.pan, 0);
                    if self.show_panel_boxes {
                        if let Some(det) = self.panels.get(p) {
                            if let Some(clicked_idx) = draw_panel_overlay(
                                &painter,
                                tex,
                                *b,
                                self.fit,
                                self.zoom,
                                self.pan,
                                &det.panels,
                                palette,
                                resp.clicked().then(|| resp.interact_pointer_pos()).flatten(),
                            ) {
                                self.current_page = *p;
                                self.enter_panel_mode(clicked_idx);
                            }
                        }
                    }
                } else {
                    painter.text(
                        b.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("Rendering page {}...", p),
                        egui::FontId::proportional(14.0),
                        palette.text_muted,
                    );
                }
            }
        } else if let Some(&p) = visible.first() {
            if let Some(tex) = self.textures.get(&p) {
                draw_fitted_texture(&painter, tex, rect, self.fit, self.zoom, self.pan, 0);
                if self.show_panel_boxes {
                    if let Some(det) = self.panels.get(&p) {
                        if let Some(clicked_idx) = draw_panel_overlay(
                            &painter,
                            tex,
                            rect,
                            self.fit,
                            self.zoom,
                            self.pan,
                            &det.panels,
                            palette,
                            resp.clicked().then(|| resp.interact_pointer_pos()).flatten(),
                        ) {
                            self.enter_panel_mode(clicked_idx);
                        }
                    }
                }
            } else {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("Rendering page {}...", p),
                    egui::FontId::proportional(15.0),
                    palette.text_muted,
                );
            }
        }

        if resp.double_clicked() && !self.show_panel_boxes {
            self.toggle_zoom();
        }

        action
    }
}
