//! Archive browser for ZIP, RAR, TAR, TGZ, TAR.GZ, and OAR files backed by `fbcore::archives`
//! and `fbcore::thumbs::archive_batch` (`/api/archive-thumbnails`).
//! Matches the web browser's `ArchiveRenderer`: Poster Shelf (default) + Split List toggle,
//! streaming 2-pass thumbnails for images & PDFs inside ZIP/RAR, full-view preview with
//! `PgDn`/`PgUp` sibling navigation, `Z` full-screen zen zoom, and `P`/`.`/`,` panel mode.

use egui::{ColorImage, Context, Pos2, RichText, ScrollArea, Sense, TextureHandle, TextureOptions, Ui, Vec2};

use crate::theme::{kind_color, Palette};
use crate::thumbs::{archive_thumb_key, ThumbCache};
use crate::types::{format_size, join_rel, ArchiveItem, FileKind, PanelDetection, SortField};
use crate::viewers::comic::{draw_panel_crop, draw_panel_hud};
use crate::viewers::image::{draw_fitted_texture, FitMode};
use crate::viewers::library::{draw_poster_card, poster_thumb_height, show_thumb_progress};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ArchiveViewMode {
    PosterShelf,
    SplitList,
}

pub enum ArchivePreview {
    None,
    Loading(String),
    Image {
        entry_path: String,
        name: String,
        texture: TextureHandle,
        raw: Vec<u8>,
        panels: Option<PanelDetection>,
        panel_loading: bool,
        panel_mode: bool,
        panel_index: usize,
        zoom: f32,
        fit: FitMode,
        pan: Vec2,
    },
    Text {
        name: String,
        content: String,
    },
    Error {
        name: String,
        message: String,
    },
}

pub struct ArchiveViewer {
    pub path: String,
    pub sub_path: String,
    pub items: Vec<ArchiveItem>,
    pub loading: bool,
    pub error: Option<String>,
    pub view_mode: ArchiveViewMode,
    pub sort_field: SortField,
    pub sort_asc: bool,
    pub filter: String,
    pub full_preview: bool,
    pub preview_entry: Option<String>,
    pub preview: ArchivePreview,
}

pub enum ArchiveAction {
    None,
    LoadSubPath(String),
    PreviewEntry { entry_path: String, kind: FileKind },
    DetectPanels { entry_path: String, raw: Vec<u8> },
    OpenExternal,
}

impl ArchiveViewer {
    pub fn new(path: String) -> Self {
        Self {
            path,
            sub_path: String::new(),
            items: Vec::new(),
            loading: true,
            error: None,
            view_mode: ArchiveViewMode::PosterShelf,
            sort_field: SortField::Name,
            sort_asc: true,
            filter: String::new(),
            full_preview: false,
            preview_entry: None,
            preview: ArchivePreview::None,
        }
    }

    pub fn set_items(&mut self, sub_path: String, items: Vec<ArchiveItem>) {
        self.sub_path = sub_path;
        self.items = items;
        self.loading = false;
        self.error = None;
        self.full_preview = false;
        self.preview_entry = None;
        self.preview = ArchivePreview::None;
    }

    pub fn set_preview_image(&mut self, ctx: &Context, entry_path: String, name: String, img: ColorImage, raw: Vec<u8>) {
        let tex = ctx.load_texture(
            format!("arc-preview:{}:{}", self.path, entry_path),
            img,
            TextureOptions::LINEAR,
        );
        self.preview_entry = Some(entry_path.clone());
        self.preview = ArchivePreview::Image {
            entry_path,
            name,
            texture: tex,
            raw,
            panels: None,
            panel_loading: false,
            panel_mode: false,
            panel_index: 0,
            zoom: 1.0,
            fit: FitMode::FitPage,
            pan: Vec2::ZERO,
        };
    }

    pub fn set_preview_panels(&mut self, entry_path: &str, det: PanelDetection) {
        if let ArchivePreview::Image {
            entry_path: cur,
            panels,
            panel_loading,
            panel_index,
            ..
        } = &mut self.preview
        {
            if cur == entry_path {
                *panel_loading = false;
                if !det.panels.is_empty() {
                    *panel_index = (*panel_index).min(det.panels.len() - 1);
                }
                *panels = Some(det);
            }
        }
    }

    pub fn in_panel_mode(&self) -> bool {
        matches!(self.preview, ArchivePreview::Image { panel_mode: true, .. })
    }

