//! Comic book viewer (CBZ / CBR) with single/double-page, cover mode, zoom/pan,
//! LRU page texture cache, and smart panel-by-panel guided reading (`Z`, `.`, `,`, `0`)
//! via `fbcore::panels`.

use std::collections::{HashMap, HashSet, VecDeque};

use egui::{Color32, ColorImage, Context, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2};

use crate::theme::Palette;
use crate::types::{ComicInfo, PanelBox, PanelDetection};
use crate::viewers::image::{draw_fitted_texture, FitMode};

const MAX_CACHED_PAGES: usize = 14;

pub struct ComicViewer {
    pub path: String,
    pub info: Option<ComicInfo>,
    pub loading_info: bool,
    pub error: Option<String>,
    /// 1-based current page
    pub current_page: usize,
    pub page_input: String,
    pub double_page: bool,
    pub cover_mode: bool,
    pub zoom: f32,
    pub fit: FitMode,
    pub pan: Vec2,
    /// Guided panel-by-panel reading (`Z` toggles full-page <-> panel zoom)
    pub panel_mode: bool,
    pub panel_index: usize,
    pub land_on_last_panel: bool,
    pub show_panel_boxes: bool,
    pub panels: HashMap<usize, PanelDetection>,
    pub panel_loading: HashSet<usize>,
    /// Page image cache (1-based page -> TextureHandle + raw bytes for panel detection)
    pub textures: HashMap<usize, TextureHandle>,
    pub raw_pages: HashMap<usize, Vec<u8>>,
    pub tex_order: VecDeque<usize>,
    pub inflight: HashSet<usize>,
}

pub enum ComicAction {
    None,
    RequestPage(usize),
    DetectPanels { page: usize, raw: Vec<u8> },
    ToggleToc,
    OpenExternal,
}

