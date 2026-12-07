//! Minimal pure-Rust reader for GZIP-compressed multi-row-group Parquet shards
//! emitted by `scripts/generate-web-catalog.py` (`2.1-E1`).
//!
//! Parses the Thrift Compact Protocol `FileMetaData` footer to support projected
//! column reads at startup and O(row-group) detail lookups by `slug`.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;

/// Metadata for one column chunk inside a Parquet row group.
#[derive(Clone, Debug)]
struct ColumnChunkMeta {
    name: String,
    data_page_offset: usize,
}

/// Metadata for one Parquet row group parsed from `FileMetaData`.
#[derive(Clone, Debug)]
struct RowGroupMeta {
    num_rows: usize,
    columns: Vec<ColumnChunkMeta>,
}

/// Looks up one species detail row by `slug` across Parquet shards in O(row-group) time.
///
/// For each row group, only the `slug` column is decompressed first; the remaining
/// columns of that row group are decompressed only when `slug` matches.
pub fn lookup_parquet_detail_by_slug(
    species_shards: &[&Path],
    slug: &str,
) -> Result<Option<HashMap<String, String>>, String> {
    for path in species_shards {
        let data = std::fs::read(path).map_err(|e| format!("parquet read failed: {e}"))?;
        if let Some(row) = lookup_parquet_detail_by_slug_from_bytes(&data, slug)? {
            return Ok(Some(row));
        }
    }
    Ok(None)
}

/// In-memory O(row-group) detail lookup by `slug` on a Parquet buffer.
pub fn lookup_parquet_detail_by_slug_from_bytes(
    data: &[u8],
    slug: &str,
) -> Result<Option<HashMap<String, String>>, String> {
    let row_groups = parse_parquet_footer(data)?;
    for rg in &row_groups {
        let Some(slug_chunk) = rg.columns.iter().find(|c| c.name == "slug") else {
            continue;
        };
        let slugs = read_column_chunk(data, slug_chunk)?;
        let Some(row_idx) = slugs.iter().position(|s| s == slug) else {
            continue;
        };
        let mut row = HashMap::with_capacity(rg.columns.len());
        row.insert("slug".to_owned(), slug.to_owned());
        for chunk in &rg.columns {
            if chunk.name == "slug" {
                continue;
            }
            let vals = read_column_chunk(data, chunk)?;
            if let Some(val) = vals.into_iter().nth(row_idx) {
                row.insert(chunk.name.clone(), val);
            }
        }
        return Ok(Some(row));
    }
    Ok(None)
}

/// Looks up multiple species detail rows by `slug` in a single pass across Parquet shards.
///
/// Each shard is read from disk at most once; each row group decompresses its `slug` column
/// first and only decompresses the remaining columns when at least one requested slug is present.
pub fn lookup_parquet_details_by_slugs(
    species_shards: &[&Path],
    wanted: &HashSet<&str>,
) -> Result<HashMap<String, HashMap<String, String>>, String> {
    let mut found = HashMap::with_capacity(wanted.len());
    if wanted.is_empty() {
        return Ok(found);
    }
    for path in species_shards {
        if found.len() == wanted.len() {
            break;
        }
        let data = std::fs::read(path).map_err(|e| format!("parquet read failed: {e}"))?;
        lookup_parquet_details_by_slugs_from_bytes(&data, wanted, &mut found)?;
    }
    Ok(found)
}

fn lookup_parquet_details_by_slugs_from_bytes(
    data: &[u8],
    wanted: &HashSet<&str>,
    found: &mut HashMap<String, HashMap<String, String>>,
) -> Result<(), String> {
    let row_groups = parse_parquet_footer(data)?;
    for rg in &row_groups {
        if found.len() == wanted.len() {
            break;
        }
        let Some(slug_chunk) = rg.columns.iter().find(|c| c.name == "slug") else {
            continue;
        };
        let slugs = read_column_chunk(data, slug_chunk)?;
        let matches: Vec<(usize, String)> = slugs
            .into_iter()
            .enumerate()
            .filter(|(_, s)| wanted.contains(s.as_str()) && !found.contains_key(s))
            .collect();
        if matches.is_empty() {
            continue;
        }
        let mut rows: Vec<(String, HashMap<String, String>)> = matches
            .iter()
            .map(|(_, slug)| {
                let mut row = HashMap::with_capacity(rg.columns.len());
                row.insert("slug".to_owned(), slug.clone());
                (slug.clone(), row)
            })
            .collect();
        for chunk in &rg.columns {
            if chunk.name == "slug" {
                continue;
            }
            let vals = read_column_chunk(data, chunk)?;
            for ((row_idx, _), (_, row)) in matches.iter().zip(rows.iter_mut()) {
                if let Some(val) = vals.get(*row_idx) {
                    row.insert(chunk.name.clone(), val.clone());
                }
            }
        }
        for (slug, row) in rows {
            found.insert(slug, row);
        }
    }
    Ok(())
}

