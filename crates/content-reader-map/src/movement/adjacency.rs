
use std::{collections::HashMap, io};

use content_reader_layers::ResolvedLayers;
use content_reader_parser::fields::invalid;
use crate::terrain::DefaultMap;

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
