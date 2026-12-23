use content_reader_localisation::{localisation::Argument, localisation::Localisation};
use replay_data::{
    rows::NavalCombatDetailsRow, rows::NavalCombatShipRow, rows::VariantDefinitionRow, rows::tables,
};
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, io};
use dashboard_text::table_access::country_slot;
use viewer_foundation::tooltip_text::displayable;
use viewer_foundation::tooltip_text::state_name;
use viewer_foundation::tooltip_text::tooltip_keys;
use super::content::Content as StaticContent;
use dashboard_text::table_access::rows;
use {
    super::{
        INLINE_FLAG,
        binding::Bindings,
        tooltips::{hover_text, set_hover},
    },
    viewer_foundation::tooltip_text::{TextIcons, builtin, token},
};

struct VariantContext<'a> {
    static_content: &'a StaticContent,
    frame: &'a DecodedFrame,
    names: super::naval_variants::Names<'a>,
    escape: EscapeContext<'a>,
}

struct EscapeContext<'a> {
    details: Result<&'a [NavalCombatDetailsRow], String>,
    sources: super::naval_trees::Sources<'a>,
}

tooltip_keys! {
    NAVAL_COMBAT_INCOMING_UNKNOWN = "NAVAL_COMBAT_INCOMING_UNKNOWN",
    SEPARATION_LINE = "SEPARATION_LINE",
    NAVAL_COMBAT_HIDDEN_SUBS = "NAVAL_COMBAT_HIDDEN_SUBS",
    SHIP_AND_TYPE = "SHIP_AND_TYPE",
    SHIP_SUNK_BY = "SHIP_SUNK_BY",
    FEX_STATE_UNINITIALIZED = "FEX_STATE_UNINITIALIZED",
    FEX_STATE_WAITING = "FEX_STATE_WAITING",
    FEX_STATE_FIGHTING = "FEX_STATE_FIGHTING",
    FEX_STATE_ON_THE_WAY = "FEX_STATE_ON_THE_WAY",
    FEX_STATE_ESCAPING = "FEX_STATE_ESCAPING",
    FEX_STATE_RUN_AWAY = "FEX_STATE_RUN_AWAY",
    FEX_STATE_SUNK = "FEX_STATE_SUNK",
    NAVAL_COMBAT_SHIP_TOOLTIP = "NAVAL_COMBAT_SHIP_TOOLTIP",
    NAVAL_COMBAT_SHIP_STRENGTH = "NAVAL_COMBAT_SHIP_STRENGTH",
    NAVAL_COMBAT_SHIP_ORGANIZATION_FACTOR = "NAVAL_COMBAT_SHIP_ORGANIZATION_FACTOR",
    ESCAPE_PROGRESS = "ESCAPE_PROGRESS",
    CHANCE_TO_ESCAPE = "CHANCE_TO_ESCAPE",
    BASE_ESCAPE_SPEED = "BASE_ESCAPE_SPEED",
    ESCAPE_SPEED_COMBAT_DURATION = "ESCAPE_SPEED_COMBAT_DURATION",
    ESCAPE_SPEED_FROM_SHIP_SPEED = "ESCAPE_SPEED_FROM_SHIP_SPEED",
    HIDDEN_SUBS_ESCAPE_BONUS = "HIDDEN_SUBS_ESCAPE_BONUS",
    SUBS_ESCAPE_BONUS = "SUBS_ESCAPE_BONUS",
    SCREENING_VALUE = "SCREENING_VALUE",
    NAVAL_COMBAT_HOURS_TO_ARRIVE = "NAVAL_COMBAT_HOURS_TO_ARRIVE",
    NAVAL_COMBAT_RECEIVED_CRITICALS = "NAVAL_COMBAT_RECEIVED_CRITICALS",
    CARRIER_PLANES_EVAC_STATUS_DESTROYED = "CARRIER_PLANES_EVAC_STATUS_DESTROYED",
    CARRUER_PLANES_EVAC_STATUS_STATE = "CARRUER_PLANES_EVAC_STATUS_STATE",
    TOTAL_DAMAGE_RECEIVED = "total_damage_received",
    DAMAGE_DEALT_LIGHT_GUNS = "damage_dealt_light_guns",
    DAMAGE_DEALT_HEAVY_GUNS = "damage_dealt_heavy_guns",
    DAMAGE_DEALT_TORPEDOES = "damage_dealt_torpedoes",
    DAMAGE_DEALT_DEPTH_CHARGES = "damage_dealt_depth_charges",
    DAMAGE_DEALT_AIR = "damage_dealt_air",
    NAVAL_COMBAT_AIRWING_TOOLTIP_SHOT_DOWN = "NAVAL_COMBAT_AIRWING_TOOLTIP_SHOT_DOWN",
    NAVAL_COMBAT_AIRWING_TOOLTIP_SHOT_DOWN_ENTRY = "NAVAL_COMBAT_AIRWING_TOOLTIP_SHOT_DOWN_ENTRY",
}