/// Reads projected columns from all row groups of a Parquet file on disk.
/// If `projected_columns` is empty, reads all columns present in the footer.
pub fn read_projected_parquet_row_groups(
    path: &Path,
    projected_columns: &[&str],
) -> Result<Vec<Vec<HashMap<String, String>>>, String> {
    let data = std::fs::read(path).map_err(|e| format!("parquet read failed: {e}"))?;
    read_projected_parquet_row_groups_from_bytes(&data, projected_columns)
}

/// Reads projected columns from all row groups of an in-memory Parquet buffer.
/// If `projected_columns` is empty, reads all columns present in the footer.
pub fn read_projected_parquet_row_groups_from_bytes(
    data: &[u8],
    projected_columns: &[&str],
) -> Result<Vec<Vec<HashMap<String, String>>>, String> {
    let row_groups = parse_parquet_footer(data)?;
    let filter: HashSet<&str> = projected_columns.iter().copied().collect();
    let mut groups = Vec::with_capacity(row_groups.len());
    for rg in &row_groups {
        let selected: Vec<&ColumnChunkMeta> = rg
            .columns
            .iter()
            .filter(|c| filter.is_empty() || filter.contains(c.name.as_str()))
            .collect();
        let mut rows = vec![HashMap::with_capacity(selected.len()); rg.num_rows];
        for chunk in selected {
            let vals = read_column_chunk(data, chunk)?;
            for (i, v) in vals.into_iter().enumerate() {
                if let Some(row) = rows.get_mut(i) {
                    row.insert(chunk.name.clone(), v);
                }
            }
        }
        groups.push(rows);
    }
    Ok(groups)
}

fn read_column_chunk(data: &[u8], chunk: &ColumnChunkMeta) -> Result<Vec<String>, String> {
    let (header_end, uncompressed_size, compressed_size, num_values) =
        parse_page_header(data, chunk.data_page_offset)?;
    let page_end = header_end
        .checked_add(compressed_size)
        .ok_or_else(|| format!("parquet page overflow for {}", chunk.name))?;
    let raw = data
        .get(header_end..page_end)
        .ok_or_else(|| format!("parquet truncated page for {}", chunk.name))?;
    let page = decode_page_bytes(raw, uncompressed_size, &chunk.name)?;
    decode_plain_utf8(&page, num_values, &chunk.name)
}

