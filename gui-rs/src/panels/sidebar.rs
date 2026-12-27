//! Left file browser panel: breadcrumbs, search (local & recursive), filters, sort,
//! bookmarks drawer, file list, and file operation context menus.

use std::collections::HashMap;

use egui::{Color32, CornerRadius, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::theme::{annotation_tag_color, kind_color, Palette};
use crate::types::{format_size, AnnotatedItem, Annotation, FileEntry, FilterKind, SearchHit, SortField};

pub enum SidebarAction {
    None,
    NavigateDir(String),
    NavigateParent,
    SelectFile(FileEntry),
    OpenExternal(String),
    RunRecursiveSearch(String),
    ClearSearch,
    OpenSearchHit(SearchHit),
    LoadBookmarks,
    OpenBookmarkPath(String),
    StartRename(FileEntry),
    StartMove(FileEntry),
    RequestDelete(FileEntry),
    OpenLibraryView,
    Refresh,
}

#[derive(Default)]
pub struct SidebarState {
    pub search_query: String,
    pub filter: Option<FilterKind>,
    pub sort_field: Option<SortField>,
    pub sort_asc: bool,
    pub show_bookmarks: bool,
    pub bookmark_filter: String,
    pub recursive_results: Option<(Vec<SearchHit>, bool)>,
    pub searching: bool,
    /// Set by the `/` shortcut; the search box takes the focus on the next frame.
    pub focus_search: bool,
    pub bookmarks: Vec<AnnotatedItem>,
}

impl SidebarState {
    pub fn new() -> Self {
        Self {
            search_query: String::new(),
            filter: Some(FilterKind::All),
            sort_field: Some(SortField::Name),
            sort_asc: true,
            show_bookmarks: false,
            bookmark_filter: String::new(),
            recursive_results: None,
            searching: false,
            focus_search: false,
            bookmarks: Vec::new(),
        }
    }

    pub fn active_filter(&self) -> FilterKind {
        self.filter.unwrap_or(FilterKind::All)
    }

    pub fn active_sort(&self) -> SortField {
        self.sort_field.unwrap_or(SortField::Name)
    }

    /// Filter and sort entries according to current sidebar controls.
    pub fn filtered_sorted(&self, entries: &[FileEntry]) -> Vec<FileEntry> {
        let q = self.search_query.trim().to_ascii_lowercase();
        let filter = self.active_filter();
        let mut out: Vec<FileEntry> = entries
            .iter()
            .filter(|e| filter.matches(e.kind))
            .filter(|e| q.is_empty() || e.name.to_ascii_lowercase().contains(&q))
            .cloned()
            .collect();

        let asc = self.sort_asc;
        let field = self.active_sort();
        out.sort_by(|a, b| {
            // Directories always come first
            let dir_ord = b.is_dir.cmp(&a.is_dir);
            if dir_ord != std::cmp::Ordering::Equal {
                return dir_ord;
            }
            let ord = match field {
                SortField::Name => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),
                SortField::Date => a.modified.cmp(&b.modified),
                SortField::Size => a.size.unwrap_or(0).cmp(&b.size.unwrap_or(0)),
                SortField::Type => a
                    .kind
                    .label()
                    .cmp(b.kind.label())
                    .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
            };
            if asc { ord } else { ord.reverse() }
        });
        out
    }
}

