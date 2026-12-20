use super::{
    Assets, Database, DecodedFrame, DesignerKind, EquipmentDesignData, GameWindowError, Localisation,
    ResolvedLayers, VariantDefinitionRow, add_sprite, c_string, edit, loc_or, localised_stat, native, spell, stat_metadata, tables,
};
use crate::{compose::{collect_template_assets, set_frame_by_name, set_sprite_by_name}, designer_menu::{Action, Item, Menu}};
use game_base::modifiers::{Shown, Tone};
use std::collections::BTreeMap;

const GRID: &str = "info/adjuster_stats/stats_grid";
const SEA: &str = "designer_adjuster_entry_with_modifier";
const AIR: &str = "designer_adjuster_entry";

#[derive(Hash)]
pub(super) struct Entry {
    name: String,
    sprite: String,
    lines: Vec<String>,
    signs: [i64; 3],
}

fn modifier(frame: &DecodedFrame, loc: &Localisation, term: &content_reader_script::modifiers::Modifier) -> Result<(String, i64), String> {
    let lexical = frame.complete::<tables::LexicalTokens>().map_err(|why| why.to_string())?;
    let definitions = frame.complete::<tables::ModifierDefinitions>().map_err(|why| why.to_string())?;
    let definition = definitions.iter().find(|row| spell(lexical, row.token).is_some_and(|token| token.eq_ignore_ascii_case(&term.name)))
        .ok_or_else(|| format!("Unknown naval terrain modifier {}", term.name))?;
    let name = loc_or(loc, &String::from_utf8_lossy(c_string(&definition.name_key)));
    let (text, tone) = match game_base::modifiers::shown(definition.flags, definition.precision, definition.precision, term.value, true, false) {
        Shown::Number { text, tone } => (text, tone),
        Shown::YesNo { yes, tone } => (loc_or(loc, if yes { "YES" } else { "NO" }), tone),
    };
    let (colour, weight) = match tone {
        Tone::Good => ('G', term.value.abs()),
        Tone::Bad => ('R', -term.value.abs()),
        Tone::Neutral => ('Y', 0),
    };
    Ok((format!("{name} {}", edit::coloured(colour, &text)), weight))
}

pub(super) fn sea(data: &EquipmentDesignData, frame: &DecodedFrame, layers: &ResolvedLayers, loc: &Localisation, warnings: &mut Vec<String>) -> Result<Vec<Entry>, String> {
    let unit = data.subunit.as_ref().ok_or("No sub-unit for this hull")?.as_ref().map_err(Clone::clone)?;
    let terrain = content_reader_map::terrain::read_definitions(layers).map_err(|why| why.to_string())?;
    let mut entries = Vec::new();
    for category in terrain.categories.iter().filter(|category| category.naval) {
        let key = String::from_utf8_lossy(&category.name);
        let mut effects = category.common_adjuster;
        let mut modifiers: Vec<_> = category.modifiers.listed().collect();
        for ((name, extra), class) in category.classes.iter().zip(&category.class_adjusters) {
            if name.eq_ignore_ascii_case(unit.key.as_bytes()) {
                effects.movement += class.movement;
                effects.attack += class.attack;
                effects.defence += class.defence;
                modifiers.extend(extra.listed());
            }
        }
        let mut lines = Vec::new();
        for (stat, value) in [("MOVEMENT", effects.movement), ("ATTACK", effects.attack), ("DEFENCE", effects.defence)] {
            if value != 0 {
                let label = format!("STAT_ADJUSTER_{stat}");
                let delta = localised_stat(loc, &format!("{label}_DIFF"), Some(value)).unwrap_or_else(|| super::format_percent_fixed5(value, 1));
                lines.push(format!("{}{delta}", loc_or(loc, &label)));
            }
        }
        let mut other = 0;
        let mut has_modifier = false;
        for term in modifiers {
            match modifier(frame, loc, term) {
                Ok((line, weight)) => {
                    lines.push(line);
                    other += weight;
                    has_modifier |= term.value != 0;
                }
                Err(why) => warnings.push(why),
            }
        }
        // RefreshIcons uses the weighted total. A nonempty tie is positive.
        if other == 0 && has_modifier {
            other = 1;
        }
        let combat = effects.attack + effects.defence;
        entries.push(Entry {
            name: loc_or(loc, &key), sprite: format!("GFX_adjuster_{key}_bg"), lines,
            signs: [effects.movement, if combat == 0 { effects.attack } else { combat }, other],
        });
    }
    Ok(entries)
}

