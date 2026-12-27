//! Poster / Masonry Shelf library view matching the web browser's `LibraryRenderer`:
//! natural aspect-ratio poster cards, full-bleed cover framing, book-spine left accent,
//! movie play overlay, corrupted badges, annotation tags, and live thumbnail progress bar.

use std::collections::HashMap;

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2};

use crate::theme::{annotation_tag_color, kind_color, Palette};
use crate::thumbs::ThumbCache;
use crate::types::{format_size, Annotation, FileEntry, FileKind};

pub enum LibraryAction {
    None,
    OpenDir(String),
    OpenFile(FileEntry),
    OpenExternal(String),
    SelectFile(FileEntry),
}

/// Draw a full-bleed (`object-fit: cover`) cropped texture filling `dst` without distortion.
pub fn draw_cover_texture(painter: &egui::Painter, tex: &TextureHandle, dst: Rect) {
    let tex_sz = tex.size_vec2();
    if tex_sz.x <= 0.0 || tex_sz.y <= 0.0 || dst.width() <= 0.0 || dst.height() <= 0.0 {
        return;
    }
    let tex_ratio = tex_sz.x / tex_sz.y;
    let dst_ratio = dst.width() / dst.height();
    let uv = if tex_ratio > dst_ratio {
        // Wider than target: crop left & right evenly
        let keep = (dst_ratio / tex_ratio).clamp(0.05, 1.0);
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(Pos2::new(pad, 0.0), Pos2::new(1.0 - pad, 1.0))
    } else {
        // Taller than target: crop top & bottom evenly (slightly biased toward top for posters/covers)
        let keep = (tex_ratio / dst_ratio).clamp(0.05, 1.0);
        let top = (1.0 - keep) * 0.35;
        Rect::from_min_max(Pos2::new(0.0, top), Pos2::new(1.0, (top + keep).min(1.0)))
    };
    painter.image(tex.id(), dst, uv, Color32::WHITE);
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
    let hovered = resp.hovered();

    // Subtle lift on hover + size-scaled drop shadow (matching web browser book-shadow-depth)
    let draw_rect = if hovered { rect.translate(Vec2::new(0.0, -3.0)) } else { rect };
    let size_ratio = (size.unwrap_or(0) as f32 / max_size.max(1) as f32).clamp(0.0, 1.0);
    let shadow_off = (3.0 + size_ratio * 8.0).round();
    let shadow_rect = draw_rect.translate(Vec2::new(shadow_off * 0.55, shadow_off * 0.7));
    ui.painter().rect_filled(
        shadow_rect,
        CornerRadius::same(9),
        Color32::from_rgba_unmultiplied(0, 0, 0, if hovered { 130 } else { 85 }),
    );

    let bg = if is_selected {
        palette.bg_selected
    } else if hovered {
        palette.bg_card_hover
    } else {
        palette.bg_card
    };
    let border_col = if corrupted_reason.is_some() {
        palette.danger
    } else if is_selected || hovered {
        Color32::from_rgb(78, 205, 196)
    } else {
        palette.border
    };

    let painter = ui.painter_at(draw_rect.expand(2.0));
    painter.rect_filled(draw_rect, CornerRadius::same(8), bg);

    // Poster image region (full-bleed edge-to-edge)
    let thumb_rect = Rect::from_min_size(draw_rect.min, Vec2::new(col_w, thumb_h));
    painter.rect_filled(
        thumb_rect,
        CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        },
        palette.bg_base,
    );

    if let Some(t) = tex {
        let clip_painter = ui.painter_at(thumb_rect);
        draw_cover_texture(&clip_painter, t, thumb_rect);
    } else {
        let kc = kind_color(kind);
        let badge_bg = Color32::from_rgba_unmultiplied(kc.r(), kc.g(), kc.b(), 34);
        let pill = Rect::from_center_size(thumb_rect.center(), Vec2::new(72.0, 38.0));
        painter.rect_filled(pill, CornerRadius::same(8), badge_bg);
        painter.rect_stroke(pill, CornerRadius::same(8), Stroke::new(1.0_f32, kc), StrokeKind::Inside);
        painter.text(
            pill.center(),
            Align2::CENTER_CENTER,
            kind.badge(),
            FontId::proportional(15.0),
            kc,
        );
    }

    // Movie / Video play button overlay badge on poster
    if kind == FileKind::Video {
        let center = thumb_rect.center();
        let radius = if hovered { 22.0 } else { 19.0 };
        painter.circle_filled(
            center,
            radius,
            Color32::from_rgba_unmultiplied(12, 16, 26, if hovered { 215 } else { 175 }),
        );
        painter.circle_stroke(
            center,
            radius,
            Stroke::new(1.5_f32, Color32::from_rgb(78, 205, 196)),
        );
        painter.text(
            center + Vec2::new(2.0, 0.0),
            Align2::CENTER_CENTER,
            "▶",
            FontId::proportional(17.0),
            Color32::WHITE,
        );
    }

    // Corrupted warning overlay (matches library-corrupted-badge)
    if let Some(reason) = corrupted_reason {
        let banner = Rect::from_min_size(
            Pos2::new(thumb_rect.min.x + 8.0, thumb_rect.center().y - 12.0),
            Vec2::new((col_w - 16.0).max(40.0), 24.0),
        );
        painter.rect_filled(
            banner,
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(190, 38, 48, 225),
        );
        painter.text(
            banner.center(),
            Align2::CENTER_CENTER,
            "⚠ CORRUPTED",
            FontId::proportional(11.0),
            Color32::WHITE,
        );
        let short_r = truncate_label(reason.trim_start_matches("Corrupted:").trim(), 24);
        painter.text(
            Pos2::new(thumb_rect.center().x, banner.max.y + 10.0),
            Align2::CENTER_CENTER,
            short_r,
            FontId::proportional(10.0),
            Color32::from_rgb(255, 205, 205),
        );
    }

    // Top-left file type badge pill
    if kind != FileKind::Directory {
        let kc = kind_color(kind);
        let tag_rect = Rect::from_min_size(thumb_rect.min + Vec2::new(9.0, 6.0), Vec2::new(38.0, 18.0));
        painter.rect_filled(
            tag_rect,
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(14, 18, 28, 210),
        );
        painter.text(
            tag_rect.center(),
            Align2::CENTER_CENTER,
            kind.badge(),
            FontId::proportional(10.0),
            kc,
        );
    }

    // Top-right annotation badges (color dot, stars, comment/bookmark)
    if let Some(a) = annotation {
        let mut x_right = thumb_rect.max.x - 6.0;
        let y_top = thumb_rect.min.y + 13.0;
        if let Some(col_name) = a.color.as_deref() {
            if let Some(col) = annotation_tag_color(col_name) {
                painter.circle_filled(Pos2::new(x_right - 5.0, y_top), 5.5, col);
                painter.circle_stroke(Pos2::new(x_right - 5.0, y_top), 5.5, Stroke::new(1.0_f32, Color32::WHITE));
                x_right -= 15.0;
            }
        }
        if let Some(stars) = a.stars.filter(|&s| s > 0) {
            let s_txt = "★".repeat(stars as usize);
            let pill_w = (stars as f32) * 10.5 + 8.0;
            let pill = Rect::from_min_size(Pos2::new(x_right - pill_w, thumb_rect.min.y + 5.0), Vec2::new(pill_w, 16.0));
            painter.rect_filled(pill, CornerRadius::same(4), Color32::from_rgba_unmultiplied(14, 18, 28, 205));
            painter.text(
                pill.center(),
                Align2::CENTER_CENTER,
                s_txt,
                FontId::proportional(10.5),
                palette.star_gold,
            );
            x_right -= pill_w + 4.0;
        }
        if a.comment.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false) {
            let pill = Rect::from_min_size(Pos2::new(x_right - 18.0, thumb_rect.min.y + 5.0), Vec2::new(18.0, 16.0));
            painter.rect_filled(pill, CornerRadius::same(4), Color32::from_rgba_unmultiplied(14, 18, 28, 205));
            painter.text(
                pill.center(),
                Align2::CENTER_CENTER,
                "✎",
                FontId::proportional(10.5),
                Color32::from_rgb(78, 205, 196),
            );
        }
    }

    // Footer bar (name + teal size pill matching `.library-info` / `.library-size`)
    let footer_rect = Rect::from_min_size(Pos2::new(draw_rect.min.x, thumb_rect.max.y), Vec2::new(col_w, footer_h));
    painter.rect_filled(
        footer_rect,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 8,
            se: 8,
        },
        Color32::from_rgba_unmultiplied(12, 16, 26, 170),
    );
    let max_chars = ((col_w - 20.0) / 7.2).max(10.0) as usize;
    painter.text(
        Pos2::new(footer_rect.min.x + 11.0, footer_rect.min.y + 7.0),
        Align2::LEFT_TOP,
        truncate_label(name, max_chars),
        FontId::proportional(12.5),
        palette.text_primary,
    );
    let meta = if kind == FileKind::Directory {
        "Folder".to_string()
    } else {
        size.map(format_size).unwrap_or_else(|| kind.label().to_string())
    };
    let pill_w = (meta.len() as f32 * 6.5 + 14.0).min(col_w - 22.0);
    let size_pill = Rect::from_min_size(
        Pos2::new(footer_rect.min.x + 11.0, footer_rect.min.y + 25.0),
        Vec2::new(pill_w, 17.0),
    );
    let teal = Color32::from_rgb(78, 205, 196);
    painter.rect_filled(
        size_pill,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(78, 205, 196, 36),
    );
    painter.text(
        size_pill.center(),
        Align2::CENTER_CENTER,
        meta,
        FontId::proportional(10.5),
        teal,
    );

    // Signature 4px left book-spine accent bar (matching `.library-book::after`)
    let spine = Rect::from_min_size(draw_rect.min, Vec2::new(4.0, total_h));
    let spine_col = if corrupted_reason.is_some() {
        palette.danger
    } else if kind == FileKind::Video {
        kind_color(FileKind::Video)
    } else if kind == FileKind::Archive {
        kind_color(FileKind::Archive)
    } else {
        teal
    };
    painter.rect_filled(
        spine,
        CornerRadius {
            nw: 8,
            ne: 0,
            sw: 8,
            se: 0,
        },
        Color32::from_rgba_unmultiplied(spine_col.r(), spine_col.g(), spine_col.b(), 205),
    );

    // Card border
    painter.rect_stroke(
        draw_rect,
        CornerRadius::same(8),
        Stroke::new(if is_selected || hovered { 1.8_f32 } else { 1.0_f32 }, border_col),
        StrokeKind::Inside,
    );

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
