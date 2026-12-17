use super::super::rules::Lines;
use super::*;
use engine_native_air::raid_tooltip_operands::{
    ADDITIONAL_ORDER,
    ESSENTIAL_ORDER,
    definition_key,
};
use content_reader_parser::parser::Item;
use std::collections::BTreeMap;
use viewer_foundation::tooltip_text::country_localised;

fn add(lines: &mut Lines, key: &str, text: Result<String>) {
    lines.push((key.into(), text));
}

fn combine(result: &mut Eval, next: Eval) {
    *result = result.clone().and(|| next);
}

impl Context<'_, '_> {
    fn unit_requirements(&self, kind: &RaidType) -> Lines {
        super::super::requirements::build(
            self.loc,
            self.assets.equipment(),
            kind,
            |key| self.equipment_name(key),
            |key| {
                let token = self
                    .world
                    .token_of(key.as_bytes())
                    .map_err(|why| why.to_string())?
                    .unwrap_or(0);
                let rows = self
                    .world
                    .frame()
                    .complete::<tables::RaidTooltipOperands>()
                    .map_err(|e| e.to_string())?;
                let mut active = rows
                    .iter()
                    .filter(|r| {
                        r.raid == 0
                            && r.kind == engine_native_air::raid_tooltip_operands::SUBUNIT_ACTIVE
                    })
                    .collect::<Vec<_>>();
                active.sort_unstable_by_key(|r| r.ordinal);
                active
                    .iter()
                    .find(|r| r.key == token)
                    .or_else(|| active.iter().find(|r| r.key == 0))
                    .map(|r| r.raw != 0)
                    .ok_or_else(|| "global subunit definition witness absent".into())
            },
        )
    }
    fn source_description(&self, raid: &RaidRow) -> Result<String> {
        let source = &raid.source;
        let ship =
            (u64::from(source.ship_reference_id) << 32) | u64::from(source.ship_reference_type);
        let is_ship = source.kind_present != 0 && matches!(source.kind, Some(3 | 4));
        let location = if is_ship {
            super::super::names::Name::new(self.world.frame(), raid)?.source(
                &self.assets.tooltip,
                self.loc,
                self.recorded_language,
                ship,
            )?
        } else {
            let province = if source.kind_present != 0 && source.kind == Some(5) {
                unit_inputs::source_province(self.assets, self.world, raid, &mut None)?.0
            } else {
                source.province
            };
            let rows = self
                .world
                .frame()
                .complete::<tables::Provinces>()
                .map_err(|e| e.to_string())?;
            self.state_name(
                rows.iter()
                    .find(|r| r.id == province)
                    .ok_or("source province absent")?
                    .state,
            )?
        };
        let what = if source.kind_present == 0 {
            String::new()
        } else {
            match source.kind {
                Some(0 | 3 | 4) => {
                    match super::super::names::Name::new(self.world.frame(), raid)?
                        .source_air_base_kind()?
                    {
                        0 => self.plain("air_base")?,
                        1 => self.plain("rocket_site")?,
                        2 => self.plain("mega_gun_emplacement")?,
                        _ => String::new(),
                    }
                }
                Some(1) => self.plain("rocket_site")?,
                Some(2) => self.plain("naval_base")?,
                Some(5) => {
                    self.plain(&self.assets.building(self.world, source.building_type)?.name)?
                }
                _ => String::new(),
            }
        };
        localise(
            self.loc,
            "raid_source_desc",
            &[
                ("WHAT", Arg::Text(&what)),
                ("LOCATION", Arg::Text(&location)),
            ],
        )
    }
    fn plain(&self, key: &str) -> Result<String> {
        localise(self.loc, key, &[])
    }
    fn condition(&self, lines: &mut Lines, trigger: &[Item], scopes: Scopes, name: &str) -> Eval {
        let result = self.world.evaluate(trigger, scopes);
        match &result {
            Eval::False => {
                let title = match scopes.root {
                    Scope::Country(c) => self.countries.name(c),
                    _ => Err("raid trigger ROOT is not country".into()),
                };
                add(
                    lines,
                    "raid_tooltip_trigger_title",
                    title.and_then(|title| {
                        localise(
                            self.loc,
                            "raid_tooltip_trigger_title",
                            &[("TITLE", Arg::Text(&title))],
                        )
                    }),
                );
                lines.extend(self.trigger_text(trigger, scopes, name));
            }
            Eval::Unknown(reasons) => add(
                lines,
                name,
                Err(reasons.iter().cloned().collect::<Vec<_>>().join("; ")),
            ),
            Eval::True => {}
        }
        result
    }
    pub(super) fn conditions(
        &self,
        kind: &RaidType,
        scope: &RaidScope,
        scopes: Scopes,
        launch: bool,
        source: Option<Result<Option<u32>>>,
    ) -> (Eval, Lines) {
        let mut lines = Vec::new();
        let owner = match scopes.root {
            Scope::Country(c) => c,
            _ => self.ours,
        };
        let mut result = self.condition(
            &mut lines,
            &kind.visible,
            Scopes::of(Scope::Country(owner)),
            "raid visible",
        );
        combine(
            &mut result,
            offers::category_admits_unlock(self.assets, self.world, owner, kind),
        );
        let used = crate::map::raids::eligibility::used_up(self.assets, self.world, owner, kind);
        match &used {
            Eval::True => add(
                &mut lines,
                "tooltip_raid_already_launched",
                self.plain("tooltip_raid_already_launched"),
            ),
            Eval::Unknown(r) => add(
                &mut lines,
                "tooltip_raid_already_launched",
                Err(r.iter().cloned().collect::<Vec<_>>().join("; ")),
            ),
            _ => {}
        }
        combine(&mut result, used.negate());
        combine(
            &mut result,
            self.condition(&mut lines, &kind.show_target, scopes, "raid show_target"),
        );
        let cooldown = self.cooldown_days(owner, kind, scope);
        match cooldown {
            Ok(Some(days)) => {
                add(
                    &mut lines,
                    "tooltip_raid_on_cooldown",
                    localise(
                        self.loc,
                        "tooltip_raid_on_cooldown",
                        &[("DAYS", Arg::Int32(days))],
                    ),
                );
                combine(&mut result, Eval::False);
            }
            Ok(None) => {}
            Err(reason) => {
                add(&mut lines, "tooltip_raid_on_cooldown", Err(reason.clone()));
                combine(&mut result, Eval::unknown(reason));
            }
        }
        combine(
            &mut result,
            self.condition(&mut lines, &kind.available, scopes, "raid available"),
        );
        if launch {
            combine(
                &mut result,
                self.condition(&mut lines, &kind.launchable, scopes, "raid launchable"),
            );
        }
        if let Some(source) = source
            && self.world.has_children(&kind.launchable_from) != Ok(false)
        {
            match source {
                Ok(Some(country)) => combine(
                    &mut result,
                    self.condition(
                        &mut lines,
                        &kind.launchable_from,
                        Scopes {
                            root: Scope::Country(country),
                            this: Scope::Country(country),
                            ..scopes
                        },
                        "raid launchable_from",
                    ),
                ),
                other => {
                    let reason = other
                        .err()
                        .unwrap_or_else(|| "raid source country is null".into());
                    add(&mut lines, "raid launchable_from", Err(reason.clone()));
                    combine(&mut result, Eval::unknown(reason));
                }
            }
        }
        (result, lines)
    }
    fn cooldown_days(&self, owner: u32, kind: &RaidType, scope: &RaidScope) -> Result<Option<i32>> {
        let rows = self
            .world
            .frame()
            .complete::<tables::RaidCooldowns>()
            .map_err(|e| e.to_string())?;
        let Some(token) = self
            .world
            .token_of(kind.name.as_bytes())
            .map_err(|why| why.to_string())?
        else {
            return Ok(None);
        };
        Ok(rows
            .iter()
            .find(|row| {
                let s = &row.scope;
                row.owner_slot == owner
                    && row.raid_type == token
                    && s.building_type == scope.building_type
                    && (scope.building_type == 0
                        || (s.building_location == scope.building_location
                            && s.building_flags == scope.building_flags))
                    && s.province == scope.province
                    && s.state == scope.state
                    && s.leader_reference == scope.leader_reference
            })
            .map(|row| row.days))
    }
    fn equipment_order<'a>(
        &self,
        kind: &'a RaidType,
        additional: bool,
    ) -> Result<Vec<(&'a str, i32)>> {
        let required = if additional {
            &kind.additional_equipment
        } else {
            &kind.essential_equipment
        };
        let mut amounts: BTreeMap<&str, i32> =
            required.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        if amounts.is_empty() {
            return Ok(Vec::new());
        }
        let token = self
            .world
            .token_of(kind.name.as_bytes())
            .map_err(|why| why.to_string())?
            .ok_or("raid type token absent")?;
        let key = definition_key(token);
        let family = if additional {
            ADDITIONAL_ORDER
        } else {
            ESSENTIAL_ORDER
        };
        let rows = self
            .world
            .frame()
            .complete::<tables::RaidTooltipOperands>()
            .map_err(|e| e.to_string())?;
        let mut rows: Vec<_> = rows
            .iter()
            .filter(|r| r.raid == key && r.kind == family)
            .collect();
        rows.sort_unstable_by_key(|r| r.ordinal);
        let count = rows
            .first()
            .filter(|r| r.key == 0)
            .ok_or("raid equipment map order witness absent")?
            .raw;
        if usize::try_from(count).ok() != Some(amounts.len()) || rows.len() != amounts.len() + 1 {
            return Err("raid equipment map differs from content".into());
        }
        let mut out = Vec::new();
        for row in rows.into_iter().skip(1) {
            let key = self
                .world
                .token(row.key)
                .map_err(|why| why.to_string())?
                .ok_or("raid equipment token absent")?;
            let name = std::str::from_utf8(key).map_err(|e| e.to_string())?;
            let (name, amount) = amounts
                .remove_entry(name)
                .ok_or("raid equipment map token differs from content")?;
            out.push((name, amount));
        }
        Ok(out)
    }
    fn shortages(
        &self,
        kind: &RaidType,
        additional: bool,
        waiting: bool,
        header: bool,
        nukes: Result<i32>,
        have: impl Fn(&str) -> Result<i32>,
    ) -> (bool, Lines) {
        let mut lines = Vec::new();
        let mut met = true;
        let required = if additional {
            kind.additional_nukes
        } else {
            kind.nukes
        };
        let nuke = if kind.thermonuclear {
            engine_executable::fixed_tokens::FixedToken::ThermonuclearBomb
        } else {
            engine_executable::fixed_tokens::FixedToken::NuclearBomb
        };
        let name = || {
            self.world
                .token(nuke.id())
                .map_err(|why| why.to_string())?
                .ok_or("nuke name token absent")
                .and_then(|b| nuke.verify(b).map(|()| b))
                .and_then(|b| std::str::from_utf8(b).map_err(|_| "nuke token is not UTF8"))
                .map_err(str::to_owned)
                .and_then(|key| self.plain(key))
        };
        let mut entry =
            |label: &str, name: Result<String>, required: i32, have: Result<i32>| match have {
                Ok(have) if have >= required => {}
                Ok(have) => {
                    met = false;
                    add(
                        &mut lines,
                        label,
                        name.and_then(|name| {
                            localise(
                                self.loc,
                                "tooltip_raid_missing_equipment_entry",
                                &[
                                    ("EQUIPMENT", Arg::Text(&name)),
                                    ("AMOUNT", Arg::Int32(required.wrapping_sub(have))),
                                ],
                            )
                        }),
                    );
                }
                Err(reason) => {
                    met = false;
                    add(&mut lines, label, Err(reason));
                }
            };
        entry(
            "tooltip_raid_missing_equipment_entry: nukes",
            name(),
            required,
            nukes,
        );
        match self.equipment_order(kind, additional) {
            Ok(order) => {
                for (name, required) in order {
                    entry(
                        &format!("tooltip_raid_missing_equipment_entry: {name}"),
                        self.equipment_name(name),
                        required,
                        have(name),
                    );
                }
            }
            Err(reason) => {
                met = false;
                add(
                    &mut lines,
                    "tooltip_raid_missing_equipment_entry",
                    Err(reason),
                );
            }
        }
        if !met && header {
            let key = if waiting {
                "tooltip_raid_waiting_for_equipment"
            } else {
                "tooltip_raid_missing_equipment_header"
            };
            lines.insert(0, (key.into(), self.plain(key)));
        }
        (met, lines)
    }
    fn equipment_name(&self, key: &str) -> Result<String> {
        let operands = self
            .countries
            .operands(self.ours)
            .ok_or("viewer country naming operands absent")?
            .as_ref()?;
        country_localised(self.loc, Ok(&operands.tag), key)
    }
    pub(super) fn offer_denial<'a, 'w>(
        &self,
        launcher: &launch::Launcher<'w, 'a>,
        local: &launch::Local<'_, 'a>,
        kind: &RaidType,
        scope: &RaidScope,
        scopes: Result<Scopes>,
    ) -> Lines {
        let mut lines = Vec::new();
        match known(launcher.command_power(kind)) {
            Ok(false) => add(
                &mut lines,
                "raid_insufficient_command_power",
                localise(
                    self.loc,
                    "raid_insufficient_command_power",
                    &[("COST", Arg::Fixed5(kind.command_power_raw))],
                ),
            ),
            Err(reason) => add(&mut lines, "raid_insufficient_command_power", Err(reason)),
            _ => {}
        }
        lines.extend(
            self.shortages(
                kind,
                false,
                false,
                true,
                launcher.nuke_count(kind),
                |name| launcher.stockpile(name),
            )
            .1,
        );
        match scopes {
            Ok(scopes) => lines.extend(self.conditions(kind, scope, scopes, false, None).1),
            Err(e) => add(&mut lines, "raid preparation triggers", Err(e)),
        }
        match known(launcher.valid_units(local, kind)) {
            Ok(false) => {
                add(
                    &mut lines,
                    "tooltip_raid_no_valid_unit",
                    self.plain("tooltip_raid_no_valid_unit"),
                );
                lines.extend(self.unit_requirements(kind));
            }
            Ok(true) => match known(launcher.reachable(local, kind, scope)) {
                Ok(false) => add(
                    &mut lines,
                    "tooltip_raid_cannot_reach",
                    self.plain("tooltip_raid_cannot_reach"),
                ),
                Err(e) => add(&mut lines, "tooltip_raid_cannot_reach", Err(e)),
                _ => {}
            },
            Err(e) => add(&mut lines, "tooltip_raid_no_valid_unit", Err(e)),
        }
        lines
    }
    pub(super) fn raid_diagnostics(
        &self,
        raid: &RaidRow,
        target: &RaidTargetRow,
        kind: &RaidType,
    ) -> (Result<bool>, Lines) {
        let mut lines = Vec::new();
        let source = unit_inputs::source_province(self.assets, self.world, raid, &mut None);
        match source
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|(province, _)| unit_inputs::unit_at_source(self.world, raid, *province))
        {
            Ok(false) => add(
                &mut lines,
                "raid_unit_not_yet_at_source",
                (|| {
                    let name = super::super::names::Name::new(self.world.frame(), raid)?
                        .description(&self.assets.tooltip, self.loc, self.recorded_language)?;
                    localise(
                        self.loc,
                        "raid_unit_not_yet_at_source",
                        &[
                            ("UNIT", Arg::Text(&name)),
                            ("SOURCE", Arg::Text(&self.source_description(raid)?)),
                        ],
                    )
                })(),
            ),
            Err(reason) => add(&mut lines, "raid_unit_not_yet_at_source", Err(reason)),
            _ => {}
        }
        match unit_inputs::raid_pool(self.world.frame(), raid) {
            Ok(pool) => {
                let have = |name: &str| -> Result<i32> {
                    let token = self
                        .world
                        .token_of(name.as_bytes())
                        .map_err(|why| why.to_string())?
                        .ok_or("raid pool equipment token absent")?;
                    let mut value = (pool
                        .archetype_totals
                        .iter()
                        .find(|(key, _)| *key == token)
                        .map(|(_, v)| *v)
                        .unwrap_or(0)
                        / 100_000) as i32;
                    let (equipment, _) = self.assets.equipment()?;
                    let definition = equipment
                        .named(name)
                        .ok_or_else(|| format!("raid equipment {name} is not in the content"))?;
                    if equipment.category(definition) & 1 != 0 {
                        value = value.max(-1);
                    }
                    Ok(value)
                };
                let (met, essential) =
                    self.shortages(kind, false, true, true, Ok(pool.nukes), have);
                lines.extend(essential);
                lines.extend(
                    self.shortages(kind, true, true, met, Ok(pool.nukes), have)
                        .1,
                );
            }
            Err(reason) => add(
                &mut lines,
                "tooltip_raid_waiting_for_equipment",
                Err(reason),
            ),
        }
        let scopes = match self.scopes(&target.scope) {
            Ok(s) => Scopes {
                root: Scope::Country(raid.parent_slot),
                this: Scope::Country(raid.parent_slot),
                ..s
            },
            Err(reason) => {
                add(&mut lines, "raid trigger scope", Err(reason.clone()));
                return (Err(reason), lines);
            }
        };
        let source = source.map(|(_, country)| country).and_then(|c| c);
        let (allowed, triggers) = self.conditions(
            kind,
            &target.scope,
            scopes,
            raid.phase == 3,
            (raid.phase == 3).then_some(source),
        );
        lines.extend(triggers);
        (known(allowed), lines)
    }
}
