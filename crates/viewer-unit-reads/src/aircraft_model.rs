use viewer_foundation::tables::whole_rows;
use replay_data::{rows::VariantDefinitionRow, rows::WingEquipmentRow, rows::tables};
use replay_frame::frame::DecodedSource;

pub type Selected = Result<Option<String>, String>;

pub fn primary(rows: &[WingEquipmentRow], wing: u64) -> Option<u64> {
    let mut best: Option<&WingEquipmentRow> = None;
    for row in rows.iter().filter(|row| row.wing == wing) {
        if best.is_none_or(|old| {
            row.amount_raw > old.amount_raw
                || (row.amount_raw == old.amount_raw && row.ordinal < old.ordinal)
        }) {
            best = Some(row);
        }
    }
    best.map(|row| row.variant)
}

pub fn wing_primary(frame: &dyn DecodedSource, wing: u64) -> Result<Option<u64>, String> {
    Ok(primary(
        whole_rows::<tables::WingEquipment>(frame)?,
        wing,
    ))
}

pub fn resolve_lazy(
    variant: &VariantDefinitionRow,
    dlc_mask: u32,
    designer: &dyn Fn() -> Result<Option<String>, String>,
    graphical: &dyn Fn() -> Result<Option<String>, String>,
    prefixed: &dyn Fn() -> Result<Option<String>, String>,
    declared: &dyn Fn(&str) -> bool,
) -> Result<Option<String>, String> {
    if dlc_mask & 0x100 != 0
        && let Some(name) = designer()?
        && declared(&name)
    {
        return Ok(Some(name));
    }
    let saved = std::str::from_utf8(&variant.explicit_entity)
        .map_err(|_| format!("equipment variant {} saved model is not text", variant.id))?;
    if !saved.is_empty() && declared(saved) {
        return Ok(Some(saved.to_owned()));
    }
    if dlc_mask & 0x100 != 0
        && let Some(name) = graphical()?
    {
        return Ok(declared(&name).then_some(name));
    }
    prefixed()
}


pub fn prefixed(
    cosmetic: &dyn Fn() -> Result<String, String>,
    tag: &dyn Fn() -> Result<String, String>,
    key: &dyn Fn(usize) -> Result<String, String>,
    declared: &dyn Fn(&str) -> bool,
) -> Result<Option<String>, String> {
    for prefix in 0..3 {
        let prefix = match prefix {
            0 => {
                let value = cosmetic()?;
                if value.is_empty() {
                    continue;
                }
                Some(value)
            }
            1 => Some(tag()?),
            _ => None,
        };
        for index in 0..3 {
            let key = key(index)?;
            let name = match &prefix {
                Some(prefix) => format!("{prefix}_{key}_entity"),
                None => format!("{key}_entity"),
            };
            if declared(&name) {
                return Ok(Some(name));
            }
        }
    }
    Ok(None)
}


