use std::collections::HashMap;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};

use calamine::{open_workbook_auto, Data, Reader, Sheets};

use crate::styles::{load_sheet_styles, SheetStyles};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CellKind {
    Empty,
    Text,
    Number,
    Bool,
    Date,
    Error,
}

#[derive(Clone, Debug)]
pub struct CellData {
    pub display: String,
    pub kind: CellKind,
}

impl CellData {
    fn empty() -> Self {
        Self {
            display: String::new(),
            kind: CellKind::Empty,
        }
    }

    fn from_calamine(data: &Data) -> Self {
        match data {
            Data::Empty => Self::empty(),
            Data::String(s) => Self {
                display: s.clone(),
                kind: CellKind::Text,
            },
            Data::Int(i) => Self {
                display: i.to_string(),
                kind: CellKind::Number,
            },
            Data::Float(f) => {
                let display = if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 {
                    format!("{:.0}", f)
                } else {
                    // Trim trailing zeros while keeping precision readable.
                    let s = format!("{:.6}", f);
                    s.trim_end_matches('0').trim_end_matches('.').to_string()
                };
                Self {
                    display,
                    kind: CellKind::Number,
                }
            }
            Data::Bool(b) => Self {
                display: if *b {
                    "TRUE".to_string()
                } else {
                    "FALSE".to_string()
                },
                kind: CellKind::Bool,
            },
            Data::DateTime(dt) => Self {
                display: format_excel_datetime(dt.as_f64()),
                kind: CellKind::Date,
            },
            Data::DateTimeIso(s) | Data::DurationIso(s) => Self {
                display: s.clone(),
                kind: CellKind::Date,
            },
            Data::Error(e) => Self {
                display: format!("#{:?}", e),
                kind: CellKind::Error,
            },
        }
    }
}

/// Format an Excel serial date/datetime (1900 epoch) without pulling in `chrono`.
fn format_excel_datetime(serial: f64) -> String {
    if !serial.is_finite() || serial < 0.0 {
        return serial.to_string();
    }
    let days = serial.floor() as i64;
    let frac = serial - (days as f64);

    // Excel's 1900 leap-year bug: day 60 is the nonexistent 1900-02-29.
    let adjusted_days = if days >= 60 { days - 1 } else { days };
    // Days since 1970-01-01 (Excel day 25568 after adjustment).
    let unix_days = adjusted_days - 25568;
    let (y, m, d) = civil_from_days(unix_days);

    if frac > 1e-6 {
        let total_secs = (frac * 86400.0).round() as i64;
        let hh = (total_secs / 3600) % 24;
        let mm = (total_secs % 3600) / 60;
        let ss = total_secs % 60;
        if ss > 0 {
            format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}")
        } else {
            format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}")
        }
    } else {
        format!("{y:04}-{m:02}-{d:02}")
    }
}

/// Howard Hinnant's algorithm to convert days since 1970-01-01 to (year, month, day).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

#[derive(Clone, Debug)]
pub struct SheetView {
    pub name: String,
    pub rows: Vec<Vec<CellData>>,
    pub formulas: HashMap<(usize, usize), String>,
    pub styles: SheetStyles,
    pub col_count: usize,
    pub col_widths: Vec<f32>,
}

impl SheetView {
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn cell(&self, row: usize, col: usize) -> Option<&CellData> {
        self.rows.get(row).and_then(|r| r.get(col))
    }

    pub fn formula(&self, row: usize, col: usize) -> Option<&str> {
        self.formulas.get(&(row, col)).map(String::as_str)
    }

    pub fn compute_auto_widths(&mut self, zoom: f32) {
        let mut widths = vec![68.0_f32; self.col_count];
        let sample_rows = self.rows.len().min(1000);
        for (r, row) in self.rows.iter().take(sample_rows).enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if c >= widths.len() {
                    break;
                }
                // Skip horizontally merged cells so a wide title banner doesn't bloat column A.
                if let Some(m) = self.styles.merge_at(r, c) {
                    if m.c_end > m.c_start {
                        continue;
                    }
                }
                let char_len = cell.display.chars().count();
                let is_bold = self
                    .styles
                    .style_at(r, c)
                    .map(|s| s.bold)
                    .unwrap_or(false);
                let per_char = if is_bold { 8.4 } else { 7.8 };
                let est = (char_len as f32 * per_char + 24.0) * zoom;
                if est > widths[c] {
                    widths[c] = est;
                }
            }
        }
        // Generous cap so descriptive headers fit without premature clipping.
        for w in &mut widths {
            *w = w.clamp(68.0 * zoom, 480.0 * zoom);
        }
        self.col_widths = widths;
    }

    pub fn set_cell_value(&mut self, row: usize, col: usize, value: String) {
        while self.rows.len() <= row {
            self.rows.push(vec![CellData::empty(); self.col_count]);
        }
        if col >= self.col_count {
            let new_cols = col + 1;
            for r in &mut self.rows {
                r.resize_with(new_cols, CellData::empty);
            }
            self.col_widths.resize(new_cols, 120.0);
            self.col_count = new_cols;
        }
        let kind = if value.is_empty() {
            CellKind::Empty
        } else if value.parse::<f64>().map(|v| v.is_finite()).unwrap_or(false) {
            CellKind::Number
        } else if value.eq_ignore_ascii_case("TRUE") || value.eq_ignore_ascii_case("FALSE") {
            CellKind::Bool
        } else {
            CellKind::Text
        };
        self.rows[row][col] = CellData {
            display: value,
            kind,
        };
        // Clear stale cached formula display on edited cell.
        self.formulas.remove(&(row, col));
    }

    pub fn export_csv(&self, path: &Path) -> Result<(), String> {
        let mut wtr = csv::Writer::from_path(path).map_err(|e| format!("Failed to create CSV: {e}"))?;
        for row in &self.rows {
            let record: Vec<&str> = (0..self.col_count)
                .map(|c| row.get(c).map(|cell| cell.display.as_str()).unwrap_or(""))
                .collect();
            wtr.write_record(&record)
                .map_err(|e| format!("CSV write error: {e}"))?;
        }
        wtr.flush().map_err(|e| format!("CSV flush error: {e}"))?;
        Ok(())
    }
}