pub(super) fn bind(
    out: &mut Bindings,
    static_content: &StaticContent,
    frame: &DecodedFrame,
    id: u64,
) -> io::Result<()> {
    let ships = rows::<tables::NavalCombatShips>(frame)?;
    let variants = rows::<tables::VariantDefinitions>(frame)?;
    let countries = rows::<tables::Countries>(frame)?;
    let by_slot: BTreeMap<_, _> = ships
        .rows()
        .iter()
        .filter(|row| row.combat == id)
        .map(|row| ((row.side, row.battle_slot), row))
        .collect();
    let by_variant: BTreeMap<_, _> = variants.rows().iter().map(|row| (row.id, row)).collect();
    let links: BTreeMap<_, _> = rows::<tables::CountryLinks>(frame)?
        .rows()
        .iter()
        .map(|row| (row.id, row.canonical_slot))
        .collect();
    let by_country = super::naval_details::countries_by_reference(&links, countries.rows());
    let context = VariantContext {
        static_content,
        frame,
        names: super::naval_variants::Names::new(static_content, frame),
        escape: EscapeContext {
            details: rows::<tables::NavalCombatDetails>(frame)
                .map_err(|error| error.to_string())
                .and_then(|read| {
                    if read.is_complete() {
                        Ok(read.rows())
                    } else {
                        Err("NavalCombatDetails is incomplete".into())
                    }
                }),
            sources: super::naval_trees::Sources::read(frame, &static_content.recorded_labels)?,
        },
    };
    let icons = static_content.assets.as_ref();
    let loc = &static_content.localisation;
    let mut refusals = Vec::new();
    for entry in &mut out.naval_entries {
        if entry.battle_slots.is_empty() {
            continue;
        }
        let side = entry.side;
        let anchor = group_anchor(&entry.battle_slots, side, &by_slot);
        let built = if entry.unknown {
            builtin(icons, loc, NAVAL_COMBAT_INCOMING_UNKNOWN, &[]).map_err(|reason| vec![reason])
        } else {
            group_tooltip(
                &entry.battle_slots,
                side,
                &by_slot,
                &by_variant,
                &by_country,
                icons,
                loc,
                Some(&context),
                Some(&static_content.recorded_language),
            )
        };
        match built {
            Ok(text) => group_hovers(&mut entry.values, hover_text(&text), anchor),
            Err(reasons) => {
                group_hovers(&mut entry.values, None, anchor);
                for reason in reasons {
                    refusals.push(format!(
                        "Naval combat {id} ship box hover is withheld: {reason}."
                    ));
                }
            }
        }
    }
    for refusal in refusals {
        out.refuse(refusal);
    }
    Ok(())
}

fn group_anchor(
    slots: &[u32],
    side: u8,
    ships: &BTreeMap<(u8, u32), &NavalCombatShipRow>,
) -> super::TooltipAnchor {
    if slots
        .first()
        .and_then(|slot| ships.get(&(side, *slot)))
        .is_some_and(|row| row.state == 32)
    {
        super::TooltipAnchor::Pointer
    } else {
        super::TooltipAnchor::NavalWindow
    }
}

fn group_hovers(
    values: &mut super::Values,
    text: Option<super::HoverText>,
    anchor: super::TooltipAnchor,
) {
    for key in [
        "icon",
        "desc_left",
        "desc_right",
        "icon_hidden",
        "bar_str",
        "bar_org",
        "escape_progress",
        "escape_icon_left",
        "escape_icon_right",
    ] {
        set_hover(values, key, text.clone(), None);
        values.entry(key.into()).or_default().tooltip_anchor = anchor;
    }
}

