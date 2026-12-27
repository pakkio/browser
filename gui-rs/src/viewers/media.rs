//! Video & Audio previewer: ffprobe codec/stream metadata, chapters, live frame scrubbing via
//! `fbcore::media::video`, and native OS media player launch.

use egui::{ColorImage, Context, RichText, ScrollArea, TextureHandle, TextureOptions, Ui};

use crate::theme::Palette;
use crate::types::{format_duration, FileKind, VideoInfo};

pub struct MediaViewer {
    pub path: String,
    pub kind: FileKind,
    pub info: Option<VideoInfo>,
    pub frame: Option<TextureHandle>,
    pub loading_info: bool,
    pub loading_frame: bool,
    pub scrub_secs: f64,
    pub last_requested_secs: f64,
}

pub enum MediaAction {
    None,
    RequestFrame(f64),
    OpenExternal,
    ToggleToc,
}

impl MediaViewer {
    pub fn new(path: String, kind: FileKind) -> Self {
        Self {
            path,
            kind,
            info: None,
            frame: None,
            loading_info: kind == FileKind::Video,
            loading_frame: kind == FileKind::Video,
            scrub_secs: 0.0,
            last_requested_secs: -1.0,
        }
    }

    pub fn set_frame(&mut self, ctx: &Context, img: ColorImage) {
        self.frame = Some(ctx.load_texture(format!("vid-frame:{}", self.path), img, TextureOptions::LINEAR));
        self.loading_frame = false;
    }

    pub fn seek_to(&mut self, secs: f64) -> MediaAction {
        self.scrub_secs = secs.max(0.0);
        self.last_requested_secs = self.scrub_secs;
        self.loading_frame = true;
        MediaAction::RequestFrame(self.scrub_secs)
    }

    pub fn show(&mut self, ui: &mut Ui, palette: &Palette) -> MediaAction {
        let mut action = MediaAction::None;

        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if self.kind == FileKind::Video {
                    "▶ Play in System Video Player"
                } else {
                    "▶ Play in System Audio Player"
                })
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
        ui.separator();

        if self.kind == FileKind::Audio {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    ui.heading(RichText::new("Audio File").color(palette.accent));
                    ui.add_space(8.0);
                    ui.label(RichText::new(&self.path).color(palette.text_primary));
                    ui.add_space(12.0);
                    if ui.button("▶ Open in Default Audio Player").clicked() {
                        action = MediaAction::OpenExternal;
                    }
                });
            });
            return action;
        }

        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Frame preview
            ui.vertical_centered(|ui| {
                if let Some(tex) = &self.frame {
                    let max_w = ui.available_width().min(920.0);
                    let max_h = 460.0;
                    let sz = tex.size_vec2();
                    let scale = (max_w / sz.x.max(1.0)).min(max_h / sz.y.max(1.0));
                    ui.image((tex.id(), sz * scale));
                } else if self.loading_frame {
                    ui.add_space(60.0);
                    ui.spinner();
                    ui.label("Extracting preview frame via ffmpeg...");
                    ui.add_space(60.0);
                } else {
                    ui.add_space(40.0);
                    ui.label(RichText::new("No preview frame available (install ffmpeg).").color(palette.text_muted));
                    ui.add_space(40.0);
                }
            });

            ui.add_space(10.0);

            if let Some(info) = self.info.clone() {
                // Timeline scrubber
                if info.duration > 0.0 {
                    ui.horizontal(|ui| {
                        ui.label("Preview frame:");
                        let resp = ui.add(
                            egui::Slider::new(&mut self.scrub_secs, 0.0..=info.duration)
                                .text(format!("/ {}", format_duration(info.duration)))
                                .custom_formatter(|v, _| format_duration(v)),
                        );
                        if (resp.drag_stopped() || (resp.changed() && !resp.dragged()))
                            && (self.scrub_secs - self.last_requested_secs).abs() > 0.5
                        {
                            self.last_requested_secs = self.scrub_secs;
                            self.loading_frame = true;
                            action = MediaAction::RequestFrame(self.scrub_secs);
                        }
                    });
                    ui.add_space(8.0);
                }

                // Stream info card
                egui::Frame::group(ui.style())
                    .fill(palette.bg_card)
                    .show(ui, |ui| {
                        ui.label(RichText::new("Media Stream Details").strong().color(palette.accent));
                        ui.separator();
                        egui::Grid::new("video_meta_grid").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                            if !info.format_name.is_empty() {
                                ui.label(RichText::new("Format:").color(palette.text_muted));
                                ui.label(&info.format_name);
                                ui.end_row();
                            }
                            ui.label(RichText::new("Codec:").color(palette.text_muted));
                            ui.label(&info.codec);
                            ui.end_row();
                            if info.width > 0 && info.height > 0 {
                                ui.label(RichText::new("Resolution:").color(palette.text_muted));
                                ui.label(format!("{} × {}", info.width, info.height));
                                ui.end_row();
                            }
                            if info.duration > 0.0 {
                                ui.label(RichText::new("Duration:").color(palette.text_muted));
                                ui.label(format_duration(info.duration));
                                ui.end_row();
                            }
                            if info.bit_rate > 0 {
                                ui.label(RichText::new("Bitrate:").color(palette.text_muted));
                                ui.label(format!("{:.1} Mbps", info.bit_rate as f64 / 1_000_000.0));
                                ui.end_row();
                            }
                        });
                        if let Some(err) = &info.raw_error {
                            ui.add_space(4.0);
                            ui.label(RichText::new(err).small().color(palette.danger));
                        }
                    });

                // Chapter jump buttons
                if !info.chapters.is_empty() {
                    ui.add_space(10.0);
                    ui.label(RichText::new("Chapters").strong().color(palette.accent));
                    for ch in &info.chapters {
                        if ui
                            .selectable_label(false, format!("{}  —  {}", format_duration(ch.start), ch.title))
                            .clicked()
                        {
                            self.scrub_secs = ch.start;
                            self.last_requested_secs = ch.start;
                            self.loading_frame = true;
                            action = MediaAction::RequestFrame(ch.start);
                        }
                    }
                }
            } else if self.loading_info {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Probing video metadata...");
                });
            }
        });

        action
    }
}
