use std::collections::HashMap;
use std::path::PathBuf;

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Key, Layout, Margin, Rect, RichText,
    ScrollArea, Sense, Stroke, TextEdit, Vec2,
};
use egui_extras::{Column, TableBuilder};

use crate::icon::paint_logo;
use crate::saver::save_xlsx_edits;
use crate::styles::{relative_luminance, CellStyle, MergeRegion};
use crate::theme::Palette;
use crate::workbook::{
    cell_ref, col_to_letters, format_file_size, load_recent_files, parse_jump_target,
    push_recent_file, CellKind, WorkbookDoc,
};

struct MergedLabel {
    rect: Rect,
    text: String,
    color: Color32,
    font_size: f32,
    bold: bool,
}

pub struct RxlsxApp {
    doc: Option<WorkbookDoc>,
    active_sheet_idx: usize,
    selected: Option<(usize, usize)>,
    dark_mode: bool,
    show_sidebar: bool,
    show_tabs: bool,
    show_sheet_styles: bool,
    freeze_first_row: bool,
    zoom: f32,

    // Editing & saving state
    pending_edits: HashMap<(String, usize, usize), String>,
    editing_cell: Option<(usize, usize)>,
    edit_buffer: String,
    edit_focus_next: bool,
    formula_buffer: String,
    formula_editing_target: Option<(usize, usize)>,

    // Find bar state
    show_find: bool,
    find_focus_next: bool,
    find_query: String,
    find_matches: Vec<(usize, usize)>,
    find_active_idx: usize,
    scroll_to_row: Option<usize>,

    // Jump bar state
    show_jump: bool,
    jump_focus_next: bool,
    jump_query: String,

    // Misc state
    status: String,
    recent_files: Vec<PathBuf>,
    applied_theme_once: bool,
}

impl RxlsxApp {
    pub fn new(initial_file: Option<PathBuf>) -> Self {
        let mut app = Self {
            doc: None,
            active_sheet_idx: 0,
            selected: None,
            dark_mode: false,
            show_sidebar: true,
            show_tabs: true,
            show_sheet_styles: true,
            freeze_first_row: true,
            zoom: 1.0,

            pending_edits: HashMap::new(),
            editing_cell: None,
            edit_buffer: String::new(),
            edit_focus_next: false,
            formula_buffer: String::new(),
            formula_editing_target: None,

            show_find: false,
            find_focus_next: false,
            find_query: String::new(),
            find_matches: Vec::new(),
            find_active_idx: 0,
            scroll_to_row: None,

            show_jump: false,
            jump_focus_next: false,
            jump_query: String::new(),

            status: "Ready — open or drop an .xlsx, .xls, or .ods file".to_string(),
            recent_files: load_recent_files(),
            applied_theme_once: false,
        };

        if let Some(path) = initial_file {
            app.open_path(path);
        }
        app
    }

    fn palette(&self) -> Palette {
        if self.dark_mode {
            Palette::dark()
        } else {
            Palette::light()
        }
    }

    fn is_dirty(&self) -> bool {
        !self.pending_edits.is_empty()
    }

    fn open_file_dialog(&mut self) {
        let file = rfd::FileDialog::new()
            .add_filter("Spreadsheets", &["xlsx", "xls", "xlsb", "ods", "xlsm"])
            .add_filter("All files", &["*"])
            .pick_file();
        if let Some(path) = file {
            self.open_path(path);
        }
    }

    fn open_path(&mut self, path: PathBuf) {
        match WorkbookDoc::open(path.clone()) {
            Ok(doc) => {
                let name = doc.file_name.clone();
                let sheets = doc.sheet_names.len();
                self.doc = Some(doc);
                self.active_sheet_idx = 0;
                self.selected = Some((0, 0));
                self.pending_edits.clear();
                self.cancel_edit();
                self.clear_search();
                self.sync_formula_buffer();
                self.scroll_to_row = Some(0);
                push_recent_file(&mut self.recent_files, &path);
                self.status = format!(
                    "Loaded {name} ({sheets} sheet{})",
                    if sheets == 1 { "" } else { "s" }
                );
            }
            Err(err) => {
                self.status = err;
            }
        }
    }

    fn reload_file(&mut self) {
        let Some(path) = self.doc.as_ref().map(|d| d.path.clone()) else {
            return;
        };
        let prev_sheet = self.active_sheet_idx;
        let prev_selected = self.selected;
        match WorkbookDoc::open(path) {
            Ok(mut doc) => {
                let idx = prev_sheet.min(doc.sheet_names.len().saturating_sub(1));
                if idx != 0 {
                    let _ = doc.load_sheet(idx, self.zoom);
                }
                let name = doc.file_name.clone();
                self.doc = Some(doc);
                self.active_sheet_idx = idx;
                self.selected = prev_selected;
                self.pending_edits.clear();
                self.cancel_edit();
                self.sync_formula_buffer();
                self.recompute_search();
                self.status = format!("Reloaded {name}");
            }
            Err(err) => {
                self.status = err;
            }
        }
    }

    fn save_file(&mut self) {
        if self.editing_cell.is_some() {
            self.commit_edit();
        }
        if self.pending_edits.is_empty() {
            self.status = "No unsaved changes".to_string();
            return;
        }
        let Some(path) = self.doc.as_ref().map(|d| d.path.clone()) else {
            return;
        };
        match save_xlsx_edits(&path, &self.pending_edits) {
            Ok(count) => {
                self.pending_edits.clear();
                self.status = format!(
                    "Saved {count} edit{} to {}",
                    if count == 1 { "" } else { "s" },
                    path.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("workbook")
                );
            }
            Err(err) => {
                self.status = err;
            }
        }
    }

    fn switch_sheet(&mut self, index: usize) {
        if index == self.active_sheet_idx {
            return;
        }
        if self.editing_cell.is_some() {
            self.commit_edit();
        }
        let zoom = self.zoom;
        let load_result = match self.doc.as_mut() {
            Some(doc) => doc
                .load_sheet(index, zoom)
                .map(|()| doc.active_sheet.as_ref().map(|s| s.name.clone())),
            None => return,
        };
        match load_result {
            Ok(sheet_name) => {
                self.active_sheet_idx = index;
                self.selected = Some((0, 0));
                self.scroll_to_row = Some(0);
                // Re-apply any unsaved edits belonging to this sheet so nothing is lost on switch.
                if let (Some(name), Some(sheet)) = (
                    sheet_name.as_ref(),
                    self.doc.as_mut().and_then(|d| d.active_sheet.as_mut()),
                ) {
                    for ((sname, r, c), val) in &self.pending_edits {
                        if sname == name {
                            sheet.set_cell_value(*r, *c, val.clone());
                        }
                    }
                }
                self.sync_formula_buffer();
                self.recompute_search();
                if let Some(name) = sheet_name {
                    self.status = format!("Sheet: {name}");
                }
            }
            Err(err) => {
                self.status = err;
            }
        }
    }