    pub fn exit_panel_mode(&mut self) {
        if let ArchivePreview::Image {
            panel_mode,
            zoom,
            fit,
            pan,
            ..
        } = &mut self.preview
        {
            *panel_mode = false;
            *zoom = 1.0;
            *fit = FitMode::FitPage;
            *pan = Vec2::ZERO;
        }
    }

    pub fn toggle_panel_mode(&mut self) {
        if let ArchivePreview::Image {
            panel_mode,
            panel_index,
            zoom,
            fit,
            pan,
            ..
        } = &mut self.preview
        {
            *panel_mode = !*panel_mode;
            *panel_index = 0;
            *zoom = 1.0;
            *fit = FitMode::FitPage;
            *pan = Vec2::ZERO;
        }
    }

    pub fn next_panel(&mut self) -> Option<ArchiveAction> {
        if let ArchivePreview::Image {
            panel_mode,
            panel_index,
            panels,
            pan,
            ..
        } = &mut self.preview
        {
            if !*panel_mode {
                *panel_mode = true;
                *panel_index = 0;
                *pan = Vec2::ZERO;
                return None;
            }
            if let Some(det) = panels {
                if *panel_index + 1 < det.panels.len() {
                    *panel_index += 1;
                    *pan = Vec2::ZERO;
                    return None;
                }
            }
        }
        self.step_sibling(1)
    }

    pub fn prev_panel(&mut self) -> Option<ArchiveAction> {
        if let ArchivePreview::Image {
            panel_mode,
            panel_index,
            pan,
            ..
        } = &mut self.preview
        {
            if !*panel_mode {
                *panel_mode = true;
                *panel_index = 0;
                *pan = Vec2::ZERO;
                return None;
            }
            if *panel_index > 0 {
                *panel_index -= 1;
                *pan = Vec2::ZERO;
                return None;
            }
        }
        self.step_sibling(-1)
    }

    pub fn first_panel(&mut self) {
        if let ArchivePreview::Image {
            panel_mode,
            panel_index,
            pan,
            ..
        } = &mut self.preview
        {
            *panel_mode = true;
            *panel_index = 0;
            *pan = Vec2::ZERO;
        }
    }

