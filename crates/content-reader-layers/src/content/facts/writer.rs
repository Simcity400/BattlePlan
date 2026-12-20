use super::*;
use crate::content::ResolvedLayers;
use std::{collections::BTreeMap, io::Write};

pub(super) const LEVEL: i32 = 19;

#[derive(Clone, Debug, Default)]
pub struct WriteStats {
    pub files: usize,
    pub raw_bytes: u64,
    pub pack_bytes: u64,
    pub cached_chunks: usize,
    pub chunks: usize,
    pub withheld_layers: usize,
    pub held_bytes: u64,
}

pub struct Source<'a> {
    pub layers: &'a ResolvedLayers,
    pub withheld: BTreeMap<usize, String>,
    pub loaded: replay_identity::Loaded,
}

pub fn write_manifest_only(
    source: &Source<'_>,
    identity: &Identity,
    executable: Result<Vec<u8>, String>,
    equipment_reason: &str,
) -> io::Result<(Vec<u8>, WriteStats)> {
    let mut pack = Vec::new();
    let stats = write_manifest_only_to(source, identity, executable, equipment_reason, &mut pack)?;
    Ok((pack, stats))
}

pub fn write_manifest_only_to(
    source: &Source<'_>,
    identity: &Identity,
    executable: Result<Vec<u8>, String>,
    equipment_reason: &str,
    out: &mut dyn Write,
) -> io::Result<WriteStats> {
    let mut planned = Vec::new();
    for (index, layer) in source.layers.layers.iter().enumerate() {
        if matches!(layer.role, LayerRole::UserDirectory | LayerRole::Visual) {
            continue;
        }
        planned.push((index, layer));
    }
    let mut head = Vec::new();
    put_u32(&mut head, INSTALL_BACKED_POLICY);
    head.extend_from_slice(&identity.exe_hash);
    head.extend_from_slice(&identity.vanilla_hash);
    put_bytes(&mut head, identity.language.as_bytes())?;
    put_u32(&mut head, count(planned.len())?);
    let mut withheld_layers = 0usize;
    for &(index, layer) in &planned {
        head.push(layer.role.byte());
        put_bytes(&mut head, layer.id.as_bytes())?;
        head.push(u8::from(matches!(layer.source, LayerSource::Archive(_))));
        head.extend_from_slice(&layer_identity_hash(layer, identity)?);
        put_u32(&mut head, count(layer.replace_paths.len())?);
        for path in &layer.replace_paths {
            put_bytes(&mut head, path)?;
        }
        match layer.dlc_name()? {
            Some(name) => {
                head.push(1);
                put_bytes(&mut head, name.as_bytes())?;
            }
            None => head.push(0),
        }
        match source.withheld.get(&index) {
            Some(reason) => {
                withheld_layers += 1;
                head.push(1);
                put_bytes(&mut head, reason.as_bytes())?;
            }
            None => {
                head.push(0);
                put_u32(&mut head, 0);
            }
        }
    }
    let equipment: Result<u32, String> = Err(equipment_reason.to_owned());
    let pack = prefix(&head, &[], &[], &executable, &equipment, LEVEL)?;
    out.write_all(&pack)?;
    Ok(WriteStats {
        files: 0,
        raw_bytes: 0,
        pack_bytes: pack.len() as u64,
        cached_chunks: 0,
        chunks: 0,
        withheld_layers,
        held_bytes: pack.len() as u64,
    })
}

pub(super) fn prefix(
    head: &[u8],
    files: &[FileEntry],
    chunks: &[(usize, usize)],
    executable: &Result<Vec<u8>, String>,
    equipment: &Result<u32, String>,
    level: i32,
) -> io::Result<Vec<u8>> {
    let mut manifest = head.to_vec();
    put_u32(&mut manifest, count(files.len())?);
    for file in files {
        manifest.extend_from_slice(&file.digest);
        manifest.extend_from_slice(&file.offset.to_le_bytes());
        manifest.extend_from_slice(&file.length.to_le_bytes());
    }
    put_u32(&mut manifest, count(chunks.len())?);
    for (raw, compressed) in chunks {
        put_u32(&mut manifest, count(*compressed)?);
        put_u32(&mut manifest, count(*raw)?);
    }
    match executable {
        Ok(bytes) => {
            manifest.push(0);
            put_bytes(&mut manifest, bytes)?;
        }
        Err(reason) => {
            manifest.push(1);
            put_bytes(&mut manifest, reason.as_bytes())?;
        }
    }
    match equipment {
        Ok(needs) => {
            manifest.push(0);
            put_u32(&mut manifest, EQUIPMENT_VERSION);
            put_u32(&mut manifest, *needs);
        }
        Err(reason) => {
            manifest.push(1);
            put_bytes(&mut manifest, reason.as_bytes())?;
        }
    }
    let packed_manifest = zstd::bulk::compress(&manifest, level)?;
    let mut pack = Vec::with_capacity(14 + packed_manifest.len());
    pack.extend_from_slice(MAGIC);
    pack.extend_from_slice(&VERSION.to_le_bytes());
    put_u32(&mut pack, count(packed_manifest.len())?);
    put_u32(&mut pack, count(manifest.len())?);
    pack.extend_from_slice(&packed_manifest);
    Ok(pack)
}

pub(super) fn layer_identity_hash(layer: &ResolvedLayer, identity: &Identity) -> io::Result<[u8; 32]> {
    Ok(match layer.role {
        LayerRole::Dlc => identity
            .dlc
            .iter()
            .find(|dlc| dlc.id == layer.id)
            .map(|dlc| dlc.hash)
            .ok_or_else(|| invalid(format!("DLC {} is not in the recording's identity", layer.id)))?,
        LayerRole::Mod => identity
            .mods
            .iter()
            .find(|layer_mod| crate::content::same_mod_id(&layer_mod.id, &layer.id))
            .map(|layer_mod| layer_mod.hash)
            .ok_or_else(|| invalid(format!("Mod {} is not in the recording's identity", layer.id)))?,
        _ => crate::content::layer_hash(&layer.hashes)?,
    })
}
