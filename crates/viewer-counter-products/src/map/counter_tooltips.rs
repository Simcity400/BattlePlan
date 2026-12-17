
use viewer_foundation::tooltip_text::country_localised;
mod ability;
mod air_base_transfer;
pub(super) mod air_fuel;
pub(crate) mod attrition;
mod carrier_summary;
mod children;
mod naval_management;
mod railway_gun;
mod supply;
pub mod task_force;
mod task_force_children;
pub mod task_force_port;
pub(crate) mod task_force_port_mission;
mod task_force_summary;
mod template_facts;

use std::{collections::BTreeMap, sync::Arc};
use viewer_native_gui::counter_hovers::{land::Timing, refuse};

use content_reader_country_names::country_names::CountryNames;
use content_reader_localisation::{localisation::Argument as Arg, localisation::Localisation};
use replay_data::{
    rows::CountryLinkRow, rows::DivisionMovementRow, rows::DivisionRow, rows::DivisionStatusRow,
    rows::tables,
};
use replay_frame::frame::DecodedFrame;

use {
    super::counter_content,
    viewer_foundation::tooltip_text::{TextIcons, displayable, localise},
};
use super::{counter_eta, province_tooltips::units};
use viewer_native_gui::counter_hovers::land::CounterHover;
use viewer_unit_reads::{counter_inputs, counter_status};
use viewer_foundation::{perspective::Vision, tooltip_text::Tooltip};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub nato: bool,
    pub diagnostics: bool,
}

#[derive(Default)]
pub struct Cache {
    held: Option<(CounterHover, Style, Arc<Tooltip>)>,
    naval: Option<(
        viewer_native_gui::counter_hovers::task_force::Hover,
        Style,
        Arc<Tooltip>,
    )>,
    port: Option<(
        viewer_native_gui::counter_hovers::task_force_port::Hover,
        Style,
        Arc<Tooltip>,
    )>,
    source: Option<(
        Arc<counter_content::Content>,
        Arc<DecodedFrame>,
        Arc<Vision>,
    )>,
}

impl Cache {
    pub fn request(
        &mut self,
        content: &Arc<counter_content::Content>,
        reads: viewer_unit_reads::movement_reads::ReadOperands<'_>,
        frame: &Arc<DecodedFrame>,
        hover: &CounterHover,
        vision: &Arc<Vision>,
        style: Style,
    ) -> Arc<Tooltip> {
        if let Some((held_content, held_frame, held_vision)) = &self.source
            && Arc::ptr_eq(content, held_content)
            && Arc::ptr_eq(frame, held_frame)
            && Arc::ptr_eq(vision, held_vision)
            && let Some((held, held_style, text)) = &self.held
            && *held_style == style
            && held.control == hover.control
            && held.members == hover.members
            && held.timing == hover.timing
            && held.coarse == hover.coarse
            && held.remaining == hover.remaining
            && held.ours == hover.ours
            && held.hidden == hover.hidden
            && held.railway_gun == hover.railway_gun
            && held.authored == hover.authored
        {
            return Arc::clone(text);
        }
        let text = Arc::new(build(content, reads, frame, hover, vision, style));
        self.naval = None;
        self.port = None;
        self.source = Some((Arc::clone(content), Arc::clone(frame), Arc::clone(vision)));
        self.held = Some((hover.clone(), style, Arc::clone(&text)));
        text
    }

    pub fn request_task_force(
        &mut self,
        content: &Arc<counter_content::Content>,
        reads: viewer_unit_reads::movement_reads::ReadOperands<'_>,
        frame: &Arc<DecodedFrame>,
        hover: &viewer_native_gui::counter_hovers::task_force::Hover,
        vision: &Arc<Vision>,
        style: Style,
    ) -> Arc<Tooltip> {
        if let Some((held_content, held_frame, held_vision)) = &self.source
            && Arc::ptr_eq(content, held_content)
            && Arc::ptr_eq(frame, held_frame)
            && Arc::ptr_eq(vision, held_vision)
            && let Some((held, held_style, text)) = &self.naval
            && *held_style == style
            && held.control == hover.control
            && held.members == hover.members
            && held.coarse == hover.coarse
            && held.ours == hover.ours
            && held.hidden == hover.hidden
            && held.authored == hover.authored
        {
            return Arc::clone(text);
        }
        let text =
            Arc::new(Batch::new(content, reads, frame, vision, style).build_task_force(hover));
        self.held = None;
        self.port = None;
        self.source = Some((Arc::clone(content), Arc::clone(frame), Arc::clone(vision)));
        self.naval = Some((hover.clone(), style, Arc::clone(&text)));
        text
    }

    pub fn request_task_force_port(
        &mut self,
        content: &Arc<counter_content::Content>,
        reads: viewer_unit_reads::movement_reads::ReadOperands<'_>,
        frame: &Arc<DecodedFrame>,
        hover: &viewer_native_gui::counter_hovers::task_force_port::Hover,
        vision: &Arc<Vision>,
        style: Style,
    ) -> Arc<Tooltip> {
        if let Some((held_content, held_frame, held_vision)) = &self.source
            && Arc::ptr_eq(content, held_content)
            && Arc::ptr_eq(frame, held_frame)
            && Arc::ptr_eq(vision, held_vision)
            && let Some((held, held_style, text)) = &self.port
            && *held_style == style
            && held.control == hover.control
            && held.members == hover.members
            && held.metadata == hover.metadata
            && held.authored == hover.authored
        {
            return Arc::clone(text);
        }
        let text =
            Arc::new(Batch::new(content, reads, frame, vision, style).build_task_force_port(hover));
        self.held = None;
        self.naval = None;
        self.source = Some((Arc::clone(content), Arc::clone(frame), Arc::clone(vision)));
        self.port = Some((hover.clone(), style, Arc::clone(&text)));
        text
    }
}

