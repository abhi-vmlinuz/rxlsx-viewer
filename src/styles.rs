use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader as XmlReader;
use zip::ZipArchive;

#[derive(Clone, Copy, Debug, Default)]
pub struct CellStyle {
    pub fill: Option<[u8; 3]>,
    pub font_color: Option<[u8; 3]>,
    pub bold: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct MergeRegion {
    pub r_start: usize,
    pub c_start: usize,
    pub r_end: usize,
    pub c_end: usize,
}

impl MergeRegion {
    pub fn contains(&self, r: usize, c: usize) -> bool {
        r >= self.r_start && r <= self.r_end && c >= self.c_start && c <= self.c_end
    }
}

#[derive(Clone, Debug, Default)]
pub struct SheetStyles {
    pub cells: HashMap<(usize, usize), CellStyle>,
    pub merges: Vec<MergeRegion>,
    /// Quick lookup: (row, col) -> index into `merges`
    merge_map: HashMap<(usize, usize), usize>,
}

impl SheetStyles {
    pub fn merge_at(&self, row: usize, col: usize) -> Option<&MergeRegion> {
        self.merge_map.get(&(row, col)).map(|&idx| &self.merges[idx])
    }

    pub fn style_at(&self, row: usize, col: usize) -> Option<CellStyle> {
        if let Some(m) = self.merge_at(row, col) {
            if let Some(s) = self.cells.get(&(m.r_start, m.c_start)) {
                return Some(*s);
            }
        }
        self.cells.get(&(row, col)).copied()
    }

    /// Returns true if a significant portion of styled cells use light fills (e.g. white/pastel),
    /// meaning unstyled neighbor cells should render on a light sheet canvas instead of dark slate.
    pub fn is_light_sheet(&self) -> bool {
        let mut light = 0usize;
        let mut dark = 0usize;
        for style in self.cells.values() {
            if let Some(rgb) = style.fill {
                if relative_luminance(rgb) > 0.60 {
                    light += 1;
                } else {
                    dark += 1;
                }
            }
        }
        light >= 4 && light >= dark
    }
}

/// Relative luminance (0.0 = black, 1.0 = white) for contrast fallback.
pub fn relative_luminance(rgb: [u8; 3]) -> f32 {
    let ch = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(rgb[0]) + 0.7152 * ch(rgb[1]) + 0.0722 * ch(rgb[2])
}

/// Load cell fills, font colors, bold flags, and merged regions for a named sheet inside an `.xlsx`/`.xlsm` file.
/// Returns default empty styles gracefully for non-OOXML formats or on parse errors.
pub fn load_sheet_styles(path: &Path, sheet_name: &str) -> SheetStyles {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext != "xlsx" && ext != "xlsm" {
        return SheetStyles::default();
    }

    let Ok(file) = File::open(path) else {
        return SheetStyles::default();
    };
    let Ok(mut zip) = ZipArchive::new(file) else {
        return SheetStyles::default();
    };

    let theme = read_zip_string(&mut zip, "xl/theme/theme1.xml")
        .map(|xml| parse_theme_colors(&xml))
        .unwrap_or_else(default_theme_colors);

    let xfs = read_zip_string(&mut zip, "xl/styles.xml")
        .map(|xml| parse_styles(&xml, &theme))
        .unwrap_or_default();

    let Some(sheet_xml_path) = resolve_sheet_path(&mut zip, sheet_name) else {
        return SheetStyles::default();
    };
    let Some(sheet_xml) = read_zip_string(&mut zip, &sheet_xml_path) else {
        return SheetStyles::default();
    };

    parse_sheet_xml(&sheet_xml, &xfs)
}

pub fn resolve_sheet_path_for_file(path: &Path, sheet_name: &str) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut zip = ZipArchive::new(file).ok()?;
    resolve_sheet_path(&mut zip, sheet_name)
}

fn read_zip_string(zip: &mut ZipArchive<File>, name: &str) -> Option<String> {
    let mut entry = zip.by_name(name).ok()?;
    let mut out = String::new();
    entry.read_to_string(&mut out).ok()?;
    Some(out)
}

