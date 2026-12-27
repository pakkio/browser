//! Native in-app Video & Audio player with `ffmpeg` real-time RGBA/PCM decoding, `rodio` audio
//! output, timeline seek, chapters, `.srt`/`.vtt` subtitles overlay, `Z` full-screen playback,
//! and system external player fallback.

use std::path::PathBuf;

use egui::{Align2, Color32, ColorImage, Context, CornerRadius, FontId, Pos2, Rect, RichText, Sense, TextureHandle, TextureOptions, Ui, Vec2};

use crate::theme::Palette;
use crate::types::{format_duration, FileKind, VideoInfo};
use crate::viewers::player::{active_subtitle, parse_subtitles, NativePlayer, SubtitleCue};

pub struct MediaViewer {
    pub path: String,
    pub kind: FileKind,
    pub info: Option<VideoInfo>,
    pub frame: Option<TextureHandle>,
    pub loading_info: bool,
    pub scrub_secs: f64,
    pub is_scrubbing: bool,
    pub show_subtitles: bool,
    pub subtitles: Vec<SubtitleCue>,
    pub subtitle_name: Option<String>,
    pub player: NativePlayer,
    pub auto_started: bool,
}

pub enum MediaAction {
    None,
    OpenExternal,
    ToggleToc,
}

impl MediaViewer {
    pub fn new(path: String, full_path: PathBuf, kind: FileKind) -> Self {
        let is_video = kind == FileKind::Video;
        let player = NativePlayer::new(full_path, is_video, 0, 0, 0.0);
        Self {
            path,
            kind,
            info: None,
            frame: None,
            loading_info: is_video,
            scrub_secs: 0.0,
            is_scrubbing: false,
            show_subtitles: true,
            subtitles: Vec::new(),
            subtitle_name: None,
            player,
            auto_started: false,
        }
    }

    pub fn set_info(&mut self, info: VideoInfo, ctx: &Context) {
        self.loading_info = false;
        self.player.update_meta(info.width, info.height, info.duration);
        self.info = Some(info);
        if !self.auto_started {
            self.auto_started = true;
            self.player.start_at(0.0, ctx);
        }
    }

    pub fn set_subtitles(&mut self, name: String, raw: &str) {
        self.subtitles = parse_subtitles(raw);
        self.subtitle_name = Some(name);
    }

    pub fn set_preview_frame(&mut self, ctx: &Context, img: ColorImage) {
        if self.frame.is_none() {
            self.frame = Some(ctx.load_texture(format!("vid-frame:{}", self.path), img, TextureOptions::LINEAR));
        }
    }

    pub fn toggle_pause(&mut self, ctx: &Context) {
        self.player.toggle_pause(ctx);
    }

    pub fn seek_to(&mut self, secs: f64, ctx: &Context) {
        let max_d = self.player.duration;
        let clamped = if max_d > 0.0 {
            secs.clamp(0.0, max_d)
        } else {
            secs.max(0.0)
        };
        self.scrub_secs = clamped;
        self.player.start_at(clamped, ctx);
    }

    pub fn seek_relative(&mut self, delta: f64, ctx: &Context) {
        let cur = self.player.current_time();
        self.seek_to(cur + delta, ctx);
    }

    pub fn toggle_mute(&mut self) {
        self.player.muted = !self.player.muted;
        self.player.apply_volume();
    }

    pub fn toggle_subtitles(&mut self) {
        self.show_subtitles = !self.show_subtitles;
    }

