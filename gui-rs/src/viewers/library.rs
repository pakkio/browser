//! Poster / Masonry Shelf library view: thumbnails shown as a hand-made collage of taped photo
//! prints in natural aspect ratios, with movie play overlay, corrupted badges, annotation tags
//! and live thumbnail progress bar.

use std::collections::HashMap;

use egui::emath::Rot2;
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, TextureHandle, Ui, Vec2};

use crate::theme::{annotation_tag_color, kind_color, Palette};
use crate::thumbs::ThumbCache;
use crate::types::{format_size, Annotation, FileEntry, FileKind};

pub enum LibraryAction {
    None,
    OpenDir(String),
    OpenFile(FileEntry),
    OpenExternal(String),
    SelectFile(FileEntry),
    StartRename(FileEntry),
    StartMove(FileEntry),
    RequestDelete(FileEntry),
}

/// Texture region that fills `dst` like `object-fit: cover`, without distortion.
fn cover_uv(tex: &TextureHandle, dst: Vec2) -> Rect {
    let tex_sz = tex.size_vec2();
    let full = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    if tex_sz.x <= 0.0 || tex_sz.y <= 0.0 || dst.x <= 0.0 || dst.y <= 0.0 {
        return full;
    }
    let tex_ratio = tex_sz.x / tex_sz.y;
    let dst_ratio = dst.x / dst.y;
    if tex_ratio > dst_ratio {
        // Wider than target: crop left & right evenly
        let keep = (dst_ratio / tex_ratio).clamp(0.05, 1.0);
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(Pos2::new(pad, 0.0), Pos2::new(1.0 - pad, 1.0))
    } else {
        // Taller than target: crop top & bottom (biased toward the top for posters/covers)
        let keep = (tex_ratio / dst_ratio).clamp(0.05, 1.0);
        let top = (1.0 - keep) * 0.35;
        Rect::from_min_max(Pos2::new(0.0, top), Pos2::new(1.0, (top + keep).min(1.0)))
    }
}

/// Stable per-name randomness, so a card keeps its tilt and tape between frames.
fn name_hash(name: &str) -> u32 {
    name.bytes()
        .fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619))
}

/// Rotation of a card about its centre.
#[derive(Clone, Copy)]
struct Tilt {
    center: Pos2,
    rot: Rot2,
}

impl Tilt {
    fn pos(&self, p: Pos2) -> Pos2 {
        self.center + self.rot * (p - self.center)
    }

    fn quad(&self, r: Rect) -> [Pos2; 4] {
        [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].map(|p| self.pos(p))
    }

    fn fill(&self, painter: &egui::Painter, r: Rect, fill: Color32, stroke: Stroke) {
        painter.add(Shape::convex_polygon(self.quad(r).to_vec(), fill, stroke));
    }

    fn image(&self, painter: &egui::Painter, tex: &TextureHandle, dst: Rect) {
        let uv = cover_uv(tex, dst.size());
        let uvs = [uv.left_top(), uv.right_top(), uv.right_bottom(), uv.left_bottom()];
        let mut mesh = egui::Mesh::with_texture(tex.id());
        for (pos, uv) in self.quad(dst).into_iter().zip(uvs) {
            mesh.vertices.push(egui::epaint::Vertex { pos, uv, color: Color32::WHITE });
        }
        mesh.indices = vec![0, 1, 2, 0, 2, 3];
        painter.add(Shape::mesh(mesh));
    }

    fn text(&self, painter: &egui::Painter, at: Pos2, anchor: Align2, text: impl ToString, size: f32, color: Color32) {
        let galley = painter.layout_no_wrap(text.to_string(), FontId::proportional(size), color);
        let top_left = anchor.anchor_size(at, galley.size()).min;
        let mut shape = egui::epaint::TextShape::new(self.pos(top_left), galley, color);
        shape.angle = self.rot.angle();
        painter.add(shape);
    }
}

/// Poster height for a card of width `col_w`, honoring the loaded thumbnail's true aspect ratio
/// (clamped to `0.50..=1.80`, identical to `library-renderer.js`).
pub fn poster_thumb_height(col_w: f32, kind: FileKind, tex: Option<&TextureHandle>, name: &str) -> f32 {
    let ratio = if let Some(t) = tex {
        let s = t.size_vec2();
        if s.y > 0.0 {
            (s.x / s.y).clamp(0.50, 1.80)
        } else {
            0.72
        }
    } else {
        match kind {
            FileKind::Comic | FileKind::Pdf | FileKind::Epub => 0.68,
            FileKind::Video => 1.55,
            FileKind::Directory => 1.25,
            FileKind::Archive => 0.92,
            _ => {
                // Stable per-file collage placeholder ratio while loading
                let mut hash: u32 = 0;
                for b in name.bytes() {
                    hash = hash.wrapping_mul(31).wrapping_add(b as u32);
                }
                0.65 + ((hash >> 3) % 7) as f32 * 0.11
            }
        }
    };
    (col_w / ratio).clamp(col_w * 0.55, col_w * 2.0).round()
}