pub fn count_refusals(tooltips: impl IntoIterator<Item = Tooltip>) -> BTreeMap<String, usize> {
    let mut refused = BTreeMap::new();
    for tooltip in tooltips {
        for (reason, count) in tooltip.refused {
            *refused.entry(reason).or_default() += count;
        }
    }
    refused
}

fn append(
    out: &mut Tooltip,
    context: &Context<'_>,
    body: bool,
    line: &str,
    value: Result<String, String>,
) {
    match value.and_then(|text| displayable(context.icons, text)) {
        Ok(text) => {
            if body {
                out.body.push_str(&text);
            } else {
                out.title.push_str(&text);
            }
        }
        Err(reason) => refuse(out, line, reason),
    }
}

fn append_facts(
    out: &mut Tooltip,
    label: &str,
    value: Result<dashboard_text::template_facts::Rendered, String>,
) {
    match value {
        Ok(rendered) => {
            for (field, reason) in rendered.refused {
                refuse(out, &format!("{label}/{field}"), reason);
            }
            out.body.push_str(&rendered.text);
        }
        Err(reason) => refuse(out, label, reason),
    }
}

struct Context<'a> {
    nato: bool,
    diagnostics: bool,
    content: Option<&'a counter_content::Content>,
    reads: Option<viewer_unit_reads::movement_reads::ReadOperands<'a>>,
    dig_in_factor: Result<i64, String>,
    loc: &'a Localisation,
    recorded_language: &'a str,
    icons: &'a dyn TextIcons,
    names: &'a content_reader_division_names::division_names::Database,
    units: &'a Result<units::Content, String>,
    supply_grace: Result<i32, String>,
    comms_max_distance: Result<i32, String>,
    frame: &'a DecodedFrame,
    vision: &'a Vision,
    links: Result<&'a [CountryLinkRow], String>,
}

impl<'a> Context<'a> {
    fn template_sections(&self, out: &mut Tooltip, members: &[u64]) {
        let mut templates = std::collections::BTreeSet::new();
        let mut countries = std::collections::BTreeSet::new();
        let mut groups = std::collections::BTreeSet::new();
        for &id in members {
            let result = (|| {
                let division = self.division(id)?;
                let owner = self.slot(division.roster_owner)?;
                let shared = !self.vision.fog()
                    || self
                        .vision
                        .shares_vision_proven(owner)
                        .map_err(|error| error.describe())?;
                Ok::<_, String>((division, owner, shared))
            })();
            let (division, owner, shared) = match result {
                Ok(value) => value,
                Err(reason) => {
                    refuse(out, "Template context", reason);
                    continue;
                }
            };
            if shared {
                if templates.insert(division.template) {
                    append_facts(
                        out,
                        "Template settings and layout",
                        template_facts::template_with(
                            self.frame,
                            division.template,
                            self.loc,
                            &|text| viewer_foundation::tooltip_text::validate(self.icons, text),
                        ),
                    );
                }
                if countries.insert(owner) {
                    append_facts(
                        out,
                        "Garrison and staff templates",
                        template_facts::country_with(
                            self.frame,
                            owner,
                            self.loc,
                            |raw| self.slot(raw),
                            &|text| viewer_foundation::tooltip_text::validate(self.icons, text),
                        ),
                    );
                }
                if division.orders_group != 0 && groups.insert(division.orders_group) {
                    append_facts(
                        out,
                        "HQ deployment",
                        template_facts::hq_with(
                            self.frame,
                            division.orders_group,
                            self.loc,
                            &|text| viewer_foundation::tooltip_text::validate(self.icons, text),
                        ),
                    );
                }
            } else if countries.insert(owner) {
                let ledger = (|| {
                    use viewer_foundation::visibility::template_reveal;
                    let defines = self
                        .units
                        .as_ref()
                        .map_err(Clone::clone)?
                        .template_reveal_defines()?;
                    let links: BTreeMap<_, _> = self
                        .links
                        .as_ref()
                        .map_err(Clone::clone)?
                        .iter()
                        .map(|row| (row.id, row.canonical_slot))
                        .collect();
                    let viewer = links
                        .iter()
                        .find(|(_, slot)| **slot == self.vision.ours())
                        .map(|(&raw, _)| raw)
                        .ok_or("viewing country link missing")?;
                    let entries = template_reveal::entries(
                        self.frame,
                        &links,
                        viewer,
                        division.roster_owner,
                        self.vision.fog(),
                        defines,
                        self.loc,
                    )?;
                    let mut rendered =
                        dashboard_text::template_facts::Rendered::text("\nEnemy templates\n");
                    for entry in entries {
                        let name =
                            template_reveal::display_name(self.frame, entry.template, self.loc)
                                .and_then(|name| displayable(self.icons, name))
                                .unwrap_or_else(|reason| {
                                    rendered.refused.push((
                                        format!("Template {} name", entry.template),
                                        reason,
                                    ));
                                    format!("Template {} (name unavailable)", entry.template)
                                });
                        let count = if entry.count_known {
                            format!("{}–{}", entry.count[0], entry.count[1])
                        } else {
                            "Unknown".to_owned()
                        };
                        rendered
                            .text
                            .push_str(&format!("{name}: {count} divisions\n"));
                    }
                    Ok(rendered)
                })();
                append_facts(out, "Enemy templates", ledger);
            }
        }
    }
    fn slot(&self, raw: u32) -> Result<u32, String> {
        let rows = self.links.as_ref().map_err(Clone::clone)?;
        rows.binary_search_by_key(&raw, |row| row.id)
            .map(|i| rows[i].canonical_slot)
            .map_err(|_| format!("CountryLinks country {raw} is absent"))
    }