    fn export_csv_dialog(&mut self) {
        let Some(sheet) = self.doc.as_ref().and_then(|d| d.active_sheet.as_ref()) else {
            return;
        };
        let default_name = format!("{}.csv", sheet.name.replace(' ', "_"));
        let dest = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter("CSV", &["csv"])
            .save_file();
        if let Some(path) = dest {
            match sheet.export_csv(&path) {
                Ok(()) => {
                    self.status = format!("Exported CSV to {}", path.display());
                }
                Err(err) => {
                    self.status = err;
                }
            }
        }
    }

    fn autofit_columns(&mut self) {
        let zoom = self.zoom;
        if let Some(sheet) = self.doc.as_mut().and_then(|d| d.active_sheet.as_mut()) {
            sheet.compute_auto_widths(zoom);
            self.status = "Auto-fit columns complete".to_string();
        }
    }

    fn set_zoom(&mut self, new_zoom: f32) {
        let clamped = new_zoom.clamp(0.7, 1.6);
        let ratio = clamped / self.zoom;
        self.zoom = clamped;
        if let Some(sheet) = self.doc.as_mut().and_then(|d| d.active_sheet.as_mut()) {
            for w in &mut sheet.col_widths {
                *w = (*w * ratio).clamp(50.0, 520.0);
            }
        }
    }

    fn begin_edit(&mut self, r: usize, c: usize) {
        let val = self
            .doc
            .as_ref()
            .and_then(|d| d.active_sheet.as_ref())
            .and_then(|s| s.cell(r, c))
            .map(|cd| cd.display.clone())
            .unwrap_or_default();
        self.selected = Some((r, c));
        self.editing_cell = Some((r, c));
        self.edit_buffer = val.clone();
        self.edit_focus_next = true;
        self.formula_buffer = val;
        self.formula_editing_target = Some((r, c));
    }

    fn commit_edit(&mut self) {
        let Some((r, c)) = self.editing_cell.take() else {
            return;
        };
        let new_val = self.edit_buffer.clone();
        self.apply_cell_edit(r, c, new_val);
    }

    fn cancel_edit(&mut self) {
        self.editing_cell = None;
        self.edit_buffer.clear();
        self.formula_editing_target = None;
        self.sync_formula_buffer();
    }

    fn apply_cell_edit(&mut self, r: usize, c: usize, new_val: String) {
        let Some(sheet) = self.doc.as_mut().and_then(|d| d.active_sheet.as_mut()) else {
            return;
        };
        let old_val = sheet
            .cell(r, c)
            .map(|cd| cd.display.clone())
            .unwrap_or_default();
        if old_val == new_val {
            return;
        }
        let sheet_name = sheet.name.clone();
        sheet.set_cell_value(r, c, new_val.clone());
        self.pending_edits.insert((sheet_name, r, c), new_val);
        self.sync_formula_buffer();
        self.status = format!(
            "Edited {} ({} unsaved)",
            cell_ref(r, c),
            self.pending_edits.len()
        );
    }

    fn sync_formula_buffer(&mut self) {
        if self.formula_editing_target.is_some() && self.formula_editing_target == self.selected {
            return;
        }
        self.formula_editing_target = None;
        self.formula_buffer = match (
            self.selected,
            self.doc.as_ref().and_then(|d| d.active_sheet.as_ref()),
        ) {
            (Some((r, c)), Some(sheet)) => {
                if let Some(f) = sheet.formula(r, c) {
                    f.to_string()
                } else {
                    sheet
                        .cell(r, c)
                        .map(|cd| cd.display.clone())
                        .unwrap_or_default()
                }
            }
            _ => String::new(),
        };
    }

    fn clear_search(&mut self) {
        self.find_matches.clear();
        self.find_active_idx = 0;
    }

    fn recompute_search(&mut self) {
        self.find_matches.clear();
        self.find_active_idx = 0;
        let query = self.find_query.trim().to_ascii_lowercase();
        if query.is_empty() {
            return;
        }
        let Some(sheet) = self.doc.as_ref().and_then(|d| d.active_sheet.as_ref()) else {
            return;
        };
        for (r_idx, row) in sheet.rows.iter().enumerate() {
            for (c_idx, cell) in row.iter().enumerate() {
                if cell.display.to_ascii_lowercase().contains(&query) {
                    self.find_matches.push((r_idx, c_idx));
                }
            }
        }
        if let Some(&pos) = self.find_matches.first() {
            self.selected = Some(pos);
            self.sync_formula_buffer();
            self.scroll_to_row = Some(pos.0);
        }
    }

    fn step_search(&mut self, forward: bool) {
        if self.find_matches.is_empty() {
            return;
        }
        let len = self.find_matches.len();
        self.find_active_idx = if forward {
            (self.find_active_idx + 1) % len
        } else {
            (self.find_active_idx + len - 1) % len
        };
        let pos = self.find_matches[self.find_active_idx];
        self.selected = Some(pos);
        self.sync_formula_buffer();
        self.scroll_to_row = Some(pos.0);
    }

    fn execute_jump(&mut self) {
        let Some((row, col_opt)) = parse_jump_target(&self.jump_query) else {
            self.status = format!("Invalid jump target '{}'", self.jump_query);
            return;
        };
        let Some(sheet) = self.doc.as_ref().and_then(|d| d.active_sheet.as_ref()) else {
            return;
        };
        if sheet.row_count() == 0 || sheet.col_count == 0 {
            return;
        }
        let r = row.min(sheet.row_count() - 1);
        let c = col_opt
            .unwrap_or_else(|| self.selected.map(|s| s.1).unwrap_or(0))
            .min(sheet.col_count - 1);
        self.selected = Some((r, c));
        self.sync_formula_buffer();
        self.scroll_to_row = Some(r);
        self.show_jump = false;
        self.status = format!("Jumped to {}", cell_ref(r, c));
    }