#[expect(clippy::too_many_arguments, reason = "the slots and side, the ship, variant and country rows, and the text resources")]
fn group_tooltip(
    slots: &[u32],
    side: u8,
    ships: &BTreeMap<(u8, u32), &NavalCombatShipRow>,
    variants: &BTreeMap<u64, &VariantDefinitionRow>,
    countries: &BTreeMap<u32, &replay_data::rows::CountryRow>,
    icons: &dyn TextIcons,
    loc: &Localisation,
    context: Option<&VariantContext<'_>>,
    recorded_language: Option<&str>,
) -> Result<String, Vec<String>> {
    let hidden = slots
        .first()
        .and_then(|slot| ships.get(&(side, *slot)))
        .is_some_and(|row| super::naval_details::column(row, 0) == Some("hidden"));
    let members = slots.iter().map(|slot| {
        let row = ships
            .get(&(side, *slot))
            .ok_or_else(|| format!("NavalCombatShips side {side} slot {slot} is absent"))?;
        let country = countries
            .get(&row.owner)
            .ok_or_else(|| format!("country {} has no Countries row", row.owner))?;
        let tag = std::str::from_utf8(&country.tag)
            .map_err(|_| format!("country {} tag is not UTF-8", row.owner))?;
        member_tooltip(row, tag, variants, icons, loc, context, recorded_language)
    });
    group_text(hidden, members, icons, loc)
}

pub fn group_text(hidden: bool, members: impl Iterator<Item = Result<String, String>>, icons: &dyn TextIcons, loc: &Localisation) -> Result<String, Vec<String>> {
    let mut text = if hidden {
        builtin(icons, loc, NAVAL_COMBAT_HIDDEN_SUBS, &[]).map_err(|reason| vec![reason])?
    } else {
        String::new()
    };
    let mut refusals = Vec::new();
    for (index, part) in members.enumerate() {
        match part {
            Ok(part) => {
                if index != 0 {
                    if !text.trim_end_matches(' ').ends_with('\n') {
                        text.push('\n');
                    }
                    match builtin(icons, loc, SEPARATION_LINE, &[]) {
                        Ok(separator) => text.push_str(&separator),
                        Err(reason) => refusals.push(reason),
                    }
                }
                text.push_str(&part);
                text.push('\n');
            }
            Err(reason) => refusals.push(reason),
        }
    }
    if refusals.is_empty() { Ok(text) } else { Err(refusals) }
}

fn variant_name(
    row: &VariantDefinitionRow,
    icons: &dyn TextIcons,
    loc: &Localisation,
    context: Option<&VariantContext<'_>>,
    recorded_language: Option<&str>,
) -> Result<String, String> {
    super::naval_variants::name(
        row,
        icons,
        loc,
        context.map(|context| &context.names),
        recorded_language,
    )
}

pub struct Member<'a> {
    pub tag: &'a str,
    pub name: &'a str,
    pub kind: &'a str,
    pub state: u32,
    pub gone: bool,
    pub strength: i64,
    pub organisation: i64,
    pub arrival_hours: i32,
    pub escape: &'a str,
    pub sunk_by: &'a str,
    pub criticals: i32,
    pub received: [i64; 5],
    pub evacuation: &'a str,
    pub shot_down: &'a [Vec<(i32, String)>],
}

pub fn member_text(member: &Member<'_>, icons: &dyn TextIcons, loc: &Localisation) -> Result<String, String> {
    let title = builtin(icons, loc, SHIP_AND_TYPE, &[("SHIP", Argument::Text(member.name)), ("TYPE", Argument::Text(member.kind))])?;
    let flag = format!("{INLINE_FLAG}{}", member.tag);
    let state_key = match member.state {
        0 => FEX_STATE_UNINITIALIZED,
        1 => FEX_STATE_WAITING,
        2 => FEX_STATE_FIGHTING,
        4 => FEX_STATE_ON_THE_WAY,
        8 => FEX_STATE_ESCAPING,
        16 => FEX_STATE_RUN_AWAY,
        32 => FEX_STATE_SUNK,
        state => return Err(format!("{} has unsupported state {state}", member.name)),
    };
    let mut text;
    if member.gone {
        text = format!("{flag} \u{11}G{title}\u{11}!\n");
        text.push_str(&if member.sunk_by.is_empty() {
            builtin(icons, loc, FEX_STATE_SUNK, &[])?
        } else {
            builtin(icons, loc, SHIP_SUNK_BY, &[("NAME", Argument::Text(member.sunk_by))])?
        });
    } else {
        let status = builtin(icons, loc, state_key, &[])?;
        text = builtin(
            icons,
            loc,
            NAVAL_COMBAT_SHIP_TOOLTIP,
            &[("FLAG", Argument::Text(&flag)), ("NAME", Argument::Text(&title)), ("STATUS", Argument::Text(&status))],
        )?;
        let strength = builtin(icons, loc, NAVAL_COMBAT_SHIP_STRENGTH, &[("STR", Argument::Fixed5(member.strength))])?;
        let colour = match member.strength {
            ..33_001 => 'R',
            33_001..66_001 => 'Y',
            _ => 'W',
        };
        text.push_str(&format!("\u{11}{colour}{strength}\u{11}!"));
        text.push_str(&builtin(icons, loc, NAVAL_COMBAT_SHIP_ORGANIZATION_FACTOR, &[("ORG", Argument::Fixed5(member.organisation))])?);
        if member.state == 4 {
            text.push_str(&builtin(icons, loc, NAVAL_COMBAT_HOURS_TO_ARRIVE, &[("NUM", Argument::Int32(member.arrival_hours))])?);
        }
        text.push_str(member.escape);
    }
    criticals_and_damage(&mut text, member, icons, loc)?;
    text.push_str(member.evacuation);
    air_hits(&mut text, member.shot_down, icons, loc)?;
    Ok(text)
}

