//! Settings, Cache Management, Keyboard Shortcuts, and README modal window.

use egui::{Context, RichText, ScrollArea};

use crate::theme::{Palette, ThemeMode};
use crate::types::{format_size, CacheStats};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Shortcuts,
    Readme,
}

pub struct SettingsModal {
    pub open: bool,
    pub tab: SettingsTab,
    pub root_input: String,
    pub cache_stats: Option<CacheStats>,
    pub readme_text: Option<String>,
    pub card_size: f32,
}

impl Default for SettingsModal {
    fn default() -> Self {
        Self {
            open: false,
            tab: SettingsTab::General,
            root_input: String::new(),
            cache_stats: None,
            readme_text: None,
            card_size: 185.0,
        }
    }
}

pub enum SettingsAction {
    None,
    PickRootFolder,
    ApplyRootPath(String),
    ToggleTheme(ThemeMode),
    RefreshCache,
    ClearCache,
    LoadReadme,
}

pub fn show_settings_modal(
    ctx: &Context,
    palette: &Palette,
    theme: ThemeMode,
    state: &mut SettingsModal,
    current_root: &str,
) -> SettingsAction {
    if !state.open {
        return SettingsAction::None;
    }
    let mut action = SettingsAction::None;
    let mut keep_open = state.open;

    egui::Window::new("Settings & Help")
        .open(&mut keep_open)
        .default_width(560.0)
        .default_height(460.0)
        .resizable(true)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut state.tab, SettingsTab::General, "General & Cache");
                ui.selectable_value(&mut state.tab, SettingsTab::Shortcuts, "Shortcuts");
                if ui
                    .selectable_value(&mut state.tab, SettingsTab::Readme, "README")
                    .clicked()
                    && state.readme_text.is_none()
                {
                    action = SettingsAction::LoadReadme;
                }
            });
            ui.separator();

            match state.tab {
                SettingsTab::General => {
                    ui.label(RichText::new("Served Root Folder").strong().color(palette.accent));
                    ui.label(RichText::new(current_root).small().monospace().color(palette.text_muted));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.root_input)
                                .desired_width(340.0)
                                .hint_text("Enter folder path..."),
                        );
                        if ui.button("Browse...").clicked() {
                            action = SettingsAction::PickRootFolder;
                        }
                        if ui.button("Apply").clicked() && !state.root_input.trim().is_empty() {
                            action = SettingsAction::ApplyRootPath(state.root_input.trim().to_string());
                        }
                    });

                    ui.separator();
                    ui.label(RichText::new("Appearance").strong().color(palette.accent));
                    ui.horizontal(|ui| {
                        if ui.selectable_label(theme == ThemeMode::Dark, "Dark Theme").clicked() {
                            action = SettingsAction::ToggleTheme(ThemeMode::Dark);
                        }
                        if ui.selectable_label(theme == ThemeMode::Light, "Light Theme").clicked() {
                            action = SettingsAction::ToggleTheme(ThemeMode::Light);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Library card size:");
                        ui.add(egui::Slider::new(&mut state.card_size, 130.0..=300.0).suffix(" px"));
                    });

                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Disk Cache").strong().color(palette.accent));
                        if ui.small_button("Refresh").clicked() {
                            action = SettingsAction::RefreshCache;
                        }
                        if ui
                            .small_button(RichText::new("Clear Cache").color(palette.danger))
                            .clicked()
                        {
                            action = SettingsAction::ClearCache;
                        }
                    });
                    if let Some(stats) = &state.cache_stats {
                        ui.label(format!(
                            "{} cached files ({})",
                            stats.files,
                            format_size(stats.total_bytes)
                        ));
                        for (cat, (count, bytes)) in &stats.categories {
                            ui.label(
                                RichText::new(format!("  • {}: {} files ({})", cat, count, format_size(*bytes)))
                                    .small()
                                    .color(palette.text_muted),
                            );
                        }
                    } else {
                        ui.label(RichText::new("Click Refresh to inspect cache usage.").small().color(palette.text_muted));
                    }
                }
                SettingsTab::Shortcuts => {
                    egui::Grid::new("shortcuts_grid").striped(true).spacing([24.0, 6.0]).show(ui, |ui| {
                        let rows = [
                            ("Z", "Full-Screen Full-Page Zen Mode (hides panels & chrome)"),
                            ("PgDn / PgUp", "Next / Previous image or whole page (stays full-screen in Z mode)"),
                            ("P / . / ,", "Toggle discovered panels / Next panel / Previous panel (Comics & PDF)"),
                            ("0", "Jump to first panel of current page (Images: reset zoom)"),
                            ("Left / Right / Space", "Previous / Next panel (in panel mode) or page / image"),
                            ("Home / End", "First / Last page (Comics / PDF)"),
                            ("1", "Toggle Single-Page / Double-Page mode"),
                            ("A / D", "Previous / Next page (Comics, PDF, images)"),
                            ("N / P", "Next / Previous comic, PDF, or file in an archive"),
                            ("Arrows / Enter", "Library: select a file / open it"),
                            ("1-5", "Library: rate the selected file"),
                            ("B R G W L O P Y / S", "Library: colour tag (L = black) / clear it"),
                            ("/", "Search"),
                            ("?", "This list"),
                            ("C", "Toggle Cover mode (PDF / Comic)"),
                            ("L / R", "Toggle left Explorer / right Inspector panel"),
                            ("T", "Toggle Table of Contents panel"),
                            ("F", "Toggle fullscreen window"),
                            ("+ / -", "Zoom in / Zoom out"),
                            ("Backspace", "Go to parent directory"),
                            ("Ctrl+O", "Open / switch root folder"),
                            ("Escape", "Exit panel zoom, exit Z full-screen, or return to Library"),
                        ];
                        for (key, desc) in rows {
                            ui.label(RichText::new(key).monospace().strong().color(palette.accent));
                            ui.label(desc);
                            ui.end_row();
                        }
                    });
                }
                SettingsTab::Readme => {
                    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        if let Some(txt) = &state.readme_text {
                            ui.label(RichText::new(txt).monospace().small().color(palette.text_primary));
                        } else {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Loading README...");
                            });
                        }
                    });
                }
            }
        });

    state.open = keep_open;
    action
}