/// Shared poster card painter used by both Library view and Archive Poster Shelf view.
#[allow(clippy::too_many_arguments)]
pub fn draw_poster_card(
    ui: &mut Ui,
    palette: &Palette,
    col_w: f32,
    name: &str,
    kind: FileKind,
    size: Option<u64>,
    max_size: u64,
    is_selected: bool,
    tex: Option<&TextureHandle>,
    corrupted_reason: Option<&str>,
    annotation: Option<&Annotation>,
) -> egui::Response {
    let thumb_h = poster_thumb_height(col_w, kind, tex, name);
    let footer_h = 48.0;
    let total_h = thumb_h + footer_h;

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(col_w, total_h), Sense::click());
    // Folders can hold thousands of files: only paint what is on screen
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let hovered = resp.hovered();
    let teal = Color32::from_rgb(78, 205, 196);
    let ink = Color32::from_rgb(48, 40, 34);

    // A photo print dropped on a table: tilted a little, straightening when picked up
    let hash = name_hash(name);
    let degrees = if hovered { 0.0 } else { ((hash % 1000) as f32 / 1000.0 - 0.5) * 6.0 };
    let paper = Rect::from_min_max(
        rect.min + Vec2::new(7.0, 9.0),
        rect.max - Vec2::new(7.0, 5.0),
    )
    .translate(Vec2::new(0.0, if hovered { -3.0 } else { 0.0 }));
    let tilt = Tilt {
        center: paper.center(),
        rot: Rot2::from_angle(degrees.to_radians()),
    };
    let painter = ui.painter_at(rect.expand(10.0));

    let size_ratio = (size.unwrap_or(0) as f32 / max_size.max(1) as f32).clamp(0.0, 1.0);
    let shadow_off = (3.0 + size_ratio * 6.0).round() + if hovered { 3.0 } else { 0.0 };
    tilt.fill(
        &painter,
        paper.translate(Vec2::new(shadow_off * 0.5, shadow_off * 0.8)),
        Color32::from_black_alpha(if hovered { 120 } else { 85 }),
        Stroke::NONE,
    );

    let paper_col = if is_selected {
        Color32::from_rgb(214, 244, 240)
    } else {
        // Slightly different paper stocks
        let warm = ((hash >> 11) % 12) as u8;
        Color32::from_rgb(244 - warm / 2, 240 - warm, 230 - warm)
    };
    let border = if corrupted_reason.is_some() {
        Stroke::new(2.0_f32, palette.danger)
    } else if is_selected || hovered {
        Stroke::new(2.0_f32, teal)
    } else {
        Stroke::new(1.0_f32, Color32::from_rgb(190, 182, 168))
    };
    tilt.fill(&painter, paper, paper_col, border);

    let edge = 6.0;
    let photo_w = paper.width() - edge * 2.0;
    let photo = Rect::from_min_size(
        paper.min + Vec2::splat(edge),
        Vec2::new(photo_w, (thumb_h * photo_w / col_w).round()),
    );
    tilt.fill(&painter, photo, palette.bg_base, Stroke::NONE);

    if let Some(t) = tex {
        tilt.image(&painter, t, photo);
    } else {
        let kc = kind_color(kind);
        let badge_bg = Color32::from_rgba_unmultiplied(kc.r(), kc.g(), kc.b(), 34);
        let pill = Rect::from_center_size(photo.center(), Vec2::new(72.0, 38.0));
        tilt.fill(&painter, pill, badge_bg, Stroke::new(1.0_f32, kc));
        tilt.text(&painter, pill.center(), Align2::CENTER_CENTER, kind.badge(), 15.0, kc);
    }

    if kind == FileKind::Video {
        let center = tilt.pos(photo.center());
        let radius = if hovered { 22.0 } else { 19.0 };
        painter.circle(
            center,
            radius,
            Color32::from_rgba_unmultiplied(12, 16, 26, if hovered { 215 } else { 175 }),
            Stroke::new(1.5_f32, teal),
        );
        painter.text(
            center + Vec2::new(2.0, 0.0),
            Align2::CENTER_CENTER,
            "▶",
            FontId::proportional(17.0),
            Color32::WHITE,
        );
    }

    if let Some(reason) = corrupted_reason {
        let banner = Rect::from_center_size(photo.center(), Vec2::new((photo_w - 8.0).max(40.0), 24.0));
        tilt.fill(&painter, banner, Color32::from_rgba_unmultiplied(190, 38, 48, 225), Stroke::NONE);
        tilt.text(&painter, banner.center(), Align2::CENTER_CENTER, "⚠ CORRUPTED", 11.0, Color32::WHITE);
        let short_r = truncate_label(reason.trim_start_matches("Corrupted:").trim(), 24);
        tilt.text(
            &painter,
            Pos2::new(photo.center().x, banner.max.y + 10.0),
            Align2::CENTER_CENTER,
            short_r,
            10.0,
            Color32::from_rgb(255, 205, 205),
        );
    }

    let label_bg = Color32::from_rgba_unmultiplied(14, 18, 28, 210);
    if kind != FileKind::Directory {
        let tag = Rect::from_min_size(photo.min + Vec2::new(5.0, 5.0), Vec2::new(38.0, 18.0));
        tilt.fill(&painter, tag, label_bg, Stroke::NONE);
        tilt.text(&painter, tag.center(), Align2::CENTER_CENTER, kind.badge(), 10.0, kind_color(kind));
    }

    // Top-right annotation badges (color dot, stars, comment)
    if let Some(a) = annotation {
        let mut x_right = photo.max.x - 4.0;
        let y_top = photo.min.y + 13.0;
        if let Some(col) = a.color.as_deref().and_then(annotation_tag_color) {
            painter.circle(tilt.pos(Pos2::new(x_right - 5.0, y_top)), 5.5, col, Stroke::new(1.0_f32, Color32::WHITE));
            x_right -= 15.0;
        }
        if let Some(stars) = a.stars.filter(|&s| s > 0) {
            let pill_w = (stars as f32) * 10.5 + 8.0;
            let pill = Rect::from_min_size(Pos2::new(x_right - pill_w, photo.min.y + 5.0), Vec2::new(pill_w, 16.0));
            tilt.fill(&painter, pill, label_bg, Stroke::NONE);
            tilt.text(&painter, pill.center(), Align2::CENTER_CENTER, "★".repeat(stars as usize), 10.5, palette.star_gold);
            x_right -= pill_w + 4.0;
        }
        if a.comment.as_deref().is_some_and(|s| !s.trim().is_empty()) {
            let pill = Rect::from_min_size(Pos2::new(x_right - 18.0, photo.min.y + 5.0), Vec2::new(18.0, 16.0));
            tilt.fill(&painter, pill, label_bg, Stroke::NONE);
            tilt.text(&painter, pill.center(), Align2::CENTER_CENTER, "✎", 10.5, teal);
        }
    }

    // Caption written on the print's lower border
    let max_chars = ((photo_w - 4.0) / 7.0).max(10.0) as usize;
    tilt.text(
        &painter,
        Pos2::new(paper.center().x, photo.max.y + 4.0),
        Align2::CENTER_TOP,
        truncate_label(name, max_chars),
        12.5,
        ink,
    );
    let meta = if kind == FileKind::Directory {
        "Folder".to_string()
    } else {
        size.map(format_size).unwrap_or_else(|| kind.label().to_string())
    };
    tilt.text(
        &painter,
        Pos2::new(paper.center().x, photo.max.y + 20.0),
        Align2::CENTER_TOP,
        meta,
        10.0,
        Color32::from_rgb(122, 110, 98),
    );

    // Strip of translucent tape holding the top edge, placed differently on each print
    let tape_x = paper.min.x + paper.width() * (0.3 + ((hash >> 17) % 40) as f32 / 100.0);
    let tape = Rect::from_center_size(Pos2::new(tape_x, paper.min.y), Vec2::new((col_w * 0.3).min(58.0), 15.0));
    let tape_tilt = Tilt {
        center: tilt.pos(tape.center()),
        rot: Rot2::from_angle((degrees + ((hash >> 23) % 17) as f32 - 8.0).to_radians()),
    };
    let tape = Rect::from_center_size(tape_tilt.center, tape.size());
    tape_tilt.fill(&painter, tape, Color32::from_rgba_unmultiplied(232, 214, 160, 150), Stroke::NONE);

    resp
}

