mod commander;
mod organisation;
mod panel;

use super::{
    Army, Array, Block, Country, DIVISION_TEMPLATE, DivisionLandInputsRow, DivisionMovementRow,
    DivisionPanelStatsRow, Game, NAME_MEMBER, Recorded::Value, Result, Rva, Snapshot, TableId,
    TableRows, carmy, cgame_state, cunit, movement, template, templates,
};
use crate::native::game::{
    COUNTRY, CURRENT_GAME,
    equipment::entries,
    modifiers::{FEATURE_FLAGS, Modifiers},
};
use engine_executable::modifier_keys as keys;
use engine_native::{
    acclimatization_category, carmy_combat_inputs::NAME_GROUP_MEMBER, cname_group_member as naming,
    corders_group as group, creference_registry, cunit_supply_inputs as supply,
};
use engine_native_memory::walk::Buffer;
use engine_native_parts::{
    acclimatization_data as data, acclimatization_entry as entry, unit_history_layout as history,
};
use game_base::fixed5::fraction;
use game_land::acclimatization;
use replay_data::rows::{
    DivisionCamouflage, DivisionRetreatBanRow, DivisionStatusRow as Row, NameOperands,
    UnitSupplyDemand, UnitSupplyInputs, UnitSupplyOrigin, Witnessed,
};
use std::{cell::OnceCell, collections::HashMap};

const OFFICER: Rva = Rva(0x43eb6e8);
const OFFICER_DATA: Rva = Rva(0x43eb670);
const ACCLIMATIZATION: Rva = Rva(0x4423540);
const CATEGORIES: Rva = Rva(0x45a0ca0);

struct Rules {
    state: usize,
    countries: Array,
    modifiers: Modifiers,
    attrition_threshold: i64,
    training_maximum: i32,
    training_minimum: i64,
    experience_levels: Vec<i64>,
    separate_hq: bool,
    show_camouflage: i64,
    categories: Vec<usize>,
    low_organisation: i64,
}

impl Rules {
    fn read(game: &Game) -> Result<Self> {
        let define = |value: Rva, registered: Rva, bytes: usize| {
            let address = game.site(value)?;
            game.check(
                address + bytes,
                registered,
                "native division define identity mismatch",
            )?;
            Ok::<usize, &'static str>(address)
        };
        let state = game.pointer(game.site(CURRENT_GAME)?, 0)?;
        let levels = define(Rva(0x45b0ea8), Rva(0x445ed00), 24)?;
        let categories = game.pointer(game.site(CATEGORIES)?, 0)?;
        Ok(Self {
            state,
            countries: game.array(state, cgame_state::COUNTRIES, 8)?,
            modifiers: Modifiers::read(game)?,
            attrition_threshold: game.field(define(Rva(0x45b1358), Rva(0x445fcc0), 8)?, 0)?,
            training_maximum: game.field(define(Rva(0x45b0ec8), Rva(0x445ed38), 8)?, 0)?,
            training_minimum: game.field(define(Rva(0x45b0ed8), Rva(0x445ed70), 8)?, 0)?,
            experience_levels: entries::<8, _>(game, game.array(levels, 0, 8)?, |entry| {
                entry.field(0)
            })?,
            separate_hq: game.field::<u32>(game.site(FEATURE_FLAGS)?, 0)? & (1 << 17) != 0,
            show_camouflage: game.field(define(Rva(0x45ab208), Rva(0x444d810), 8)?, 0)?,
            categories: game.pointers(categories, 0)?,
            low_organisation: game.field(define(Rva(0x45b1458), Rva(0x4460040), 8)?, 0)?,
        })
    }

    fn country(&self, game: &Game, slot: u32) -> Result<usize> {
        let pointer = game.pointer(
            self.countries
                .element(slot, 8)
                .ok_or("native division country missing")?,
            0,
        )?;
        game.check(pointer, COUNTRY, "native division country type mismatch")?;
        Ok(pointer)
    }

    fn threshold(&self, game: &Game, owner: usize) -> Result<i64> {
        let key = keys::UNIT_UPKEEP_ATTRITION_FACTOR;
        let operand =
            self.modifiers
                .operands(game, key, b"MODIFIER_UNIT_UPKEEP_ATTRITION_FACTOR")?;
        let [modifier] = game.country_modifiers(owner, [key], [operand])?;
        Ok(modifier
            .wrapping_add(100_000)
            .max(0)
            .wrapping_mul(self.attrition_threshold)
            / 100_000)
    }
}