impl ComicViewer {
    pub fn new(path: String) -> Self {
        Self {
            path,
            info: None,
            loading_info: true,
            error: None,
            current_page: 1,
            page_input: "1".into(),
            double_page: true,
            cover_mode: true,
            zoom: 1.0,
            fit: FitMode::FitPage,
            pan: Vec2::ZERO,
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

    pub fn total_pages(&self) -> usize {
        self.info.as_ref().map(|i| i.total_pages).unwrap_or(0)
    }

    pub fn set_info(&mut self, info: ComicInfo) {
        self.loading_info = false;
        self.error = None;
        self.info = Some(info);
        self.current_page = 1;
        self.page_input = "1".into();
    }

    pub fn insert_page(&mut self, ctx: &Context, page: usize, img: ColorImage, raw: Vec<u8>) {
        self.inflight.remove(&page);
        let tex = ctx.load_texture(format!("comic:{}:{}", self.path, page), img, TextureOptions::LINEAR);
        self.textures.insert(page, tex);
        self.raw_pages.insert(page, raw);
        self.tex_order.retain(|&p| p != page);
        self.tex_order.push_back(page);
        while self.tex_order.len() > MAX_CACHED_PAGES {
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

    /// `Z`: toggle between full-page fit and zoomed panel view (starts at panel 1).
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

    /// `.` key: step to next discovered panel (enters panel mode if not active; advances page at end).
    pub fn next_panel(&mut self) {
        let total = self.total_pages();
        if total == 0 {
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
        if self.current_page < total {
            self.current_page += 1;
            self.panel_index = 0;
            self.land_on_last_panel = false;
            self.page_input = self.current_page.to_string();
            self.pan = Vec2::ZERO;
        }
    }

    /// `,` key: step to previous discovered panel (retreats to previous page's last panel at start).
    pub fn prev_panel(&mut self) {
        if self.total_pages() == 0 {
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

    /// `0` key: jump to first panel of current page (entering panel mode if needed).
    pub fn first_panel(&mut self) {
        if self.total_pages() == 0 {
            return;
        }
        self.enter_panel_mode(0);
    }

    pub fn visible_pages(&self) -> Vec<usize> {
        let total = self.total_pages();
        if total == 0 {
            return Vec::new();
        }
        let p = self.current_page.clamp(1, total);
        if self.panel_mode || !self.double_page {
            return vec![p];
        }
        if self.cover_mode && p == 1 {
            return vec![1];
        }
        if p < total {
            vec![p, p + 1]
        } else {
            vec![p]
        }
    }

    pub fn next_step(&mut self) {
        if self.panel_mode {
            self.next_panel();
            return;
        }
        self.next_whole_page();
    }

    pub fn prev_step(&mut self) {
        if self.panel_mode {
            self.prev_panel();
            return;
        }
        self.prev_whole_page();
    }

    /// Always advance a whole page (PgDn), even while in panel mode.
    pub fn next_whole_page(&mut self) {
        let total = self.total_pages();
        if total == 0 {
            return;
        }
        let step = if self.double_page && !self.panel_mode {
            if self.cover_mode && self.current_page == 1 { 1 } else { 2 }
        } else {
            1
        };
        self.current_page = (self.current_page + step).min(total);
        self.panel_index = 0;
        self.land_on_last_panel = false;
        self.page_input = self.current_page.to_string();
        self.pan = Vec2::ZERO;
    }

    /// Always retreat a whole page (PgUp), even while in panel mode.
    pub fn prev_whole_page(&mut self) {
        if self.total_pages() == 0 {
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
        let total = self.total_pages().max(1);
        self.current_page = page.clamp(1, total);
        self.panel_index = 0;
        self.land_on_last_panel = false;
        self.page_input = self.current_page.to_string();
        self.pan = Vec2::ZERO;
    }

    /// Return the next page number that should be fetched (visible pages first, then lookahead).
    pub fn next_needed_page(&self) -> Option<usize> {
        let total = self.total_pages();
        if total == 0 {
            return None;
        }
        let mut wanted = self.visible_pages();
        for delta in 1..=2 {
            let p = self.current_page + delta;
            if p <= total && !wanted.contains(&p) {
                wanted.push(p);
            }
        }
        wanted
            .into_iter()
            .find(|p| !self.textures.contains_key(p) && !self.inflight.contains(p))
    }

    pub fn show(&mut self, ui: &mut Ui, palette: &Palette, hide_toolbar: bool) -> ComicAction {
        let mut action = ComicAction::None;
        let total = self.total_pages();

        // Toolbar (hidden in Z full-screen zen zoom)
        if !hide_toolbar {
            ui.horizontal_wrapped(|ui| {
                if ui.button("◀").on_hover_text("Previous (Left / ,)").clicked() {
                    self.prev_step();
                }
                ui.label(format!("Page {} / {}", self.current_page, total));
                if ui.button("▶").on_hover_text("Next (Right / Space / .)").clicked() {
                    self.next_step();
                }
                let resp = ui.add(egui::TextEdit::singleline(&mut self.page_input).desired_width(42.0));
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    if let Ok(p) = self.page_input.trim().parse::<usize>() {
                        self.go_to_page(p);
                    }
                }
                ui.separator();
                if ui
                    .selectable_label(self.double_page && !self.panel_mode, "2-Page")
                    .on_hover_text("Toggle single/double page (1 or D)")
                    .clicked()
                {
                    self.double_page = !self.double_page;
                    self.panel_mode = false;
                }
                if ui.selectable_label(self.cover_mode, "Cover").clicked() {
                    self.cover_mode = !self.cover_mode;
                }
                if ui
                    .selectable_label(self.panel_mode, if self.panel_mode { "Full Page (P)" } else { "Panels (P)" })
                    .on_hover_text("Toggle discovered-panel zoom (P / . / ,)")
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
                    .on_hover_text("Highlight discovered panels on the full page (click any box to zoom in)")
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
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("External").clicked() {
                        action = ComicAction::OpenExternal;
                    }
                    if ui.small_button("TOC (T)").clicked() {
                        action = ComicAction::ToggleToc;
                    }
                });
            });
            ui.separator();
        }

        if self.loading_info {
            ui.centered_and_justified(|ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Indexing comic archive...");
                });
            });
            return action;
        }
        if let Some(err) = &self.error {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(format!("Comic error: {}", err)).color(palette.danger));
            });
            return action;
        }

        // Trigger async page loads if needed
        if let Some(p) = self.next_needed_page() {
            self.inflight.insert(p);
            action = ComicAction::RequestPage(p);
        }

