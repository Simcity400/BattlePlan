
use std::{collections::HashMap, io};

use content_reader_layers::ResolvedLayers;
use content_reader_parser::fields::invalid;
use content_reader_key_names::terrain::DefaultMap;

pub fn read_authored(
    layers: &ResolvedLayers,
    default_map: &DefaultMap,
) -> io::Result<Option<content_reader_layers::content::Bytes>> {
    let Some(path) = authored_path(default_map) else {
        return Ok(None);
    };
    match layers.read(&path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                && !layers.paths().map_or(true, |mut paths| {
                    paths.any(|known| known.eq_ignore_ascii_case(path.as_bytes()))
                }) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn authored_path(default_map: &DefaultMap) -> Option<String> {
    default_map.file("adjacencies").ok()
}

fn append(lists: &mut [Vec<u32>], source: u32, target: u32) {
    let list = &mut lists[source as usize];
    if !list.contains(&target) {
        list.push(target);
    }
}

fn append_pair(lists: &mut [Vec<u32>], source: u32, target: u32) {
    if target != 0 && source != target && !lists[source as usize].contains(&target) {
        append(lists, target, source);
        append(lists, source, target);
    }
}

pub fn raster(width: usize, height: usize, ids: &[u32], count: usize) -> io::Result<Vec<Vec<u32>>> {
    if width == 0
        || height == 0
        || width.checked_mul(height) != Some(ids.len())
        || ids.iter().any(|&id| id as usize >= count)
    {
        return Err(invalid(
            "adjacency raster dimensions or province identities are invalid",
        ));
    }
    let mut lists = vec![Vec::new(); count];
    let at = |x: usize, y: usize| ids[y * width + x];
    for y in 0..height {
        for x in 0..width {
            let source = at(x, y);
            if source == 0 {
                continue;
            }
            let right_x = if x + 1 == width { 0 } else { x + 1 };
            let left_x = if x == 0 { width - 1 } else { x - 1 };
            let right = at(right_x, y);
            let next = if y + 1 < height { at(x, y + 1) } else { 0 };
            let left = at(left_x, y);
            let previous = if y > 0 { at(x, y - 1) } else { 0 };
            for target in [right, next, left, previous] {
                append_pair(&mut lists, source, target);
            }
            let diagonal = if y + 1 < height {
                at(right_x, y + 1)
            } else {
                0
            };
            let four = [source, right, next, diagonal];
            if four.iter().all(|&id| id != 0)
                && (0..4).all(|a| (a + 1..4).all(|b| four[a] != four[b]))
            {
                append_pair(&mut lists, source, diagonal);
            }
        }
    }
    Ok(lists)
}

pub fn append_authored(
    lists: &mut [Vec<u32>],
    kinds: &mut HashMap<(u32, u32), (u8, i32)>,
    authored: &[u8],
) -> io::Result<()> {
    let count = lists.len();
    for row in crate::adjacencies::parse(authored)? {
        let (source, target) = (row.from, row.to);
        if source as usize >= count || target == 0 || target as usize >= count {
            return Err(invalid(format!(
                "authored adjacency {source};{target} names an unknown province"
            )));
        }
        append(lists, source, target);
        append(lists, target, source);
        kinds.insert((source, target), (row.kind, row.through));
        kinds.insert((target, source), (row.kind, row.through));
    }
    Ok(())
}