    pub fn sorted_filtered(&self) -> Vec<ArchiveItem> {
        let q = self.filter.trim().to_ascii_lowercase();
        let mut out: Vec<ArchiveItem> = self
            .items
            .iter()
            .filter(|i| q.is_empty() || i.name.to_ascii_lowercase().contains(&q))
            .cloned()
            .collect();
        let asc = self.sort_asc;
        let field = self.sort_field;
        out.sort_by(|a, b| {
            let dir_ord = b.is_dir.cmp(&a.is_dir);
            if dir_ord != std::cmp::Ordering::Equal {
                return dir_ord;
            }
            let ord = match field {
                SortField::Name => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),
                SortField::Size => a.size.unwrap_or(0).cmp(&b.size.unwrap_or(0)),
                SortField::Type | SortField::Date => a
                    .kind
                    .label()
                    .cmp(b.kind.label())
                    .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
            };
            if asc { ord } else { ord.reverse() }
        });
        out
    }

    /// Next (+1) or previous (-1) PDF after `entry_path` in the current archive folder.
    pub fn sibling_pdf(&self, entry_path: &str, delta: isize) -> Option<ArchiveItem> {
        let pdfs: Vec<ArchiveItem> = self
            .sorted_filtered()
            .into_iter()
            .filter(|i| !i.is_dir && i.kind == FileKind::Pdf)
            .collect();
        let pos = pdfs
            .iter()
            .position(|i| join_rel(&self.sub_path, &i.name) == entry_path)?;
        pdfs.get(pos.checked_add_signed(delta)?).cloned()
    }

    /// Step to the next (+1) or previous (-1) file inside the current archive folder.
    pub fn step_sibling(&mut self, delta: isize) -> Option<ArchiveAction> {
        let files: Vec<ArchiveItem> = self
            .sorted_filtered()
            .into_iter()
            .filter(|i| !i.is_dir)
            .collect();
        if files.is_empty() {
            return None;
        }
        let cur = self.preview_entry.as_deref()?;
        let pos = files
            .iter()
            .position(|i| join_rel(&self.sub_path, &i.name) == cur)?;
        let next = (pos as isize + delta).clamp(0, files.len() as isize - 1) as usize;
        if next == pos {
            return None;
        }
        let item = &files[next];
        let entry_path = join_rel(&self.sub_path, &item.name);
        self.preview_entry = Some(entry_path.clone());
        self.preview = ArchivePreview::Loading(item.name.clone());
        Some(ArchiveAction::PreviewEntry {
            entry_path,
            kind: item.kind,
        })
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        thumbs: &ThumbCache,
        card_size: &mut f32,
        hide_toolbar: bool,
    ) -> ArchiveAction {
        let mut action = ArchiveAction::None;

        // Top navigation bar (hidden when full-preview + Z zen zoom)
        if !(hide_toolbar && self.full_preview) {
            ui.horizontal_wrapped(|ui| {
                if self.full_preview {
                    if ui.button("◀ Back to Shelf").clicked() {
                        self.full_preview = false;
                    }
                    if ui.button("◀ Prev").on_hover_text("Previous file (PgUp)").clicked() {
                        if let Some(a) = self.step_sibling(-1) {
                            action = a;
                        }
                    }
                    if ui.button("Next ▶").on_hover_text("Next file (PgDn)").clicked() {
                        if let Some(a) = self.step_sibling(1) {
                            action = a;
                        }
                    }
                    if let ArchivePreview::Image {
                        panel_mode,
                        zoom,
                        fit,
                        pan,
                        ..
                    } = &mut self.preview
                    {
                        ui.separator();
                        if ui
                            .selectable_label(*panel_mode, if *panel_mode { "Full Page (P)" } else { "Panels (P)" })
                            .clicked()
                        {
                            *panel_mode = !*panel_mode;
                            *zoom = 1.0;
                            *fit = FitMode::FitPage;
                            *pan = Vec2::ZERO;
                        }
                        if ui.button("−").clicked() {
                            *fit = FitMode::Actual;
                            *zoom = (*zoom * 0.85).clamp(0.25, 4.0);
                        }
                        if ui.button("+").clicked() {
                            *fit = FitMode::Actual;
                            *zoom = (*zoom * 1.18).clamp(0.25, 4.0);
                        }
                        if ui.button("Fit").clicked() {
                            *fit = FitMode::FitPage;
                            *zoom = 1.0;
                            *pan = Vec2::ZERO;
                        }
                    }
                } else {
                    if !self.sub_path.is_empty() && ui.button("⬆ Up").clicked() {
                        let parent = self
                            .sub_path
                            .rsplit_once('/')
                            .map(|(p, _)| p.to_string())
                            .unwrap_or_default();
                        self.loading = true;
                        action = ArchiveAction::LoadSubPath(parent);
                    }
                    if ui.small_button("Archive Root").clicked() && !self.sub_path.is_empty() {
                        self.loading = true;
                        action = ArchiveAction::LoadSubPath(String::new());
                    }
                    let mut acc = String::new();
                    for seg in self.sub_path.split('/').filter(|s| !s.is_empty()) {
                        if !acc.is_empty() {
                            acc.push('/');
                        }
                        acc.push_str(seg);
                        ui.label(RichText::new("›").color(palette.text_muted));
                        let target = acc.clone();
                        if ui.small_button(seg).clicked() {
                            self.loading = true;
                            action = ArchiveAction::LoadSubPath(target);
                        }
                    }
                    ui.separator();
                    ui.add(
                        egui::TextEdit::singleline(&mut self.filter)
                            .desired_width(130.0)
                            .hint_text("Filter entries..."),
                    );
                    egui::ComboBox::from_id_salt("arc_sort")
                        .width(72.0)
                        .selected_text(self.sort_field.label())
                        .show_ui(ui, |ui| {
                            for opt in [SortField::Name, SortField::Size, SortField::Type] {
                                ui.selectable_value(&mut self.sort_field, opt, opt.label());
                            }
                        });
                    if ui.small_button(if self.sort_asc { "↑" } else { "↓" }).clicked() {
                        self.sort_asc = !self.sort_asc;
                    }
                    let toggle_lbl = match self.view_mode {
                        ArchiveViewMode::PosterShelf => "☰ Split List",
                        ArchiveViewMode::SplitList => "📚 Poster Shelf",
                    };
                    if ui.small_button(toggle_lbl).clicked() {
                        self.view_mode = match self.view_mode {
                            ArchiveViewMode::PosterShelf => ArchiveViewMode::SplitList,
                            ArchiveViewMode::SplitList => ArchiveViewMode::PosterShelf,
                        };
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("External").clicked() {
                        action = ArchiveAction::OpenExternal;
                    }
                    if !self.full_preview && self.view_mode == ArchiveViewMode::PosterShelf {
                        ui.add(
                            egui::Slider::new(card_size, 130.0..=300.0)
                                .show_value(false)
                                .text("Poster"),
                        );
                    }
                    ui.label(
                        RichText::new(format!("{} entries", self.items.len()))
                            .small()
                            .color(palette.text_muted),
                    );
                });
            });
            if !self.full_preview {
                show_thumb_progress(ui, palette, thumbs);
            }
            ui.separator();
        }

        if self.loading {
            ui.centered_and_justified(|ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Reading archive contents...");
                });
            });
            return action;
        }
        if let Some(err) = &self.error {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(format!("Archive error: {}", err)).color(palette.danger));
            });
            return action;
        }

        // Trigger panel detection if user enabled panel mode on an archive image
        if matches!(action, ArchiveAction::None) {
            if let ArchivePreview::Image {
                entry_path,
                raw,
                panels,
                panel_loading,
                panel_mode,
                ..
            } = &mut self.preview
            {
                if *panel_mode && panels.is_none() && !*panel_loading {
                    *panel_loading = true;
                    action = ArchiveAction::DetectPanels {
                        entry_path: entry_path.clone(),
                        raw: raw.clone(),
                    };
                }
            }
        }

        // Full-view preview (opened from Poster Shelf or double-click in Split List)
        if self.full_preview {
            render_preview_pane(ui, palette, &mut self.preview, true);
            return action;
        }

        let sorted = self.sorted_filtered();

        match self.view_mode {
            ArchiveViewMode::PosterShelf => {
                if sorted.is_empty() {
                    ui.centered_and_justified(|ui| {
                        ui.label(RichText::new("No matching entries in this archive folder.").color(palette.text_muted));
                    });
                    return action;
                }

                let avail_w = ui.available_width().max(*card_size);
                let spacing = 14.0;
                let cols = ((avail_w + spacing) / (*card_size + spacing)).floor().max(1.0) as usize;
                let col_w = ((avail_w - spacing * (cols as f32 - 1.0)) / cols as f32).max(120.0);
                let max_size = sorted.iter().filter_map(|e| e.size).max().unwrap_or(1).max(1);

                let mut col_items: Vec<Vec<&ArchiveItem>> = vec![Vec::new(); cols];
                let mut col_heights: Vec<f32> = vec![0.0; cols];
                for item in &sorted {
                    let best_col = col_heights
                        .iter()
                        .enumerate()
                        .min_by(|a, b| a.1.total_cmp(b.1))
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    let entry_rel = join_rel(&self.sub_path, &item.name);
                    let key = archive_thumb_key(&self.path, &entry_rel);
                    let tex = thumbs.get(&key);
                    let h = poster_thumb_height(col_w, item.kind, tex, &item.name) + 48.0 + spacing;
                    col_heights[best_col] += h;
                    col_items[best_col].push(item);
                }

                ScrollArea::vertical()
                    .id_salt("arc_poster_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_space(4.0);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = spacing;
                            for col in &col_items {
                                ui.vertical(|ui| {
                                    ui.set_width(col_w);
                                    ui.spacing_mut().item_spacing.y = spacing;
                                    for item in col {
                                        let entry_rel = join_rel(&self.sub_path, &item.name);
                                        let key = archive_thumb_key(&self.path, &entry_rel);
                                        let tex = thumbs.get(&key);
                                        let corrupted = thumbs.corrupted_reason(&key);
                                        let selected = self.preview_entry.as_deref() == Some(entry_rel.as_str());

                                        let resp = draw_poster_card(
                                            ui,
                                            palette,
                                            col_w,
                                            &item.name,
                                            item.kind,
                                            item.size,
                                            max_size,
                                            selected,
                                            tex,
                                            corrupted,
                                            None,
                                        );
                                        if resp.clicked() || resp.double_clicked() {
                                            if item.is_dir {
                                                self.loading = true;
                                                action = ArchiveAction::LoadSubPath(entry_rel);
                                            } else {
                                                self.full_preview = true;
                                                self.preview_entry = Some(entry_rel.clone());
                                                self.preview = ArchivePreview::Loading(item.name.clone());
                                                action = ArchiveAction::PreviewEntry {
                                                    entry_path: entry_rel,
                                                    kind: item.kind,
                                                };
                                            }
                                        }
                                        let tip = match corrupted {
                                            Some(r) => format!("{}\n⚠ {}", item.name, r),
                                            None => item.name.clone(),
                                        };
                                        resp.on_hover_text(tip);
                                    }
                                });
                            }
                        });
                        ui.add_space(16.0);
                    });
            }
            ArchiveViewMode::SplitList => {
                ui.columns(2, |cols| {
                    ScrollArea::vertical()
                        .id_salt("arc_list")
                        .auto_shrink([false, false])
                        .show(&mut cols[0], |ui| {
                            for item in &sorted {
                                let entry_rel = join_rel(&self.sub_path, &item.name);
                                let selected = self.preview_entry.as_deref() == Some(entry_rel.as_str());
                                let kc = kind_color(item.kind);
                                let resp = ui.horizontal(|ui| {
                                    ui.label(RichText::new(item.kind.badge()).small().monospace().color(kc));
                                    let lbl = ui.selectable_label(selected, &item.name);
                                    if let Some(sz) = item.size {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.label(RichText::new(format_size(sz)).small().color(palette.text_muted));
                                        });
                                    }
                                    lbl
                                });
                                if resp.inner.double_clicked() && !item.is_dir {
                                    self.full_preview = true;
                                    self.preview_entry = Some(entry_rel.clone());
                                    self.preview = ArchivePreview::Loading(item.name.clone());
                                    action = ArchiveAction::PreviewEntry {
                                        entry_path: entry_rel,
                                        kind: item.kind,
                                    };
                                } else if resp.inner.clicked() {
                                    if item.is_dir {
                                        self.loading = true;
                                        action = ArchiveAction::LoadSubPath(entry_rel);
                                    } else {
                                        self.preview_entry = Some(entry_rel.clone());
                                        self.preview = ArchivePreview::Loading(item.name.clone());
                                        action = ArchiveAction::PreviewEntry {
                                            entry_path: entry_rel,
                                            kind: item.kind,
                                        };
                                    }
                                }
                            }
                        });

                    render_preview_pane(&mut cols[1], palette, &mut self.preview, false);
                });
            }
        }

        action
    }
}