fn parse_parquet_footer(data: &[u8]) -> Result<Vec<RowGroupMeta>, String> {
    if data.len() < 12 || &data[..4] != b"PAR1" || &data[data.len() - 4..] != b"PAR1" {
        return Err("parquet shard is not framed as Parquet".to_owned());
    }
    let footer_bytes: [u8; 4] = data[data.len() - 8..data.len() - 4]
        .try_into()
        .map_err(|_| "parquet shard has invalid footer slice".to_owned())?;
    let footer_len = u32::from_le_bytes(footer_bytes) as usize;
    let footer_start = data
        .len()
        .checked_sub(8 + footer_len)
        .ok_or_else(|| "parquet shard has invalid footer length".to_owned())?;
    let footer_slice = &data[footer_start..data.len() - 8];
    let (_, fields) = parse_compact_struct(footer_slice, 0)?;
    let Some(CompactVal::List(rg_vals)) = fields.get(&4) else {
        return Ok(Vec::new());
    };
    let mut row_groups = Vec::with_capacity(rg_vals.len());
    for rg_val in rg_vals {
        let CompactVal::Struct(rg_fields) = rg_val else {
            continue;
        };
        let num_rows = rg_fields
            .get(&3)
            .and_then(CompactVal::as_usize)
            .unwrap_or(0);
        let mut columns = Vec::new();
        if let Some(CompactVal::List(chunk_vals)) = rg_fields.get(&1) {
            for chunk_val in chunk_vals {
                let CompactVal::Struct(chunk_fields) = chunk_val else {
                    continue;
                };
                let file_offset = chunk_fields
                    .get(&2)
                    .and_then(CompactVal::as_usize)
                    .unwrap_or(0);
                let Some(CompactVal::Struct(meta_fields)) = chunk_fields.get(&3) else {
                    continue;
                };
                let name = match meta_fields.get(&3) {
                    Some(CompactVal::List(path_parts)) => path_parts
                        .first()
                        .and_then(CompactVal::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    _ => String::new(),
                };
                if name.is_empty() {
                    continue;
                }
                let data_page_offset = meta_fields
                    .get(&9)
                    .and_then(CompactVal::as_usize)
                    .unwrap_or(file_offset);
                columns.push(ColumnChunkMeta {
                    name,
                    data_page_offset,
                });
            }
        }
        row_groups.push(RowGroupMeta { num_rows, columns });
    }
    Ok(row_groups)
}

fn decode_page_bytes(raw: &[u8], uncompressed_size: usize, col: &str) -> Result<Vec<u8>, String> {
    if raw.starts_with(&[0x1f, 0x8b]) {
        let mut dec = GzDecoder::new(raw);
        let mut buf = Vec::with_capacity(uncompressed_size);
        dec.read_to_end(&mut buf)
            .map_err(|e| format!("parquet gzip decode {col}: {e}"))?;
        Ok(buf)
    } else {
        Ok(raw.to_vec())
    }
}

fn decode_plain_utf8(page: &[u8], num_values: usize, col: &str) -> Result<Vec<String>, String> {
    let mut pos = 0usize;
    let mut vals = Vec::with_capacity(num_values);
    for _ in 0..num_values {
        let len_bytes: [u8; 4] = page
            .get(pos..pos + 4)
            .ok_or_else(|| format!("parquet truncated len in {col}"))?
            .try_into()
            .map_err(|_| format!("parquet invalid len slice in {col}"))?;
        let len = u32::from_le_bytes(len_bytes) as usize;
        let s = std::str::from_utf8(
            page.get(pos + 4..pos + 4 + len)
                .ok_or_else(|| format!("parquet truncated utf8 in {col}"))?,
        )
        .map_err(|e| format!("parquet invalid utf8 in {col}: {e}"))?;
        vals.push(s.to_owned());
        pos += 4 + len;
    }
    Ok(vals)
}

fn parse_page_header(data: &[u8], start: usize) -> Result<(usize, usize, usize, usize), String> {
    let (end, fields) = parse_compact_struct(data, start)?;
    let uncompressed = fields.get(&2).and_then(CompactVal::as_usize).unwrap_or(0);
    let compressed = fields.get(&3).and_then(CompactVal::as_usize).unwrap_or(0);
    let num_values = fields
        .get(&5)
        .and_then(|v| match v {
            CompactVal::Struct(s) => s.get(&1).and_then(CompactVal::as_usize),
            _ => None,
        })
        .unwrap_or(0);
    Ok((end, uncompressed, compressed, num_values))
}

enum CompactVal {
    Int(i64),
    Bytes(Vec<u8>),
    Struct(HashMap<u16, CompactVal>),
    List(Vec<CompactVal>),
    Other,
}

impl CompactVal {
    fn as_usize(&self) -> Option<usize> {
        match self {
            Self::Int(v) => usize::try_from(*v).ok(),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Bytes(b) => std::str::from_utf8(b).ok(),
            _ => None,
        }
    }
}

fn read_varint(data: &[u8], mut pos: usize) -> Result<(u64, usize), String> {
    let mut val = 0u64;
    let mut shift = 0u32;
    loop {
        let b = *data
            .get(pos)
            .ok_or_else(|| "parquet varint EOF".to_owned())?;
        pos += 1;
        val |= u64::from(b & 0x7f) << shift;
        if (b & 0x80) == 0 {
            return Ok((val, pos));
        }
        shift += 7;
        if shift >= 64 {
            return Err("parquet varint overflow".to_owned());
        }
    }
}

fn unzigzag(n: u64) -> i64 {
    ((n >> 1) as i64) ^ -((n & 1) as i64)
}

fn parse_compact_struct(
    data: &[u8],
    mut pos: usize,
) -> Result<(usize, HashMap<u16, CompactVal>), String> {
    let mut fields = HashMap::new();
    let mut last_id = 0u16;
    loop {
        let header = *data
            .get(pos)
            .ok_or_else(|| "parquet struct EOF".to_owned())?;
        pos += 1;
        if header == 0 {
            return Ok((pos, fields));
        }
        let delta = u16::from((header >> 4) & 0x0f);
        let ftype = header & 0x0f;
        let fid = if delta == 0 {
            let (raw, next) = read_varint(data, pos)?;
            pos = next;
            u16::try_from(unzigzag(raw)).map_err(|_| "parquet field id out of range".to_owned())?
        } else {
            last_id + delta
        };
        last_id = fid;
        let (val, next) = parse_compact_val(data, pos, ftype)?;
        pos = next;
        fields.insert(fid, val);
    }
}

fn parse_compact_val(data: &[u8], pos: usize, ftype: u8) -> Result<(CompactVal, usize), String> {
    match ftype {
        1 | 2 => Ok((CompactVal::Other, pos)),
        3 => Ok((CompactVal::Other, pos + 1)),
        4..=6 => {
            let (raw, next) = read_varint(data, pos)?;
            Ok((CompactVal::Int(unzigzag(raw)), next))
        }
        7 => Ok((CompactVal::Other, pos + 8)),
        8 => {
            let (len, next) = read_varint(data, pos)?;
            let len = usize::try_from(len).map_err(|_| "parquet binary len overflow".to_owned())?;
            let end = next
                .checked_add(len)
                .ok_or_else(|| "parquet binary len overflow".to_owned())?;
            let bytes = data
                .get(next..end)
                .ok_or_else(|| "parquet binary EOF".to_owned())?
                .to_vec();
            Ok((CompactVal::Bytes(bytes), end))
        }
        9 | 10 => {
            let b = *data.get(pos).ok_or_else(|| "parquet list EOF".to_owned())?;
            let mut p = pos + 1;
            let elem_type = b & 0x0f;
            let count = if (b >> 4) == 0x0f {
                let (c, next) = read_varint(data, p)?;
                p = next;
                usize::try_from(c).map_err(|_| "parquet list len overflow".to_owned())?
            } else {
                usize::from(b >> 4)
            };
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                let (item, next) = parse_compact_val(data, p, elem_type)?;
                p = next;
                items.push(item);
            }
            Ok((CompactVal::List(items), p))
        }
        12 => {
            let (next, s) = parse_compact_struct(data, pos)?;
            Ok((CompactVal::Struct(s), next))
        }
        other => Err(format!("unsupported parquet thrift type {other}")),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use canopi_types::species::{Sort, SpeciesFilter, SpeciesSearchRequest};

    use super::super::species_parquet_adapter::ParquetCatalogHandle;
    use super::super::species_parquet_catalog::ParquetSpeciesCatalog;

    #[test]
    fn cross_engine_parquet_parity_fixture_matches_expected_results() {
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("desktop has repo root parent")
            .to_path_buf();
        let fixture_dir = repo_root.join("canopi-types/fixtures/parquet-parity");
        let expected: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(fixture_dir.join("expected-results.json"))
                .expect("read expected-results.json"),
        )
        .expect("parse expected-results.json");

        let species_path = fixture_dir.join("species/species-0000.parquet");
        let names_en_path = fixture_dir.join("names/names-en.parquet");
        let names_fr_path = fixture_dir.join("names/names-fr.parquet");
        let catalog = ParquetSpeciesCatalog::load_from_parquet_shards(
            &[species_path.as_path()],
            &[names_en_path.as_path(), names_fr_path.as_path()],
        )
        .expect("load shared parquet parity fixture");

        for case in expected["queries"].as_array().expect("queries array") {
            let name = case["name"].as_str().expect("case name");
            let query = case["query"].as_str().expect("case query");
            let locale = case["locale"].as_str().expect("case locale");
            let expected_slugs: Vec<&str> = case["expected_slugs"]
                .as_array()
                .expect("expected_slugs array")
                .iter()
                .map(|v| v.as_str().expect("slug string"))
                .collect();
            let hits = catalog.search(query, locale, 10);
            let actual_slugs: Vec<&str> = hits.iter().map(|h| h.slug.as_str()).collect();
            assert_eq!(
                actual_slugs, expected_slugs,
                "Desktop parity mismatch on {name}"
            );
        }

        let apple = catalog
            .species()
            .iter()
            .find(|s| s.id == "species-apple")
            .expect("species-apple present in parity fixture");
        let expected_apple = &expected["cards"]["species-apple"];
        assert_eq!(
            apple.canonical_name,
            expected_apple["scientific_name"].as_str().unwrap()
        );
        assert_eq!(
            apple.default_common_name.as_deref(),
            expected_apple["common_name_en"].as_str()
        );
        assert_eq!(
            apple.meta.height_max_m.map(f64::from),
            expected_apple["height_max_m"].as_f64()
        );

        let handle =
            ParquetCatalogHandle::open_dir(&fixture_dir).expect("open ParquetCatalogHandle");
        let browse = handle.search_species(
            &SpeciesSearchRequest {
                text: String::new(),
                filters: SpeciesFilter::default(),
                cursor: None,
                limit: 10,
                sort: Sort::Recommended,
                locale: "en".to_owned(),
                include_total: true,
            },
            &HashSet::new(),
        );
        let browse_slugs: Vec<&str> = browse.items.iter().map(|i| i.slug.as_str()).collect();
        assert_eq!(
            browse_slugs,
            vec!["malus-domestica", "melissa-officinalis"],
            "ParquetCatalogHandle Recommended browse order mismatch"
        );
        assert_eq!(
            browse.items[0].canonical_name,
            expected_apple["scientific_name"].as_str().unwrap()
        );
        assert_eq!(
            browse.items[0].height_max_m.map(f64::from),
            expected_apple["height_max_m"].as_f64()
        );
    }
}
