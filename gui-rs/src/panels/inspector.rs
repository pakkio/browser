//! Right-hand inspector panel: Details + Annotation Editor, AI Summary, and Debug Log tabs.

use egui::{RichText, ScrollArea, Ui};

use crate::theme::{annotation_tag_color, Palette, TAG_COLORS};
use crate::types::{format_size, AiSummaryResult, Annotation, FileEntry, LogEntry};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InspectorTab {
    Details,
    Summary,
    Debug,
}

pub struct InspectorState {
    pub tab: InspectorTab,
    pub edit_path: Option<String>,
    pub comment_draft: String,
    pub stars_draft: u8,
    pub color_draft: String,
    pub saving_annotation: bool,
    pub summary_loading: bool,
    pub summary_result: Option<AiSummaryResult>,
    pub summary_error: Option<String>,
}

impl Default for InspectorState {
    fn default() -> Self {
        Self {
            tab: InspectorTab::Details,
            edit_path: None,
            comment_draft: String::new(),
            stars_draft: 0,
            color_draft: String::new(),
            saving_annotation: false,
            summary_loading: false,
            summary_result: None,
            summary_error: None,
        }
    }
}

impl InspectorState {
    pub fn sync_for_file(&mut self, path: &str, ann: Option<&Annotation>) {
        if self.edit_path.as_deref() == Some(path) {
            return;
        }
        self.edit_path = Some(path.to_string());
        self.comment_draft = ann.and_then(|a| a.comment.clone()).unwrap_or_default();
        self.stars_draft = ann.and_then(|a| a.stars).unwrap_or(0);
        self.color_draft = ann.and_then(|a| a.color.clone()).unwrap_or_default();
        self.summary_result = None;
        self.summary_error = None;
        self.summary_loading = false;
    }
}

pub enum InspectorAction {
    None,
    SaveAnnotation {
        path: String,
        comment: String,
        stars: Option<u8>,
        color: Option<String>,
    },
    DeleteAnnotation(String),
    GenerateSummary(String),
    OpenExternal(String),
    ClearLogs,
}