    fn copy_selected(&mut self, ctx: &egui::Context) {
        let Some((r, c)) = self.selected else {
            return;
        };
        let Some(sheet) = self.doc.as_ref().and_then(|d| d.active_sheet.as_ref()) else {
            return;
        };
        if let Some(cell) = sheet.cell(r, c) {
            ctx.copy_text(cell.display.clone());
            self.status = format!("Copied {} to clipboard", cell_ref(r, c));
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let (open, save, find, jump, reload, copy, esc, start_edit, nav) = ctx.input(|i| {
            let cmd = i.modifiers.command;
            (
                cmd && i.key_pressed(Key::O),
                cmd && i.key_pressed(Key::S),
                cmd && i.key_pressed(Key::F),
                cmd && i.key_pressed(Key::G),
                i.key_pressed(Key::F5) || (cmd && i.key_pressed(Key::R)),
                cmd && i.key_pressed(Key::C),
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::F2) || i.key_pressed(Key::Enter),
                (
                    i.key_pressed(Key::ArrowUp),
                    i.key_pressed(Key::ArrowDown),
                    i.key_pressed(Key::ArrowLeft),
                    i.key_pressed(Key::ArrowRight),
                ),
            )
        });

        if open {
            self.open_file_dialog();
        }
        if save {
            self.save_file();
        }
        if find {
            self.show_find = true;
            self.show_jump = false;
            self.find_focus_next = true;
        }
        if jump {
            self.show_jump = true;
            self.show_find = false;
            self.jump_focus_next = true;
        }
        if reload {
            self.reload_file();
        }
        if copy && !ctx.wants_keyboard_input() {
            self.copy_selected(ctx);
        }
        if esc {
            if self.editing_cell.is_some() {
                self.cancel_edit();
            } else {
                self.show_find = false;
                self.show_jump = false;
            }
        }
        if start_edit && !ctx.wants_keyboard_input() && self.editing_cell.is_none() {
            if let Some((r, c)) = self.selected {
                self.begin_edit(r, c);
            }
        }

        if !ctx.wants_keyboard_input() && self.editing_cell.is_none() {
            let (up, down, left, right) = nav;
            if up || down || left || right {
                if let (Some((r, c)), Some(sheet)) = (
                    self.selected,
                    self.doc.as_ref().and_then(|d| d.active_sheet.as_ref()),
                ) {
                    let max_r = sheet.row_count().saturating_sub(1);
                    let max_c = sheet.col_count.saturating_sub(1);
                    let nr = if up {
                        r.saturating_sub(1)
                    } else if down {
                        (r + 1).min(max_r)
                    } else {
                        r
                    };
                    let nc = if left {
                        c.saturating_sub(1)
                    } else if right {
                        (c + 1).min(max_c)
                    } else {
                        c
                    };
                    if (nr, nc) != (r, c) {
                        self.selected = Some((nr, nc));
                        self.sync_formula_buffer();
                        self.scroll_to_row = Some(nr);
                    }
                }
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if let Some(first) = dropped.into_iter().next() {
            self.open_path(first);
        }
    }

    fn render_toolbar(&mut self, ctx: &egui::Context, p: Palette) {
        let dirty = self.is_dirty();
        let has_sheet = self
            .doc
            .as_ref()
            .and_then(|d| d.active_sheet.as_ref())
            .is_some();

        egui::TopBottomPanel::top("toolbar")
            .frame(
                Frame::new()
                    .fill(p.bg_toolbar)
                    .inner_margin(Margin::symmetric(12, 8))
                    .stroke(Stroke::new(1.0_f32, p.border_subtle)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);

                    Frame::new()
                        .fill(p.accent_soft)
                        .stroke(Stroke::new(1.0_f32, p.accent))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(7, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                let (icon_rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                                paint_logo(ui.painter(), icon_rect);
                                ui.label(
                                    RichText::new("Rxlsx")
                                        .strong()
                                        .size(12.5)
                                        .color(p.accent_text),
                                );
                            });
                        });

                    ui.separator();

                    if ui.button("Open").on_hover_text("Open spreadsheet (Ctrl+O)").clicked() {
                        self.open_file_dialog();
                    }

                    let save_label = if dirty {
                        format!("Save • ({})", self.pending_edits.len())
                    } else {
                        "Save".to_string()
                    };
                    let save_btn = if dirty {
                        egui::Button::new(
                            RichText::new(save_label)
                                .strong()
                                .color(Color32::from_rgb(0x0b, 0x1a, 0x12)),
                        )
                        .fill(p.accent)
                    } else {
                        egui::Button::new(save_label)
                    };
                    if ui
                        .add_enabled(has_sheet, save_btn)
                        .on_hover_text("Save edits directly into the .xlsx file (Ctrl+S)")
                        .clicked()
                    {
                        self.save_file();
                    }

                    if ui
                        .add_enabled(has_sheet, egui::Button::new("Export CSV"))
                        .clicked()
                    {
                        self.export_csv_dialog();
                    }

                    ui.separator();

                    if ui
                        .add_enabled(
                            has_sheet,
                            egui::Button::new("Find").selected(self.show_find),
                        )
                        .on_hover_text("Find in active sheet (Ctrl+F)")
                        .clicked()
                    {
                        self.show_find = !self.show_find;
                        if self.show_find {
                            self.show_jump = false;
                            self.find_focus_next = true;
                        }
                    }

                    if ui
                        .add_enabled(
                            has_sheet,
                            egui::Button::new("Jump").selected(self.show_jump),
                        )
                        .on_hover_text("Jump to cell or row (Ctrl+G)")
                        .clicked()
                    {
                        self.show_jump = !self.show_jump;
                        if self.show_jump {
                            self.show_find = false;
                            self.jump_focus_next = true;
                        }
                    }

                    ui.separator();

                    if ui
                        .add_enabled(
                            has_sheet,
                            egui::Button::new("Freeze Row 1").selected(self.freeze_first_row),
                        )
                        .clicked()
                    {
                        self.freeze_first_row = !self.freeze_first_row;
                    }

                    if ui
                        .add_enabled(
                            has_sheet,
                            egui::Button::new("Sheet Colors").selected(self.show_sheet_styles),
                        )
                        .on_hover_text("Display Excel cell fills, fonts, and adaptive light canvas")
                        .clicked()
                    {
                        self.show_sheet_styles = !self.show_sheet_styles;
                    }

                    if ui
                        .add_enabled(has_sheet, egui::Button::new("Auto-fit"))
                        .clicked()
                    {
                        self.autofit_columns();
                    }

                    if ui
                        .add_enabled(self.doc.is_some(), egui::Button::new("Reload"))
                        .on_hover_text("Reload file from disk (F5)")
                        .clicked()
                    {
                        self.reload_file();
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let theme_label = if self.dark_mode { "Light" } else { "Dark" };
                        if ui.button(theme_label).clicked() {
                            self.dark_mode = !self.dark_mode;
                            self.palette().apply(ctx, self.dark_mode);
                        }

                        if ui
                            .button(if self.show_tabs { "Tabs" } else { "Show Tabs" })
                            .on_hover_text("Toggle bottom sheet tab bar")
                            .clicked()
                        {
                            self.show_tabs = !self.show_tabs;
                        }

                        if ui
                            .button(if self.show_sidebar {
                                "Sidebar"
                            } else {
                                "Show Sidebar"
                            })
                            .on_hover_text("Toggle left workbook sidebar")
                            .clicked()
                        {
                            self.show_sidebar = !self.show_sidebar;
                        }

                        ui.separator();

                        if ui.small_button("+").on_hover_text("Zoom in").clicked() {
                            self.set_zoom(self.zoom + 0.1);
                        }
                        ui.label(
                            RichText::new(format!("{:.0}%", self.zoom * 100.0))
                                .size(12.0)
                                .color(p.text_muted),
                        );
                        if ui.small_button("-").on_hover_text("Zoom out").clicked() {
                            self.set_zoom(self.zoom - 0.1);
                        }
                    });
                });
            });
    }

    fn render_formula_bar(&mut self, ctx: &egui::Context, p: Palette) {
        let (cell_badge, is_formula) = match (
            self.selected,
            self.doc.as_ref().and_then(|d| d.active_sheet.as_ref()),
        ) {
            (Some((r, c)), Some(sheet)) => (cell_ref(r, c), sheet.formula(r, c).is_some()),
            _ => ("—".to_string(), false),
        };

        let mut commit_formula: Option<(usize, usize, String)> = None;

        egui::TopBottomPanel::top("formula_bar")
            .frame(
                Frame::new()
                    .fill(p.bg_panel)
                    .inner_margin(Margin::symmetric(12, 6))
                    .stroke(Stroke::new(1.0_f32, p.border_subtle)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (badge_rect, _) =
                        ui.allocate_exact_size(Vec2::new(56.0, 24.0), Sense::hover());
                    ui.painter()
                        .rect_filled(badge_rect, CornerRadius::same(4), p.bg_header);
                    ui.painter().rect_stroke(
                        badge_rect,
                        CornerRadius::same(4),
                        Stroke::new(1.0_f32, p.border),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        badge_rect.center(),
                        Align2::CENTER_CENTER,
                        &cell_badge,
                        FontId::monospace(12.0),
                        p.text,
                    );

                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("fx")
                            .italics()
                            .strong()
                            .size(13.0)
                            .color(if is_formula { p.accent_text } else { p.text_muted }),
                    );
                    ui.add_space(4.0);

                    let avail = ui.available_width().max(80.0);
                    let resp = ui.add_sized(
                        Vec2::new(avail, 24.0),
                        TextEdit::singleline(&mut self.formula_buffer)
                            .font(FontId::monospace(12.5))
                            .hint_text("Double-click a cell or type here to edit...")
                            .text_color(if is_formula { p.accent_text } else { p.text }),
                    );
                    if resp.gained_focus() {
                        if let Some(sel) = self.selected {
                            self.formula_editing_target = Some(sel);
                            // When editing a formula cell, start from the displayed value if desired.
                        }
                    }
                    if resp.lost_focus() {
                        if let Some((r, c)) = self.formula_editing_target.take() {
                            if ui.input(|i| i.key_pressed(Key::Enter)) {
                                commit_formula = Some((r, c, self.formula_buffer.clone()));
                            } else {
                                self.sync_formula_buffer();
                            }
                        }
                    }
                });
            });

        if let Some((r, c, val)) = commit_formula {
            self.apply_cell_edit(r, c, val);
        }
    }

    fn render_find_or_jump_bar(&mut self, ctx: &egui::Context, p: Palette) {
        if self.show_find {
            egui::TopBottomPanel::top("find_bar")
                .frame(
                    Frame::new()
                        .fill(p.bg_toolbar)
                        .inner_margin(Margin::symmetric(12, 6))
                        .stroke(Stroke::new(1.0_f32, p.border)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Find:").strong().size(12.0).color(p.text_muted));
                        let resp = ui.add(
                            TextEdit::singleline(&mut self.find_query)
                                .desired_width(240.0)
                                .hint_text("Search active sheet..."),
                        );
                        if self.find_focus_next {
                            resp.request_focus();
                            self.find_focus_next = false;
                        }
                        if resp.changed() {
                            self.recompute_search();
                        }
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            let back = ui.input(|i| i.modifiers.shift);
                            self.step_search(!back);
                            resp.request_focus();
                        }

                        if !self.find_query.trim().is_empty() {
                            let count_text = if self.find_matches.is_empty() {
                                "0 matches".to_string()
                            } else {
                                format!(
                                    "{} / {}",
                                    self.find_active_idx + 1,
                                    self.find_matches.len()
                                )
                            };
                            ui.label(RichText::new(count_text).size(12.0).color(p.text_muted));
                        }

                        if ui.button("Prev").clicked() {
                            self.step_search(false);
                        }
                        if ui.button("Next").clicked() {
                            self.step_search(true);
                        }
                        if ui.button("Close").clicked() {
                            self.show_find = false;
                        }
                    });
                });
        }

        if self.show_jump {
            egui::TopBottomPanel::top("jump_bar")
                .frame(
                    Frame::new()
                        .fill(p.bg_toolbar)
                        .inner_margin(Margin::symmetric(12, 6))
                        .stroke(Stroke::new(1.0_f32, p.border)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Jump to cell/row:")
                                .strong()
                                .size(12.0)
                                .color(p.text_muted),
                        );
                        let resp = ui.add(
                            TextEdit::singleline(&mut self.jump_query)
                                .desired_width(140.0)
                                .hint_text("e.g. D42 or 250"),
                        );
                        if self.jump_focus_next {
                            resp.request_focus();
                            self.jump_focus_next = false;
                        }
                        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        if enter || ui.button("Go").clicked() {
                            self.execute_jump();
                        }
                        if ui.button("Close").clicked() {
                            self.show_jump = false;
                        }
                    });
                });
        }
    }

    fn render_sidebar(&mut self, ctx: &egui::Context, p: Palette) {
        if !self.show_sidebar {
            return;
        }
        let mut switch_to: Option<usize> = None;
        let mut open_recent: Option<PathBuf> = None;

        egui::SidePanel::left("sidebar")
            .default_width(215.0)
            .width_range(160.0..=320.0)
            .frame(
                Frame::new()
                    .fill(p.bg_panel)
                    .inner_margin(Margin::symmetric(10, 10))
                    .stroke(Stroke::new(1.0_f32, p.border_subtle)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("WORKBOOK")
                        .size(11.0)
                        .strong()
                        .color(p.text_dim),
                );
                ui.add_space(6.0);

                if let Some(doc) = self.doc.as_ref() {
                    let max_list_h = (ui.available_height() - 180.0).max(120.0);
                    ScrollArea::vertical()
                        .id_salt("sidebar_sheets")
                        .max_height(max_list_h)
                        .show(ui, |ui| {
                            for (idx, name) in doc.sheet_names.iter().enumerate() {
                                let active = idx == self.active_sheet_idx;
                                let bg = if active {
                                    p.accent_soft
                                } else {
                                    Color32::TRANSPARENT
                                };
                                let stroke = if active {
                                    Stroke::new(1.0_f32, p.accent)
                                } else {
                                    Stroke::NONE
                                };
                                let text_color = if active { p.accent_text } else { p.text_muted };

                                let resp = Frame::new()
                                    .fill(bg)
                                    .stroke(stroke)
                                    .corner_radius(CornerRadius::same(5))
                                    .inner_margin(Margin::symmetric(9, 5))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(name)
                                                    .size(12.2)
                                                    .strong()
                                                    .color(text_color),
                                            )
                                            .truncate(),
                                        );
                                    })
                                    .response
                                    .interact(Sense::click());
                                if resp.clicked() {
                                    switch_to = Some(idx);
                                }
                            }
                        });

                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(8.0);

                    ui.label(
                        RichText::new("FILE INSPECTOR")
                            .size(11.0)
                            .strong()
                            .color(p.text_dim),
                    );
                    ui.add_space(6.0);

                    let meta_row = |ui: &mut egui::Ui, key: &str, val: &str| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(key).size(11.5).color(p.text_dim));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(val).size(11.5).color(p.text_muted),
                                    )
                                    .truncate(),
                                );
                            });
                        });
                    };

                    meta_row(ui, "File", &doc.file_name);
                    meta_row(ui, "Size", &format_file_size(doc.file_size_bytes));
                    meta_row(ui, "Sheets", &doc.sheet_names.len().to_string());
                    if let Some(sheet) = doc.active_sheet.as_ref() {
                        meta_row(ui, "Rows", &sheet.row_count().to_string());
                        meta_row(ui, "Columns", &sheet.col_count.to_string());
                    }
                    if self.is_dirty() {
                        meta_row(ui, "Unsaved", &self.pending_edits.len().to_string());
                    }
                } else {
                    ui.label(
                        RichText::new("No workbook open.")
                            .size(12.0)
                            .color(p.text_dim),
                    );
                }

                if !self.recent_files.is_empty() {
                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(8.0);

                    ui.label(
                        RichText::new("RECENT FILES")
                            .size(11.0)
                            .strong()
                            .color(p.text_dim),
                    );
                    ui.add_space(4.0);

                    for path in &self.recent_files {
                        let label = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("file");
                        let resp = ui
                            .add(
                                egui::Button::new(
                                    RichText::new(label).size(11.5).color(p.text_muted),
                                )
                                .frame(false),
                            )
                            .on_hover_text(path.display().to_string());
                        if resp.clicked() {
                            open_recent = Some(path.clone());
                        }
                    }
                }
            });

        if let Some(idx) = switch_to {
            self.switch_sheet(idx);
        }
        if let Some(path) = open_recent {
            self.open_path(path);
        }
    }

    fn render_sheet_tabs(&mut self, ctx: &egui::Context, p: Palette) {
        if !self.show_tabs {
            return;
        }
        let mut switch_to: Option<usize> = None;

        egui::TopBottomPanel::bottom("sheet_tabs")
            .frame(
                Frame::new()
                    .fill(p.bg_panel)
                    .inner_margin(Margin::symmetric(8, 0))
                    .stroke(Stroke::new(1.0_f32, p.border_subtle)),
            )
            .show(ctx, |ui| {
                ScrollArea::horizontal()
                    .id_salt("bottom_sheet_tabs")
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
                            if let Some(doc) = self.doc.as_ref() {
                                for (idx, name) in doc.sheet_names.iter().enumerate() {
                                    let active = idx == self.active_sheet_idx;
                                    let w = (name.chars().count() as f32 * 7.4 + 26.0).max(76.0);
                                    let (rect, resp) =
                                        ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
                                    let bg = if active {
                                        p.bg_canvas
                                    } else if resp.hovered() {
                                        p.bg_row_hover
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    ui.painter().rect_filled(rect, CornerRadius::ZERO, bg);
                                    if active {
                                        ui.painter().line_segment(
                                            [
                                                egui::pos2(rect.left(), rect.bottom() - 1.5),
                                                egui::pos2(rect.right(), rect.bottom() - 1.5),
                                            ],
                                            Stroke::new(2.5_f32, p.accent),
                                        );
                                    }
                                    ui.painter().text(
                                        rect.center(),
                                        Align2::CENTER_CENTER,
                                        name,
                                        FontId::proportional(12.0),
                                        if active { p.accent_text } else { p.text_muted },
                                    );
                                    if resp.clicked() {
                                        switch_to = Some(idx);
                                    }
                                }
                            }
                        });
                    });
            });

        if let Some(idx) = switch_to {
            self.switch_sheet(idx);
        }
    }

    fn render_status_bar(&self, ctx: &egui::Context, p: Palette) {
        egui::TopBottomPanel::bottom("status_bar")
            .frame(
                Frame::new()
                    .fill(p.bg_toolbar)
                    .inner_margin(Margin::symmetric(12, 4))
                    .stroke(Stroke::new(1.0_f32, p.border_subtle)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&self.status).size(11.5).color(p.text_muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("Zoom: {:.0}%", self.zoom * 100.0))
                                .size(11.5)
                                .color(p.text_dim),
                        );
                        if let Some((r, c)) = self.selected {
                            ui.separator();
                            ui.label(
                                RichText::new(format!("Cell: {}", cell_ref(r, c)))
                                    .size(11.5)
                                    .color(p.accent_text),
                            );
                        }
                        if let Some(sheet) = self.doc.as_ref().and_then(|d| d.active_sheet.as_ref())
                        {
                            ui.separator();
                            ui.label(
                                RichText::new(format!(
                                    "{} rows × {} cols",
                                    sheet.row_count(),
                                    sheet.col_count
                                ))
                                .size(11.5)
                                .color(p.text_muted),
                            );
                        }
                        if self.is_dirty() {
                            ui.separator();
                            ui.label(
                                RichText::new("• Unsaved changes (Ctrl+S)")
                                    .size(11.5)
                                    .color(p.accent_text),
                            );
                        }
                    });
                });
            });
    }

    fn render_grid(&mut self, ctx: &egui::Context, p: Palette) {
        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.bg_canvas))
            .show(ctx, |ui| {
                let Some(doc) = self.doc.as_ref() else {
                    self.render_empty_state(ui, p);
                    return;
                };
                let Some(sheet) = doc.active_sheet.as_ref() else {
                    self.render_empty_state(ui, p);
                    return;
                };
                if sheet.row_count() == 0 || sheet.col_count == 0 {
                    ui.centered_and_justified(|ui| {
                        ui.label(
                            RichText::new("This sheet is empty.")
                                .size(14.0)
                                .color(p.text_muted),
                        );
                    });
                    return;
                }

                // Adaptive sheet backdrop: if the workbook paints explicit light fills (white/pastel),
                // use a clean paper-light canvas for unstyled cells so there are no harsh dark stripes!
                let use_light_sheet_canvas = self.show_sheet_styles && sheet.styles.is_light_sheet();
                let sheet_bg = if use_light_sheet_canvas {
                    Color32::from_rgb(0xff, 0xff, 0xff)
                } else {
                    p.bg_canvas
                };
                let sheet_bg_alt = if use_light_sheet_canvas {
                    Color32::from_rgb(0xf2, 0xf5, 0xf3)
                } else {
                    p.bg_row_alt
                };
                let sheet_fg = if use_light_sheet_canvas {
                    Color32::from_rgb(0x1f, 0x23, 0x28)
                } else {
                    p.text
                };
                let sheet_border = if use_light_sheet_canvas {
                    Color32::from_rgb(0xd8, 0xde, 0xe4)
                } else {
                    p.border_subtle
                };

                let font_size = 12.5 * self.zoom;
                let row_height = 25.0 * self.zoom;
                let header_height = 25.0 * self.zoom;
                let col_count = sheet.col_count;
                let total_rows = sheet.row_count();
                let freeze_row0 = self.freeze_first_row && total_rows > 0;
                let body_start_row = if freeze_row0 { 1 } else { 0 };
                let body_rows = total_rows.saturating_sub(body_start_row);
                let row_num_width =
                    (total_rows.to_string().len().max(3) as f32 * 8.5 + 18.0) * self.zoom;

                let active_match = self.find_matches.get(self.find_active_idx).copied();
                let query_active = !self.find_query.trim().is_empty();
                let query_lower = self.find_query.trim().to_ascii_lowercase();
                let selected = self.selected;
                let editing_cell = self.editing_cell;
                let scroll_target = self
                    .scroll_to_row
                    .take()
                    .map(|r| r.saturating_sub(body_start_row));

                let mut new_selection: Option<(usize, usize)> = None;
                let mut start_edit: Option<(usize, usize)> = None;
                let mut commit_inline = false;
                let mut cancel_inline = false;

                // Track exact painted union rects for merged cells so their text renders in a clean
                // overlay pass AFTER all column backgrounds (zero clipping, zero overwrite!).
                let mut merge_rects: HashMap<(usize, usize), Rect> = HashMap::new();
                let mut merged_labels: Vec<MergedLabel> = Vec::new();
                let mut edit_buf = self.edit_buffer.clone();
                let mut focus_edit = self.edit_focus_next;

                ScrollArea::horizontal()
                    .id_salt("grid_hscroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        let mut table = TableBuilder::new(ui)
                            .striped(false)
                            .resizable(true)
                            .cell_layout(Layout::left_to_right(Align::Center))
                            .column(Column::exact(row_num_width).resizable(false));

                        for c in 0..col_count {
                            let w = sheet
                                .col_widths
                                .get(c)
                                .copied()
                                .unwrap_or(120.0 * self.zoom);
                            table = table.column(Column::initial(w).at_least(44.0).resizable(true));
                        }

                        if let Some(target_body_idx) = scroll_target {
                            table = table.scroll_to_row(target_body_idx, Some(Align::Center));
                        }

                        let header_height_total = if freeze_row0 {
                            header_height + row_height
                        } else {
                            header_height
                        };

                        table
                            .header(header_height_total, |mut header| {
                                header.col(|ui| {
                                    let rect = ui.max_rect();
                                    if freeze_row0 {
                                        let top = Rect::from_min_max(
                                            rect.min,
                                            egui::pos2(rect.max.x, rect.min.y + header_height),
                                        );
                                        let bot = Rect::from_min_max(
                                            egui::pos2(rect.min.x, rect.min.y + header_height),
                                            rect.max,
                                        );
                                        ui.painter().rect_filled(top, CornerRadius::ZERO, p.bg_header);
                                        ui.painter().rect_stroke(
                                            top,
                                            CornerRadius::ZERO,
                                            Stroke::new(0.5_f32, p.border_subtle),
                                            egui::StrokeKind::Inside,
                                        );
                                        let is_sel_row = selected.map(|s| s.0 == 0).unwrap_or(false);
                                        ui.painter().rect_filled(
                                            bot,
                                            CornerRadius::ZERO,
                                            if is_sel_row { p.accent_soft } else { p.bg_header },
                                        );
                                        ui.painter().rect_stroke(
                                            bot,
                                            CornerRadius::ZERO,
                                            Stroke::new(0.5_f32, p.border),
                                            egui::StrokeKind::Inside,
                                        );
                                        ui.painter().text(
                                            bot.center(),
                                            Align2::CENTER_CENTER,
                                            "1",
                                            FontId::monospace(11.0 * self.zoom),
                                            if is_sel_row { p.accent_text } else { p.text_dim },
                                        );
                                    } else {
                                        ui.painter().rect_filled(rect, CornerRadius::ZERO, p.bg_header);
                                        ui.painter().rect_stroke(
                                            rect,
                                            CornerRadius::ZERO,
                                            Stroke::new(0.5_f32, p.border_subtle),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                });

                                for c in 0..col_count {
                                    header.col(|ui| {
                                        let rect = ui.max_rect();
                                        let is_sel_col = selected.map(|s| s.1 == c).unwrap_or(false);
                                        let col_rect = if freeze_row0 {
                                            Rect::from_min_max(
                                                rect.min,
                                                egui::pos2(rect.max.x, rect.min.y + header_height),
                                            )
                                        } else {
                                            rect
                                        };
                                        ui.painter().rect_filled(
                                            col_rect,
                                            CornerRadius::ZERO,
                                            if is_sel_col { p.accent_soft } else { p.bg_header },
                                        );
                                        ui.painter().rect_stroke(
                                            col_rect,
                                            CornerRadius::ZERO,
                                            Stroke::new(0.5_f32, p.border_subtle),
                                            egui::StrokeKind::Inside,
                                        );
                                        ui.painter().text(
                                            col_rect.center(),
                                            Align2::CENTER_CENTER,
                                            col_to_letters(c),
                                            FontId::proportional(11.5 * self.zoom),
                                            if is_sel_col { p.accent_text } else { p.text_muted },
                                        );

                                        if freeze_row0 {
                                            let r0_rect = Rect::from_min_max(
                                                egui::pos2(rect.min.x, rect.min.y + header_height),
                                                rect.max,
                                            );
                                            let merge = sheet.styles.merge_at(0, c);
                                            let is_sel = selected == Some((0, c))
                                                || merge
                                                    .map(|m| {
                                                        selected
                                                            .map(|(sr, sc)| m.contains(sr, sc))
                                                            .unwrap_or(false)
                                                    })
                                                    .unwrap_or(false);
                                            let cell_style = if self.show_sheet_styles {
                                                sheet.styles.style_at(0, c)
                                            } else {
                                                None
                                            };
                                            let (base_bg, fg, is_bold) = resolve_cell_colors(
                                                cell_style,
                                                if use_light_sheet_canvas {
                                                    sheet_bg
                                                } else {
                                                    p.bg_toolbar
                                                },
                                                if use_light_sheet_canvas {
                                                    sheet_fg
                                                } else {
                                                    p.accent_text
                                                },
                                            );
                                            let bg = if is_sel
                                                && cell_style.and_then(|s| s.fill).is_none()
                                            {
                                                p.bg_cell_selected
                                            } else {
                                                base_bg
                                            };

                                            ui.painter().rect_filled(r0_rect, CornerRadius::ZERO, bg);
                                            let border_stroke = if is_sel {
                                                Stroke::new(1.5_f32, p.accent)
                                            } else {
                                                Stroke::new(0.5_f32, sheet_border)
                                            };
                                            paint_merge_borders(
                                                ui.painter(),
                                                r0_rect,
                                                border_stroke,
                                                merge,
                                                0,
                                                c,
                                            );

                                            if editing_cell == Some((0, c)) {
                                                let resp = ui.put(
                                                    r0_rect.shrink2(Vec2::new(2.0, 1.0)),
                                                    TextEdit::singleline(&mut edit_buf)
                                                        .font(FontId::proportional(font_size)),
                                                );
                                                if focus_edit {
                                                    resp.request_focus();
                                                    focus_edit = false;
                                                }
                                                if resp.lost_focus() {
                                                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                                                        cancel_inline = true;
                                                    } else {
                                                        commit_inline = true;
                                                    }
                                                }
                                            } else if let Some(m) = merge {
                                                let key = (m.r_start, m.c_start);
                                                merge_rects
                                                    .entry(key)
                                                    .and_modify(|u| *u = u.union(r0_rect))
                                                    .or_insert(r0_rect);
                                                if m.r_start == 0 && m.c_start == c {
                                                    if let Some(cd) = sheet.cell(0, c) {
                                                        if !cd.display.is_empty() {
                                                            merged_labels.push(MergedLabel {
                                                                rect: Rect::NOTHING,
                                                                text: cd.display.clone(),
                                                                color: fg,
                                                                font_size: font_size
                                                                    + if is_bold { 1.0 } else { 0.0 },
                                                                bold: is_bold,
                                                            });
                                                            // Store anchor coords temporarily inside rect.min via separate lookup below
                                                            let last_idx = merged_labels.len() - 1;
                                                            merged_labels[last_idx].rect = Rect::from_min_size(
                                                                egui::pos2(key.0 as f32, key.1 as f32),
                                                                Vec2::ZERO,
                                                            );
                                                        }
                                                    }
                                                }
                                            } else if let Some(cd) = sheet.cell(0, c) {
                                                if !cd.display.is_empty() {
                                                    let padded = r0_rect.shrink2(Vec2::new(7.0, 2.0));
                                                    let clipped = ui.painter().with_clip_rect(padded);
                                                    clipped.text(
                                                        padded.left_center(),
                                                        Align2::LEFT_CENTER,
                                                        &cd.display,
                                                        FontId::proportional(font_size),
                                                        fg,
                                                    );
                                                    if is_bold {
                                                        clipped.text(
                                                            padded.left_center()
                                                                + Vec2::new(0.45, 0.0),
                                                            Align2::LEFT_CENTER,
                                                            &cd.display,
                                                            FontId::proportional(font_size),
                                                            fg,
                                                        );
                                                    }
                                                }
                                            }

                                            let resp = ui.interact(
                                                r0_rect,
                                                ui.id().with(("frozen_cell", 0usize, c)),
                                                Sense::click(),
                                            );
                                            if resp.double_clicked() {
                                                let target = merge
                                                    .map(|m| (m.r_start, m.c_start))
                                                    .unwrap_or((0, c));
                                                start_edit = Some(target);
                                            } else if resp.clicked() {
                                                let target = merge
                                                    .map(|m| (m.r_start, m.c_start))
                                                    .unwrap_or((0, c));
                                                new_selection = Some(target);
                                            }
                                        }
                                    });
                                }
                            })
                            .body(|body| {
                                body.rows(row_height, body_rows, |mut row| {
                                    let body_idx = row.index();
                                    let r_idx = body_idx + body_start_row;
                                    let is_alt = r_idx % 2 == 1;
                                    let is_sel_row =
                                        selected.map(|s| s.0 == r_idx).unwrap_or(false);

                                    row.col(|ui| {
                                        let rect = ui.max_rect();
                                        ui.painter().rect_filled(
                                            rect,
                                            CornerRadius::ZERO,
                                            if is_sel_row { p.accent_soft } else { p.bg_header },
                                        );
                                        ui.painter().rect_stroke(
                                            rect,
                                            CornerRadius::ZERO,
                                            Stroke::new(0.5_f32, p.border_subtle),
                                            egui::StrokeKind::Inside,
                                        );
                                        ui.painter().text(
                                            rect.center(),
                                            Align2::CENTER_CENTER,
                                            (r_idx + 1).to_string(),
                                            FontId::monospace(11.0 * self.zoom),
                                            if is_sel_row { p.accent_text } else { p.text_dim },
                                        );
                                    });

                                    for c_idx in 0..col_count {
                                        row.col(|ui| {
                                            let rect = ui.max_rect();
                                            let cell = sheet.cell(r_idx, c_idx);
                                            let merge = sheet.styles.merge_at(r_idx, c_idx);
                                            let is_sel = selected == Some((r_idx, c_idx))
                                                || merge
                                                    .map(|m| {
                                                        selected
                                                            .map(|(sr, sc)| m.contains(sr, sc))
                                                            .unwrap_or(false)
                                                    })
                                                    .unwrap_or(false);
                                            let is_active_match =
                                                active_match == Some((r_idx, c_idx));
                                            let is_match = query_active
                                                && cell
                                                    .map(|cd| {
                                                        cd.display
                                                            .to_ascii_lowercase()
                                                            .contains(&query_lower)
                                                    })
                                                    .unwrap_or(false);

                                            let cell_style = if self.show_sheet_styles {
                                                sheet.styles.style_at(r_idx, c_idx)
                                            } else {
                                                None
                                            };

                                            let default_bg = if is_alt { sheet_bg_alt } else { sheet_bg };
                                            let default_fg = match cell.map(|cd| cd.kind) {
                                                Some(CellKind::Number) => {
                                                    if use_light_sheet_canvas {
                                                        sheet_fg
                                                    } else {
                                                        p.number
                                                    }
                                                }
                                                Some(CellKind::Bool) => {
                                                    if cell.map(|cd| cd.display.as_str())
                                                        == Some("TRUE")
                                                    {
                                                        p.bool_true
                                                    } else {
                                                        p.bool_false
                                                    }
                                                }
                                                Some(CellKind::Error) => p.error,
                                                _ => sheet_fg,
                                            };
                                            let (styled_bg, styled_fg, is_bold) =
                                                resolve_cell_colors(
                                                    cell_style,
                                                    default_bg,
                                                    default_fg,
                                                );

                                            let bg = if is_active_match {
                                                p.bg_match_active
                                            } else if is_match {
                                                p.bg_match
                                            } else if is_sel
                                                && cell_style.and_then(|s| s.fill).is_none()
                                            {
                                                p.bg_cell_selected
                                            } else {
                                                styled_bg
                                            };

                                            ui.painter().rect_filled(rect, CornerRadius::ZERO, bg);
                                            let border_stroke = if is_sel {
                                                Stroke::new(1.5_f32, p.accent)
                                            } else {
                                                Stroke::new(0.5_f32, sheet_border)
                                            };
                                            paint_merge_borders(
                                                ui.painter(),
                                                rect,
                                                border_stroke,
                                                merge,
                                                r_idx,
                                                c_idx,
                                            );

                                            if editing_cell == Some((r_idx, c_idx)) {
                                                let resp = ui.put(
                                                    rect.shrink2(Vec2::new(2.0, 1.0)),
                                                    TextEdit::singleline(&mut edit_buf)
                                                        .font(FontId::proportional(font_size)),
                                                );
                                                if focus_edit {
                                                    resp.request_focus();
                                                    focus_edit = false;
                                                }
                                                if resp.lost_focus() {
                                                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                                                        cancel_inline = true;
                                                    } else {
                                                        commit_inline = true;
                                                    }
                                                }
                                            } else if let Some(m) = merge {
                                                let key = (m.r_start, m.c_start);
                                                merge_rects
                                                    .entry(key)
                                                    .and_modify(|u| *u = u.union(rect))
                                                    .or_insert(rect);
                                                if m.r_start == r_idx && m.c_start == c_idx {
                                                    if let Some(cd) = cell {
                                                        if !cd.display.is_empty() {
                                                            merged_labels.push(MergedLabel {
                                                                rect: Rect::from_min_size(
                                                                    egui::pos2(
                                                                        key.0 as f32,
                                                                        key.1 as f32,
                                                                    ),
                                                                    Vec2::ZERO,
                                                                ),
                                                                text: cd.display.clone(),
                                                                color: styled_fg,
                                                                font_size,
                                                                bold: is_bold,
                                                            });
                                                        }
                                                    }
                                                }
                                            } else if let Some(cd) = cell {
                                                if !cd.display.is_empty() {
                                                    let padded =
                                                        rect.shrink2(Vec2::new(7.0, 2.0));
                                                    let (pos, align) = match cd.kind {
                                                        CellKind::Number => (
                                                            padded.right_center(),
                                                            Align2::RIGHT_CENTER,
                                                        ),
                                                        _ => (
                                                            padded.left_center(),
                                                            Align2::LEFT_CENTER,
                                                        ),
                                                    };
                                                    let clipped =
                                                        ui.painter().with_clip_rect(padded);
                                                    clipped.text(
                                                        pos,
                                                        align,
                                                        &cd.display,
                                                        FontId::proportional(font_size),
                                                        styled_fg,
                                                    );
                                                    if is_bold {
                                                        clipped.text(
                                                            pos + Vec2::new(0.45, 0.0),
                                                            align,
                                                            &cd.display,
                                                            FontId::proportional(font_size),
                                                            styled_fg,
                                                        );
                                                    }
                                                }
                                            }

                                            let resp = ui.interact(
                                                rect,
                                                ui.id().with(("cell", r_idx, c_idx)),
                                                Sense::click(),
                                            );
                                            if resp.double_clicked() {
                                                let target = merge
                                                    .map(|m| (m.r_start, m.c_start))
                                                    .unwrap_or((r_idx, c_idx));
                                                start_edit = Some(target);
                                            } else if resp.clicked() {
                                                let target = merge
                                                    .map(|m| (m.r_start, m.c_start))
                                                    .unwrap_or((r_idx, c_idx));
                                                new_selection = Some(target);
                                            }
                                        });
                                    }
                                });
                            });

                        // Overlay pass: render merged-cell text AFTER all cell backgrounds are painted
                        // so adjacent columns never cover merged titles like "Capture the Flag (Cybertrack)"!
                        let overlay_painter = ui.ctx().layer_painter(egui::LayerId::new(
                            egui::Order::Middle,
                            egui::Id::new("merged_text_overlay"),
                        ));
                        let viewport_clip = ui.clip_rect();
                        for label in &merged_labels {
                            let key = (label.rect.min.x as usize, label.rect.min.y as usize);
                            if let Some(&union_rect) = merge_rects.get(&key) {
                                let clip = union_rect.intersect(viewport_clip);
                                if clip.is_positive() {
                                    let p_clip = overlay_painter.with_clip_rect(clip);
                                    let font = FontId::proportional(label.font_size);
                                    p_clip.text(
                                        union_rect.center(),
                                        Align2::CENTER_CENTER,
                                        &label.text,
                                        font.clone(),
                                        label.color,
                                    );
                                    if label.bold {
                                        p_clip.text(
                                            union_rect.center() + Vec2::new(0.5, 0.0),
                                            Align2::CENTER_CENTER,
                                            &label.text,
                                            font,
                                            label.color,
                                        );
                                    }
                                }
                            }
                        }
                    });

                self.edit_buffer = edit_buf;
                self.edit_focus_next = focus_edit;

                if cancel_inline {
                    self.cancel_edit();
                } else if commit_inline {
                    self.commit_edit();
                }
                if let Some((r, c)) = start_edit {
                    self.begin_edit(r, c);
                } else if let Some(pos) = new_selection {
                    if self.editing_cell.is_some() && self.editing_cell != Some(pos) {
                        self.commit_edit();
                    }
                    self.selected = Some(pos);
                    self.sync_formula_buffer();
                }
            });
    }

    fn render_empty_state(&mut self, ui: &mut egui::Ui, p: Palette) {
        ui.centered_and_justified(|ui| {
            Frame::new()
                .fill(p.bg_panel)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(36, 32))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        let (logo_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(88.0), Sense::hover());
                        paint_logo(ui.painter(), logo_rect);
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("Rxlsx Viewer")
                                .size(22.0)
                                .strong()
                                .color(p.accent_text),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Drop an .xlsx, .xls, .xlsb, or .ods file here")
                                .size(13.5)
                                .color(p.text_muted),
                        );
                        ui.add_space(16.0);
                        if ui.button("Open Spreadsheet (Ctrl+O)").clicked() {
                            self.open_file_dialog();
                        }
                    });
                });
        });
    }
}