pub(super) fn mission_deltas(state: &super::VariantDesignState) -> BTreeMap<u32, BTreeMap<usize, i64>> {
    // The mission values include the airframe's stats, before sub-unit bonuses.
    state.mission_stats.iter().filter(|group| group.mask != 0).map(|group| {
        let changes = group.stats.iter().map(|entry| {
            let index = entry.index as usize;
            (index, entry.value - super::equipment_of(state, index))
        }).collect();
        (group.mask, changes)
    }).collect()
}

// Stat groups in CDesignerAdjusterItem::RefreshIcons, in equipment stat order.
fn air_badge(index: usize) -> Option<usize> {
    match index {
        62 | 46 | 11 | 67 | 68 | 65 | 69 => Some(0),
        48 | 51 | 52 | 53 | 54 | 50 | 35 | 19 | 20 | 76 => Some(1),
        47 | 49 | 36 => Some(2),
        _ => None,
    }
}

pub(super) fn air(data: &EquipmentDesignData, definition: &VariantDefinitionRow, db: &Database, loc: &Localisation) -> Result<Vec<Entry>, String> {
    let missions = engine_executable::executable_tables::auxiliary_part(|tables| &tables.equipment_missions).map_err(|why| why.to_string())?;
    let mut enabled = definition.mission_mask;
    if !data.editing.edit.fit.is_empty() {
        let mut allowed = 0;
        for module in super::recorded_fit(&data.fitted_modules).values() {
            let design = db.module_design(module).ok_or_else(|| format!("Unknown aircraft module {module}"))?;
            for mission in &design.allow_missions {
                allowed |= content_reader_key_names::equipment::mission_mask(mission)?;
            }
        }
        enabled = allowed;
    }
    let mut entries = Vec::new();
    enabled &= !replay_data::rows::AIR_MISSION_TRAINING;
    let mut active: Vec<_> = missions.iter().copied().filter(|(_, mask)| enabled & mask != 0).collect();
    active.sort_by_key(|&(_, mask)| mask);
    for (key, mask) in active {
        let mut lines = Vec::new();
        let mut signs = [0; 3];
        let mut affected = [false; 3];
        for (_, group) in data.mission_deltas.iter().filter(|(group, _)| **group & mask != 0) {
            for (&index, &delta) in group {
                let Some(&(_, label, positive)) = stat_metadata().get(index) else { continue };
                if let Some(slot) = air_badge(index) {
                    affected[slot] = true;
                    signs[slot] += if positive == (delta > 0) { 1 } else { -1 };
                }
                let change = localised_stat(loc, &format!("{label}_DIFF"), Some(delta)).unwrap_or_else(|| super::format_fixed5(delta, 2));
                lines.push(format!("{}{change}", loc_or(loc, label)));
            }
        }
        for (value, touched) in signs.iter_mut().zip(affected) {
            if touched && *value == 0 {
                *value = 1;
            }
        }
        entries.push(Entry { name: edit::mission_name(loc, key.as_bytes()), sprite: format!("GFX_adjuster_{key}_bg"), lines, signs });
    }
    Ok(entries)
}

fn template(kind: DesignerKind) -> &'static str {
    if kind == DesignerKind::Ship { SEA } else { AIR }
}

pub(super) fn assets(kind: DesignerKind, entries: &[Entry], guis: &native::Guis, loc: &Localisation, assets: &mut Assets) {
    if entries.is_empty() {
        return;
    }
    collect_template_assets(guis, loc, &[template(kind)], assets);
    for entry in entries {
        add_sprite(assets, &entry.sprite);
    }
}

pub(super) fn show(menu: &mut Menu<'_>, kind: DesignerKind, entries: &[Entry]) -> Result<(), GameWindowError> {
    if entries.is_empty() {
        return Ok(());
    }
    let fields = if kind == DesignerKind::Ship { ["movement", "attack_defense", "other"] } else { ["movement", "attack", "defense"] };
    let items: Vec<_> = entries.iter().map(|entry| Item { name: entry.name.clone(), action: Action::Inspect(entry.lines.clone()), model: None }).collect();
    let resources = menu.resources;
    menu.grid(GRID, template(kind), &items, |instance, root, index| {
        let entry = &entries[index];
        if resources.sprite(entry.sprite.as_bytes()).is_some() {
            set_sprite_by_name(instance, root, "background", &entry.sprite);
        }
        for (field, value) in fields.iter().zip(entry.signs) {
            set_frame_by_name(instance, root, field, super::super::division_designer::adjuster_frame(value));
        }
    })
}
