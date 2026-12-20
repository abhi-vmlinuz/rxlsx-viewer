use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use quick_xml::Reader as XmlReader;
use quick_xml::Writer as XmlWriter;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use crate::styles::resolve_sheet_path_for_file;
use crate::workbook::cell_ref;

/// Save cell edits directly into an existing `.xlsx`/`.xlsm` file while preserving
/// all styles, themes, merged cells, formulas on untouched cells, and other sheets.
pub fn save_xlsx_edits(
    path: &Path,
    edits: &HashMap<(String, usize, usize), String>,
) -> Result<usize, String> {
    if edits.is_empty() {
        return Ok(0);
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext != "xlsx" && ext != "xlsm" {
        return Err("Direct saving is currently supported for .xlsx and .xlsm files. Use Export CSV for other formats.".to_string());
    }

    // Group edits by resolved worksheet XML path: xml_path -> row -> col -> new_value
    let mut by_xml: HashMap<String, BTreeMap<usize, BTreeMap<usize, String>>> = HashMap::new();
    for ((sheet_name, row, col), value) in edits {
        let xml_path = resolve_sheet_path_for_file(path, sheet_name)
            .ok_or_else(|| format!("Could not locate worksheet XML for '{sheet_name}'"))?;
        by_xml
            .entry(xml_path)
            .or_default()
            .entry(*row)
            .or_default()
            .insert(*col, value.clone());
    }

    let tmp_path = path.with_file_name(format!(
        "{}.rxlsx_tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("workbook.xlsx")
    ));

    let src_file = File::open(path).map_err(|e| format!("Failed to open workbook: {e}"))?;
    let mut src_zip = ZipArchive::new(src_file).map_err(|e| format!("Invalid ZIP archive: {e}"))?;

    let dst_file = File::create(&tmp_path).map_err(|e| format!("Failed to create temp file: {e}"))?;
    let mut dst_zip = ZipWriter::new(dst_file);

    for i in 0..src_zip.len() {
        let mut entry = src_zip
            .by_index(i)
            .map_err(|e| format!("Failed to read archive entry: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("Invalid ZIP entry name: {e}"))?
            .to_string();
        let options = SimpleFileOptions::default().compression_method(entry.compression());

        if let Some(sheet_edits) = by_xml.get(&name) {
            let mut xml = String::new();
            entry
                .read_to_string(&mut xml)
                .map_err(|e| format!("Failed to read sheet XML '{name}': {e}"))?;
            let patched = patch_sheet_xml(&xml, sheet_edits)?;
            dst_zip
                .start_file(&name, options)
                .map_err(|e| format!("Failed to write '{name}': {e}"))?;
            dst_zip
                .write_all(patched.as_bytes())
                .map_err(|e| format!("Failed to write patched XML: {e}"))?;
        } else {
            let mut buf = Vec::new();
            entry
                .read_to_end(&mut buf)
                .map_err(|e| format!("Failed to copy '{name}': {e}"))?;
            dst_zip
                .start_file(&name, options)
                .map_err(|e| format!("Failed to start '{name}': {e}"))?;
            dst_zip
                .write_all(&buf)
                .map_err(|e| format!("Failed to copy bytes for '{name}': {e}"))?;
        }
    }

    dst_zip
        .finish()
        .map_err(|e| format!("Failed to finalize archive: {e}"))?;
    drop(src_zip);

    fs::rename(&tmp_path, path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("Failed to replace workbook file: {e}")
    })?;

    Ok(edits.len())
}

fn patch_sheet_xml(
    xml: &str,
    edits: &BTreeMap<usize, BTreeMap<usize, String>>,
) -> Result<String, String> {
    let mut reader = XmlReader::from_str(xml);
    let mut writer = XmlWriter::new(Vec::new());
    let mut buf = Vec::new();

    let mut remaining = edits.clone();
    let mut current_row: Option<usize> = None;
    let mut skipping_cell = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let name = e.name();
                let ln = local_name(name.as_ref());

                if skipping_cell {
                    // Skip children of a replaced <c> element
                } else if ln == b"row" {
                    current_row = get_attr(e, b"r")
                        .and_then(|s| s.parse::<usize>().ok())
                        .and_then(|r| r.checked_sub(1));
                    writer
                        .write_event(Event::Start(e.clone()))
                        .map_err(|err| err.to_string())?;
                } else if ln == b"c" {
                    if let (Some(r), Some(ref_str)) = (current_row, get_attr(e, b"r")) {
                        if let Some((cr, cc)) = parse_cell_ref(&ref_str) {
                            if let Some(new_val) = remaining
                                .get_mut(&r)
                                .and_then(|cols| cols.remove(&cc))
                            {
                                let style_attr = get_attr(e, b"s");
                                write_patched_cell(&mut writer, cr, cc, style_attr.as_deref(), &new_val)?;
                                skipping_cell = true;
                                buf.clear();
                                continue;
                            }
                        }
                    }
                    writer
                        .write_event(Event::Start(e.clone()))
                        .map_err(|err| err.to_string())?;
                } else {
                    writer
                        .write_event(Event::Start(e.clone()))
                        .map_err(|err| err.to_string())?;
                }
            }
            Ok(Event::Empty(ref e)) => {
                if skipping_cell {
                    buf.clear();
                    continue;
                }
                let name = e.name();
                let ln = local_name(name.as_ref());
                if ln == b"c" {
                    if let (Some(r), Some(ref_str)) = (current_row, get_attr(e, b"r")) {
                        if let Some((cr, cc)) = parse_cell_ref(&ref_str) {
                            if let Some(new_val) = remaining
                                .get_mut(&r)
                                .and_then(|cols| cols.remove(&cc))
                            {
                                let style_attr = get_attr(e, b"s");
                                write_patched_cell(&mut writer, cr, cc, style_attr.as_deref(), &new_val)?;
                                buf.clear();
                                continue;
                            }
                        }
                    }
                }
                writer
                    .write_event(Event::Empty(e.clone()))
                    .map_err(|err| err.to_string())?;
            }
            Ok(Event::End(ref e)) => {
                let name = e.name();
                let ln = local_name(name.as_ref());
                if skipping_cell {
                    if ln == b"c" {
                        skipping_cell = false;
                    }
                    buf.clear();
                    continue;
                }
                if ln == b"row" {
                    // Append any newly edited cells in this row that didn't exist in the XML yet.
                    if let Some(r) = current_row.take() {
                        if let Some(cols) = remaining.remove(&r) {
                            for (c, val) in cols {
                                write_patched_cell(&mut writer, r, c, None, &val)?;
                            }
                        }
                    }
                } else if ln == b"sheetData" {
                    // Append any brand-new rows that didn't exist in the XML yet.
                    for (r, cols) in remaining.iter() {
                        if cols.is_empty() {
                            continue;
                        }
                        let mut row_start = BytesStart::new("row");
                        row_start.push_attribute(("r", (r + 1).to_string().as_str()));
                        writer
                            .write_event(Event::Start(row_start))
                            .map_err(|err| err.to_string())?;
                        for (c, val) in cols {
                            write_patched_cell(&mut writer, *r, *c, None, val)?;
                        }
                        writer
                            .write_event(Event::End(BytesEnd::new("row")))
                            .map_err(|err| err.to_string())?;
                    }
                    remaining.clear();
                }
                writer
                    .write_event(Event::End(e.clone()))
                    .map_err(|err| err.to_string())?;
            }
            Ok(Event::Eof) => break,
            Ok(ev) => {
                if !skipping_cell {
                    writer.write_event(ev).map_err(|err| err.to_string())?;
                }
            }
            Err(err) => return Err(format!("XML parse error while saving: {err}")),
        }
        buf.clear();
    }

    String::from_utf8(writer.into_inner()).map_err(|e| format!("Invalid UTF-8 XML: {e}"))
}