    fn country_name(&self, slot: u32) -> Result<String, String> {
        CountryNames::read_selected(self.frame, self.loc, [slot]).name(slot)
    }

    fn division(&self, id: u64) -> Result<&'a DivisionRow, String> {
        let rows = self
            .frame
            .complete::<tables::Divisions>()
            .map_err(|e| e.to_string())?;
        rows.binary_search_by_key(&id, |row| row.id)
            .map(|i| &rows[i])
            .map_err(|_| format!("Divisions division {id} is absent"))
    }

    fn orders_group(&self, handle: u64) -> Result<&'a replay_data::rows::OrdersGroupRow, String> {
        let rows = self
            .frame
            .complete::<tables::OrdersGroups>()
            .map_err(|e| e.to_string())?;
        rows.binary_search_by_key(&handle, |row| row.handle)
            .map(|index| &rows[index])
            .map_err(|_| format!("OrdersGroups group {handle} is absent"))
    }

    fn group_input(
        &self,
        handle: u64,
    ) -> Result<&'a replay_data::rows::OrdersGroupCounterInputRow, String> {
        let rows = self
            .frame
            .complete::<tables::OrdersGroupCounterInputs>()
            .map_err(|e| e.to_string())?;
        rows.binary_search_by_key(&handle, |row| row.group)
            .map(|index| &rows[index])
            .map_err(|_| format!("OrdersGroupCounterInputs group {handle} is absent"))
    }

    fn status(&self, id: u64) -> Result<&'a DivisionStatusRow, String> {
        let rows = self
            .frame
            .complete::<tables::DivisionStatus>()
            .map_err(|e| e.to_string())?;
        rows.binary_search_by_key(&id, |row| row.division)
            .map(|i| &rows[i])
            .map_err(|_| format!("DivisionStatus division {id} is absent"))
    }

    fn maxima(&self, id: u64) -> Result<[i64; 2], String> {
        let rows = self
            .frame
            .complete::<tables::DivisionPanelStats>()
            .map_err(|e| e.to_string())?;
        let panel = rows
            .binary_search_by_key(&id, |row| row.division)
            .map(|i| &rows[i])
            .map_err(|_| format!("DivisionPanelStats division {id} is absent"))?;
        let refused = |what| format!("division {id}'s maximum {what} was refused when recorded");
        Ok([
            panel
                .maximum_hit_points()
                .ok_or_else(|| refused("strength"))?,
            panel
                .maximum_organisation()
                .ok_or_else(|| refused("organisation"))?,
        ])
    }

    fn movement(&self, id: u64) -> Result<&'a DivisionMovementRow, String> {
        let rows = self
            .frame
            .complete::<tables::DivisionMovement>()
            .map_err(|e| e.to_string())?;
        rows.binary_search_by_key(&id, |row| row.division)
            .map(|i| &rows[i])
            .map_err(|_| format!("DivisionMovement division {id} is absent"))
    }

    fn known(&self, members: &[u64]) -> Result<Vec<u64>, String> {
        let mut known = Vec::new();
        for &id in members {
            let division = self.division(id)?;
            let owner = self.slot(division.roster_owner)?;
            let intel = self
                .vision
                .land_byte_known(id, owner, division.province)
                .ok_or_else(|| format!("division {id} unit intel is unavailable"))?;
            if intel >= 250 {
                known.push(id);
            }
        }
        Ok(known)
    }

    fn template(&self, handle: u64) -> Result<(u32, String), String> {
        let rows = self
            .frame
            .complete::<tables::DivisionTemplates>()
            .map_err(|e| e.to_string())?;
        let row = rows
            .binary_search_by_key(&handle, |row| row.template)
            .map(|i| &rows[i])
            .map_err(|_| format!("DivisionTemplates template {handle} is absent"))?;
        let icons = self
            .frame
            .complete::<tables::DivisionTemplateIcons>()
            .map_err(|e| e.to_string())?;
        let icon = icons
            .binary_search_by_key(&handle, |icon| icon.template)
            .map(|i| &icons[i])
            .map_err(|_| format!("DivisionTemplateIcons template {handle} is absent"))?;
        let raw = u32::try_from(icon.country)
            .map_err(|_| format!("template {handle} country {} is unresolved", icon.country))?;
        let slot = self.slot(raw)?;
        let name_key: &[u8] = if row.name.is_empty() {
            row.name_key.require("DivisionTemplates.name_key")?
        } else {
            &[]
        };
        let name = if !name_key.is_empty() {
            let key =
                std::str::from_utf8(name_key).map_err(|_| "template name key is not UTF-8")?;
            let countries = self
                .frame
                .complete::<tables::Countries>()
                .map_err(|e| e.to_string())?;
            let country = countries
                .binary_search_by_key(&raw, |country| country.id)
                .map(|i| &countries[i])
                .map_err(|_| format!("Countries country {raw} is absent"))?;
            country_localised(
                self.loc,
                std::str::from_utf8(&country.tag)
                    .map_err(|_| "template country's tag is not UTF-8"),
                key,
            )?
        } else {
            std::str::from_utf8(&row.name)
                .map_err(|_| "template name is not UTF-8")?
                .to_owned()
        };
        Ok((slot, name))
    }

    fn single_header(&self, id: u64) -> Result<String, String> {
        let status = self.status(id)?;
        let name = dashboard_text::unit_names::army_name(
            status,
            self.loc,
            self.recorded_language,
            || Ok(self.names),
        )?;
        let division = self.division(id)?;
        let owner = self.slot(division.roster_owner)?;
        let country = self.country_name(owner)?;
        let colour = if self.vision.at_war_proven(owner).map_err(|e| e.describe())? {
            'R'
        } else {
            'Y'
        };
        let mut text = localise(
            self.loc,
            "UNIT_COUNTER_TOOLTIP",
            &[("DIVISION", Arg::Text(&name))],
        )?;
        text.push_str(&format!(" (\u{11}{colour}{country}\u{11}!)\n"));
        Ok(text)
    }

    fn template_headers(&self, prepared: &units::PreparedMembers) -> Result<String, String> {
        let mut text = String::new();
        for &(handle, amount) in &prepared.groups {
            let (country, template) = self.template(handle)?;
            let disclosed = self
                .vision
                .shares_vision_proven(country)
                .map_err(|e| e.describe())?;
            let key = template_header_key(country == self.vision.ours(), disclosed, || {
                self.vision.at_war_proven(country).map_err(|e| e.describe())
            })?;
            let country = self.country_name(country)?;
            text.push_str(&localise(
                self.loc,
                key,
                &[
                    ("AMOUNT", Arg::Int32(amount)),
                    ("TEMPLATE", Arg::Text(&template)),
                    ("COUNTRY", Arg::Text(&country)),
                ],
            )?);
            text.push('\n');
        }
        Ok(text)
    }

    fn attrition(&self, known: &[u64]) -> Result<String, String> {
        let mut count = 0_i32;
        let mut maximum = 0_i64;
        for &id in known {
            let status = self.status(id)?;
            if status.attrition_value > status.attrition_threshold {
                count = count.wrapping_add(1);
                maximum = maximum.max(status.attrition_value);
            }
        }
        if maximum <= 0 {
            return Ok(String::new());
        }
        localise(
            self.loc,
            "ATTRITION_SOME_UNITS",
            &[("COUNT", Arg::Int32(count)), ("MAX", Arg::Fixed5(maximum))],
        )
        .map(|text| format!("{text}\n"))
    }

    fn leader_name(&self, handle: u64) -> Result<String, String> {
        let leaders = self
            .frame
            .complete::<tables::UnitLeaders>()
            .map_err(|e| e.to_string())?;
        let leader = leaders
            .iter()
            .find(|row| u64::from(row.id) << 32 | u64::from(row.reference_type) == handle)
            .ok_or_else(|| format!("UnitLeaders leader {handle} is absent"))?;
        dashboard_text::scripted_text::stored_text(
            self.loc,
            self.recorded_language,
            &leader.inherited_text_b,
            "unit leader name",
        )
    }

    fn hq(&self, out: &mut Tooltip, candidates: &[u64]) {
        for &id in candidates {
            let result: Result<
                (
                    String,
                    Option<&replay_data::rows::OrdersGroupCounterInputRow>,
                ),
                String,
            > = (|| {
                let division = self.division(id)?;
                if division.orders_group == 0 {
                    return Ok((String::new(), None));
                }
                let group = self.orders_group(division.orders_group)?;
                if group.leader == 0 || group.hq_provider != id {
                    return Ok((String::new(), None));
                }
                let input = self.group_input(group.handle)?;
                let distance = input
                    .hq_distance
                    .require("OrdersGroupCounterInputs.hq_distance")?
                    .ok_or("OrdersGroupCounterInputs.hq_distance was unreadable when recorded")?;
                let maximum = self.comms_max_distance.as_ref().map_err(Clone::clone)?;
                let name = self.leader_name(group.leader)?;
                let key = if distance >= *maximum {
                    "UNIT_LEADER_FRONT_MAX_DISTANCE_TOOLTIP"
                } else if distance < 1 {
                    "UNIT_LEADER_TOOLTIP"
                } else {
                    "UNIT_LEADER_FRONT_DISTANCE_TOOLTIP"
                };
                let text = localise(
                    self.loc,
                    key,
                    &[
                        ("NAME", Arg::Text(&name)),
                        ("DISTANCE", Arg::Int32(distance)),
                    ],
                )?;
                Ok((text, Some(input)))
            })();
            match result {
                Ok((text, Some(input))) if !text.is_empty() => {
                    if !out.title.is_empty() && !out.title.ends_with('\n') {
                        out.title.push('\n');
                    }
                    append(out, self, false, "HQ leader", Ok(text));
                    if input.withdrawing != 0 {
                        let suffix = input.leader_enroute_days
                            .require("OrdersGroupCounterInputs.leader_enroute_days")
                            .and_then(|days| days.ok_or_else(|| "OrdersGroupCounterInputs.leader_enroute_days was unreadable when recorded".to_owned()))
                            .and_then(|days| localise(self.loc, if days == 1 {
                                "UNIT_LEADER_WITHDRAWING_SUFFIX_SINGULAR"
                            } else { "UNIT_LEADER_WITHDRAWING_SUFFIX" }, &[("DAYS", Arg::Int32(days))]));
                        append(out, self, false, "HQ leader withdrawing", suffix);
                    }
                }
                Ok(_) => (),
                Err(reason) => refuse(out, "HQ leader", reason),
            }
        }
    }
}

