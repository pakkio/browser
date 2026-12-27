//! Native image viewer with zoom, drag-to-pan, fit modes, rotation, and double-page pair mode.

use egui::{Color32, ColorImage, Context, Pos2, Rect, RichText, Sense, TextureHandle, TextureOptions, Ui, Vec2};

use crate::theme::Palette;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FitMode {
    FitPage,
    FitWidth,
    Actual,
}

pub struct ImageViewer {
    pub path: String,
    pub texture: Option<TextureHandle>,
    pub pair_path: Option<String>,
    pub pair_texture: Option<TextureHandle>,
    pub loading: bool,
    pub error: Option<String>,
    pub zoom: f32,
    pub fit: FitMode,
    pub rotation_steps: u8, // 0, 1, 2, 3 (* 90 deg)
    pub pan: Vec2,
    pub double_mode: bool,
    pub original_size: Option<[usize; 2]>,
}

pub enum ImageAction {
    None,
    PrevImage,
    NextImage,
    ToggleDouble(bool),
    OpenExternal,
}

impl ImageViewer {
    pub fn new(path: String) -> Self {
        Self {
            path,
            texture: None,
            pair_path: None,
            pair_texture: None,
            loading: true,
            error: None,
            zoom: 1.0,
            fit: FitMode::FitPage,
            rotation_steps: 0,
            pan: Vec2::ZERO,
            double_mode: false,
            original_size: None,
        }
    }

    pub fn set_image(&mut self, ctx: &Context, img: ColorImage) {
        self.original_size = Some(img.size);
        let tex = ctx.load_texture(format!("img:{}", self.path), img, TextureOptions::LINEAR);
        self.texture = Some(tex);
        self.loading = false;
        self.error = None;
        self.pan = Vec2::ZERO;
    }

    pub fn set_pair_image(&mut self, ctx: &Context, pair_path: String, img: ColorImage) {
        let tex = ctx.load_texture(format!("img-pair:{}", pair_path), img, TextureOptions::LINEAR);
        self.pair_path = Some(pair_path);
        self.pair_texture = Some(tex);
    }

    pub fn zoom_by(&mut self, factor: f32) {
        self.fit = FitMode::Actual;
        self.zoom = (self.zoom * factor).clamp(0.1, 8.0);
    }

    pub fn reset_view(&mut self) {
        self.fit = FitMode::FitPage;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.rotation_steps = 0;
    }

