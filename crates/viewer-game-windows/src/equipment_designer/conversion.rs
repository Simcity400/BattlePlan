use super::{
    Database, DesignInputs, DesignerKind, EditInputs, EquipmentDesignData, Recorded, VariantDefinitionRow,
    country_links, country_modifier, defines, design_parts, slice_by_variant, spell, tables,
};
use content_reader_key_names::equipment::{Assignment, StatValue};
use content_reader_parser::parser::c_string;
use content_reader_script::equipment_stats::BUILD_COST_IC_STAT as IC;

#[derive(Clone, Debug, Hash)]
pub(super) struct Cost {
    pub value: i64,
    pub source: String,
}

fn ic(values: &[StatValue]) -> i64 {
    values.iter().find(|value| value.index == IC).map_or(0, |value| value.value)
}

fn multiplier(parts: &DesignInputs, db: &Database) -> Result<i64, String> {
    // Conversion uses the raw module multipliers, before the chassis's production scaling.
    let mut total = parts.bonuses.iter().flatten().chain(&parts.organisation)
        .filter(|(index, _)| *index == IC).map(|(_, value)| value).sum::<i64>();
    for (name, level) in &parts.upgrades {
        let stats = db.upgrade_stats(name).ok_or_else(|| format!("Unknown upgrade {name}"))?;
        total += ic(&stats.multiply) * i64::from(*level);
    }
    for name in &parts.modules {
        let stats = db.module_stats(name).ok_or_else(|| format!("Unknown module {name}"))?;
        total += ic(&stats.multiply);
    }
    Ok(total)
}

fn valid(source: &VariantDefinitionRow, inputs: &EditInputs<'_>) -> Result<bool, String> {
    let name = |token| spell(inputs.lexical, token).ok_or_else(|| format!("Unrecorded source token {token}"));
    let key = name(source.equipment_token)?;
    let db = inputs.equipment_db;
    let kind = db.named(&key).ok_or_else(|| format!("Unknown source equipment {key}"))?;
    let modules = inputs.frame.complete::<tables::VariantModules>().map_err(|why| why.to_string())?;
    let slots = slice_by_variant(modules, source.id, |row| row.variant).iter().map(|row| {
        let module = (row.definition_active != 0).then(|| name(row.definition_token)).transpose()?;
        Ok((name(row.slot)?, module))
    }).collect::<Result<Vec<_>, String>>()?;
    let assignments: Vec<_> = slots.iter().map(|(slot, module)| Assignment {
        slot: slot.as_bytes(), module: module.as_deref().unwrap_or_default().as_bytes(), active: module.is_some(),
    }).collect();
    Ok(db.validate_modules(kind, &assignments)?.problems.is_empty())
}

fn source<'a>(data: &EquipmentDesignData, inputs: &'a EditInputs<'_>) -> Result<Option<&'a VariantDefinitionRow>, String> {
    let rows = inputs.frame.complete::<tables::VariantDefinitions>().map_err(|why| why.to_string())?;
    let lookup = |id| rows.binary_search_by_key(&id, |row| row.id).ok().map(|at| &rows[at]);
    let root = |mut id| {
        let mut seen = std::collections::BTreeSet::new();
        while seen.insert(id) {
            let row = lookup(id)?;
            let Recorded::Value(state) = &row.design else { return None };
            let Some(parent) = state.parent else { return Some(id) };
            id = parent;
        }
        None
    };
    let current = inputs.definition;
    let state = inputs.design_state.ok_or("The original design is not recorded")?;
    let links = country_links(inputs.frame, current.creator_link)?;
    if valid(current, inputs)? {
        if data.editing.edit.edited() {
            return Ok(Some(current));
        }
        if let Some(parent) = state.parent.and_then(lookup)
            && links.contains(&parent.creator_link) && valid(parent, inputs)?
        {
            return Ok(Some(parent));
        }
    }
    // The designer walks the primary roster backwards, preferring the same role.
    let roster = inputs.frame.complete::<tables::AvailableEquipmentVariants>().map_err(|why| why.to_string())?;
    let family = root(current.id);
    let mut fallback = None;
    for entry in roster.iter().rev().filter(|entry| entry.roster_kind == 0 && links.contains(&entry.country)) {
        let Some(candidate) = lookup(entry.variant).filter(|row| row.id != current.id) else { continue };
        let related = family.is_some() && family == root(candidate.id);
        let listed = spell(inputs.lexical, candidate.equipment_token).is_some_and(|key| {
            let counterpart = inputs.equipment_db.named(&key).is_some_and(|other| {
                !std::ptr::eq(other, inputs.equipment) && (other.duplicate || inputs.equipment.duplicate)
                    && other.family == inputs.equipment.family
            });
            counterpart || inputs.equipment.can_convert_from.iter().any(|name| name.eq_ignore_ascii_case(key.as_bytes()))
        });
        if (related || listed) && valid(candidate, inputs)? {
            if candidate.classifier_flags == data.category_mask {
                return Ok(Some(candidate));
            }
            fallback.get_or_insert(candidate);
        }
    }
    Ok(fallback)
}