fn template_header_key(
    ours: bool,
    disclosed: bool,
    hostile: impl FnOnce() -> Result<bool, String>,
) -> Result<&'static str, String> {
    Ok(if disclosed && !ours {
        "DIVISION_TEMPLATE_HEADER_FRIEND"
    } else if hostile()? {
        "DIVISION_TEMPLATE_HEADER_HOSTILE"
    } else if ours {
        "DIVISION_TEMPLATE_HEADER"
    } else {
        "DIVISION_TEMPLATE_HEADER_NEUTRAL"
    })
}

fn counts(loc: &Localisation, known: i32, unknown: i32, coarse: bool) -> Result<String, String> {
    let mut text = String::new();
    if unknown > 0 {
        if coarse {
            let key = if known == 0 {
                "COARSE_COUNTER_UNKNOWN_UNITS"
            } else {
                "COARSE_COUNTER_KNOWN_UNITS"
            };
            text.push_str(&localise(loc, key, &[])?);
            text.push('\n');
        } else {
            text.push_str(&localise(
                loc,
                "UNKNOWN_ARMY_DESC",
                &[("UNKNOWN", Arg::Int32(unknown))],
            )?);
            text.push('\n');
            if known > 0 {
                text.push_str(&localise(
                    loc,
                    "KNOWN_ARMY_DESC",
                    &[("KNOWN", Arg::Int32(known))],
                )?);
                text.push('\n');
            }
        }
    }
    if coarse && known > 0 {
        text.push_str(&localise(
            loc,
            "COARSE_COUNTER_ARMIES_DESC",
            &[("ARMIES", Arg::Int32(known))],
        )?);
        text.push('\n');
    }
    Ok(text)
}

