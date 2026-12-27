//! Unified viewer for text, source code, Markdown, JSON, CSV tables, Jupyter notebooks (.ipynb),
//! SRT subtitles, and extracted DOCX text.

use egui::text::LayoutJob;
use egui::{Color32, FontId, RichText, ScrollArea, TextFormat, Ui};
use serde_json::Value;

use crate::theme::Palette;
use crate::types::FileKind;

#[derive(Clone, Debug)]
pub struct HeadingToc {
    pub level: usize,
    pub title: String,
    pub line: usize,
}

pub struct TextViewer {
    pub path: String,
    pub kind: FileKind,
    pub raw_text: String,
    pub lines: Vec<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub search: String,
    pub word_wrap: bool,
    pub show_line_numbers: bool,
    pub font_size: f32,
    pub pretty_mode: bool, // rendered mode for markdown/csv/ipynb/json
    pub headings: Vec<HeadingToc>,
    pub scroll_to_line: Option<usize>,
    notebook_cells: Vec<NotebookCell>,
    csv_rows: Vec<Vec<String>>,
    sheets: crate::office::Sheets,
    sheet: usize,
}

struct NotebookCell {
    cell_type: String,
    source: String,
    outputs: Vec<String>,
}

pub enum TextAction {
    None,
    ToggleToc,
    OpenExternal,
}

impl TextViewer {
    pub fn new(path: String, kind: FileKind) -> Self {
        Self {
            path,
            kind,
            raw_text: String::new(),
            lines: Vec::new(),
            loading: true,
            error: None,
            search: String::new(),
            word_wrap: kind == FileKind::Text || kind == FileKind::Subtitle,
            show_line_numbers: kind == FileKind::Code,
            font_size: 13.5,
            pretty_mode: true,
            headings: Vec::new(),
            scroll_to_line: None,
            notebook_cells: Vec::new(),
            csv_rows: Vec::new(),
            sheets: Vec::new(),
            sheet: 0,
        }
    }

    pub fn set_content(&mut self, text: String) {
        self.loading = false;
        self.error = None;
        let lower = self.path.to_ascii_lowercase();

        if lower.ends_with(".ipynb") {
            self.notebook_cells = parse_notebook(&text);
        } else if lower.ends_with(".csv") || lower.ends_with(".tsv") {
            let delim = if lower.ends_with(".tsv") { '\t' } else { ',' };
            self.csv_rows = parse_csv(&text, delim);
        }

        // Pretty-print JSON if valid
        let final_text = if lower.ends_with(".json") {
            serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| serde_json::to_string_pretty(&v).ok())
                .unwrap_or(text)
        } else {
            text
        };