impl eframe::App for RxlsxApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let p = self.palette();
        if !self.applied_theme_once {
            p.apply(ctx, self.dark_mode);
            self.applied_theme_once = true;
        }

        self.handle_dropped_files(ctx);
        self.handle_shortcuts(ctx);

        self.render_toolbar(ctx, p);
        self.render_formula_bar(ctx, p);
        self.render_find_or_jump_bar(ctx, p);
        self.render_status_bar(ctx, p);
        self.render_sheet_tabs(ctx, p);
        self.render_sidebar(ctx, p);
        self.render_grid(ctx, p);
    }
}

fn resolve_cell_colors(
    style: Option<CellStyle>,
    default_bg: Color32,
    default_fg: Color32,
) -> (Color32, Color32, bool) {
    let Some(s) = style else {
        return (default_bg, default_fg, false);
    };
    let bg = match s.fill {
        Some([r, g, b]) => Color32::from_rgb(r, g, b),
        None => default_bg,
    };
    let bg_lum = relative_luminance([bg.r(), bg.g(), bg.b()]);
    let fg = match s.font_color {
        Some(fc) => {
            let fg_lum = relative_luminance(fc);
            let (l1, l2) = if bg_lum > fg_lum {
                (bg_lum, fg_lum)
            } else {
                (fg_lum, bg_lum)
            };
            let contrast = (l1 + 0.05) / (l2 + 0.05);
            if contrast >= 2.6 {
                Color32::from_rgb(fc[0], fc[1], fc[2])
            } else if bg_lum > 0.45 {
                Color32::from_rgb(0x16, 0x1b, 0x22)
            } else {
                Color32::from_rgb(0xf0, 0xf4, 0xf8)
            }
        }
        None if s.fill.is_some() => {
            if bg_lum > 0.45 {
                Color32::from_rgb(0x16, 0x1b, 0x22)
            } else {
                Color32::from_rgb(0xf0, 0xf4, 0xf8)
            }
        }
        None => default_fg,
    };
    (bg, fg, s.bold)
}

fn paint_merge_borders(
    painter: &egui::Painter,
    rect: Rect,
    stroke: Stroke,
    merge: Option<&MergeRegion>,
    row: usize,
    col: usize,
) {
    let Some(m) = merge else {
        painter.rect_stroke(rect, CornerRadius::ZERO, stroke, egui::StrokeKind::Inside);
        return;
    };
    if row == m.r_start {
        painter.line_segment([rect.left_top(), rect.right_top()], stroke);
    }
    if row == m.r_end {
        painter.line_segment([rect.left_bottom(), rect.right_bottom()], stroke);
    }
    if col == m.c_start {
        painter.line_segment([rect.left_top(), rect.left_bottom()], stroke);
    }
    if col == m.c_end {
        painter.line_segment([rect.right_top(), rect.right_bottom()], stroke);
    }
}
