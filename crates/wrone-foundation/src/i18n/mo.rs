//! GNU gettext catalog (`PO` and binary `MO`) support with no external tools.
//!
//! The same source file is also included by `build.rs` to compile the
//! checked-in `po/*.po` catalogs into embedded `.mo` bytes. It depends only on
//! `std` so it can be shared between the build script and the runtime.

use std::collections::BTreeMap;

const MO_MAGIC: u32 = 0x9504_12de;
const MO_HEADER_BYTES: usize = 28;
const MAX_ENTRIES: usize = 1_000_000;

/// A parsed catalog: English source message id mapped to translated text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    entries: BTreeMap<String, String>,
}

impl Catalog {
    /// Parse a GNU gettext PO file. Untranslated entries (`msgstr ""`) are
    /// accepted and skipped, so the source msgid remains visible; malformed
    /// syntax is rejected with a line number.
    pub fn from_po(po: &str) -> Result<Self, String> {
        let mut entries = BTreeMap::new();
        let mut current = Entry::default();
        let mut started = false;

        for (index, raw_line) in po.lines().enumerate() {
            let line_number = index + 1;
            let line = raw_line.trim();
            if line.is_empty() {
                finalize_entry(&mut entries, &mut current, &mut started, line_number)?;
                continue;
            }
            if line.starts_with('#') {
                continue;
            }
            if let Some(rest) = keyword_rest(line, "msgid") {
                if started && current.msgstr.is_some() {
                    finalize_entry(&mut entries, &mut current, &mut started, line_number)?;
                } else if started {
                    return Err(format!(
                        "line {line_number}: new msgid before previous msgstr"
                    ));
                }
                current.msgid = Some(parse_po_string(rest, line_number)?);
                current.field = Some(Field::MsgId);
                started = true;
            } else if let Some(rest) = keyword_rest(line, "msgstr") {
                if !started || current.msgid.is_none() {
                    return Err(format!("line {line_number}: msgstr without msgid"));
                }
                if current.msgstr.is_some() {
                    return Err(format!("line {line_number}: duplicate msgstr"));
                }
                current.msgstr = Some(parse_po_string(rest, line_number)?);
                current.field = Some(Field::MsgStr);
            } else if line.starts_with("msgid_plural") || line.starts_with("msgstr[") {
                return Err(format!(
                    "line {line_number}: plural forms are not supported by wrone catalogs"
                ));
            } else if line.starts_with("msgctxt") {
                return Err(format!(
                    "line {line_number}: msgctxt is not supported by wrone catalogs"
                ));
            } else if line.starts_with('"') {
                let text = parse_po_string(line, line_number)?;
                match current.field {
                    Some(Field::MsgId) => current
                        .msgid
                        .as_mut()
                        .expect("msgid exists while parsing its continuation")
                        .push_str(&text),
                    Some(Field::MsgStr) => current
                        .msgstr
                        .as_mut()
                        .expect("msgstr exists while parsing its continuation")
                        .push_str(&text),
                    None => {
                        return Err(format!(
                            "line {line_number}: string continuation without msgid/msgstr"
                        ));
                    }
                }
            } else {
                return Err(format!("line {line_number}: unexpected PO syntax: {line}"));
            }
        }
        finalize_entry(
            &mut entries,
            &mut current,
            &mut started,
            po.lines().count() + 1,
        )?;
        Ok(Self { entries })
    }

