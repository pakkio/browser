//! Archive browser for ZIP, RAR, TAR, TGZ, TAR.GZ, and OAR files backed by `fbcore::archives`.

use egui::{ColorImage, Context, RichText, ScrollArea, TextureHandle, TextureOptions, Ui};

use crate::theme::{kind_color, Palette};
use crate::types::{format_size, join_rel, ArchiveItem, FileKind};

pub enum ArchivePreview {
    None,
    Loading(String),
    Image { name: String, texture: TextureHandle },
    Text { name: String, content: String },
    Error { name: String, message: String },
}

pub struct ArchiveViewer {
    pub path: String,
    pub sub_path: String,
    pub items: Vec<ArchiveItem>,
    pub loading: bool,
    pub error: Option<String>,
    pub preview: ArchivePreview,
}

pub enum ArchiveAction {
    None,
    LoadSubPath(String),
    PreviewEntry { entry_path: String, kind: FileKind },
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
            preview: ArchivePreview::None,
        }
    }

    pub fn set_items(&mut self, sub_path: String, items: Vec<ArchiveItem>) {
        self.sub_path = sub_path;
        self.items = items;
        self.loading = false;
        self.error = None;
    }

    pub fn set_preview_image(&mut self, ctx: &Context, name: String, img: ColorImage) {
        let tex = ctx.load_texture(format!("arc:{}:{}", self.path, name), img, TextureOptions::LINEAR);
        self.preview = ArchivePreview::Image { name, texture: tex };
    }

    pub fn show(&mut self, ui: &mut Ui, palette: &Palette) -> ArchiveAction {
        let mut action = ArchiveAction::None;

        // Toolbar with breadcrumbs inside the archive
        ui.horizontal_wrapped(|ui| {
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
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("External").clicked() {
                    action = ArchiveAction::OpenExternal;
                }
                ui.label(
                    RichText::new(format!("{} entries", self.items.len()))
                        .small()
                        .color(palette.text_muted),
                );
            });
        });
        ui.separator();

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

        // Split view: entry list on left, inline preview on right
        ui.columns(2, |cols| {
            ScrollArea::vertical()
                .id_salt("arc_list")
                .auto_shrink([false, false])
                .show(&mut cols[0], |ui| {
                    for item in &self.items {
                        let kc = kind_color(item.kind);
                        let resp = ui.horizontal(|ui| {
                            ui.label(RichText::new(item.kind.badge()).small().monospace().color(kc));
                            let lbl = ui.selectable_label(false, &item.name);
                            if let Some(sz) = item.size {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(RichText::new(format_size(sz)).small().color(palette.text_muted));
                                });
                            }
                            lbl
                        });
                        if resp.inner.clicked() {
                            let next = join_rel(&self.sub_path, &item.name);
                            if item.is_dir {
                                self.loading = true;
                                action = ArchiveAction::LoadSubPath(next);
                            } else {
                                self.preview = ArchivePreview::Loading(item.name.clone());
                                action = ArchiveAction::PreviewEntry {
                                    entry_path: next,
                                    kind: item.kind,
                                };
                            }
                        }
                    }
                });

            ScrollArea::both()
                .id_salt("arc_preview")
                .auto_shrink([false, false])
                .show(&mut cols[1], |ui| match &self.preview {
                    ArchivePreview::None => {
                        ui.centered_and_justified(|ui| {
                            ui.label(
                                RichText::new("Select an entry to preview its contents.")
                                    .color(palette.text_muted),
                            );
                        });
                    }
                    ArchivePreview::Loading(name) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(format!("Extracting {}...", name));
                        });
                    }
                    ArchivePreview::Image { name, texture } => {
                        ui.label(RichText::new(name).strong().color(palette.accent));
                        ui.add_space(6.0);
                        let avail = ui.available_size();
                        let sz = texture.size_vec2();
                        let scale = (avail.x / sz.x.max(1.0)).min((avail.y - 24.0).max(120.0) / sz.y.max(1.0));
                        ui.image((texture.id(), sz * scale));
                    }
                    ArchivePreview::Text { name, content } => {
                        ui.label(RichText::new(name).strong().color(palette.accent));
                        ui.separator();
                        ui.label(RichText::new(content).monospace().color(palette.text_primary));
                    }
                    ArchivePreview::Error { name, message } => {
                        ui.label(RichText::new(format!("{}: {}", name, message)).color(palette.danger));
                    }
                });
        });

        action
    }
}