/// Show the live thumbnail loading bar if a thumbnail stream is active.
pub fn show_thumb_progress(ui: &mut Ui, palette: &Palette, thumbs: &ThumbCache) {
    if let Some((done, total)) = thumbs.progress() {
        let pct = (done as f32 / total.max(1) as f32).clamp(0.0, 1.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "Loading posters… {} / {} ({:.0}%)",
                    done,
                    total,
                    pct * 100.0
                ))
                .small()
                .color(Color32::from_rgb(78, 205, 196)),
            );
            ui.add(
                egui::ProgressBar::new(pct)
                    .desired_width((ui.available_width() - 12.0).max(80.0))
                    .desired_height(6.0),
            );
        });
        ui.add_space(4.0);
    } else {
        let _ = palette;
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show_library_grid(
    ui: &mut Ui,
    palette: &Palette,
    current_dir: &str,
    entries: &[FileEntry],
    selected_path: Option<&str>,
    annotations: &HashMap<String, Annotation>,
    thumbs: &ThumbCache,
    card_size: &mut f32,
) -> LibraryAction {
    let mut action = LibraryAction::None;

    // Header bar matching `.library-header`
    ui.horizontal_wrapped(|ui| {
        let title = current_dir
            .rsplit('/')
            .find(|s| !s.is_empty())
            .unwrap_or("Library");
        ui.heading(RichText::new(title).color(Color32::from_rgb(78, 205, 196)));
        ui.label(
            RichText::new(format!("{} items", entries.len()))
                .small()
                .color(palette.text_muted),
        );
        if !current_dir.is_empty() {
            ui.separator();
            ui.label(RichText::new(current_dir).small().monospace().color(palette.text_muted));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(
                egui::Slider::new(card_size, 130.0..=300.0)
                    .show_value(false)
                    .text("Poster size"),
            );
        });
    });
    ui.add_space(4.0);
    show_thumb_progress(ui, palette, thumbs);
    ui.separator();

    if entries.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(RichText::new("No matching files in this folder.").color(palette.text_muted));
        });
        return action;
    }

    let avail_w = ui.available_width().max(*card_size);
    let spacing = 14.0;
    let cols = ((avail_w + spacing) / (*card_size + spacing)).floor().max(1.0) as usize;
    let col_w = ((avail_w - spacing * (cols as f32 - 1.0)) / cols as f32).max(120.0);
    let max_size = entries.iter().filter_map(|e| e.size).max().unwrap_or(1).max(1);

    // Distribute items across masonry columns (always placing the next item in the shortest column)
    let mut col_items: Vec<Vec<&FileEntry>> = vec![Vec::new(); cols];
    let mut col_heights: Vec<f32> = vec![0.0; cols];
    for entry in entries {
        let best_col = col_heights
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap_or(0);
        let tex = thumbs.get(&entry.rel_path);
        let h = poster_thumb_height(col_w, entry.kind, tex, &entry.name) + 48.0 + spacing;
        col_heights[best_col] += h;
        col_items[best_col].push(entry);
    }

    egui::ScrollArea::vertical()
        .id_salt("library_poster_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = spacing;
                for col in &col_items {
                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        ui.spacing_mut().item_spacing.y = spacing;
                        for entry in col {
                            let is_selected = selected_path == Some(entry.rel_path.as_str());
                            let ann = annotations.get(&entry.rel_path);
                            let tex = thumbs.get(&entry.rel_path);
                            let corrupted = thumbs.corrupted_reason(&entry.rel_path);

                            let resp = draw_poster_card(
                                ui,
                                palette,
                                col_w,
                                &entry.name,
                                entry.kind,
                                entry.size,
                                max_size,
                                is_selected,
                                tex,
                                corrupted,
                                ann,
                            );

                            if resp.clicked() || resp.double_clicked() {
                                if entry.is_dir {
                                    action = LibraryAction::OpenDir(entry.rel_path.clone());
                                } else {
                                    action = LibraryAction::OpenFile((*entry).clone());
                                }
                            } else if resp.secondary_clicked() {
                                action = LibraryAction::SelectFile((*entry).clone());
                            }

                            resp.context_menu(|ui| {
                                if !entry.is_dir && ui.button("▶ Open with Default App").clicked() {
                                    action = LibraryAction::OpenExternal(entry.rel_path.clone());
                                    ui.close_menu();
                                }
                                if ui.button("Inspect Details").clicked() {
                                    action = LibraryAction::SelectFile((*entry).clone());
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button("Rename... (F2)").clicked() {
                                    action = LibraryAction::StartRename((*entry).clone());
                                    ui.close_menu();
                                }
                                if ui.button("Move...").clicked() {
                                    action = LibraryAction::StartMove((*entry).clone());
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button(RichText::new("Delete (Del)").color(palette.danger)).clicked() {
                                    action = LibraryAction::RequestDelete((*entry).clone());
                                    ui.close_menu();
                                }
                            });

                            let tip = match corrupted {
                                Some(reason) => format!("{}\n⚠ {}", entry.name, reason),
                                None => entry.name.clone(),
                            };
                            resp.on_hover_text(tip);
                        }
                    });
                }
            });
            ui.add_space(16.0);
        });

    action
}

pub fn truncate_label(s: &str, max_chars: usize) -> String {
    let max_chars = max_chars.max(8);
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let kept: String = s.chars().take(max_chars - 1).collect();
        format!("{}…", kept)
    }
}