fn member_tooltip(
    row: &NavalCombatShipRow,
    tag: &str,
    variants: &BTreeMap<u64, &VariantDefinitionRow>,
    icons: &dyn TextIcons,
    loc: &Localisation,
    context: Option<&VariantContext<'_>>,
    recorded_language: Option<&str>,
) -> Result<String, String> {
    let place = format!("side {} slot {}", row.side, row.battle_slot);
    let stored = |bytes: &[u8], field: &str| {
        let language = recorded_language.ok_or_else(|| format!("{place} has no recording language for its {field}"))?;
        dashboard_text::scripted_text::stored_text(loc, language, bytes, &format!("{place} combat member {field}"))
    };
    let named = |variant: u64| {
        let variant = variants.get(&variant).ok_or_else(|| format!("{place} variant {variant} has no VariantDefinitions row"))?;
        variant_name(variant, icons, loc, context, recorded_language)
    };
    let (name, kind) = if row.ship != 0 || row.live_ship != 0 {
        (stored(&row.name, "name")?, stored(&row.type_name, "type")?)
    } else {
        (String::new(), named(row.variant)?)
    };
    let gone = row.state == 32 && row.live_ship == 0 && row.live_convoy == 0;
    if !gone && row.live_convoy == 0 && row.live_ship == 0 {
        return Err(format!("{place} has no live convoy for state {}", row.state));
    }
    let known = || context.ok_or_else(|| format!("{place} has no naval tooltip context"));
    let (mut strength, mut organisation, mut escape, mut sunk_by, mut evacuation) = (0, 0, String::new(), String::new(), String::new());
    if gone {
        if !row.sunk_by.is_empty() {
            sunk_by = stored(&row.sunk_by, "sinking attribution")?;
        }
        if row.evacuation_state == -1 {
            evacuation = format!("\n{}", builtin(icons, loc, CARRIER_PLANES_EVAC_STATUS_DESTROYED, &[])?);
        } else if row.evacuation_state > 0 {
            let context = known()?;
            let (state, country) = evacuation_names(context.static_content, context.frame, row.evacuation_state as u32, icons, loc)?;
            let arguments = [("STATE", Argument::Text(&state)), ("COUNTRY", Argument::Text(&country))];
            evacuation = format!("\n{}", builtin(icons, loc, CARRUER_PLANES_EVAC_STATUS_STATE, &arguments)?);
        }
    } else {
        strength = ratio(row.strength, row.maximum_hit_points.max(100))?;
        organisation = ratio(row.organisation, super::naval_details::organisation_maximum(row)?)?;
        if row.state == 8 {
            escape = escape_description(row, icons, loc, known()?)?;
        }
    }
    let shot_down = row
        .air_hits
        .iter()
        .map(|hits| hits.iter().map(|hit| Ok((hit.count, named(hit.variant)?))).collect::<Result<Vec<_>, String>>())
        .collect::<Result<Vec<_>, String>>()?;
    let member = Member {
        tag,
        name: &name,
        kind: &kind,
        state: row.state,
        gone,
        strength,
        organisation,
        arrival_hours: row.arrival_hours,
        escape: &escape,
        sunk_by: &sunk_by,
        criticals: row.received_criticals,
        received: std::array::from_fn(|weapon| row.received_damage[weapon]),
        evacuation: &evacuation,
        shot_down: &shot_down,
    };
    member_text(&member, icons, loc)
}