fn resolve_sheet_path(zip: &mut ZipArchive<File>, sheet_name: &str) -> Option<String> {
    let wb_xml = read_zip_string(zip, "xl/workbook.xml")?;
    let rels_xml = read_zip_string(zip, "xl/_rels/workbook.xml.rels")?;

    // Find r:id for matching sheet name in workbook.xml
    let mut target_rid: Option<String> = None;
    let mut reader = XmlReader::from_str(&wb_xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                if local_name(e.name().as_ref()) == b"sheet" {
                    let name_attr = get_attr(e, b"name");
                    if name_attr.as_deref() == Some(sheet_name) {
                        target_rid = get_attr(e, b"r:id").or_else(|| get_attr_local(e, b"id"));
                        break;
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    let rid = target_rid?;

    // Map rId -> Target in workbook.xml.rels
    let mut reader = XmlReader::from_str(&rels_xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                if local_name(e.name().as_ref()) == b"Relationship" {
                    if get_attr(e, b"Id").as_deref() == Some(&rid) {
                        let target = get_attr(e, b"Target")?;
                        let cleaned = target.trim_start_matches('/');
                        return if cleaned.starts_with("xl/") {
                            Some(cleaned.to_string())
                        } else {
                            Some(format!("xl/{cleaned}"))
                        };
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    None
}

/// Default Office theme colors in OOXML slot order:
/// 0=lt1, 1=dk1, 2=lt2, 3=dk2, 4..9=accent1..accent6, 10=hlink, 11=folHlink
fn default_theme_colors() -> [[u8; 3]; 12] {
    [
        [0xFF, 0xFF, 0xFF], // lt1
        [0x00, 0x00, 0x00], // dk1
        [0xEE, 0xEC, 0xE1], // lt2
        [0x1F, 0x49, 0x7D], // dk2
        [0x4F, 0x81, 0xBD], // accent1
        [0xC0, 0x50, 0x4D], // accent2
        [0x9B, 0xBB, 0x59], // accent3
        [0x80, 0x64, 0xA2], // accent4
        [0x4B, 0xAC, 0xC6], // accent5
        [0xF7, 0x96, 0x46], // accent6
        [0x00, 0x00, 0xFF], // hlink
        [0x80, 0x00, 0x80], // folHlink
    ]
}

fn parse_theme_colors(xml: &str) -> [[u8; 3]; 12] {
    let mut colors = default_theme_colors();
    let mut reader = XmlReader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut in_clr_scheme = false;
    let mut current_slot: Option<usize> = None;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let name = e.name();
                let ln = local_name(name.as_ref());
                if ln == b"clrScheme" {
                    in_clr_scheme = true;
                } else if in_clr_scheme {
                    if let Some(slot) = theme_slot_index(ln) {
                        current_slot = Some(slot);
                    } else if let Some(slot) = current_slot {
                        if let Some(rgb) = parse_theme_color_child(e) {
                            colors[slot] = rgb;
                        }
                    }
                }
            }
            Ok(Event::Empty(ref e)) => {
                if in_clr_scheme {
                    if let Some(slot) = current_slot {
                        if let Some(rgb) = parse_theme_color_child(e) {
                            colors[slot] = rgb;
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let name = e.name();
                let ln = local_name(name.as_ref());
                if ln == b"clrScheme" {
                    break;
                } else if theme_slot_index(ln).is_some() {
                    current_slot = None;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    colors
}

fn theme_slot_index(name: &[u8]) -> Option<usize> {
    match name {
        b"lt1" => Some(0),
        b"dk1" => Some(1),
        b"lt2" => Some(2),
        b"dk2" => Some(3),
        b"accent1" => Some(4),
        b"accent2" => Some(5),
        b"accent3" => Some(6),
        b"accent4" => Some(7),
        b"accent5" => Some(8),
        b"accent6" => Some(9),
        b"hlink" => Some(10),
        b"folHlink" => Some(11),
        _ => None,
    }
}

fn parse_theme_color_child(e: &BytesStart<'_>) -> Option<[u8; 3]> {
    let name = e.name();
    let ln = local_name(name.as_ref());
    if ln == b"srgbClr" {
        let val = get_attr(e, b"val")?;
        parse_hex_rgb(&val)
    } else if ln == b"sysClr" {
        let val = get_attr(e, b"lastClr").or_else(|| get_attr(e, b"val"))?;
        parse_hex_rgb(&val)
    } else {
        None
    }
}

#[derive(Clone, Copy, Default)]
struct FontSpec {
    color: Option<[u8; 3]>,
    bold: bool,
}

fn parse_styles(xml: &str, theme: &[[u8; 3]; 12]) -> Vec<CellStyle> {
    let mut fonts: Vec<FontSpec> = Vec::new();
    let mut fills: Vec<Option<[u8; 3]>> = Vec::new();
    let mut xfs: Vec<CellStyle> = Vec::new();

    let mut reader = XmlReader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();

    let mut in_fonts = false;
    let mut in_font = false;
    let mut cur_font = FontSpec::default();

    let mut in_fills = false;
    let mut in_fill = false;
    let mut cur_fill: Option<[u8; 3]> = None;
    let mut cur_pattern_is_solid = false;

    let mut in_cell_xfs = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let name = e.name();
                let ln = local_name(name.as_ref());
                match ln {
                    b"fonts" => in_fonts = true,
                    b"font" if in_fonts => {
                        in_font = true;
                        cur_font = FontSpec::default();
                    }
                    b"b" if in_font => {
                        cur_font.bold = parse_bool_attr(get_attr(e, b"val").as_deref());
                    }
                    b"color" if in_font => {
                        cur_font.color = parse_color_elem(e, theme);
                    }
                    b"fills" => in_fills = true,
                    b"fill" if in_fills => {
                        in_fill = true;
                        cur_fill = None;
                        cur_pattern_is_solid = false;
                    }
                    b"patternFill" if in_fill => {
                        let ptype = get_attr(e, b"patternType").unwrap_or_default();
                        cur_pattern_is_solid = ptype == "solid";
                    }
                    b"fgColor" if in_fill && cur_pattern_is_solid => {
                        cur_fill = parse_color_elem(e, theme);
                    }
                    b"bgColor" if in_fill && cur_pattern_is_solid && cur_fill.is_none() => {
                        cur_fill = parse_color_elem(e, theme);
                    }
                    b"cellXfs" => in_cell_xfs = true,
                    b"xf" if in_cell_xfs => {
                        let fill_id: usize = get_attr(e, b"fillId")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0);
                        let font_id: usize = get_attr(e, b"fontId")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0);
                        let apply_fill = get_attr(e, b"applyFill").as_deref() != Some("0");
                        let fill = if apply_fill {
                            fills.get(fill_id).copied().flatten()
                        } else {
                            None
                        };
                        let font = fonts.get(font_id).copied().unwrap_or_default();
                        xfs.push(CellStyle {
                            fill,
                            font_color: font.color,
                            bold: font.bold,
                        });
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(ref e)) => {
                let name = e.name();
                let ln = local_name(name.as_ref());
                match ln {
                    b"b" if in_font => {
                        cur_font.bold = parse_bool_attr(get_attr(e, b"val").as_deref());
                    }
                    b"color" if in_font => {
                        cur_font.color = parse_color_elem(e, theme);
                    }
                    b"fgColor" if in_fill && cur_pattern_is_solid => {
                        cur_fill = parse_color_elem(e, theme);
                    }
                    b"bgColor" if in_fill && cur_pattern_is_solid && cur_fill.is_none() => {
                        cur_fill = parse_color_elem(e, theme);
                    }
                    b"xf" if in_cell_xfs => {
                        let fill_id: usize = get_attr(e, b"fillId")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0);
                        let font_id: usize = get_attr(e, b"fontId")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0);
                        let apply_fill = get_attr(e, b"applyFill").as_deref() != Some("0");
                        let fill = if apply_fill {
                            fills.get(fill_id).copied().flatten()
                        } else {
                            None
                        };
                        let font = fonts.get(font_id).copied().unwrap_or_default();
                        xfs.push(CellStyle {
                            fill,
                            font_color: font.color,
                            bold: font.bold,
                        });
                    }
                    _ => {}
                }
            }
            Ok(Event::End(ref e)) => {
                let name = e.name();
                let ln = local_name(name.as_ref());
                match ln {
                    b"font" if in_font => {
                        fonts.push(cur_font);
                        in_font = false;
                    }
                    b"fonts" => in_fonts = false,
                    b"fill" if in_fill => {
                        fills.push(cur_fill);
                        in_fill = false;
                    }
                    b"fills" => in_fills = false,
                    b"cellXfs" => in_cell_xfs = false,
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    xfs
}

fn parse_sheet_xml(xml: &str, xfs: &[CellStyle]) -> SheetStyles {
    let mut out = SheetStyles::default();
    let mut reader = XmlReader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let name = e.name();
                let ln = local_name(name.as_ref());
                if ln == b"c" {
                    if let (Some(r_attr), Some(s_attr)) = (get_attr(e, b"r"), get_attr(e, b"s")) {
                        if let (Some((r, c)), Ok(s_idx)) =
                            (parse_cell_ref(&r_attr), s_attr.parse::<usize>())
                        {
                            if let Some(&style) = xfs.get(s_idx) {
                                if style.fill.is_some()
                                    || style.font_color.is_some()
                                    || style.bold
                                {
                                    out.cells.insert((r, c), style);
                                }
                            }
                        }
                    }
                } else if ln == b"mergeCell" {
                    if let Some(ref_attr) = get_attr(e, b"ref") {
                        if let Some(region) = parse_merge_ref(&ref_attr) {
                            let idx = out.merges.len();
                            out.merges.push(region);
                            for r in region.r_start..=region.r_end {
                                for c in region.c_start..=region.c_end {
                                    out.merge_map.insert((r, c), idx);
                                }
                            }
                        }
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    out
}

fn parse_bool_attr(val: Option<&str>) -> bool {
    match val {
        None => true,
        Some("0") | Some("false") | Some("FALSE") => false,
        Some(_) => true,
    }
}

fn parse_color_elem(e: &BytesStart<'_>, theme: &[[u8; 3]; 12]) -> Option<[u8; 3]> {
    let base = if let Some(rgb) = get_attr(e, b"rgb") {
        parse_hex_rgb(&rgb)
    } else if let Some(idx_str) = get_attr(e, b"theme") {
        let idx: usize = idx_str.parse().ok()?;
        theme.get(idx).copied()
    } else if let Some(idx_str) = get_attr(e, b"indexed") {
        let idx: usize = idx_str.parse().ok()?;
        indexed_color(idx)
    } else {
        None
    }?;

    if let Some(tint_str) = get_attr(e, b"tint") {
        if let Ok(tint) = tint_str.parse::<f64>() {
            return Some(apply_tint(base, tint));
        }
    }
    Some(base)
}

fn parse_hex_rgb(hex: &str) -> Option<[u8; 3]> {
    let h = hex.trim().trim_start_matches('#');
    let rgb_part = if h.len() == 8 {
        &h[2..8] // ARGB -> RGB
    } else if h.len() == 6 {
        h
    } else {
        return None;
    };
    let r = u8::from_str_radix(&rgb_part[0..2], 16).ok()?;
    let g = u8::from_str_radix(&rgb_part[2..4], 16).ok()?;
    let b = u8::from_str_radix(&rgb_part[4..6], 16).ok()?;
    Some([r, g, b])
}

/// Exact OOXML HSL tint formula:
/// - `tint > 0` lightens toward white (`L = L * (1 - tint) + tint`)
/// - `tint < 0` darkens toward black (`L = L * (1 + tint)`)
fn apply_tint(rgb: [u8; 3], tint: f64) -> [u8; 3] {
    if tint.abs() < 1e-6 {
        return rgb;
    }
    let (h, s, mut l) = rgb_to_hsl(rgb);
    if tint < 0.0 {
        l *= 1.0 + tint;
    } else {
        l = l * (1.0 - tint) + tint;
    }
    l = l.clamp(0.0, 1.0);
    hsl_to_rgb(h, s, l)
}

fn rgb_to_hsl(rgb: [u8; 3]) -> (f64, f64, f64) {
    let r = rgb[0] as f64 / 255.0;
    let g = rgb[1] as f64 / 255.0;
    let b = rgb[2] as f64 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if (max - min).abs() < 1e-10 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if (max - r).abs() < 1e-10 {
        ((g - b) / d + if g < b { 6.0 } else { 0.0 }) / 6.0
    } else if (max - g).abs() < 1e-10 {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    (h, s, l)
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> [u8; 3] {
    if s.abs() < 1e-10 {
        let v = (l * 255.0).round().clamp(0.0, 255.0) as u8;
        return [v, v, v];
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let hue = |mut t: f64| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 1.0 / 2.0 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    [
        (hue(h + 1.0 / 3.0) * 255.0).round().clamp(0.0, 255.0) as u8,
        (hue(h) * 255.0).round().clamp(0.0, 255.0) as u8,
        (hue(h - 1.0 / 3.0) * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

fn parse_cell_ref(r: &str) -> Option<(usize, usize)> {
    let split = r.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = r.split_at(split);
    let row_1: usize = digits.parse().ok()?;
    if row_1 == 0 || letters.is_empty() {
        return None;
    }
    let mut col = 0usize;
    for b in letters.bytes() {
        if !b.is_ascii_alphabetic() {
            return None;
        }
        col = col * 26 + (b.to_ascii_uppercase() - b'A' + 1) as usize;
    }
    Some((row_1 - 1, col - 1))
}

fn parse_merge_ref(s: &str) -> Option<MergeRegion> {
    let (a, b) = s.split_once(':')?;
    let (r1, c1) = parse_cell_ref(a)?;
    let (r2, c2) = parse_cell_ref(b)?;
    Some(MergeRegion {
        r_start: r1.min(r2),
        c_start: c1.min(c2),
        r_end: r1.max(r2),
        c_end: c1.max(c2),
    })
}

fn local_name(name: &str) -> &[u8] {
    let bytes = name.as_bytes();
    match bytes.iter().position(|&b| b == b':') {
        Some(pos) => &bytes[pos + 1..],
        None => bytes,
    }
}

fn get_attr(e: &BytesStart<'_>, key: &[u8]) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref().as_bytes() == key {
            return Some(attr.value.into_owned());
        }
    }
    None
}

fn get_attr_local(e: &BytesStart<'_>, local: &[u8]) -> Option<String> {
    for attr in e.attributes().flatten() {
        if local_name(attr.key.as_ref()) == local {
            return Some(attr.value.into_owned());
        }
    }
    None
}

/// Standard OOXML indexed color table (0..=63).
fn indexed_color(idx: usize) -> Option<[u8; 3]> {
    const TABLE: [[u8; 3]; 64] = [
        [0x00, 0x00, 0x00], [0xFF, 0xFF, 0xFF], [0xFF, 0x00, 0x00], [0x00, 0xFF, 0x00],
        [0x00, 0x00, 0xFF], [0xFF, 0xFF, 0x00], [0xFF, 0x00, 0xFF], [0x00, 0xFF, 0xFF],
        [0x00, 0x00, 0x00], [0xFF, 0xFF, 0xFF], [0xFF, 0x00, 0x00], [0x00, 0xFF, 0x00],
        [0x00, 0x00, 0xFF], [0xFF, 0xFF, 0x00], [0xFF, 0x00, 0xFF], [0x00, 0xFF, 0xFF],
        [0x80, 0x00, 0x00], [0x00, 0x80, 0x00], [0x00, 0x00, 0x80], [0x80, 0x80, 0x00],
        [0x80, 0x00, 0x80], [0x00, 0x80, 0x80], [0xC0, 0xC0, 0xC0], [0x80, 0x80, 0x80],
        [0x99, 0x99, 0xFF], [0x99, 0x33, 0x66], [0xFF, 0xFF, 0xCC], [0xCC, 0xFF, 0xFF],
        [0x66, 0x00, 0x66], [0xFF, 0x80, 0x80], [0x00, 0x66, 0xCC], [0xCC, 0xCC, 0xFF],
        [0x00, 0x00, 0x80], [0xFF, 0x00, 0xFF], [0xFF, 0xFF, 0x00], [0x00, 0xFF, 0xFF],
        [0x80, 0x00, 0x80], [0x80, 0x00, 0x00], [0x00, 0x80, 0x80], [0x00, 0x00, 0xFF],
        [0x00, 0xCC, 0xFF], [0xCC, 0xFF, 0xFF], [0xCC, 0xFF, 0xCC], [0xFF, 0xFF, 0x99],
        [0x99, 0xCC, 0xFF], [0xFF, 0x99, 0xCC], [0xCC, 0x99, 0xFF], [0xFF, 0xCC, 0x99],
        [0x33, 0x66, 0xFF], [0x33, 0xCC, 0xCC], [0x99, 0xCC, 0x00], [0xFF, 0xCC, 0x00],
        [0xFF, 0x99, 0x00], [0xFF, 0x66, 0x00], [0x66, 0x66, 0x99], [0x96, 0x96, 0x96],
        [0x00, 0x33, 0x66], [0x33, 0x99, 0x66], [0x00, 0x33, 0x00], [0x33, 0x33, 0x00],
        [0x99, 0x33, 0x00], [0x99, 0x33, 0x66], [0x33, 0x33, 0x99], [0x33, 0x33, 0x33],
    ];
    TABLE.get(idx).copied()
}