    pub fn show(&mut self, ui: &mut Ui, palette: &Palette, zen_zoom: bool) -> MediaAction {
        let mut action = MediaAction::None;
        let ctx = ui.ctx().clone();

        // Auto-start audio playback immediately on first frame
        if self.kind == FileKind::Audio && !self.auto_started {
            self.auto_started = true;
            self.player.start_at(0.0, &ctx);
        }

        // Pump the latest decoded video frame into the GPU texture
        if let Some(img) = self.player.take_new_frame() {
            if let Some(tex) = &mut self.frame {
                tex.set(img, TextureOptions::LINEAR);
            } else {
                self.frame = Some(ctx.load_texture(format!("vid-live:{}", self.path), img, TextureOptions::LINEAR));
            }
        }

        // Keep timeline smoothly updated while playing
        let cur_time = self.player.current_time();
        if !self.is_scrubbing {
            self.scrub_secs = cur_time;
        }
        if self.player.playing {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }

        // Top toolbar (hidden in Z full-screen zen mode)
        if !zen_zoom {
            ui.horizontal_wrapped(|ui| {
                let play_lbl = if self.player.playing { "⏸ Pause" } else { "▶ Play" };
                if ui.button(play_lbl).on_hover_text("Play / Pause (Space)").clicked() {
                    self.player.toggle_pause(&ctx);
                }
                if ui.small_button("−10s").on_hover_text("Seek back 10s (Left)").clicked() {
                    self.seek_relative(-10.0, &ctx);
                }
                if ui.small_button("+10s").on_hover_text("Seek forward 10s (Right)").clicked() {
                    self.seek_relative(10.0, &ctx);
                }
                ui.separator();
                let mute_lbl = if self.player.muted { "🔇" } else { "🔊" };
                if ui.small_button(mute_lbl).on_hover_text("Mute (M)").clicked() {
                    self.toggle_mute();
                }
                let vol_resp = ui.add(
                    egui::Slider::new(&mut self.player.volume, 0.0..=1.0)
                        .show_value(false)
                        .fixed_decimals(2),
                );
                if vol_resp.changed() {
                    self.player.muted = false;
                    self.player.apply_volume();
                }
                if !self.subtitles.is_empty() {
                    ui.separator();
                    let sub_lbl = format!("CC {}", if self.show_subtitles { "On" } else { "Off" });
                    if ui
                        .selectable_label(self.show_subtitles, sub_lbl)
                        .on_hover_text(format!(
                            "Subtitles (S): {}",
                            self.subtitle_name.as_deref().unwrap_or("")
                        ))
                        .clicked()
                    {
                        self.toggle_subtitles();
                    }
                }
                if let Some(info) = &self.info {
                    ui.separator();
                    if info.width > 0 && info.height > 0 {
                        ui.label(
                            RichText::new(format!("{} × {}  {}", info.width, info.height, info.codec))
                                .small()
                                .color(palette.text_muted),
                        );
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("External Player")
                        .on_hover_text("Open with Windows default player")
                        .clicked()
                    {
                        action = MediaAction::OpenExternal;
                    }
                    if let Some(info) = &self.info {
                        if !info.chapters.is_empty() && ui.small_button("Chapters (T)").clicked() {
                            action = MediaAction::ToggleToc;
                        }
                    }
                });
            });

            // Timeline seek bar
            let dur = self.player.duration.max(cur_time + 1.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format_duration(self.scrub_secs))
                        .small()
                        .monospace()
                        .color(palette.accent),
                );
                let slider_w = (ui.available_width() - 68.0).max(100.0);
                ui.spacing_mut().slider_width = slider_w;
                let resp = ui.add(
                    egui::Slider::new(&mut self.scrub_secs, 0.0..=dur)
                        .show_value(false),
                );
                if resp.dragged() {
                    self.is_scrubbing = true;
                }
                if resp.drag_stopped() || (resp.changed() && !resp.dragged()) {
                    self.is_scrubbing = false;
                    self.seek_to(self.scrub_secs, &ctx);
                }
                ui.label(
                    RichText::new(if self.player.duration > 0.0 {
                        format_duration(self.player.duration)
                    } else {
                        "--:--".into()
                    })
                    .small()
                    .monospace()
                    .color(palette.text_muted),
                );
            });
            ui.separator();
        }

        if let Some(err) = &self.player.error {
            ui.label(RichText::new(err).color(palette.danger));
        }

        // Audio-only clean card view
        if self.kind == FileKind::Audio {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    let name = self.path.rsplit('/').next().unwrap_or(&self.path);
                    ui.heading(RichText::new(name).color(palette.accent));
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(format!(
                            "{}  {}",
                            if self.player.playing { "▶ Playing" } else { "⏸ Paused" },
                            format_duration(cur_time)
                        ))
                        .size(18.0)
                        .color(palette.text_primary),
                    );
                    ui.add_space(12.0);
                    if ui.button(if self.player.playing { "⏸ Pause" } else { "▶ Play" }).clicked() {
                        self.player.toggle_pause(&ctx);
                    }
                });
            });
            return action;
        }

        // Video canvas filling the entire remaining viewer area
        let avail = ui.available_size();
        let (rect, resp) = ui.allocate_exact_size(avail, Sense::click());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::BLACK);

        if resp.clicked() {
            self.player.toggle_pause(&ctx);
        }

        if let Some(tex) = &self.frame {
            let sz = tex.size_vec2();
            let scale = (rect.width() / sz.x.max(1.0)).min(rect.height() / sz.y.max(1.0));
            let draw_sz = sz * scale;
            let dst = Rect::from_center_size(rect.center(), draw_sz);
            painter.image(
                tex.id(),
                dst,
                Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else if self.loading_info || self.player.playing {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Starting playback via ffmpeg…",
                FontId::proportional(15.0),
                palette.text_muted,
            );
        } else {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Click or press Space to play",
                FontId::proportional(15.0),
                palette.text_muted,
            );
        }

        // Subtitle overlay
        if self.show_subtitles && !self.subtitles.is_empty() {
            if let Some(caption) = active_subtitle(&self.subtitles, cur_time) {
                let lines = caption.lines().count().max(1) as f32;
                let box_h = lines * 24.0 + 14.0;
                let box_w = (rect.width() * 0.78).min(860.0);
                let sub_rect = Rect::from_center_size(
                    Pos2::new(rect.center().x, rect.max.y - box_h * 0.5 - 24.0),
                    Vec2::new(box_w, box_h),
                );
                painter.rect_filled(
                    sub_rect,
                    CornerRadius::same(6),
                    Color32::from_rgba_unmultiplied(0, 0, 0, 185),
                );
                painter.text(
                    sub_rect.center(),
                    Align2::CENTER_CENTER,
                    caption,
                    FontId::proportional(19.0),
                    Color32::WHITE,
                );
            }
        }

        // Minimal HUD overlay in Z full-screen mode (or when paused)
        if !self.player.playing || zen_zoom {
            let hud_txt = format!(
                "{}  {} / {}  •  Space Play/Pause  •  ←/→ ±10s  •  PgDn/PgUp Movie  •  Z Exit",
                if self.player.playing { "▶" } else { "⏸" },
                format_duration(cur_time),
                if self.player.duration > 0.0 {
                    format_duration(self.player.duration)
                } else {
                    "--:--".into()
                }
            );
            if !self.player.playing || resp.hovered() {
                let pill = Rect::from_min_size(
                    Pos2::new(rect.min.x + 12.0, rect.max.y - 30.0),
                    Vec2::new((hud_txt.len() as f32 * 6.8 + 16.0).min(rect.width() - 24.0), 22.0),
                );
                painter.rect_filled(
                    pill,
                    CornerRadius::same(6),
                    Color32::from_rgba_unmultiplied(12, 16, 26, 200),
                );
                painter.text(
                    Pos2::new(pill.min.x + 8.0, pill.center().y),
                    Align2::LEFT_CENTER,
                    hud_txt,
                    FontId::proportional(11.5),
                    Color32::WHITE,
                );
            }
        }

        action
    }
}