        self.headings = extract_headings(&final_text);
        self.lines = final_text.lines().map(String::from).collect();
        self.raw_text = final_text;
    }

    pub fn set_sheets(&mut self, sheets: crate::office::Sheets) {
        self.loading = false;
        self.error = None;
        self.sheets = sheets;
        self.show_sheet(0);
    }

    fn show_sheet(&mut self, index: usize) {
        let Some((_, rows)) = self.sheets.get(index) else {
            return;
        };
        self.sheet = index;
        self.csv_rows = rows.clone();
        self.raw_text = rows.iter().map(|r| r.join("\t")).collect::<Vec<_>>().join("\n");
        self.lines = self.raw_text.lines().map(String::from).collect();
    }

    pub fn is_markdown(&self) -> bool {
        let l = self.path.to_ascii_lowercase();
        l.ends_with(".md") || l.ends_with(".markdown")
    }

    pub fn show(&mut self, ui: &mut Ui, palette: &Palette) -> TextAction {
        let mut action = TextAction::None;

        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .desired_width(160.0)
                    .hint_text("Find in file..."),
            );
            if !self.search.is_empty() {
                let q = self.search.to_ascii_lowercase();
                let count = self
                    .lines
                    .iter()
                    .filter(|l| l.to_ascii_lowercase().contains(&q))
                    .count();
                ui.label(RichText::new(format!("{} lines", count)).small().color(palette.accent));
            }
            ui.separator();
            if ui.selectable_label(self.word_wrap, "Wrap").clicked() {
                self.word_wrap = !self.word_wrap;
            }
            if ui.selectable_label(self.show_line_numbers, "Lines").clicked() {
                self.show_line_numbers = !self.show_line_numbers;
            }
            if (self.is_markdown() || !self.notebook_cells.is_empty() || !self.csv_rows.is_empty())
                && ui.selectable_label(self.pretty_mode, "Formatted").clicked()
            {
                self.pretty_mode = !self.pretty_mode;
            }
            if ui.button("A−").clicked() {
                self.font_size = (self.font_size - 1.0).max(10.0);
            }
            if ui.button("A+").clicked() {
                self.font_size = (self.font_size + 1.0).min(24.0);
            }
            if ui.button("Copy").clicked() {
                ui.ctx().copy_text(self.raw_text.clone());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("External").clicked() {
                    action = TextAction::OpenExternal;
                }
                if !self.headings.is_empty() && ui.small_button("TOC (T)").clicked() {
                    action = TextAction::ToggleToc;
                }
            });
        });
        ui.separator();

        if self.loading {
            ui.centered_and_justified(|ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Loading text...");
                });
            });
            return action;
        }
        if let Some(err) = &self.error {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(format!("Error: {}", err)).color(palette.danger));
            });
            return action;
        }

        // Jupyter notebook rendered view
        if self.pretty_mode && !self.notebook_cells.is_empty() {
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for (i, cell) in self.notebook_cells.iter().enumerate() {
                    egui::Frame::group(ui.style())
                        .fill(palette.bg_card)
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("Cell {} [{}]", i + 1, cell.cell_type))
                                    .small()
                                    .color(palette.accent),
                            );
                            if cell.cell_type == "code" {
                                ui.label(
                                    RichText::new(&cell.source)
                                        .monospace()
                                        .size(self.font_size)
                                        .color(palette.text_primary),
                                );
                            } else {
                                ui.label(
                                    RichText::new(&cell.source)
                                        .size(self.font_size + 0.5)
                                        .color(palette.text_primary),
                                );
                            }
                            for out in &cell.outputs {
                                ui.separator();
                                ui.label(
                                    RichText::new(out)
                                        .monospace()
                                        .size(self.font_size - 1.0)
                                        .color(palette.text_muted),
                                );
                            }
                        });
                    ui.add_space(6.0);
                }
            });
            return action;
        }

        if self.sheets.len() > 1 {
            let mut picked = None;
            ui.horizontal_wrapped(|ui| {
                for (n, (name, _)) in self.sheets.iter().enumerate() {
                    if ui.selectable_label(n == self.sheet, name).clicked() {
                        picked = Some(n);
                    }
                }
            });
            if let Some(n) = picked {
                self.show_sheet(n);
            }
        }

        // CSV / TSV table view
        if self.pretty_mode && !self.csv_rows.is_empty() {
            let q = self.search.trim().to_ascii_lowercase();
            ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                egui::Grid::new("csv_table")
                    .striped(true)
                    .spacing([12.0, 4.0])
                    .show(ui, |ui| {
                        for (row_idx, row) in self.csv_rows.iter().take(2000).enumerate() {
                            if row_idx > 0
                                && !q.is_empty()
                                && !row.iter().any(|c| c.to_ascii_lowercase().contains(&q))
                            {
                                continue;
                            }
                            for cell in row {
                                if row_idx == 0 {
                                    ui.label(RichText::new(cell).strong().color(palette.accent));
                                } else {
                                    ui.label(RichText::new(cell).size(self.font_size).color(palette.text_primary));
                                }
                            }
                            ui.end_row();
                        }
                    });
            });
            return action;
        }

        // Markdown formatted view
        if self.pretty_mode && self.is_markdown() && self.search.is_empty() {
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let mut in_code = false;
                for (idx, line) in self.lines.iter().enumerate() {
                    if self.scroll_to_line == Some(idx) {
                        ui.scroll_to_cursor(Some(egui::Align::TOP));
                        self.scroll_to_line = None;
                    }
                    let trimmed = line.trim();
                    if trimmed.starts_with("```") {
                        in_code = !in_code;
                        continue;
                    }
                    if in_code {
                        ui.label(
                            RichText::new(line)
                                .monospace()
                                .size(self.font_size - 0.5)
                                .color(Color32::from_rgb(138, 214, 178)),
                        );
                    } else if let Some(h) = trimmed.strip_prefix("### ") {
                        ui.add_space(6.0);
                        ui.label(RichText::new(h).strong().size(self.font_size + 3.0).color(palette.accent));
                    } else if let Some(h) = trimmed.strip_prefix("## ") {
                        ui.add_space(8.0);
                        ui.label(RichText::new(h).strong().size(self.font_size + 5.0).color(palette.accent));
                    } else if let Some(h) = trimmed.strip_prefix("# ") {
                        ui.add_space(10.0);
                        ui.label(RichText::new(h).strong().size(self.font_size + 8.0).color(palette.text_primary));
                        ui.separator();
                    } else if let Some(item) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("•").color(palette.accent));
                            ui.label(RichText::new(item).size(self.font_size).color(palette.text_primary));
                        });
                    } else if let Some(q) = trimmed.strip_prefix("> ") {
                        ui.indent("md_q", |ui| {
                            ui.label(RichText::new(q).italics().size(self.font_size).color(palette.text_muted));
                        });
                    } else if trimmed.is_empty() {
                        ui.add_space(6.0);
                    } else {
                        ui.label(RichText::new(line).size(self.font_size).color(palette.text_primary));
                    }
                }
            });
            return action;
        }

        // Code / plain text view with syntax coloring & search highlights
        let is_code = self.kind == FileKind::Code;
        let query = self.search.trim().to_ascii_lowercase();
        let scroll = if self.word_wrap {
            ScrollArea::vertical()
        } else {
            ScrollArea::both()
        };
        scroll.auto_shrink([false, false]).show(ui, |ui| {
            let line_count = self.lines.len();
            let gutter_w = format!("{}", line_count).len().max(3);
            for (idx, line) in self.lines.iter().enumerate() {
                if self.scroll_to_line == Some(idx) {
                    ui.scroll_to_cursor(Some(egui::Align::TOP));
                    self.scroll_to_line = None;
                }
                let is_match = !query.is_empty() && line.to_ascii_lowercase().contains(&query);
                let mut job = LayoutJob::default();
                if self.word_wrap {
                    job.wrap.max_width = ui.available_width().max(200.0);
                } else {
                    job.wrap.max_width = f32::INFINITY;
                }

                let mono = FontId::monospace(self.font_size);
                if self.show_line_numbers {
                    let num = format!("{:>w$} │ ", idx + 1, w = gutter_w);
                    job.append(
                        &num,
                        0.0,
                        TextFormat {
                            font_id: mono.clone(),
                            color: palette.text_muted,
                            ..Default::default()
                        },
                    );
                }

                if is_code {
                    append_highlighted_line(&mut job, line, &mono, palette, is_match);
                } else {
                    job.append(
                        line,
                        0.0,
                        TextFormat {
                            font_id: if self.kind == FileKind::Code {
                                mono
                            } else {
                                FontId::proportional(self.font_size)
                            },
                            color: palette.text_primary,
                            background: if is_match {
                                Color32::from_rgba_unmultiplied(245, 198, 66, 60)
                            } else {
                                Color32::TRANSPARENT
                            },
                            ..Default::default()
                        },
                    );
                }
                ui.label(job);
            }
        });

        action
    }
}