fn recorded(source: &VariantDefinitionRow, inputs: &EditInputs<'_>) -> Result<(DesignInputs, i64), String> {
    let Recorded::Value(state) = &source.design else { return Err("The source design is not recorded".to_owned()) };
    let modules = inputs.frame.complete::<tables::VariantModules>().map_err(|why| why.to_string())?;
    let upgrades = inputs.frame.complete::<tables::VariantUpgrades>().map_err(|why| why.to_string())?;
    let name = |token| spell(inputs.lexical, token).ok_or_else(|| format!("Unrecorded source token {token}"));
    let slots = slice_by_variant(modules, source.id, |row| row.variant).iter()
        .filter(|row| row.definition_active != 0)
        .map(|row| Ok((name(row.slot)?, name(row.definition_token)?)))
        .collect::<Result<_, String>>()?;
    let levels = slice_by_variant(upgrades, source.id, |row| row.variant).iter()
        .map(|row| Ok((name(row.definition_token as u32)?.to_ascii_lowercase(), row.level)))
        .collect::<Result<_, String>>()?;
    Ok((design_parts(inputs, state, slots, levels, None)?, state.build_cost))
}

fn scaled(value: i64, factor: i64) -> i64 {
    value.wrapping_mul(factor) / 100_000
}

pub(super) fn cost(data: &EquipmentDesignData, target: &DesignInputs, inputs: &EditInputs<'_>) -> Result<Option<Cost>, String> {
    let EditInputs { frame, lexical, definition, equipment_db: db, .. } = *inputs;
    let Some(source) = source(data, inputs)? else { return Ok(None) };
    let (original, mut retained) = recorded(source, inputs)?;
    let old = multiplier(&original, db)?;
    let new = multiplier(target, db)?;
    let rules = defines::for_layers(inputs.layers).map_err(|why| why.to_string())?;
    let rule = |key| rules.fixed5("NProduction", key).map_err(|why| why.to_string());
    let modifier = |key| country_modifier(frame, lexical, definition.creator_link, key, false);
    let (base, refit) = if data.kind == DesignerKind::Ship {
        (rule("BASE_NAVAL_EQUIPMENT_CONVERSION_IC_COST_FACTOR")?, modifier("refit_ic_cost")?)
    } else {
        let speed = rule("CONVERSION_SPEED_BONUS")? + modifier("equipment_conversion_speed")?;
        ((rule("BASE_LAND_EQUIPMENT_CONVERSION_IC_COST_FACTOR")? - speed).max(0), 0)
    };
    let mut converted = scaled(inputs.equipment.stats[IC], base);
    let mut added = 0;
    let mut removed = 0;
    let module = |name: &str| db.module_design(name).ok_or_else(|| format!("Unknown module {name}"));
    let price = |name: &str| db.module_stats(name).map(|stats| ic(&stats.add)).ok_or_else(|| format!("Unknown module {name}"));
    for (slot, _) in &data.module_slots {
        let fitted = |parts: &DesignInputs| parts.slots.iter().position(|(key, _)| key == slot);
        let before = fitted(&original).map(|at| &original.slots[at].1);
        let after = fitted(target).map(|at| &target.slots[at].1);
        if before == after {
            continue;
        }
        if let Some(from) = before {
            retained -= scaled(price(from)?, 100_000 + old);
            let previous = module(from)?;
            if let Some(to) = after
                && let Some(conversion) = module(to)?.conversion_from(from.as_bytes(), previous)
            {
                converted += conversion.cost_ic.clone()?;
                continue;
            }
            removed += previous.dismantle_cost_ic.clone().transpose()?.unwrap_or(0);
        }
        if let Some(to) = after {
            added += price(to)?;
        }
    }
    for (name, level) in &target.upgrades {
        let initial = original.upgrades.iter().find(|(key, _)| key == name).map_or(0, |(_, level)| *level);
        if *level > initial {
            let stats = db.upgrade_stats(name).ok_or_else(|| format!("Unknown upgrade {name}"))?;
            added += ic(&stats.add) * i64::from(level - initial);
        }
    }
    // The game rounds and clamps each cost pool separately before charging for retained work.
    let factor = 100_000 + new + refit;
    let value = scaled(converted, factor).max(0) + scaled(added, factor).max(0)
        + scaled(removed, 100_000 + refit).max(0) + scaled(retained, (new - old).max(0));
    let mut name = String::from_utf8_lossy(c_string(&source.display_name)).into_owned();
    if name.is_empty() {
        name = spell(lexical, source.equipment_token).ok_or("The conversion source has no name")?;
    }
    Ok(Some(Cost { value, source: name }))
}