fn statistics(
    loc: &Localisation,
    single: bool,
    known: &[(&DivisionRow, &DivisionStatusRow, [i64; 2])],
) -> Result<String, String> {
    if known.is_empty() {
        return Ok(String::new());
    }
    let mut text = if single {
        let (division, _, [_, maximum_organisation]) = known[0];
        localise(
            loc,
            "CURRENT_ORGANIZATION",
            &[
                ("CUR", Arg::Fixed5(division.organisation)),
                (
                    "MAX",
                    Arg::Fixed5(counter_status::effective_maximum(maximum_organisation)),
                ),
            ],
        )?
    } else {
        let value =
            counter_inputs::member_mean(known.iter().map(|(division, _, maxima)| {
                counter_status::ratio(division.organisation, maxima[1])
            }))
            .expect("known members are nonempty");
        localise(loc, "UNIT_AVERAGE_ORG", &[("VALUE", Arg::Fixed5(value))])?
    };
    text.push('\n');
    let strength = counter_inputs::member_mean(known.iter().map(|(division, status, maxima)| {
        counter_status::modified_strength(division.hit_points, maxima[0], status.strength_factor)
    }))
    .expect("known members are nonempty");
    text.push_str(&localise(
        loc,
        "UNIT_AVERAGE_STR",
        &[("VALUE", Arg::Fixed5(strength))],
    )?);
    text.push('\n');
    Ok(text)
}

fn next_hours(members: &[(u64, u32, u32, &Timing)]) -> Result<Option<i32>, String> {
    let Some(&(id, province, _, timing)) = members.first() else {
        return Ok(None);
    };
    let kind = timing
        .kind
        .ok_or_else(|| format!("unit {id} stack kind is unavailable"))?;
    let mut minimum = None;
    for &(id, location, path_total, timing) in members {
        if location != province || path_total as i32 <= 0 {
            return Ok(None);
        }
        let other = timing
            .kind
            .ok_or_else(|| format!("unit {id} stack kind is unavailable"))?;
        if other != kind {
            return Ok(None);
        }
        let remaining = timing
            .next
            .ok_or_else(|| format!("unit {id} has no next-province arrival estimate"))?;
        let hours = game_base::movement::unit::eta_hours(remaining) as i32;
        minimum = Some(minimum.map_or(hours, |previous: i32| previous.min(hours)));
    }
    Ok(minimum.filter(|&hours| hours > 0))
}