fn append_highlighted_line(
    job: &mut LayoutJob,
    line: &str,
    font: &FontId,
    palette: &Palette,
    highlight_bg: bool,
) {
    let bg = if highlight_bg {
        Color32::from_rgba_unmultiplied(245, 198, 66, 55)
    } else {
        Color32::TRANSPARENT
    };
    let trimmed = line.trim_start();
    if trimmed.starts_with("//") || trimmed.starts_with('#') || trimmed.starts_with("--") {
        job.append(
            line,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: Color32::from_rgb(122, 136, 162),
                italics: true,
                background: bg,
                ..Default::default()
            },
        );
        return;
    }

    const KEYWORDS: &[&str] = &[
        "fn", "pub", "struct", "enum", "impl", "trait", "let", "mut", "const", "use", "mod", "match",
        "if", "else", "for", "while", "loop", "return", "async", "await", "function", "class", "import",
        "export", "from", "def", "try", "catch", "throw", "new", "var", "true", "false", "null", "None",
        "Some", "Ok", "Err", "self", "Self", "where", "type", "interface",
    ];

    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let ch = line[i..].chars().next().unwrap();
        if ch == '"' || ch == '\'' {
            let quote = ch;
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let c = line[i..].chars().next().unwrap();
                i += c.len_utf8();
                if c == '\\' && i < bytes.len() {
                    let esc = line[i..].chars().next().unwrap();
                    i += esc.len_utf8();
                    continue;
                }
                if c == quote {
                    break;
                }
            }
            job.append(
                &line[start..i],
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: Color32::from_rgb(154, 214, 136),
                    background: bg,
                    ..Default::default()
                },
            );
        } else if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < bytes.len() {
                let c = line[i..].chars().next().unwrap();
                if c.is_ascii_alphanumeric() || c == '_' {
                    i += c.len_utf8();
                } else {
                    break;
                }
            }
            let tok = &line[start..i];
            let color = if KEYWORDS.contains(&tok) {
                Color32::from_rgb(198, 132, 246)
            } else if tok.chars().next().map(|c| c.is_uppercase()).unwrap_or(false) {
                Color32::from_rgb(242, 194, 108)
            } else {
                palette.text_primary
            };
            job.append(
                tok,
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color,
                    background: bg,
                    ..Default::default()
                },
            );
        } else if ch.is_ascii_digit() {
            let start = i;
            while i < bytes.len() {
                let c = line[i..].chars().next().unwrap();
                if c.is_ascii_hexdigit() || matches!(c, '.' | 'x' | 'X' | '_') {
                    i += c.len_utf8();
                } else {
                    break;
                }
            }
            job.append(
                &line[start..i],
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: Color32::from_rgb(244, 158, 96),
                    background: bg,
                    ..Default::default()
                },
            );
        } else {
            let start = i;
            i += ch.len_utf8();
            job.append(
                &line[start..i],
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: palette.text_muted,
                    background: bg,
                    ..Default::default()
                },
            );
        }
    }
}