pub(super) struct Division<'a> {
    pub pointer: usize,
    pub id: u64,
    pub ordinal: u32,
    pub country: Country,
    pub links: Array,
    pub provinces: Array,
    pub body: &'a Army,
    pub inputs: Option<&'a DivisionLandInputsRow>,
    pub movement: Option<&'a DivisionMovementRow>,
    pub stats: Option<&'a movement::Stats>,
    pub panel: Option<&'a DivisionPanelStatsRow>,
}

struct Model {
    number: Result<i32>,
    camouflage: Option<(DivisionCamouflage, i64)>,
    exercising: Result<u8>,
}

#[derive(Default)]
pub(super) struct Status {
    rules: OnceCell<Result<Rules>>,
    thresholds: HashMap<usize, Result<i64>>,
    assignments: HashMap<usize, Result<commander::Assignments>>,
    rows: Vec<Result<Row>>,
    sources: panel::Sources,
    bans: Vec<Result<Option<DivisionRetreatBanRow>>>,
}

impl Status {
    pub(super) fn primary_order(&self, pointer: usize, body: &Army) -> Result<usize> {
        let group = body.pointer(carmy::ORDERS_GROUP)?;
        self.assignments
            .get(&group)
            .ok_or("native division orders group not captured")?
            .as_ref()
            .map_err(|&reason| reason)?
            .primary_order(pointer, body)
    }

    pub(super) fn capture(&mut self, game: &Game, division: Division<'_>) {
        let rules = self
            .rules
            .get_or_init(|| Rules::read(game))
            .as_ref()
            .map_err(|&reason| reason);
        let model = Model {
            number: division.body.field(carmy::RETAINED_VISUAL_VARIANT),
            camouflage: rules
                .and_then(|rules| division.camouflage(game, rules))
                .ok(),
            exercising: rules
                .and_then(|rules| division.exercising(game, rules))
                .map(u8::from),
        };
        let result = (|| {
            let rules = rules?;
            let group = division.body.pointer(carmy::ORDERS_GROUP)?;
            let assignments = self
                .assignments
                .entry(group)
                .or_insert_with(|| commander::Assignments::read(game, rules, group))
                .as_ref()
                .map_err(|&reason| reason)?;
            let owner = division.body.field::<i32>(cunit::EXPEDITIONARY_OWNER)?;
            let pointer = if owner > 0 {
                rules.country(game, division.slot(game, owner as u32)?)?
            } else {
                division.country.pointer
            };
            let threshold = *self
                .thresholds
                .entry(pointer)
                .or_insert_with(|| rules.threshold(game, pointer));
            let commander = assignments.commander(&division);
            self.bans.push(commander.map(|leader| {
                (leader.bans != 0).then_some(DivisionRetreatBanRow {
                    division: division.id,
                    owner: division.country.id,
                    bans: leader.bans,
                })
            }));
            let source = self
                .sources
                .capture(game, &division, rules, pointer, commander.ok());
            let mut row =
                division.row(game, rules, threshold?, assignments, commander.ok(), model)?;
            row.panel_source = Value(source);
            Ok(row)
        })();
        self.rows.push(result);
    }

    pub(super) fn publish(self, snapshot: &mut Snapshot) {
        snapshot.record(
            TableId::DivisionPanelSources,
            self.sources.publish(self.rows.len()),
        );
        let rows: Result<Vec<_>> = self.rows.into_iter().collect();
        let bans: Result<Vec<_>> = self.bans.into_iter().collect();
        let complete = rows
            .as_ref()
            .map(|rows| rows.len())
            .map_err(|&reason| reason);
        snapshot.record(
            TableId::DivisionRetreatBans,
            bans.and_then(|bans| {
                if bans.len() != complete? {
                    return Err("native retreat ban roster incomplete");
                }
                let mut bans: Vec<_> = bans.into_iter().flatten().collect();
                bans.sort_unstable_by_key(|row| row.division);
                Ok(TableRows::DivisionRetreatBans(bans))
            }),
        );
        snapshot.record(
            TableId::DivisionStatus,
            rows.map(|mut rows| {
                rows.sort_unstable_by_key(|row| row.division);
                TableRows::DivisionStatus(rows)
            }),
        );
    }
}

