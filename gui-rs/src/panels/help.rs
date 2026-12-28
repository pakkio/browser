//! `?` panel: the keys that work on the page being shown, each with a short description.

use eframe::egui::{self, Context, RichText};

pub type Rows = &'static [(&'static str, &'static str)];

pub const LIBRARY: Rows = &[
    ("Arrows", "Move through the files"),
    ("Enter", "Open the selected file"),
    ("/", "Search"),
    ("Backspace", "Parent folder"),
    ("1–5", "Star rating"),
    ("R G B Y", "Label red, green, blue, yellow (R and L hide panels when no file is selected)"),
    ("W L O P", "Label white, black, orange, purple"),
    ("S", "Remove the colour label"),
];

pub const COMIC: Rows = &[
    ("← / A, → / D", "Previous / next page or panel"),
    ("PgUp / PgDn", "Previous / next whole page"),
    ("Home / End", "First / last page"),
    (". / ,", "Next / previous panel"),
    ("0", "First panel"),
    ("P", "Panel zoom on / off"),
    ("1", "Single or double page"),
    ("C", "Cover mode"),
    ("+ / −", "Zoom in / out"),
    ("N", "Next comic (P is panel zoom)"),
];

pub const PDF: Rows = &[
    ("← / A, → / D", "Previous / next page"),
    ("PgUp / PgDn", "Previous / next whole page"),
    ("Home / End", "First / last page"),
    (". / ,", "Next / previous panel"),
    ("0", "First panel"),
    ("1", "Single or double page"),
    ("C", "Cover mode"),
    ("+ / −", "Zoom in / out"),
    ("N / P", "Next / previous PDF (folder or ZIP)"),
    ("Backspace", "Back to the archive (PDF opened from a ZIP)"),
];

pub const EPUB: Rows = &[
    ("← / →", "Previous / next chapter"),
    ("D", "One or two chapters side by side"),
];

pub const ARCHIVE: Rows = &[
    ("← / →", "Previous / next entry"),
    ("PgUp / PgDn", "Previous / next entry"),
    ("N", "Next entry"),
    (". / ,", "Next / previous panel of an image"),
    ("P", "Panel zoom on / off"),
    ("0", "First panel"),
];

pub const IMAGE: Rows = &[
    ("← / A, → / D", "Previous / next image"),
    ("+ / −", "Zoom in / out"),
    ("0", "Reset the view"),
];

pub const MEDIA: Rows = &[
    ("Space", "Play / pause"),
    ("← / →", "Back / forward 10 seconds"),
    ("PgUp / PgDn", "Previous / next file"),
    ("M", "Mute"),
    ("S", "Subtitles on / off"),
];

pub const OTHER: Rows = &[];

const EVERYWHERE: Rows = &[
    ("F", "Full screen"),
    ("Z", "Full screen; with two monitors the file moves to the second one"),
    ("T", "Table of contents"),
    ("L / R", "Explorer / inspector panel"),
    ("Ctrl+O", "Open folder"),
    ("F2 / Del", "Rename / delete the selected file or folder (also on right-click)"),
    ("Esc", "Close this, or go back"),
    ("?", "Show / hide this help"),
];

pub fn show_help(ctx: &Context, open: &mut bool, title: &str, rows: Rows) {
    egui::Window::new(format!("Keys: {title}"))
        .id(egui::Id::new("key_help"))
        .open(open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            table(ui, "help_page", rows);
            ui.separator();
            ui.label(RichText::new("Everywhere").strong());
            table(ui, "help_all", EVERYWHERE);
        });
}

fn table(ui: &mut egui::Ui, id: &str, rows: Rows) {
    egui::Grid::new(id).num_columns(2).spacing([18.0, 4.0]).show(ui, |ui| {
        for (key, text) in rows {
            ui.label(RichText::new(*key).monospace().strong());
            ui.label(*text);
            ui.end_row();
        }
    });
}