    pub fn show(&mut self, ui: &mut Ui, palette: &Palette, hide_toolbar: bool) -> ImageAction {
        let mut action = ImageAction::None;

        // Toolbar (hidden in Z full-screen zen zoom)
        if !hide_toolbar {
            ui.horizontal_wrapped(|ui| {
                if ui.button("◀ Prev").clicked() {
                    action = ImageAction::PrevImage;
                }
                if ui.button("Next ▶").clicked() {
                    action = ImageAction::NextImage;
                }
                ui.separator();
                if ui.button("−").on_hover_text("Zoom out (-)").clicked() {
                    self.zoom_by(0.8);
                }
                ui.label(format!("{:.0}%", self.zoom * 100.0));
                if ui.button("+").on_hover_text("Zoom in (+)").clicked() {
                    self.zoom_by(1.25);
                }
                if ui.selectable_label(self.fit == FitMode::FitPage, "Fit").clicked() {
                    self.fit = FitMode::FitPage;
                    self.zoom = 1.0;
                    self.pan = Vec2::ZERO;
                }
                if ui.selectable_label(self.fit == FitMode::FitWidth, "Width").clicked() {
                    self.fit = FitMode::FitWidth;
                    self.zoom = 1.0;
                    self.pan = Vec2::ZERO;
                }
                if ui.selectable_label(self.fit == FitMode::Actual, "100%").clicked() {
                    self.fit = FitMode::Actual;
                    self.zoom = 1.0;
                    self.pan = Vec2::ZERO;
                }
                ui.separator();
                if ui.button("↻ Rotate").clicked() {
                    self.rotation_steps = (self.rotation_steps + 1) % 4;
                }
                let dbl = ui
                    .selectable_label(self.double_mode, "2-Page")
                    .on_hover_text("Show current + next image side by side (D)");
                if dbl.clicked() {
                    self.double_mode = !self.double_mode;
                    action = ImageAction::ToggleDouble(self.double_mode);
                }
                if let Some([w, h]) = self.original_size {
                    ui.separator();
                    ui.label(RichText::new(format!("{} × {}", w, h)).small().color(palette.text_muted));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Open Externally").clicked() {
                        action = ImageAction::OpenExternal;
                    }
                });
            });
            ui.separator();
        }

        if self.loading {
            ui.centered_and_justified(|ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Loading image...");
                });
            });
            return action;
        }
        if let Some(err) = &self.error {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(format!("Failed to load image: {}", err)).color(palette.danger));
            });
            return action;
        }

        if self.texture.is_none() {
            return action;
        }

        let avail = ui.available_size();
        let (rect, resp) = ui.allocate_exact_size(avail, Sense::click_and_drag());
        ui.painter().rect_filled(rect, 0.0, palette.bg_base);

        // Ctrl+scroll zoom, drag pan
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                if ui.input(|i| i.modifiers.ctrl) {
                    let factor = if scroll > 0.0 { 1.12 } else { 0.89 };
                    self.zoom_by(factor);
                } else if self.fit != FitMode::FitPage {
                    self.pan.y += scroll;
                }
            }
        }
        if resp.dragged() {
            self.pan += resp.drag_delta();
        }
        if resp.double_clicked() {
            self.reset_view();
        }

        let Some(tex) = &self.texture else {
            return action;
        };
        let painter = ui.painter_at(rect);

        if self.double_mode {
            if let Some(tex2) = &self.pair_texture {
                let gap = 8.0;
                let half_w = (rect.width() - gap) * 0.5;
                let left_box = Rect::from_min_size(rect.min, Vec2::new(half_w, rect.height()));
                let right_box = Rect::from_min_size(
                    Pos2::new(rect.min.x + half_w + gap, rect.min.y),
                    Vec2::new(half_w, rect.height()),
                );
                draw_fitted_texture(&painter, tex, left_box, self.fit, self.zoom, self.pan, 0);
                draw_fitted_texture(&painter, tex2, right_box, self.fit, self.zoom, self.pan, 0);
                return action;
            }
        }

        draw_fitted_texture(
            &painter,
            tex,
            rect,
            self.fit,
            self.zoom,
            self.pan,
            self.rotation_steps,
        );

        action
    }
}

pub fn draw_fitted_texture(
    painter: &egui::Painter,
    tex: &TextureHandle,
    bounds: Rect,
    fit: FitMode,
    zoom: f32,
    pan: Vec2,
    rotation_steps: u8,
) {
    let raw_size = tex.size_vec2();
    let rotated = rotation_steps % 2 == 1;
    let eff = if rotated {
        Vec2::new(raw_size.y, raw_size.x)
    } else {
        raw_size
    };

    let scale = match fit {
        FitMode::FitPage => (bounds.width() / eff.x.max(1.0)).min(bounds.height() / eff.y.max(1.0)) * zoom,
        FitMode::FitWidth => (bounds.width() / eff.x.max(1.0)) * zoom,
        FitMode::Actual => zoom,
    };

    let draw_size = raw_size * scale;
    let center = bounds.center() + pan;

    if rotation_steps.is_multiple_of(4) {
        let img_rect = Rect::from_center_size(center, draw_size);
        painter.image(
            tex.id(),
            img_rect,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        // Rotate textured quad using egui Mesh
        let angle = (rotation_steps as f32) * std::f32::consts::FRAC_PI_2;
        let (sin, cos) = angle.sin_cos();
        let hw = draw_size.x * 0.5;
        let hh = draw_size.y * 0.5;
        let corners = [
            Vec2::new(-hw, -hh),
            Vec2::new(hw, -hh),
            Vec2::new(hw, hh),
            Vec2::new(-hw, hh),
        ];
        let uvs = [
            Pos2::new(0.0, 0.0),
            Pos2::new(1.0, 0.0),
            Pos2::new(1.0, 1.0),
            Pos2::new(0.0, 1.0),
        ];
        let mut mesh = egui::Mesh::with_texture(tex.id());
        for (c, uv) in corners.iter().zip(uvs.iter()) {
            let rx = c.x * cos - c.y * sin;
            let ry = c.x * sin + c.y * cos;
            mesh.vertices.push(egui::epaint::Vertex {
                pos: Pos2::new(center.x + rx, center.y + ry),
                uv: *uv,
                color: Color32::WHITE,
            });
        }
        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        painter.add(egui::Shape::mesh(mesh));
    }
}