pub fn show_sidebar(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut SidebarState,
    current_dir: &str,
    visible_entries: &[FileEntry],
    selected_path: Option<&str>,
    annotations: &HashMap<String, Annotation>,
) -> SidebarAction {
    let mut action = SidebarAction::None;

    // Header bar
    ui.horizontal(|ui| {
        ui.label(RichText::new("Explorer").strong().size(15.0).color(palette.text_primary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("Grid").on_hover_text("Show Library thumbnail grid").clicked() {
                action = SidebarAction::OpenLibraryView;
            }
            if ui.small_button("↻").on_hover_text("Refresh folder").clicked() {
                action = SidebarAction::Refresh;
            }
            let bm_btn = ui
                .selectable_label(state.show_bookmarks, "★")
                .on_hover_text("Annotated / Bookmarked files");
            if bm_btn.clicked() {
                state.show_bookmarks = !state.show_bookmarks;
                if state.show_bookmarks {
                    action = SidebarAction::LoadBookmarks;
                }
            }
        });
    });

    // Breadcrumb & Up button
    ui.horizontal_wrapped(|ui| {
        if ui
            .small_button("⬆")
            .on_hover_text("Parent folder (Backspace)")
            .clicked()
            && !current_dir.is_empty()
        {
            action = SidebarAction::NavigateParent;
        }
        if ui.small_button("/").clicked() {
            action = SidebarAction::NavigateDir(String::new());
        }
        let mut accum = String::new();
        for seg in current_dir.split('/').filter(|s| !s.is_empty()) {
            if !accum.is_empty() {
                accum.push('/');
            }
            accum.push_str(seg);
            ui.label(RichText::new("›").color(palette.text_muted));
            let target = accum.clone();
            if ui.small_button(seg).clicked() {
                action = SidebarAction::NavigateDir(target);
            }
        }
    });

    ui.separator();

    // Search box (filters current folder; pressing Enter runs recursive search via fbcore)
    ui.horizontal(|ui| {
        let resp = ui.add(
            egui::TextEdit::singleline(&mut state.search_query)
                .desired_width(ui.available_width() - 48.0)
                .hint_text("Filter or Enter to search..."),
        );
        if std::mem::take(&mut state.focus_search) {
            resp.request_focus();
        }
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let q = state.search_query.trim().to_string();
            if !q.is_empty() {
                action = SidebarAction::RunRecursiveSearch(q);
            }
        }
        if !state.search_query.is_empty() || state.recursive_results.is_some() {
            if ui.small_button("✕").on_hover_text("Clear search").clicked() {
                state.search_query.clear();
                state.recursive_results = None;
                action = SidebarAction::ClearSearch;
            }
        } else if ui.small_button("🔍").on_hover_text("Recursive search").clicked() {
            let q = state.search_query.trim().to_string();
            if !q.is_empty() {
                action = SidebarAction::RunRecursiveSearch(q);
            }
        }
    });

    // Filter + Sort row
    ui.horizontal(|ui| {
        let mut current_filter = state.active_filter();
        egui::ComboBox::from_id_salt("file_type_filter")
            .width(108.0)
            .selected_text(current_filter.label())
            .show_ui(ui, |ui| {
                for &opt in FilterKind::all_options() {
                    ui.selectable_value(&mut current_filter, opt, opt.label());
                }
            });
        state.filter = Some(current_filter);

        let mut current_sort = state.active_sort();
        egui::ComboBox::from_id_salt("sort_field")
            .width(74.0)
            .selected_text(current_sort.label())
            .show_ui(ui, |ui| {
                for opt in [SortField::Name, SortField::Date, SortField::Size, SortField::Type] {
                    ui.selectable_value(&mut current_sort, opt, opt.label());
                }
            });
        state.sort_field = Some(current_sort);

        let arrow = if state.sort_asc { "↑" } else { "↓" };
        if ui.small_button(arrow).on_hover_text("Toggle sort order").clicked() {
            state.sort_asc = !state.sort_asc;
        }
    });

    ui.separator();

    // Bookmarks view
    if state.show_bookmarks {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Annotations & Bookmarks").strong().color(palette.accent));
            if ui.small_button("↻").clicked() {
                action = SidebarAction::LoadBookmarks;
            }
        });
        ui.add(
            egui::TextEdit::singleline(&mut state.bookmark_filter)
                .desired_width(ui.available_width())
                .hint_text("Filter annotations..."),
        );
        ui.add_space(4.0);
        let q = state.bookmark_filter.to_ascii_lowercase();
        ScrollArea::vertical().id_salt("bookmarks_scroll").show(ui, |ui| {
            if state.bookmarks.is_empty() {
                ui.label(RichText::new("No annotations saved yet.").color(palette.text_muted));
            }
            for item in &state.bookmarks {
                let matches = q.is_empty()
                    || item.file_path.to_ascii_lowercase().contains(&q)
                    || item
                        .annotation
                        .comment
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&q);
                if !matches {
                    continue;
                }
                let name = item.file_path.rsplit('/').next().unwrap_or(&item.file_path);
                let stars = item
                    .annotation
                    .stars
                    .map(|s| "★".repeat(s as usize))
                    .unwrap_or_default();
                let resp = ui.selectable_label(false, format!("{}  {}", name, stars));
                if let Some(c) = item.annotation.comment.as_deref() {
                    if !c.is_empty() {
                        ui.label(RichText::new(c).small().color(palette.text_muted));
                    }
                }
                if resp.clicked() {
                    action = SidebarAction::OpenBookmarkPath(item.file_path.clone());
                }
                resp.on_hover_text(&item.file_path);
                ui.separator();
            }
        });
        return action;
    }

    // Recursive search results view
    if state.searching {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Searching recursively...");
        });
        return action;
    }
    if let Some((hits, truncated)) = &state.recursive_results {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} results{}",
                    hits.len(),
                    if *truncated { " (truncated)" } else { "" }
                ))
                .small()
                .color(palette.accent),
            );
            if ui.small_button("Back").clicked() {
                action = SidebarAction::ClearSearch;
            }
        });
        ScrollArea::vertical().id_salt("search_results_scroll").show(ui, |ui| {
            for hit in hits {
                let kc = kind_color(hit.kind);
                let resp = ui.horizontal(|ui| {
                    ui.label(RichText::new(hit.kind.badge()).small().monospace().color(kc));
                    ui.selectable_label(false, &hit.name)
                });
                if !hit.dir.is_empty() {
                    ui.label(RichText::new(&hit.dir).small().color(palette.text_muted));
                }
                if resp.inner.clicked() {
                    action = SidebarAction::OpenSearchHit(hit.clone());
                }
            }
        });
        return action;
    }

    // Standard folder listing
    ScrollArea::vertical()
        .id_salt("file_list_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if visible_entries.is_empty() {
                ui.label(RichText::new("Empty folder").color(palette.text_muted));
            }
            for entry in visible_entries {
                let is_selected = selected_path == Some(entry.rel_path.as_str());
                let ann = annotations.get(&entry.rel_path);
                let row_h = 26.0;
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());

                if is_selected || resp.hovered() {
                    let fill = if is_selected { palette.bg_selected } else { palette.bg_card_hover };
                    ui.painter().rect_filled(rect, CornerRadius::same(5), fill);
                    if is_selected {
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(5),
                            Stroke::new(1.0_f32, palette.accent),
                            StrokeKind::Inside,
                        );
                    }
                }

                let kc = kind_color(entry.kind);
                let badge_rect = egui::Rect::from_min_size(
                    rect.min + Vec2::new(5.0, 4.0),
                    Vec2::new(34.0, row_h - 8.0),
                );
                ui.painter().rect_filled(
                    badge_rect,
                    CornerRadius::same(4),
                    Color32::from_rgba_unmultiplied(kc.r(), kc.g(), kc.b(), 34),
                );
                ui.painter().text(
                    badge_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    entry.kind.badge(),
                    egui::FontId::monospace(9.5),
                    kc,
                );

                // Right-side size + annotation dot
                let mut right_x = rect.max.x - 6.0;
                if let Some(a) = ann {
                    if let Some(col_name) = a.color.as_deref() {
                        if let Some(col) = annotation_tag_color(col_name) {
                            ui.painter()
                                .circle_filled(egui::pos2(right_x - 4.0, rect.center().y), 4.0, col);
                            right_x -= 12.0;
                        }
                    }
                    if let Some(s) = a.stars.filter(|&s| s > 0) {
                        ui.painter().text(
                            egui::pos2(right_x, rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            format!("{}★", s),
                            egui::FontId::proportional(10.5),
                            palette.star_gold,
                        );
                        right_x -= 22.0;
                    }
                }
                if let Some(sz) = entry.size {
                    ui.painter().text(
                        egui::pos2(right_x, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        format_size(sz),
                        egui::FontId::proportional(10.0),
                        palette.text_muted,
                    );
                    right_x -= 52.0;
                }

                // Name clipped safely
                let name_clip = egui::Rect::from_min_max(
                    egui::pos2(badge_rect.max.x + 6.0, rect.min.y),
                    egui::pos2(right_x.max(badge_rect.max.x + 30.0), rect.max.y),
                );
                ui.painter_at(name_clip).text(
                    egui::pos2(name_clip.min.x, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    &entry.name,
                    egui::FontId::proportional(12.5),
                    palette.text_primary,
                );

                if resp.clicked() {
                    if entry.is_dir {
                        action = SidebarAction::NavigateDir(entry.rel_path.clone());
                    } else {
                        action = SidebarAction::SelectFile(entry.clone());
                    }
                }

                resp.context_menu(|ui| {
                    if !entry.is_dir && ui.button("Open with System App").clicked() {
                        action = SidebarAction::OpenExternal(entry.rel_path.clone());
                        ui.close_menu();
                    }
                    if ui.button("Rename...").clicked() {
                        action = SidebarAction::StartRename(entry.clone());
                        ui.close_menu();
                    }
                    if ui.button("Move...").clicked() {
                        action = SidebarAction::StartMove(entry.clone());
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui
                        .button(RichText::new("Delete").color(palette.danger))
                        .clicked()
                    {
                        action = SidebarAction::RequestDelete(entry.clone());
                        ui.close_menu();
                    }
                });

                resp.on_hover_text(&entry.name);
            }
        });

    action
}