pub struct WorkbookDoc {
    pub path: PathBuf,
    pub file_name: String,
    pub file_size_bytes: u64,
    pub sheet_names: Vec<String>,
    pub active_sheet: Option<SheetView>,
    workbook: Sheets<BufReader<File>>,
}

impl WorkbookDoc {
    pub fn open(path: PathBuf) -> Result<Self, String> {
        let file_size_bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("workbook")
            .to_string();

        let workbook = open_workbook_auto(&path)
            .map_err(|e| format!("Could not open '{}': {e}", path.display()))?;
        let sheet_names = workbook.sheet_names().to_vec();

        let mut doc = Self {
            path,
            file_name,
            file_size_bytes,
            sheet_names,
            active_sheet: None,
            workbook,
        };

        if !doc.sheet_names.is_empty() {
            doc.load_sheet(0, 1.0)?;
        }
        Ok(doc)
    }

    pub fn load_sheet(&mut self, index: usize, zoom: f32) -> Result<(), String> {
        let name = self
            .sheet_names
            .get(index)
            .cloned()
            .ok_or_else(|| "Sheet index out of bounds".to_string())?;

        let range = self
            .workbook
            .worksheet_range(&name)
            .map_err(|e| format!("Failed to read sheet '{name}': {e}"))?;

        let col_count = range.width();
        let mut rows = Vec::with_capacity(range.height());
        for r in range.rows() {
            let mut out = Vec::with_capacity(col_count);
            for cell in r {
                out.push(CellData::from_calamine(cell));
            }
            while out.len() < col_count {
                out.push(CellData::empty());
            }
            rows.push(out);
        }

        // Load formulas if the format supports them (errors ignored gracefully).
        let mut formulas = HashMap::new();
        if let Ok(frange) = self.workbook.worksheet_formula(&name) {
            for (r_idx, r) in frange.rows().enumerate() {
                for (c_idx, f) in r.iter().enumerate() {
                    if !f.is_empty() {
                        formulas.insert((r_idx, c_idx), format!("={f}"));
                    }
                }
            }
        }

        let styles = load_sheet_styles(&self.path, &name);

        let mut view = SheetView {
            name,
            rows,
            formulas,
            styles,
            col_count,
            col_widths: vec![120.0 * zoom; col_count],
        };
        view.compute_auto_widths(zoom);
        self.active_sheet = Some(view);
        Ok(())
    }
}

/// Convert 0-based column index into Excel column letters (0 -> A, 25 -> Z, 26 -> AA).
pub fn col_to_letters(mut col: usize) -> String {
    let mut chars = Vec::new();
    loop {
        let rem = col % 26;
        chars.push((b'A' + rem as u8) as char);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    chars.into_iter().rev().collect()
}

pub fn cell_ref(row: usize, col: usize) -> String {
    format!("{}{}", col_to_letters(col), row + 1)
}

/// Parse user input like "D42", "c12", or "250" into (0-based row, optional 0-based col).
pub fn parse_jump_target(input: &str) -> Option<(usize, Option<usize>)> {
    let trimmed = input.trim().to_ascii_uppercase();
    if trimmed.is_empty() {
        return None;
    }
    let split = trimmed
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(trimmed.len());
    let (letters, digits) = trimmed.split_at(split);
    let row_1based: usize = digits.parse().ok()?;
    if row_1based == 0 {
        return None;
    }
    let col = if letters.is_empty() {
        None
    } else if letters.chars().all(|c| c.is_ascii_uppercase()) {
        let mut idx = 0usize;
        for b in letters.bytes() {
            idx = idx * 26 + (b - b'A' + 1) as usize;
        }
        Some(idx - 1)
    } else {
        return None;
    };
    Some((row_1based - 1, col))
}

pub fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    let b = bytes as f64;
    if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn recent_file_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".config/rxlsx-viewer/recent.txt"))
}

pub fn load_recent_files() -> Vec<PathBuf> {
    let Some(p) = recent_file_path() else {
        return Vec::new();
    };
    let Ok(content) = fs::read_to_string(p) else {
        return Vec::new();
    };
    content
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.exists())
        .take(5)
        .collect()
}

pub fn push_recent_file(recent: &mut Vec<PathBuf>, path: &Path) {
    recent.retain(|p| p != path);
    recent.insert(0, path.to_path_buf());
    recent.truncate(5);
    if let Some(store) = recent_file_path() {
        if let Some(parent) = store.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let data = recent
            .iter()
            .filter_map(|p| p.to_str())
            .collect::<Vec<_>>()
            .join("\n");
        let _ = fs::write(store, data);
    }
}