pub fn show_inspector(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut InspectorState,
    root_dir: &str,
    current_dir: &str,
    selected: Option<&FileEntry>,
    logs: &[LogEntry],
) -> InspectorAction {
    let mut action = InspectorAction::None;

    ui.horizontal(|ui| {
        ui.selectable_value(&mut state.tab, InspectorTab::Details, "Details");
        ui.selectable_value(&mut state.tab, InspectorTab::Summary, "AI Summary");
        ui.selectable_value(&mut state.tab, InspectorTab::Debug, format!("Log ({})", logs.len()));
    });
    ui.separator();

    match state.tab {
        InspectorTab::Details => {
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.label(RichText::new("Root folder").small().color(palette.text_muted));
                ui.label(RichText::new(root_dir).small().monospace().color(palette.text_primary));
                ui.add_space(4.0);
                ui.label(RichText::new("Current folder").small().color(palette.text_muted));
                let cur = if current_dir.is_empty() { "/" } else { current_dir };
                ui.label(RichText::new(cur).small().monospace().color(palette.accent));
                ui.separator();

                let Some(file) = selected else {
                    ui.label(RichText::new("Select a file to inspect details and annotations.").color(palette.text_muted));
                    return;
                };

                ui.label(RichText::new(&file.name).strong().size(14.0).color(palette.text_primary));
                ui.add_space(4.0);
                egui::Grid::new("file_details_grid").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                    ui.label(RichText::new("Type:").small().color(palette.text_muted));
                    ui.label(RichText::new(file.kind.label()).small());
                    ui.end_row();
                    if let Some(sz) = file.size {
                        ui.label(RichText::new("Size:").small().color(palette.text_muted));
                        ui.label(RichText::new(format_size(sz)).small());
                        ui.end_row();
                    }
                    if let Some(m) = &file.modified {
                        ui.label(RichText::new("Modified:").small().color(palette.text_muted));
                        ui.label(RichText::new(m.split('T').next().unwrap_or(m)).small());
                        ui.end_row();
                    }
                });

                ui.add_space(6.0);
                if !file.is_dir && ui.button("Open with Default Program").clicked() {
                    action = InspectorAction::OpenExternal(file.rel_path.clone());
                }

                ui.separator();
                ui.label(RichText::new("Annotation").strong().color(palette.accent));
                ui.add_space(4.0);

                // Star rating
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Rating:").small().color(palette.text_muted));
                    for s in 1..=5u8 {
                        let filled = s <= state.stars_draft;
                        let lbl = if filled { "★" } else { "☆" };
                        let col = if filled { palette.star_gold } else { palette.text_muted };
                        if ui.button(RichText::new(lbl).color(col)).clicked() {
                            state.stars_draft = if state.stars_draft == s { 0 } else { s };
                        }
                    }
                });

                // Color tag
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Color:").small().color(palette.text_muted));
                    for &(label, value) in TAG_COLORS {
                        let selected_c = state.color_draft.eq_ignore_ascii_case(value);
                        let txt = if let Some(col) = annotation_tag_color(value) {
                            RichText::new(format!("● {}", label)).small().color(col)
                        } else {
                            RichText::new(label).small().color(palette.text_muted)
                        };
                        if ui.selectable_label(selected_c, txt).clicked() {
                            state.color_draft = value.to_string();
                        }
                    }
                });

                // Comment textarea
                ui.add_space(4.0);
                ui.label(RichText::new("Notes:").small().color(palette.text_muted));
                ui.add(
                    egui::TextEdit::multiline(&mut state.comment_draft)
                        .desired_rows(4)
                        .desired_width(ui.available_width())
                        .hint_text("Add notes for this file..."),
                );

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let save_btn = ui.add_enabled(
                        !state.saving_annotation,
                        egui::Button::new(if state.saving_annotation { "Saving..." } else { "Save Annotation" }),
                    );
                    if save_btn.clicked() {
                        state.saving_annotation = true;
                        action = InspectorAction::SaveAnnotation {
                            path: file.rel_path.clone(),
                            comment: state.comment_draft.clone(),
                            stars: (state.stars_draft > 0).then_some(state.stars_draft),
                            color: (!state.color_draft.is_empty()).then(|| state.color_draft.clone()),
                        };
                    }
                    if ui
                        .button(RichText::new("Clear").color(palette.danger))
                        .clicked()
                    {
                        state.comment_draft.clear();
                        state.stars_draft = 0;
                        state.color_draft.clear();
                        action = InspectorAction::DeleteAnnotation(file.rel_path.clone());
                    }
                });
            });
        }
        InspectorTab::Summary => {
            ui.horizontal(|ui| {
                ui.label(RichText::new("AI Summary").strong().color(palette.accent));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_run = selected.map(|f| !f.is_dir).unwrap_or(false) && !state.summary_loading;
                    if ui
                        .add_enabled(can_run, egui::Button::new("Generate"))
                        .clicked()
                    {
                        if let Some(f) = selected {
                            state.summary_loading = true;
                            state.summary_error = None;
                            action = InspectorAction::GenerateSummary(f.rel_path.clone());
                        }
                    }
                });
            });
            ui.separator();

            if state.summary_loading {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Generating AI summary...");
                });
            } else if let Some(err) = &state.summary_error {
                ui.label(RichText::new(err).color(palette.danger));
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Configure AI_PROVIDER (lmstudio / openrouter / opencodego) in .env.")
                        .small()
                        .color(palette.text_muted),
                );
            } else if let Some(res) = &state.summary_result {
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.label(RichText::new(&res.content).color(palette.text_primary));
                    if let Some(stats) = &res.stats {
                        ui.separator();
                        ui.label(RichText::new(stats).small().monospace().color(palette.text_muted));
                    }
                });
            } else {
                ui.label(
                    RichText::new("Select a file and click Generate to summarize it with the configured AI provider.")
                        .color(palette.text_muted),
                );
            }
        }
        InspectorTab::Debug => {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Activity Log").strong().color(palette.accent));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Clear").clicked() {
                        action = InspectorAction::ClearLogs;
                    }
                });
            });
            ui.separator();
            ScrollArea::vertical()
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for entry in logs {
                        let col = match entry.level {
                            "ERROR" => palette.danger,
                            "WARN" => palette.star_gold,
                            _ => palette.text_muted,
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&entry.time).small().monospace().color(palette.text_muted));
                            ui.label(RichText::new(entry.level).small().monospace().color(col));
                            ui.label(RichText::new(&entry.message).small().color(palette.text_primary));
                        });
                    }
                });
        }
    }

    action
}