fn render_preview_pane(ui: &mut Ui, palette: &Palette, preview: &mut ArchivePreview, full_view: bool) {
    match preview {
        ArchivePreview::None => {
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new("Select an entry to preview its contents.")
                        .color(palette.text_muted),
                );
            });
        }
        ArchivePreview::Loading(name) => {
            ui.centered_and_justified(|ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("Extracting {}...", name));
                });
            });
        }
        ArchivePreview::Image {
            name,
            texture,
            panels,
            panel_loading,
            panel_mode,
            panel_index,
            zoom,
            fit,
            pan,
            ..
        } => {
            if !full_view {
                ui.label(RichText::new(name.as_str()).strong().color(palette.accent));
                ui.add_space(4.0);
            }
            let avail = ui.available_size();
            let (rect, resp) = ui.allocate_exact_size(avail, Sense::click_and_drag());
            ui.painter().rect_filled(rect, 0.0, palette.bg_base);
            if resp.dragged() {
                *pan += resp.drag_delta();
            }
            if resp.hovered() {
                let dy = ui.input(|i| i.smooth_scroll_delta.y);
                if dy.abs() > 0.1 && ui.input(|i| i.modifiers.ctrl) {
                    *fit = FitMode::Actual;
                    *zoom = (*zoom * if dy > 0.0 { 1.1 } else { 0.9 }).clamp(0.25, 4.0);
                }
            }
            if resp.double_clicked() {
                *fit = FitMode::FitPage;
                *zoom = 1.0;
                *pan = Vec2::ZERO;
            }
            let painter = ui.painter_at(rect);
            if *panel_mode {
                if let Some(det) = panels.as_ref() {
                    if let Some(panel) = det.panels.get(*panel_index) {
                        draw_panel_crop(&painter, texture, rect, panel, *zoom, *pan);
                        draw_panel_hud(&painter, rect, palette, *panel_index, det.panels.len(), &det.source);
                        return;
                    }
                }
                draw_fitted_texture(&painter, texture, rect, *fit, *zoom, *pan, 0);
                let msg = if *panel_loading {
                    "Detecting panels..."
                } else {
                    "No sub-panels detected • P to exit"
                };
                painter.text(
                    Pos2::new(rect.min.x + 12.0, rect.max.y - 12.0),
                    egui::Align2::LEFT_BOTTOM,
                    msg,
                    egui::FontId::proportional(12.0),
                    palette.accent,
                );
            } else {
                draw_fitted_texture(&painter, texture, rect, *fit, *zoom, *pan, 0);
            }
        }
        ArchivePreview::Text { name, content, .. } => {
            ScrollArea::both()
                .id_salt("arc_preview_txt")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.label(RichText::new(name.as_str()).strong().color(palette.accent));
                    ui.separator();
                    ui.label(RichText::new(content.as_str()).monospace().color(palette.text_primary));
                });
        }
        ArchivePreview::Error { name, message } => {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(format!("{}: {}", name, message)).color(palette.danger));
            });
        }
    }
}