impl Division<'_> {
    fn slot(&self, game: &Game, id: u32) -> Result<u32> {
        game.field(
            self.links
                .element(id, 4)
                .ok_or("native division country link missing")?,
            0,
        )
    }

    fn maximum(&self, index: usize) -> Result<i64> {
        self.panel
            .and_then(|panel| panel.panel_stats[index])
            .map(|maximum| maximum.max(100))
            .ok_or("native division maximum missing")
    }

    fn exercising(&self, game: &Game, rules: &Rules) -> Result<bool> {
        let group = self.body.pointer(carmy::ORDERS_GROUP)?;
        if group == 0 || game.field::<u8>(group, group::TRAINING)? == 0 {
            return Ok(false);
        }
        let flag = |offset| {
            let array = game.array(rules.state, offset, 1)?;
            game.field::<u8>(
                array
                    .element(self.country.canonical_slot, 1)
                    .ok_or("native training country missing")?,
                0,
            )
        };
        let autonomous =
            flag(cgame_state::AUTONOMOUS_STATUS)? != 0 && flag(cgame_state::HUMAN_STATUS)? == 0;
        if autonomous || game.field::<u8>(group, group::STOP_AT_MAXIMUM)? != 0 {
            let inputs = self.inputs.ok_or("native exercise manpower missing")?;
            let manpower = inputs.manpower.iter().fold(0_i32, |sum, contributor| {
                sum.wrapping_add(contributor.amount)
            });
            let experience = if manpower < 1 {
                0
            } else {
                fraction(
                    self.body.field(carmy::EXPERIENCE)?,
                    i64::from(manpower) * 100_000,
                )?
            };
            let level = rules
                .experience_levels
                .iter()
                .take_while(|&&threshold| threshold <= experience)
                .count();
            if level as i32 >= rules.training_maximum {
                return Ok(false);
            }
        }
        let deployment = self.body.field(carmy::DEPLOYMENT_TYPE)?;
        if creference_registry::resolve_linux(game, &game.image, deployment)?.is_some() {
            return Ok(false);
        }
        let strength = fraction(self.body.field(carmy::STRENGTH)?, self.maximum(0)?)?;
        Ok(strength.clamp(0, 100_000) > rules.training_minimum)
    }

    fn camouflage(&self, game: &Game, rules: &Rules) -> Result<(DivisionCamouflage, i64)> {
        let at = carmy::ACCLIMATIZATION;
        if self.body.pointer(at)? != game.site(ACCLIMATIZATION)? {
            return Err("native division acclimatization type mismatch");
        }
        let list = Array::from_header(self.body.field(at + data::DATA)?, entry::STRIDE)
            .ok_or("invalid native acclimatization entries")?;
        let mut best = acclimatization::Strongest::new();
        for (category, weight) in entries::<{ entry::STRIDE }, _>(game, list, |value| {
            Ok((
                value.pointer(entry::CATEGORY)?,
                value.field::<i64>(entry::WEIGHT)?,
            ))
        })? {
            best.offer(category, weight);
        }
        let Some((pointer, weight)) = best.winner() else {
            return Ok((DivisionCamouflage { category: None }, 100_000));
        };
        if pointer == 0 || !rules.categories.contains(&pointer) {
            return Err("native acclimatization category missing");
        }
        let maximum = self.body.field(at + data::MAXIMUM)?;
        let factor = if pointer == self.body.pointer(at + data::ACTIVE)? {
            acclimatization::movement_factor(
                weight,
                maximum,
                game.field(pointer, data::CATEGORY_FACTOR)?,
            )
        } else {
            100_000
        };
        let category = acclimatization::shows(weight, maximum, rules.show_camouflage)
            .then(|| game.field(pointer, acclimatization_category::TOKEN))
            .transpose()?;
        Ok((DivisionCamouflage { category }, factor))
    }

    fn officer_experience(&self, game: &Game) -> Result<i64> {
        if self.body.pointer(history::OFFICER)? != game.site(OFFICER)?
            || self.body.pointer(history::OFFICER + 0x18)? != game.site(OFFICER_DATA)?
        {
            return Err("native division officer type mismatch");
        }
        self.body.field(history::OFFICER + 0x88)
    }

    fn row(
        &self,
        game: &Game,
        rules: &Rules,
        threshold: i64,
        assignments: &commander::Assignments,
        commander: Option<commander::Commander>,
        model: Model,
    ) -> Result<Row> {
        let body = self.body;
        let ratio = body.field(carmy::COUNTER_SUPPLY_STATUS)?;
        let grace = body.field(carmy::REMAINING_SUPPLY_GRACE)?;
        let days: i32 = body.field(carmy::OUT_OF_SUPPLY_DAYS)?;
        let exact = days != 0;
        let invalid_orders = body.field(carmy::INVALID_ORDERS)?;
        let name = body
            .pointer(NAME_GROUP_MEMBER)
            .and_then(|pointer| Name::read(game, pointer))
            .ok();
        let cached = name
            .as_ref()
            .and_then(|name| name.body.text(game, name.pointer, naming::CACHED_NAME).ok());
        let naming = name.and_then(|name| name.operands(game).ok());
        let stats = self.stats.ok_or("native division status stats missing")?;
        let adjusters = game.division_adjusters(stats).ok();
        let organisation = self.movement_organisation(game, rules);
        let mut move_flags = 0;
        if body.field::<u8>(carmy::EXILED)? != 0 {
            move_flags |= Row::MOVE_EXILED;
        }
        if stats.field::<u8>(movement::EXFILTRATE)? != 0 {
            move_flags |= Row::MOVE_CAN_EXFILTRATE_FROM_COAST;
        }
        if carmy::linux_noncore_supply_bypass(&body.0)? != 0 {
            move_flags |= Row::MOVE_NONCORE_SUPPLY_BYPASS;
        }
        if body.field::<i64>(carmy::AIR_SUPPLY)? > 0 {
            move_flags |= Row::MOVE_NONCORE_AIR;
        }
        match organisation {
            Ok(Some(_)) => move_flags |= Row::MOVE_LOW_ORGANISATION,
            Ok(None) => {}
            Err(_) => move_flags |= Row::MOVE_ORGANISATION_REFUSED,
        }
        let exact_org = organisation.ok().flatten();
        let previous = body.pointer(carmy::PREVIOUS_TEMPLATE)?;
        Ok(Row {
            division: self.id,
            entrenchment: body.field(carmy::ENTRENCHMENT)?,
            entrenchment_cap: body.field(carmy::ENTRENCHMENT_CAP)?,
            supply_ratio: (!exact).then(|| Row::SUPPLY_RATIO_STEP.round(ratio)),
            attrition_value: Row::displayed_attrition(
                threshold,
                body.field(carmy::COUNTER_ATTRITION)?,
            ),
            attrition_threshold: threshold,
            exercising: model.exercising?,
            has_order: u8::from(assignments.has_order(self.pointer)),
            invalid_orders,
            strength_factor: body.field(carmy::STRENGTH_FACTOR)?,
            model_number: model.number?,
            acclimatization_maximum: None,
            acclimatization: Vec::new(),
            move_flags,
            border_combat_stats: Value(self.border_stats(stats)?),
            naming: Value(naming.as_ref().map(|(operands, _)| operands.clone())),
            supply_grace_maximum: Value(body.field(carmy::MAXIMUM_SUPPLY_GRACE)?),
            supply_grace_remaining: Value(if exact {
                0
            } else {
                Row::SUPPLY_GRACE_STEP.round(grace)
            }),
            country_ordinal: Value(Some(self.ordinal)),
            invalid_orders_reason: Value(
                (invalid_orders != 0)
                    .then(|| body.field(cunit::INVALID_ORDERS_REASON))
                    .transpose()?,
            ),
            supply: Value(game.unit_supply_inputs(self.pointer).ok().map(Into::into)),
            dig_in_factor: Value(commander.map(|leader| leader.dig_in)),
            name: Value(cached),
            attack: Value(Witnessed(None)),
            camouflage: Value(model.camouflage.as_ref().map(|(camo, _)| camo.clone())),
            attack_stats: Value(adjusters.as_ref().map(|(attack, _)| attack.clone())),
            weather_factor: Value(model.camouflage.map(|(_, factor)| factor)),
            name_template: Value(Witnessed(naming.map(|(_, template)| template))),
            movement_stats: Value(adjusters.map(|(_, movement)| movement)),
            out_of_supply_days: Value(Some(days)),
            commander_modifiers: Value(commander.map(|leader| leader.modifiers)),
            supply_ratio_exact: Value(exact.then_some(ratio)),
            supply_grace_exact: Value(exact.then_some(grace)),
            experience: Value(Some(body.field(carmy::EXPERIENCE)?)),
            pending_template: Value(
                game.reference(previous, DIVISION_TEMPLATE, template::REFERENCE_TYPE)
                    .ok(),
            ),
            officer_experience: Value(self.officer_experience(game).ok()),
            career_counter: Value(Some(body.field(history::CAREER_COUNTER)?)),
            panel_source: Value(None),
            combat_movement: Value(self.combat_movement(game, rules).ok()),
            organisation_exact: Value(exact_org.map(|pair| pair[0])),
            maximum_organisation_exact: Value(exact_org.map(|pair| pair[1])),
            commander_width_factor: Value(commander.and_then(|leader| leader.width)),
        })
    }
}

