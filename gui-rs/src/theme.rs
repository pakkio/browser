//! Visual theme inspired by the Modern File Browser dark & light palettes.

use egui::{Color32, CornerRadius, Stroke, Style, Visuals};

use crate::types::FileKind;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg_base: Color32,
    pub bg_panel: Color32,
    pub bg_card: Color32,
    pub bg_card_hover: Color32,
    pub bg_selected: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub border: Color32,
    pub star_gold: Color32,
    pub danger: Color32,
}

impl ThemeMode {
    pub fn palette(self) -> Palette {
        match self {
            Self::Dark => Palette {
                bg_base: Color32::from_rgb(18, 20, 30),
                bg_panel: Color32::from_rgb(25, 28, 42),
                bg_card: Color32::from_rgb(34, 38, 56),
                bg_card_hover: Color32::from_rgb(44, 49, 74),
                bg_selected: Color32::from_rgb(76, 68, 138),
                accent: Color32::from_rgb(124, 114, 240),
                accent_soft: Color32::from_rgb(54, 49, 102),
                text_primary: Color32::from_rgb(236, 239, 248),
                text_muted: Color32::from_rgb(154, 160, 184),
                border: Color32::from_rgb(56, 62, 88),
                star_gold: Color32::from_rgb(248, 200, 72),
                danger: Color32::from_rgb(232, 92, 102),
            },
            Self::Light => Palette {
                bg_base: Color32::from_rgb(242, 244, 250),
                bg_panel: Color32::from_rgb(250, 251, 255),
                bg_card: Color32::from_rgb(255, 255, 255),
                bg_card_hover: Color32::from_rgb(236, 239, 252),
                bg_selected: Color32::from_rgb(218, 214, 252),
                accent: Color32::from_rgb(102, 92, 224),
                accent_soft: Color32::from_rgb(230, 226, 255),
                text_primary: Color32::from_rgb(28, 32, 46),
                text_muted: Color32::from_rgb(104, 112, 136),
                border: Color32::from_rgb(212, 216, 232),
                star_gold: Color32::from_rgb(216, 152, 16),
                danger: Color32::from_rgb(208, 62, 72),
            },
        }
    }

    pub fn apply(self, ctx: &egui::Context) {
        let p = self.palette();
        let mut visuals = match self {
            Self::Dark => Visuals::dark(),
            Self::Light => Visuals::light(),
        };
        visuals.panel_fill = p.bg_panel;
        visuals.window_fill = p.bg_panel;
        visuals.extreme_bg_color = p.bg_base;
        visuals.faint_bg_color = p.bg_card;
        visuals.selection.bg_fill = p.accent;
        visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
        visuals.widgets.noninteractive.bg_fill = p.bg_card;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
        visuals.widgets.inactive.bg_fill = p.bg_card;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
        visuals.widgets.hovered.bg_fill = p.bg_card_hover;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
        visuals.widgets.active.bg_fill = p.accent_soft;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
        visuals.widgets.active.corner_radius = CornerRadius::same(6);
        visuals.window_corner_radius = CornerRadius::same(10);
        visuals.window_stroke = Stroke::new(1.0_f32, p.border);

        let mut style = Style {
            visuals,
            ..Default::default()
        };
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        ctx.set_style(style);
    }
}

pub fn kind_color(kind: FileKind) -> Color32 {
    match kind {
        FileKind::Directory => Color32::from_rgb(245, 188, 66),
        FileKind::Image => Color32::from_rgb(92, 196, 152),
        FileKind::Video => Color32::from_rgb(236, 108, 128),
        FileKind::Audio => Color32::from_rgb(186, 120, 242),
        FileKind::Pdf => Color32::from_rgb(232, 86, 86),
        FileKind::Comic => Color32::from_rgb(246, 146, 72),
        FileKind::Epub => Color32::from_rgb(96, 168, 244),
        FileKind::Code => Color32::from_rgb(104, 208, 224),
        FileKind::Notebook => Color32::from_rgb(244, 156, 62),
        FileKind::Text => Color32::from_rgb(164, 178, 212),
        FileKind::Table => Color32::from_rgb(84, 186, 114),
        FileKind::Presentation => Color32::from_rgb(234, 124, 82),
        FileKind::Subtitle => Color32::from_rgb(196, 186, 102),
        FileKind::Archive => Color32::from_rgb(192, 150, 96),
        FileKind::Model3d | FileKind::Blend => Color32::from_rgb(138, 128, 246),
        FileKind::Other => Color32::from_rgb(138, 144, 164),
    }
}

pub fn annotation_tag_color(name: &str) -> Option<Color32> {
    match name.to_ascii_lowercase().as_str() {
        "red" | "#ef4444" | "#ff4444" => Some(Color32::from_rgb(239, 68, 68)),
        "orange" | "#f97316" => Some(Color32::from_rgb(249, 115, 22)),
        "yellow" | "#eab308" => Some(Color32::from_rgb(234, 179, 8)),
        "green" | "#22c55e" => Some(Color32::from_rgb(34, 197, 94)),
        "blue" | "#3b82f6" => Some(Color32::from_rgb(59, 130, 246)),
        "purple" | "#a855f7" => Some(Color32::from_rgb(168, 85, 247)),
        "pink" | "#ec4899" => Some(Color32::from_rgb(236, 72, 153)),
        "white" => Some(Color32::from_rgb(241, 245, 249)),
        "black" => Some(Color32::from_rgb(71, 85, 105)),
        hex if hex.starts_with('#') && hex.len() == 7 => {
            let r = u8::from_str_radix(&hex[1..3], 16).ok()?;
            let g = u8::from_str_radix(&hex[3..5], 16).ok()?;
            let b = u8::from_str_radix(&hex[5..7], 16).ok()?;
            Some(Color32::from_rgb(r, g, b))
        }
        _ => None,
    }
}

pub const TAG_COLORS: &[(&str, &str)] = &[
    ("None", ""),
    ("Red", "red"),
    ("Orange", "orange"),
    ("Yellow", "yellow"),
    ("Green", "green"),
    ("Blue", "blue"),
    ("Purple", "purple"),
    ("Pink", "pink"),
    ("White", "white"),
    ("Black", "black"),
];