    /// Serialize the catalog as a little-endian GNU MO file with sorted
    /// original strings, which keeps builds reproducible.
    pub fn to_mo(&self) -> Vec<u8> {
        let count = self.entries.len();
        let header_size = MO_HEADER_BYTES;
        let table_size = count * 8;
        let originals_table_offset = header_size;
        let translations_table_offset = header_size + table_size;
        let originals_blob_offset = header_size + table_size * 2;
        let mut originals_blob = Vec::new();
        let mut translations_blob = Vec::new();
        let mut originals: Vec<(usize, usize)> = Vec::with_capacity(count);
        let mut translations: Vec<(usize, usize)> = Vec::with_capacity(count);

        for msgid in self.entries.keys() {
            let id_offset = originals_blob_offset + originals_blob.len();
            originals.push((msgid.len(), id_offset));
            originals_blob.extend_from_slice(msgid.as_bytes());
            originals_blob.push(0);
        }
        let translations_blob_offset = originals_blob_offset + originals_blob.len();
        for msgstr in self.entries.values() {
            let text_offset = translations_blob_offset + translations_blob.len();
            translations.push((msgstr.len(), text_offset));
            translations_blob.extend_from_slice(msgstr.as_bytes());
            translations_blob.push(0);
        }

        let mut out = Vec::with_capacity(translations_blob_offset + translations_blob.len());
        push_u32(&mut out, MO_MAGIC);
        push_u32(&mut out, 0); // revision 0
        let count_u32 = u32::try_from(count).expect("catalog entry count fits u32");
        push_u32(&mut out, count_u32);
        push_u32(&mut out, originals_table_offset as u32);
        push_u32(&mut out, translations_table_offset as u32);
        push_u32(&mut out, 0); // hash table size
        push_u32(&mut out, 0); // hash table offset
        debug_assert_eq!(out.len(), header_size);
        for (length, offset) in &originals {
            push_u32(&mut out, *length as u32);
            push_u32(&mut out, *offset as u32);
        }
        for (length, offset) in &translations {
            push_u32(&mut out, *length as u32);
            push_u32(&mut out, *offset as u32);
        }
        debug_assert_eq!(out.len(), originals_blob_offset);
        out.extend_from_slice(&originals_blob);
        out.extend_from_slice(&translations_blob);
        out
    }

    /// Parse a GNU MO file (little or big endian). Any truncated, misaligned
    /// or non-UTF-8 table is rejected; callers can then fall back to embedded
    /// catalogs instead of trusting an external file.
    pub fn from_mo(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < MO_HEADER_BYTES {
            return Err("MO file is shorter than the 28-byte header".to_string());
        }
        let endian = match &bytes[..4] {
            [0xde, 0x12, 0x04, 0x95] => Endian::Little,
            [0x95, 0x04, 0x12, 0xde] => Endian::Big,
            other => return Err(format!("invalid MO magic: {other:02x?}")),
        };
        let read = |offset: usize| -> Result<u32, String> {
            let slice = bytes
                .get(offset..offset + 4)
                .ok_or_else(|| format!("MO header/table truncated at byte {offset}"))?;
            let array: [u8; 4] = slice.try_into().expect("slice length is exactly 4");
            Ok(match endian {
                Endian::Little => u32::from_le_bytes(array),
                Endian::Big => u32::from_be_bytes(array),
            })
        };
        let revision = read(4)?;
        if revision >> 16 != 0 {
            return Err(format!("unsupported MO revision {revision}"));
        }
        let count = read(8)? as usize;
        if count > MAX_ENTRIES {
            return Err(format!("MO catalog has too many entries ({count})"));
        }
        let originals_offset = read(12)? as usize;
        let translations_offset = read(16)? as usize;
        let table_bytes = count
            .checked_mul(8)
            .ok_or_else(|| "MO table size overflow".to_string())?;
        checked_range(originals_offset, table_bytes, bytes.len(), "original table")?;
        checked_range(
            translations_offset,
            table_bytes,
            bytes.len(),
            "translation table",
        )?;

        let mut entries = BTreeMap::new();
        for index in 0..count {
            let originals_entry = originals_offset + index * 8;
            let translations_entry = translations_offset + index * 8;
            let id_len = read(originals_entry)? as usize;
            let id_offset = read(originals_entry + 4)? as usize;
            let text_len = read(translations_entry)? as usize;
            let text_offset = read(translations_entry + 4)? as usize;
            let id_bytes = slice_string(bytes, id_offset, id_len, "msgid")?;
            let text_bytes = slice_string(bytes, text_offset, text_len, "msgstr")?;
            if id_bytes.is_empty() || text_bytes.is_empty() {
                // Header entry or an untranslated entry.
                continue;
            }
            let id = std::str::from_utf8(id_bytes)
                .map_err(|_| format!("MO msgid at entry {index} is not UTF-8"))?
                .to_string();
            let text = std::str::from_utf8(text_bytes)
                .map_err(|_| format!("MO msgstr for {id:?} is not UTF-8"))?
                .to_string();
            if entries.insert(id.clone(), text).is_some() {
                return Err(format!("duplicate MO msgid {id:?}"));
            }
        }
        Ok(Self { entries })
    }