pub(super) struct Name {
    pointer: usize,
    body: Block<{ naming::FLAG_B + 1 }>,
}

impl Name {
    pub(super) fn read(game: &Game, pointer: usize) -> Result<Self> {
        let body = Block::read(game, pointer)?;
        if body.pointer(0)? != game.site(NAME_MEMBER)? {
            return Err("native division name type mismatch");
        }
        Ok(Self { pointer, body })
    }

    pub(super) fn operands(&self, game: &Game) -> Result<(NameOperands, u64)> {
        let template = self.body.field(naming::TEMPLATE_REFERENCE)?;
        let mut operands = NameOperands {
            kind: self.body.field(naming::TYPE)?,
            order: self.body.field(naming::ORDER)?,
            ordered: self.body.field(naming::FLAG_A)?,
            programmatic: self.body.field(naming::FLAG_B)?,
            custom: Vec::new(),
            group: Vec::new(),
        };
        let custom = self.body.text(game, self.pointer, naming::OVERRIDE_NAME)?;
        if operands.programmatic == 0 {
            operands.custom = custom.clone();
        } else if operands.kind == 2 && !custom.is_empty() {
            return Err("native division has an operative naming group");
        }
        if operands.kind == 0 && operands.custom.is_empty() {
            let mut group = 0;
            if let Some(object) = creference_registry::resolve_linux(game, &game.image, template)? {
                if game.reference(object, DIVISION_TEMPLATE, template::REFERENCE_TYPE)? != template
                {
                    return Err("native division naming template identity mismatch");
                }
                group = game.pointer(object, naming::TEMPLATE_NAME_GROUP)?;
            }
            if group == 0 {
                operands.custom = custom;
            } else {
                game.check(
                    group,
                    templates::NAME_GROUP,
                    "native division name group type mismatch",
                )?;
                operands.group = game.text(group + naming::GROUP_KEY)?;
            }
        }
        Ok((operands, template))
    }
}

impl Game {
    pub(in crate::native::game) fn unit_supply_inputs(
        &self,
        pointer: usize,
    ) -> Result<UnitSupplyInputs> {
        let mut origins = Vec::new();
        let inputs = supply::capture_buffer(self, pointer, Buffer::Growing(&mut origins))
            .map_err(supply::Failure::reason)?;
        let displayed = |value| UnitSupplyInputs::STEP.round(value);
        let demand = |input: supply::Demand| UnitSupplyDemand {
            count: input.count,
            value: displayed(input.value),
        };
        let origins = inputs.origins_len.ok().map(|count| {
            origins
                .into_iter()
                .take(count)
                .map(|origin| UnitSupplyOrigin {
                    province: origin.province,
                    requested: displayed(origin.requested),
                    received: displayed(origin.received),
                })
                .collect()
        });
        Ok(UnitSupplyInputs {
            asked: displayed(inputs.asked),
            received: displayed(inputs.received),
            from_state: displayed(inputs.from_state),
            air_drops: displayed(inputs.air_drops),
            disruption: displayed(inputs.disruption),
            division_demand: demand(inputs.division_demand),
            airplane_demand: demand(inputs.airplane_demand),
            ship_demand: demand(inputs.ship_demand),
            origins,
        })
    }
}