fn extract_headings(text: &str) -> Vec<HeadingToc> {
    let mut out = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let t = line.trim_start();
        let hashes = t.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes) && t.as_bytes().get(hashes) == Some(&b' ') {
            let title = t[hashes + 1..].trim().to_string();
            if !title.is_empty() {
                out.push(HeadingToc {
                    level: hashes,
                    title,
                    line: idx,
                });
            }
        }
    }
    out
}

fn parse_notebook(raw: &str) -> Vec<NotebookCell> {
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let Some(cells) = v["cells"].as_array() else {
        return Vec::new();
    };
    let join_lines = |val: &Value| -> String {
        if let Some(arr) = val.as_array() {
            arr.iter().filter_map(Value::as_str).collect::<String>()
        } else {
            val.as_str().unwrap_or("").to_string()
        }
    };
    cells
        .iter()
        .map(|c| {
            let cell_type = c["cell_type"].as_str().unwrap_or("code").to_string();
            let source = join_lines(&c["source"]);
            let outputs = c["outputs"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|o| {
                            if let Some(t) = o.get("text") {
                                Some(join_lines(t))
                            } else {
                                o.get("data").and_then(|d| d.get("text/plain")).map(join_lines)
                            }
                        })
                        .filter(|s| !s.trim().is_empty())
                        .collect()
                })
                .unwrap_or_default();
            NotebookCell {
                cell_type,
                source,
                outputs,
            }
        })
        .collect()
}

fn parse_csv(raw: &str, delim: char) -> Vec<Vec<String>> {
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            let mut row = Vec::new();
            let mut cell = String::new();
            let mut in_quotes = false;
            for ch in line.chars() {
                if ch == '"' {
                    in_quotes = !in_quotes;
                } else if ch == delim && !in_quotes {
                    row.push(cell.trim().to_string());
                    cell.clear();
                } else {
                    cell.push(ch);
                }
            }
            row.push(cell.trim().to_string());
            row
        })
        .collect()
}
