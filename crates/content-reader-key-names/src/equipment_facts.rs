use std::io;

use crate::{equipment::Database, unit_leader::needs::SubUnitNeeds};
use content_reader_layers::ResolvedLayers;
use content_reader_layers::content::facts::{self, Input, put_bytes, put_u32};

pub fn gather(layers: &ResolvedLayers) -> Result<Vec<u8>, String> {
    let database = Database::load_complete(layers)
        .map_err(|error| format!("the equipment database cannot be read: {error}"))?;
    let needs = SubUnitNeeds::read(layers, &database)
        .map_err(|error| format!("the sub-unit needs cannot be read: {error}"))?;
    encode_needs(&needs)
}

pub fn sub_unit_needs(pack: &facts::Pack) -> Result<SubUnitNeeds, String> {
    decode_needs(&pack.equipment_section()?)
        .map_err(|error| format!("the recording's sub-unit needs cannot be read: {error}"))
}

pub fn encode_needs(needs: &SubUnitNeeds) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut write = || -> io::Result<()> {
        put_u32(&mut out, facts::count(needs.needs.len())?);
        for (key, need) in &needs.needs {
            put_bytes(&mut out, key.as_bytes())?;
            put_u32(&mut out, facts::count(need.len())?);
            for (archetype, amount) in need {
                put_bytes(&mut out, archetype.as_bytes())?;
                out.extend_from_slice(&amount.to_le_bytes());
            }
        }
        put_u32(&mut out, facts::count(needs.dropped.len())?);
        for dropped in &needs.dropped {
            put_bytes(&mut out, dropped.as_bytes())?;
        }
        Ok(())
    };
    write().map_err(|error| format!("the sub-unit needs cannot be packed: {error}"))?;
    Ok(out)
}

pub fn decode_needs(bytes: &[u8]) -> io::Result<SubUnitNeeds> {
    let mut input = Input(bytes);
    let mut out = SubUnitNeeds::default();
    for _ in 0..counted(&mut input)? {
        let key = input.string()?;
        let mut need = Vec::new();
        for _ in 0..counted(&mut input)? {
            let archetype = input.string()?;
            need.push((
                archetype,
                i64::from_le_bytes(input.take(8)?.try_into().expect("eight bytes")),
            ));
        }
        out.needs.insert(key, need);
    }
    for _ in 0..counted(&mut input)? {
        out.dropped.push(input.string()?);
    }
    finished(&input)?;
    Ok(out)
}

fn counted(input: &mut Input<'_>) -> io::Result<usize> {
    let count = input.u32()? as usize;
    if count > input.0.len() / 4 + 1 {
        return Err(content_reader_parser::fields::invalid(
            "an equipment fact counts more entries than it holds",
        ));
    }
    Ok(count)
}

fn finished(input: &Input<'_>) -> io::Result<()> {
    if input.0.is_empty() {
        Ok(())
    } else {
        Err(content_reader_parser::fields::invalid(
            "an equipment fact runs past its entries",
        ))
    }
}