    pub fn lookup(&self, msgid: &str) -> Option<&str> {
        self.entries.get(msgid).map(String::as_str)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Debug, Clone, Copy)]
enum Endian {
    Little,
    Big,
}

#[derive(Debug, Clone, Copy)]
enum Field {
    MsgId,
    MsgStr,
}

#[derive(Debug, Default)]
struct Entry {
    msgid: Option<String>,
    msgstr: Option<String>,
    field: Option<Field>,
}

fn finalize_entry(
    entries: &mut BTreeMap<String, String>,
    current: &mut Entry,
    started: &mut bool,
    line_number: usize,
) -> Result<(), String> {
    if !*started {
        return Ok(());
    }
    let msgid = current
        .msgid
        .take()
        .ok_or_else(|| format!("line {line_number}: entry has no msgid"))?;
    let msgstr = current
        .msgstr
        .take()
        .ok_or_else(|| format!("line {line_number}: msgid {msgid:?} has no msgstr"))?;
    *started = false;
    current.field = None;
    if msgid.is_empty() {
        // The PO header carries metadata, not a translatable string.
        return Ok(());
    }
    if msgstr.is_empty() {
        return Ok(());
    }
    if entries.insert(msgid.clone(), msgstr).is_some() {
        return Err(format!("line {line_number}: duplicate msgid {msgid:?}"));
    }
    Ok(())
}

fn keyword_rest<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(keyword)?;
    rest.starts_with(char::is_whitespace)
        .then(|| rest.trim_start())
}

fn parse_po_string(raw: &str, line_number: usize) -> Result<String, String> {
    let raw = raw.trim();
    if !raw.starts_with('"') {
        return Err(format!("line {line_number}: expected quoted PO string"));
    }
    let mut chars = raw.char_indices();
    chars.next(); // opening quote
    let mut out = String::new();
    let mut closed = false;
    while let Some((_, ch)) = chars.next() {
        if closed {
            if !ch.is_whitespace() {
                return Err(format!(
                    "line {line_number}: unexpected text after closing quote"
                ));
            }
            continue;
        }
        match ch {
            '"' => closed = true,
            '\\' => {
                let (_, escaped) = chars
                    .next()
                    .ok_or_else(|| format!("line {line_number}: dangling escape"))?;
                match escaped {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    other => {
                        return Err(format!(
                            "line {line_number}: unsupported PO escape \\{other}"
                        ));
                    }
                }
            }
            other => out.push(other),
        }
    }
    if !closed {
        return Err(format!("line {line_number}: unterminated PO string"));
    }
    Ok(out)
}

fn checked_range(start: usize, len: usize, total: usize, what: &str) -> Result<(), String> {
    let end = start
        .checked_add(len)
        .ok_or_else(|| format!("MO {what} offset overflow"))?;
    if end > total {
        return Err(format!("MO {what} exceeds file size"));
    }
    Ok(())
}

fn slice_string<'a>(
    bytes: &'a [u8],
    offset: usize,
    len: usize,
    what: &str,
) -> Result<&'a [u8], String> {
    checked_range(offset, len, bytes.len(), what)?;
    Ok(&bytes[offset..offset + len])
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mo_round_trip_preserves_unicode_and_newlines() {
        let mut catalog = Catalog::default();
        catalog.entries.insert("Save".into(), "保存".into());
        catalog
            .entries
            .insert("Line {n}".into(), "行一\n行二".into());
        let bytes = catalog.to_mo();
        let parsed = Catalog::from_mo(&bytes).unwrap();
        assert_eq!(parsed, catalog);
        assert_eq!(parsed.lookup("Save"), Some("保存"));
    }

    #[test]
    fn malformed_mo_is_rejected() {
        assert!(Catalog::from_mo(b"short").is_err());
        let mut bytes = Catalog::default().to_mo();
        bytes[0] = 0;
        assert!(Catalog::from_mo(&bytes).is_err());
        let huge = [0xde, 0x12, 0x04, 0x95, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff];
        assert!(Catalog::from_mo(&huge).is_err());
    }
}