fn escape_description(
    row: &NavalCombatShipRow,
    icons: &dyn TextIcons,
    loc: &Localisation,
    context: &VariantContext<'_>,
) -> Result<String, String> {
    let details = context.escape.details.as_ref().map_err(Clone::clone)?;
    let combat = details
        .iter()
        .find(|detail| detail.combat == row.combat)
        .ok_or_else(|| format!("naval combat {} has no detail row for escape", row.combat))?;
    let assets = context.static_content.assets.as_ref();
    let defines = assets.naval_escape_defines.as_ref().map_err(Clone::clone)?;
    escape_text(
        row,
        combat,
        &context.escape.sources,
        defines,
        &assets.naval_escape_screening,
        icons,
        loc,
    )
}

fn escape_text(
    row: &NavalCombatShipRow,
    combat: &NavalCombatDetailsRow,
    sources: &super::naval_trees::Sources<'_>,
    defines: &super::naval_escape::Defines,
    screening_content: &super::naval_escape::Screening,
    icons: &dyn TextIcons,
    loc: &Localisation,
) -> Result<String, String> {
    let side_index = usize::from(row.side);
    let side = combat
        .sides
        .get(side_index)
        .ok_or_else(|| format!("naval combat {} has no side {}", row.combat, row.side))?;
    let opposing = &combat.sides[1 - side_index];
    let definitions = sources.definitions()?;
    let keys: &[u32] = if row.live_ship != 0 {
        if row.formation_flags & (1 << 7) != 0 {
            &[0x5c]
        } else if combat.duration > defines.initial_duration {
            &[0x5b, 0x59]
        } else {
            &[0x5b]
        }
    } else if row.live_convoy != 0 {
        &[0x5d]
    } else {
        return Err(format!(
            "side {} slot {} state-8 has no live ship or convoy",
            row.side, row.battle_slot
        ));
    };
    let mut modifiers = 0_i64;
    let mut by_key = Vec::new();
    for &key in keys {
        let side_total = if row.live_ship != 0 {
            Ok(0)
        } else {
            let mut scratch = String::new();
            sources.side(
                combat.combat,
                side,
                opposing,
                key,
                "  ",
                &mut scratch,
                icons,
                loc,
            )
        };
        let (total, screening) = super::naval_escape::modifier_value(
            row,
            side,
            key,
            side_total,
            screening_content,
            definitions,
        )?;
        modifiers = modifiers.wrapping_add(total);
        by_key.push((key, screening));
    }
    let speed_modifier = if row.live_ship != 0 {
        super::naval_environment::modifier_default_leader(
            &row.weapon_context,
            engine_executable::modifier_keys::NAVAL_SPEED_FACTOR,
        )
        .ok_or_else(|| {
            format!(
                "side {} slot {} naval speed modifier sources are unsupported",
                row.side, row.battle_slot
            )
        })?
    } else {
        0
    };
    let parts =
        super::naval_escape::chance(row, combat.duration, modifiers, speed_modifier, defines);
    let mut lines = String::new();
    for &(key, screening) in &by_key {
        if row.live_ship != 0 {
            sources.ship(row, key, "  ", &mut lines, icons, loc)?;
        } else {
            sources.side(combat.combat, side, opposing, key, "  ", &mut lines, icons, loc)?;
        }
        if screening != 0 {
            lines.push_str(&escape_line(SCREENING_VALUE, screening, icons, loc)?);
        }
    }
    let hidden = row.detection_state == 0;
    let submarine = (hidden || (row.live_ship != 0 && row.formation_flags & (1 << 7) != 0)).then_some(hidden);
    escape_lines(row.escape_progress, &parts, &lines, submarine, icons, loc)
}

fn escape_line(key: &str, value: i64, icons: &dyn TextIcons, loc: &Localisation) -> Result<String, String> {
    Ok(format!("  {}\n", builtin(icons, loc, key, &[("NUM", Argument::Fixed5(value))])?))
}

pub fn escape_lines(
    progress: i64,
    parts: &super::naval_escape::Parts,
    modifiers: &str,
    submarine: Option<bool>,
    icons: &dyn TextIcons,
    loc: &Localisation,
) -> Result<String, String> {
    let mut out = String::from("\n");
    for (key, value) in [(ESCAPE_PROGRESS, progress), (CHANCE_TO_ESCAPE, parts.total)] {
        out.push_str(&builtin(icons, loc, key, &[("NUM", Argument::Fixed5(value))])?);
        out.push('\n');
    }
    for (key, value) in [(BASE_ESCAPE_SPEED, parts.base), (ESCAPE_SPEED_COMBAT_DURATION, parts.duration)] {
        if value != 0 {
            out.push_str(&escape_line(key, value, icons, loc)?);
        }
    }
    out.push_str(modifiers);
    if parts.ship_speed != 0 {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&escape_line(ESCAPE_SPEED_FROM_SHIP_SPEED, parts.ship_speed, icons, loc)?);
    }
    if let Some(hidden) = submarine {
        let key = if hidden { HIDDEN_SUBS_ESCAPE_BONUS } else { SUBS_ESCAPE_BONUS };
        out.push_str(&escape_line(key, parts.detection, icons, loc)?);
    }
    Ok(out)
}