        // Trigger panel detection if panel mode or panel boxes overlay is active
        let need_panels_for = if self.panel_mode || self.show_panel_boxes {
            let mut pages = vec![self.current_page];
            if self.panel_mode && self.current_page < total {
                pages.push(self.current_page + 1);
            }
            pages
                .into_iter()
                .find(|p| {
                    !self.panels.contains_key(p)
                        && !self.panel_loading.contains(p)
                        && self.raw_pages.contains_key(p)
                })
        } else {
            None
        };
        if matches!(action, ComicAction::None) {
            if let Some(p) = need_panels_for {
                if let Some(raw) = self.raw_pages.get(&p).cloned() {
                    self.panel_loading.insert(p);
                    action = ComicAction::DetectPanels { page: p, raw };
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
            if dy.abs() > 0.1 && ui.input(|i| i.modifiers.ctrl) {
                self.fit = FitMode::Actual;
                self.zoom = (self.zoom * if dy > 0.0 { 1.1 } else { 0.9 }).clamp(0.25, 4.0);
            }
        }
        let painter = ui.painter_at(rect);

        let visible = self.visible_pages();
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
                    format!("Loading page {}...", p),
                    egui::FontId::proportional(15.0),
                    palette.text_muted,
                );
            }
            return action;
        }

        if visible.len() == 2 {
            let gap = 8.0;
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
                        format!("Loading page {}...", p),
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
                    format!("Loading page {}...", p),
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

/// Render a cropped UV panel magnified to fill `bounds` cleanly.
pub fn draw_panel_crop(
    painter: &egui::Painter,
    tex: &TextureHandle,
    bounds: Rect,
    panel: &PanelBox,
    zoom: f32,
    pan: Vec2,
) {
    let tex_sz = tex.size_vec2();
    let crop_w = (panel.w * tex_sz.x).max(1.0);
    let crop_h = (panel.h * tex_sz.y).max(1.0);
    let pad = 16.0;
    let scale = ((bounds.width() - pad * 2.0) / crop_w)
        .min((bounds.height() - pad * 2.0) / crop_h)
        * zoom;
    let draw_sz = Vec2::new(crop_w * scale, crop_h * scale);
    let img_rect = Rect::from_center_size(bounds.center() + pan, draw_sz);
    let uv = Rect::from_min_max(
        Pos2::new(panel.x.clamp(0.0, 1.0), panel.y.clamp(0.0, 1.0)),
        Pos2::new((panel.x + panel.w).clamp(0.0, 1.0), (panel.y + panel.h).clamp(0.0, 1.0)),
    );
    painter.image(tex.id(), img_rect, uv, Color32::WHITE);
}

/// Bottom-left HUD badge showing panel progress & shortcuts.
pub fn draw_panel_hud(
    painter: &egui::Painter,
    bounds: Rect,
    palette: &Palette,
    index: usize,
    total: usize,
    source: &str,
) {
    let text = format!(
        "Panel {} / {} ({})  •  , / . panels  •  PgDn/PgUp page  •  P/Esc full page",
        index + 1,
        total,
        source
    );
    let pill = Rect::from_min_size(
        Pos2::new(bounds.min.x + 10.0, bounds.max.y - 30.0),
        Vec2::new(470.0, 22.0),
    );
    painter.rect_filled(
        pill,
        egui::CornerRadius::same(6),
        Color32::from_rgba_unmultiplied(15, 17, 26, 210),
    );
    painter.text(
        Pos2::new(pill.min.x + 8.0, pill.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(11.5),
        palette.text_primary,
    );
}

/// Draw numbered outlines for discovered panels over the full page; returns the clicked panel index.
#[allow(clippy::too_many_arguments)]
pub fn draw_panel_overlay(
    painter: &egui::Painter,
    tex: &TextureHandle,
    bounds: Rect,
    fit: FitMode,
    zoom: f32,
    pan: Vec2,
    panels: &[PanelBox],
    palette: &Palette,
    click_pos: Option<Pos2>,
) -> Option<usize> {
    let raw = tex.size_vec2();
    let scale = match fit {
        FitMode::FitPage => (bounds.width() / raw.x.max(1.0)).min(bounds.height() / raw.y.max(1.0)) * zoom,
        FitMode::FitWidth => (bounds.width() / raw.x.max(1.0)) * zoom,
        FitMode::Actual => zoom,
    };
    let img_rect = Rect::from_center_size(bounds.center() + pan, raw * scale);
    let mut clicked = None;

    for (idx, p) in panels.iter().enumerate() {
        let pr = Rect::from_min_size(
            Pos2::new(img_rect.min.x + p.x * img_rect.width(), img_rect.min.y + p.y * img_rect.height()),
            Vec2::new(p.w * img_rect.width(), p.h * img_rect.height()),
        );
        painter.rect_stroke(
            pr,
            egui::CornerRadius::same(3),
            Stroke::new(2.0_f32, palette.accent),
            StrokeKind::Inside,
        );
        let badge = Rect::from_min_size(pr.min + Vec2::new(4.0, 4.0), Vec2::new(22.0, 18.0));
        painter.rect_filled(
            badge,
            egui::CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(15, 17, 26, 220),
        );
        painter.text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            format!("{}", idx + 1),
            egui::FontId::proportional(11.0),
            palette.accent,
        );
        if let Some(pos) = click_pos {
            if pr.contains(pos) {
                clicked = Some(idx);
            }
        }
    }
    clicked
}