fn write_patched_cell(
    writer: &mut XmlWriter<Vec<u8>>,
    row: usize,
    col: usize,
    style_attr: Option<&str>,
    value: &str,
) -> Result<(), String> {
    let coord = cell_ref(row, col);
    let mut c_start = BytesStart::new("c");
    c_start.push_attribute(("r", coord.as_str()));
    if let Some(s) = style_attr {
        c_start.push_attribute(("s", s));
    }

    if value.is_empty() {
        writer
            .write_event(Event::Empty(c_start))
            .map_err(|e| e.to_string())?;
        return Ok(());
    }

    let is_numeric = is_clean_number(value);
    if is_numeric {
        writer
            .write_event(Event::Start(c_start))
            .map_err(|e| e.to_string())?;
        writer
            .write_event(Event::Start(BytesStart::new("v")))
            .map_err(|e| e.to_string())?;
        writer
            .write_event(Event::Text(BytesText::new(value)))
            .map_err(|e| e.to_string())?;
        writer
            .write_event(Event::End(BytesEnd::new("v")))
            .map_err(|e| e.to_string())?;
        writer
            .write_event(Event::End(BytesEnd::new("c")))
            .map_err(|e| e.to_string())?;
    } else {
        c_start.push_attribute(("t", "inlineStr"));
        writer
            .write_event(Event::Start(c_start))
            .map_err(|e| e.to_string())?;
        writer
            .write_event(Event::Start(BytesStart::new("is")))
            .map_err(|e| e.to_string())?;
        let mut t_start = BytesStart::new("t");
        t_start.push_attribute(("xml:space", "preserve"));
        writer
            .write_event(Event::Start(t_start))
            .map_err(|e| e.to_string())?;
        writer
            .write_event(Event::Text(BytesText::new(value)))
            .map_err(|e| e.to_string())?;
        writer
            .write_event(Event::End(BytesEnd::new("t")))
            .map_err(|e| e.to_string())?;
        writer
            .write_event(Event::End(BytesEnd::new("is")))
            .map_err(|e| e.to_string())?;
        writer
            .write_event(Event::End(BytesEnd::new("c")))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn is_clean_number(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    // Preserve codes with leading zeros like "00123" as strings.
    let body = s.strip_prefix('-').unwrap_or(s);
    if body.len() > 1 && body.starts_with('0') && !body.starts_with("0.") {
        return false;
    }
    s.parse::<f64>().map(|v| v.is_finite()).unwrap_or(false)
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