fn evacuation_names(
    static_content: &StaticContent,
    frame: &DecodedFrame,
    id: u32,
    icons: &dyn TextIcons,
    loc: &Localisation,
) -> Result<(String, String), String> {
    let states = rows::<tables::States>(frame).map_err(|error| error.to_string())?;
    let row = states
        .rows()
        .iter()
        .find(|row| row.id == id)
        .ok_or_else(|| format!("evacuation state {id} has no States row"))?;
    let state = state_name(
        loc,
        &static_content.recorded_language,
        id,
        &row.custom_name,
        &row.owner_name,
        || {
            let key = static_content
                .state_name_keys
                .get(&id)
                .ok_or_else(|| format!("evacuation state {id} has no content definition"))?
                .as_ref()
                .map_err(Clone::clone)?;
            token(icons, loc, key.as_bytes())
        },
    )?;
    let links = rows::<tables::CountryLinks>(frame).map_err(|error| error.to_string())?;
    let owner = country_slot(&links, row.owner)?
        .ok_or_else(|| format!("evacuation state {id} has null country owner"))?;
    let names = replay_country_names::read(frame, loc);
    let country = names.name(owner)?;
    Ok((displayable(icons, state)?, displayable(icons, country)?))
}

fn ratio(value: i64, maximum: i64) -> Result<i64, String> {
    if maximum == 0 || value == i64::MAX {
        return Ok(0xffff_ffff);
    }
    value
        .wrapping_mul(100_000)
        .checked_div(maximum)
        .ok_or_else(|| format!("the game's division of {value} by {maximum} traps"))
}

fn criticals_and_damage(
    text: &mut String,
    member: &Member<'_>,
    icons: &dyn TextIcons,
    loc: &Localisation,
) -> Result<(), String> {
    if member.criticals > 0 {
        text.push('\n');
        text.push_str(&builtin(
            icons,
            loc,
            NAVAL_COMBAT_RECEIVED_CRITICALS,
            &[("NUM", Argument::Int32(member.criticals))],
        )?);
    }
    let total = member
        .received
        .iter()
        .fold(0_i64, |sum, value| sum.wrapping_add(*value));
    if total <= 0 {
        return Ok(());
    }
    text.push_str(&builtin(
        icons,
        loc,
        TOTAL_DAMAGE_RECEIVED,
        &[("NUM", Argument::Fixed5(total))],
    )?);
    const KEYS: [&str; 5] = [
        DAMAGE_DEALT_LIGHT_GUNS,
        DAMAGE_DEALT_HEAVY_GUNS,
        DAMAGE_DEALT_TORPEDOES,
        DAMAGE_DEALT_DEPTH_CHARGES,
        DAMAGE_DEALT_AIR,
    ];
    for (value, key) in member.received.iter().zip(KEYS) {
        if *value <= 0 {
            continue;
        }
        let share = if *value == i64::MAX {
            0xffff_ffff
        } else {
            value.wrapping_mul(100_000) / total
        };
        text.push_str(&builtin(
            icons,
            loc,
            key,
            &[
                ("NUM", Argument::Fixed5(*value)),
                ("RATIO", Argument::Fixed5(share)),
            ],
        )?);
    }
    Ok(())
}

fn air_hits(text: &mut String, shot_down: &[Vec<(i32, String)>], icons: &dyn TextIcons, loc: &Localisation) -> Result<(), String> {
    for hits in shot_down.iter().filter(|hits| !hits.is_empty()) {
        text.push_str(&builtin(icons, loc, NAVAL_COMBAT_AIRWING_TOOLTIP_SHOT_DOWN, &[])?);
        for (count, name) in hits {
            let arguments = [("NUM", Argument::Int32(*count)), ("MOD", Argument::Text(name))];
            text.push_str(&builtin(icons, loc, NAVAL_COMBAT_AIRWING_TOOLTIP_SHOT_DOWN_ENTRY, &arguments)?);
        }
    }
    Ok(())
}