fn next_location(
    loc: &Localisation,
    hours: Option<i32>,
    estimated: bool,
) -> Result<String, String> {
    let Some(hours) = hours else {
        return Ok(String::new());
    };
    let text = if hours / 24 == 0 {
        localise(
            loc,
            "UNIT_COUNTER_MOVE_HOURS",
            &[("HOURS", Arg::Int32(hours))],
        )?
    } else {
        localise(
            loc,
            "UNIT_COUNTER_MOVE_DAYS_HOURS",
            &[
                ("DAYS", Arg::Int32(hours / 24)),
                ("HOURS", Arg::Int32(hours % 24)),
            ],
        )?
    };
    if estimated && !text.is_empty() {
        return Ok(format!("{text}{}\n\n", counter_eta::ESTIMATED_SUFFIX));
    }
    Ok(format!("{text}\n\n"))
}

fn supply(
    context: &Context<'_>,
    known: &[(&DivisionRow, &DivisionStatusRow, [i64; 2])],
) -> Result<String, String> {
    let values = known
        .iter()
        .map(|(_, status, _)| {
            let historical = || "maximum and remaining supply grace are unrecorded".to_owned();
            let maximum = *status
                .supply_grace_maximum
                .require("DivisionStatus.supply_grace_maximum")
                .map_err(|_| historical())?;
            if maximum < 1 {
                return Ok(0);
            }
            let grace = context.supply_grace.as_ref().map_err(Clone::clone)?;
            let remaining = status
                .displayed_supply_grace(Some(*grace))
                .ok_or_else(historical)?;
            let ratio = status
                .displayed_supply_ratio()
                .ok_or("the division's supply ratio is not recorded")?;
            Ok(counter_status::effective_supply(
                ratio, maximum, remaining, *grace,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let Some(value) = counter_inputs::member_mean(values) else {
        return Ok(String::new());
    };
    if value >= counter_status::FIXED {
        return Ok(String::new());
    }
    localise(
        context.loc,
        "ARMY_UNIT_SUPPLY",
        &[("VALUE", Arg::Fixed5(value))],
    )
    .map(|text| format!("{text}\n"))
}

pub fn build(
    content: &counter_content::Content,
    reads: viewer_unit_reads::movement_reads::ReadOperands<'_>,
    frame: &DecodedFrame,
    input: &CounterHover,
    vision: &Vision,
    style: Style,
) -> Tooltip {
    Batch::new(content, reads, frame, vision, style).build(input)
}

pub struct Batch<'a> {
    context: Context<'a>,
    arrival: super::division_eta::CounterQueries<'a>,
}

impl<'a> Batch<'a> {
    pub fn new(
        content: &'a counter_content::Content,
        reads: viewer_unit_reads::movement_reads::ReadOperands<'a>,
        frame: &'a DecodedFrame,
        vision: &'a Vision,
        style: Style,
    ) -> Self {
        let context = Context {
            nato: style.nato,
            diagnostics: style.diagnostics,
            content: Some(content),
            reads: Some(reads),
            dig_in_factor: content.dig_in_factor.clone(),
            loc: &content.localisation,
            recorded_language: &content.recorded_language,
            icons: content.text_icons.as_ref(),
            names: &content.division_names,
            units: &content.province_hover.units,
            supply_grace: content.supply_grace.clone(),
            comms_max_distance: content.comms_max_distance.clone(),
            frame,
            vision,
            links: frame
                .complete::<tables::CountryLinks>()
                .map_err(|e| e.to_string()),
        };
        Self {
            context,
            arrival: super::division_eta::CounterQueries::new(content, reads, frame),
        }
    }

    pub fn build_air_base(&self, province: u32, kind: i32, selected: &[u64]) -> Tooltip {
        let mut out = Tooltip::default();
        let base = (|| {
            let rows = self
                .context
                .frame
                .complete::<tables::AirBases>()
                .map_err(|e| e.to_string())?;
            let provinces = self
                .context
                .frame
                .complete::<tables::Provinces>()
                .map_err(|e| e.to_string())?;
            let state = provinces
                .iter()
                .find(|row| row.id == province)
                .ok_or("air-base province unavailable")?
                .state;
            let mut matched = rows
                .iter()
                .filter(|row| row.state == Some(state) && row.kind == kind);
            let base = matched
                .next()
                .ok_or("state's air-base identity unavailable")?;
            if matched.next().is_some() {
                return Err("state's air-base identity is not unique".to_owned());
            }
            Ok(base.id)
        })();
        match base {
            Ok(id) => {
                carrier_summary::summary(&self.context, id, &mut out);
                if kind == 0 {
                    air_base_transfer::append(&self.context, id, selected, &mut out);
                }
            }
            Err(why) => refuse(&mut out, "air-base summary", why),
        }
        out
    }

    pub fn build(&self, input: &CounterHover) -> Tooltip {
        build_context(
            &self.context,
            input,
            self.context.nato,
            |unit, ours| match unit {
                ArrivalUnit::Division(movement) => {
                    self.arrival.division_remaining(movement.division, ours)
                }
                ArrivalUnit::Railway(gun) => self.arrival.railway_remaining(gun, ours, false),
            },
        )
    }

    pub fn build_location(&self, province: u32) -> Tooltip {
        build_location(&self.context, province)
    }

    pub fn build_task_force(
        &self,
        input: &viewer_native_gui::counter_hovers::task_force::Hover,
    ) -> Tooltip {
        task_force::build(&self.context, input, |movement, ours| {
            self.arrival.task_force_remaining(movement, ours)
        })
    }

    pub fn build_task_force_port(
        &self,
        input: &viewer_native_gui::counter_hovers::task_force_port::Hover,
    ) -> Tooltip {
        task_force_port::build(&self.context, input)
    }
}

enum ArrivalUnit<'a> {
    Division(&'a DivisionMovementRow),
    Railway(&'a replay_data::rows::RailwayGunCounterInputRow),
}

fn build_context(
    context: &Context<'_>,
    input: &CounterHover,
    nato: bool,
    arrival_remaining: impl FnOnce(ArrivalUnit<'_>, bool) -> Result<i64, String>,
) -> Tooltip {
    if matches!(
        input.control,
        viewer_native_gui::counter_hovers::land::CounterControl::Ability { .. }
    ) && let Some(out) = children::specific(context, input)
    {
        return out;
    }
    let mut out = Tooltip::default();
    let resolved = input.members.first().map_or(Ok(false), |first| {
        if input.railway_gun {
            context
                .frame
                .complete::<tables::RailwayGunCounterInputs>()
                .map(|rows| rows.binary_search_by_key(first, |row| row.gun).is_ok())
                .map_err(|error| error.to_string())
        } else {
            context
                .frame
                .complete::<tables::Divisions>()
                .map(|rows| rows.binary_search_by_key(first, |row| row.id).is_ok())
                .map_err(|error| error.to_string())
        }
    });
    match resolved {
        Ok(false) => {
            if let Some(authored) = &input.authored {
                authored.fallback(context.loc, context.icons, &mut out);
            }
            return out;
        }
        Err(reason) => {
            refuse(&mut out, "representative", reason);
            return out;
        }
        Ok(true) => (),
    }
    if let Some(out) = children::specific(context, input) {
        return out;
    }
    let (mut out, handled) = if input.railway_gun {
        let (mut out, handled) = railway_gun::build(context, input, |gun, ours| {
            arrival_remaining(ArrivalUnit::Railway(gun), ours)
        });
        children::append(context, input, &mut out);
        (out, handled)
    } else {
        build_divisions(context, input, nato, arrival_remaining)
    };
    if !input.coarse
        && let Some(authored) = &input.authored
    {
        match handled {
            Ok(false) => authored.fallback(context.loc, context.icons, &mut out),
            Ok(true) => (),
            Err(_) => refuse(
                &mut out,
                "authored tooltip dispatch",
                "arrival operands are unavailable, so the native handled result is unknown",
            ),
        }
    }
    out
}

fn ordinary_destination(context: &Context<'_>, path: &[u32], count: u32) -> Result<bool, String> {
    if path.len() != count as usize {
        return Err("ordinary route count does not match its captured path".into());
    }
    let Some(&last) = path.last().filter(|&&last| last != 0) else {
        return Ok(false);
    };
    let provinces = context
        .frame
        .complete::<tables::Provinces>()
        .map_err(|error| error.to_string())?;
    Ok(provinces.binary_search_by_key(&last, |row| row.id).is_ok())
}

fn build_divisions(
    context: &Context<'_>,
    input: &CounterHover,
    nato: bool,
    arrival_remaining: impl FnOnce(ArrivalUnit<'_>, bool) -> Result<i64, String>,
) -> (Tooltip, Result<bool, String>) {
    let mut out = Tooltip::default();
    let frame = context.frame;
    let divisions = match frame.complete::<tables::Divisions>() {
        Ok(rows) => rows,
        Err(error) => {
            let reason = error.to_string();
            refuse(&mut out, "division census", reason.clone());
            return (out, Err(reason));
        }
    };
    let members: Vec<_> = input
        .members
        .iter()
        .copied()
        .filter(|id| divisions.binary_search_by_key(id, |row| row.id).is_ok())
        .collect();
    if input.coarse {
        match context.known(&members) {
            Ok(known) => {
                let unknown = members.len().wrapping_sub(known.len()) as i32;
                append(
                    &mut out,
                    context,
                    false,
                    "intel header",
                    counts(context.loc, known.len() as i32, unknown, true),
                );
                context.hq(&mut out, &known);
            }
            Err(reason) => refuse(&mut out, "intel header/stat eligibility", reason),
        }
        return (out, Ok(true));
    }
    let first = input.members[0];
    let mut handled = Ok(false);
    match context.movement(first) {
        Ok(movement) if movement.path_total as i32 > 0 && movement.target == 0 => {
            let arrival: Result<Option<counter_eta::Arrival>, String> = (|| {
                if !input.ours && input.hidden {
                    return Ok(None);
                }
                if !ordinary_destination(context, &movement.path, movement.path_total)? {
                    return Ok(None);
                }
                let remaining = arrival_remaining(ArrivalUnit::Division(movement), input.ours)?;
                Ok(Some(counter_eta::map_arrival(remaining)))
            })();
            match arrival {
                Ok(Some(arrival)) => {
                    handled = Ok(true);
                    append(
                        &mut out,
                        context,
                        true,
                        "arrival",
                        counter_eta::estimated_sentence(context.loc, &arrival, input.ours)
                            .map(|text| format!("{text}\n")),
                    );
                }
                Ok(None) => (),
                Err(reason) => {
                    refuse(&mut out, "arrival", reason.clone());
                    handled = Err(reason);
                }
            }
            let next = (|| {
                if input.members.len() != input.timing.len() {
                    return Err("division member timing is unavailable".into());
                }
                let members = input
                    .members
                    .iter()
                    .zip(input.timing.iter())
                    .filter(|(id, _)| divisions.binary_search_by_key(*id, |row| row.id).is_ok())
                    .map(|(&id, timing)| {
                        let division = context.division(id)?;
                        let movement = context.movement(id)?;
                        Ok((id, division.province, movement.path_total, timing))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                next_location(context.loc, next_hours(&members)?, true)
            })();
            append(&mut out, context, true, "next location", next);
        }
        Ok(_) => (),
        Err(reason) => {
            refuse(&mut out, "movement", reason.clone());
            handled = Err(reason);
        }
    }
    army_list(context, &members, first, nato, &mut out);
    context.hq(&mut out, &[first]);
    if context.diagnostics {
        context.template_sections(&mut out, &members);
    }
    children::append(context, input, &mut out);
    if !out.body.is_empty() && out.title.ends_with('\n') {
        out.title.pop();
    }
    (out, handled)
}

fn build_location(context: &Context<'_>, province: u32) -> Tooltip {
    let mut out = Tooltip::default();
    let members: Vec<u64> = match context.frame.complete::<tables::Divisions>() {
        Ok(rows) => rows.iter().filter(|row| row.province == province).map(|row| row.id).collect(),
        Err(error) => {
            refuse(&mut out, "division census", error.to_string());
            return out;
        }
    };
    let Some(&first) = members.first() else {
        return out;
    };
    army_list(context, &members, first, context.nato, &mut out);
    if !out.body.is_empty() && out.title.ends_with('\n') {
        out.title.pop();
    }
    out
}

fn army_list(context: &Context<'_>, members: &[u64], first: u64, nato: bool, out: &mut Tooltip) {
    let frame = context.frame;
    let vision = context.vision;
    let canonical = |raw| context.slot(raw).ok();
    let members = members.to_vec();
    match context.known(&members) {
        Ok(known) => {
            let unknown = members.len().wrapping_sub(known.len()) as i32;
            let prepared = units::prepare_members(frame, &members, &canonical, vision);
            append(
                out,
                context,
                false,
                "intel header",
                counts(context.loc, known.len() as i32, unknown, false),
            );
            let disclosed = prepared.as_ref().ok().map(|prepared| prepared.disclosed);
            if members.len() == 1 {
                if !known.is_empty() {
                    append(
                        out,
                        context,
                        false,
                        "division name",
                        context.single_header(first),
                    );
                }
                if disclosed == Some(true) {
                    let real = (|| {
                        let division = context.division(first)?;
                        if division.reveal_skip == 0 {
                            return Ok(String::new());
                        }
                        let icons = frame
                            .complete::<tables::ArmyIconInputs>()
                            .map_err(|e| e.to_string())?;
                        let icon = icons
                            .binary_search_by_key(&first, |row| row.division)
                            .map(|i| &icons[i])
                            .map_err(|_| format!("ArmyIconInputs division {first} is absent"))?;
                        if icon.alternate_template == 0 {
                            return Ok(String::new());
                        }
                        let (_, name) = context.template(icon.alternate_template)?;
                        localise(
                            context.loc,
                            "FAKE_ARMY_REAL_INFO",
                            &[("REAL_TEMPLATE", Arg::Text(&name))],
                        )
                    })();
                    append(out, context, false, "real template", real);
                }
            } else {
                append(
                    out,
                    context,
                    false,
                    "template headers",
                    prepared
                        .as_ref()
                        .map_err(Clone::clone)
                        .and_then(|prepared| context.template_headers(prepared)),
                );
                append(
                    out,
                    context,
                    false,
                    "attrition",
                    context.attrition(&known),
                );
            }
            if !known.is_empty() && (members.len() != 1 || disclosed == Some(true)) {
                let values = known
                    .iter()
                    .map(|&id| {
                        Ok((
                            context.division(id)?,
                            context.status(id)?,
                            context.maxima(id)?,
                        ))
                    })
                    .collect::<Result<Vec<_>, String>>();
                append(
                    out,
                    context,
                    true,
                    "organisation/strength",
                    values
                        .as_ref()
                        .map_err(Clone::clone)
                        .and_then(|values| statistics(context.loc, members.len() == 1, values)),
                );
                append(
                    out,
                    context,
                    true,
                    "supply",
                    values.and_then(|values| supply(context, &values)),
                );
            }
            let composition = prepared.and_then(|prepared| {
                let units = context.units.as_ref().map_err(Clone::clone)?;
                units::summary_prepared(
                    units,
                    frame,
                    &prepared,
                    &canonical,
                    vision,
                    context.loc,
                    nato,
                )
            });
            append(out, context, true, "composition", composition);
        }
        Err(reason) => refuse(out, "intel header/stat eligibility", reason),
    }
}
