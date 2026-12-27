//! Responsive library card grid view with thumbnails, annotation badges, and kind indicators.

use std::collections::HashMap;

use egui::{Align2, Color32, CornerRadius, FontId, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::theme::{annotation_tag_color, kind_color, Palette};
use crate::thumbs::ThumbCache;
use crate::types::{format_size, Annotation, FileEntry, FileKind};

pub enum LibraryAction {
    None,
    OpenDir(String),
    OpenFile(FileEntry),
    SelectFile(FileEntry),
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
    card_size: f32,
) -> LibraryAction {
    let mut action = LibraryAction::None;

    ui.horizontal(|ui| {
        ui.heading(RichText::new("Library").color(palette.text_primary));
        ui.separator();
        let display_dir = if current_dir.is_empty() { "/" } else { current_dir };
        ui.label(RichText::new(display_dir).color(palette.text_muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{} items", entries.len()))
                    .small()
                    .color(palette.text_muted),
            );
        });
    });
    ui.add_space(6.0);

    if entries.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(RichText::new("No matching files in this folder.").color(palette.text_muted));
        });
        return action;
    }

    let avail_w = ui.available_width().max(card_size);
    let spacing = 12.0;
    let cols = ((avail_w + spacing) / (card_size + spacing)).floor().max(1.0) as usize;
    let actual_w = ((avail_w - spacing * (cols as f32 - 1.0)) / cols as f32).max(120.0);
    let thumb_h = (actual_w * 0.78).round();
    let total_h = thumb_h + 52.0;

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for row in entries.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = spacing;
                for entry in row {
                    let is_selected = selected_path == Some(entry.rel_path.as_str());
                    let ann = annotations.get(&entry.rel_path);
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(actual_w, total_h), Sense::click());

                    let bg = if is_selected {
                        palette.bg_selected
                    } else if resp.hovered() {
                        palette.bg_card_hover
                    } else {
                        palette.bg_card
                    };
                    let border_color = if is_selected || resp.hovered() {
                        palette.accent
                    } else {
                        palette.border
                    };

                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, CornerRadius::same(10), bg);
                    painter.rect_stroke(
                        rect,
                        CornerRadius::same(10),
                        Stroke::new(if is_selected { 2.0_f32 } else { 1.0_f32 }, border_color),
                        StrokeKind::Inside,
                    );

                    // Thumbnail region
                    let thumb_rect = egui::Rect::from_min_size(
                        rect.min + Vec2::new(6.0, 6.0),
                        Vec2::new(actual_w - 12.0, thumb_h - 6.0),
                    );
                    painter.rect_filled(thumb_rect, CornerRadius::same(6), palette.bg_base);

                    if let Some(tex) = thumbs.get(&entry.rel_path) {
                        let tex_size = tex.size_vec2();
                        let scale = (thumb_rect.width() / tex_size.x.max(1.0))
                            .min(thumb_rect.height() / tex_size.y.max(1.0));
                        let draw_size = tex_size * scale;
                        let img_rect = egui::Rect::from_center_size(thumb_rect.center(), draw_size);
                        painter.image(
                            tex.id(),
                            img_rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        let kc = kind_color(entry.kind);
                        let badge_bg = Color32::from_rgba_unmultiplied(kc.r(), kc.g(), kc.b(), 36);
                        let pill = egui::Rect::from_center_size(thumb_rect.center(), Vec2::new(66.0, 34.0));
                        painter.rect_filled(pill, CornerRadius::same(8), badge_bg);
                        painter.rect_stroke(pill, CornerRadius::same(8), Stroke::new(1.0_f32, kc), StrokeKind::Inside);
                        painter.text(
                            pill.center(),
                            Align2::CENTER_CENTER,
                            entry.kind.badge(),
                            FontId::proportional(14.0),
                            kc,
                        );
                    }

                    // Kind pill top-left
                    if entry.kind != FileKind::Directory {
                        let kc = kind_color(entry.kind);
                        let tag_rect = egui::Rect::from_min_size(
                            thumb_rect.min + Vec2::new(4.0, 4.0),
                            Vec2::new(38.0, 18.0),
                        );
                        painter.rect_filled(
                            tag_rect,
                            CornerRadius::same(4),
                            Color32::from_rgba_unmultiplied(15, 17, 26, 200),
                        );
                        painter.text(
                            tag_rect.center(),
                            Align2::CENTER_CENTER,
                            entry.kind.badge(),
                            FontId::proportional(10.0),
                            kc,
                        );
                    }

                    // Annotation color dot & stars top-right
                    if let Some(a) = ann {
                        let mut x_right = thumb_rect.max.x - 6.0;
                        if let Some(col_name) = a.color.as_deref() {
                            if let Some(col) = annotation_tag_color(col_name) {
                                painter.circle_filled(egui::pos2(x_right - 5.0, thumb_rect.min.y + 11.0), 5.5, col);
                                x_right -= 15.0;
                            }
                        }
                        if let Some(stars) = a.stars.filter(|&s| s > 0) {
                            let s_text = "*".repeat(stars as usize);
                            painter.text(
                                egui::pos2(x_right, thumb_rect.min.y + 11.0),
                                Align2::RIGHT_CENTER,
                                s_text,
                                FontId::proportional(14.0),
                                palette.star_gold,
                            );
                        }
                    }

                    // Title & metadata footer
                    let name_pos = egui::pos2(rect.min.x + 8.0, thumb_rect.max.y + 8.0);
                    let display_name = truncate_label(&entry.name, (actual_w / 7.5) as usize);
                    painter.text(
                        name_pos,
                        Align2::LEFT_TOP,
                        display_name,
                        FontId::proportional(13.0),
                        palette.text_primary,
                    );

                    let meta = if entry.is_dir {
                        "Folder".to_string()
                    } else {
                        entry.size.map(format_size).unwrap_or_else(|| entry.kind.label().to_string())
                    };
                    painter.text(
                        egui::pos2(rect.min.x + 8.0, thumb_rect.max.y + 27.0),
                        Align2::LEFT_TOP,
                        meta,
                        FontId::proportional(11.0),
                        palette.text_muted,
                    );

                    if resp.clicked() || resp.double_clicked() {
                        if entry.is_dir {
                            action = LibraryAction::OpenDir(entry.rel_path.clone());
                        } else {
                            action = LibraryAction::OpenFile(entry.clone());
                        }
                    } else if resp.secondary_clicked() {
                        action = LibraryAction::SelectFile(entry.clone());
                    }

                    resp.on_hover_text(&entry.name);
                }
            });
            ui.add_space(spacing);
        }
    });

    action
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    let max_chars = max_chars.max(8);
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let kept: String = s.chars().take(max_chars - 1).collect();
        format!("{}…", kept)
    }
}
