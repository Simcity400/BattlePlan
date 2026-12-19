use super::super::{
    BUILDING, BUILDING_STATUS, BUILDING_TEMPLATE, LOCAL_PLAYER, OBSERVED_COUNTRY, STATE, ordered,
};
use super::{
    Block, Country, Diplomacy, FIRST_COUNTRY, Game, Result, SECOND_COUNTRY, Snapshot, TableId,
    TableRows, crelation, cwar_relation,
};
use engine_native::{
    ccountry, cprovince::buildings, cstate, cwar_relation::participation as ledger,
};
use engine_native_parts::cbuilding_template;
use replay_data::rows::{
    WarCapturedProvinceRow, WarNameRuleRow, WarOverviewCountryRow, WarOwnedRelationRow,
    WarParticipationRow, WarRelationGoalRow,
};
use std::collections::{HashMap, HashSet};

const FIRST_GOALS: usize = 0x1a8;
const SECOND_GOALS: usize = 0x1c0;
const FIRST_LEDGER: usize = 0x70;
const SECOND_LEDGER: usize = 0x100;
const LEDGERS: [usize; 2] = [FIRST_LEDGER, SECOND_LEDGER];
const TREE_HEADER: usize = 0x68;
const SIZE: usize = 0x20;
const KEY: usize = 0x20;
const DYNAMIC_MAJOR: usize = 0x141a;
const OFFSITE: usize = 0x1318;
const BUILDING_DEFINITION: usize = 0x1c0;

#[derive(Default)]
pub(super) struct Wars {
    pub(super) active: Vec<(u32, u32, usize)>,
    pub(super) owned: Vec<(Country, u32, usize)>,
}

struct OwnedWars {
    rows: Vec<WarOwnedRelationRow>,
    goals: Result<Vec<WarRelationGoalRow>>,
}

impl Diplomacy<'_> {
    pub(super) fn overview(&self, state: usize, mut wars: Wars, snapshot: &mut Snapshot) {
        wars.active
            .sort_unstable_by_key(|&(first, second, _)| (first, second));
        snapshot.record(TableId::WarParticipation, self.game.war_scores(&wars));
        snapshot.record(
            TableId::WarCapturedProvinces,
            self.game.captured_provinces(&wars, state),
        );
        let view = self.viewpoint(state);
        snapshot.record(
            TableId::WarNameRules,
            view.and_then(|country| self.game.war_name_rule(country)),
        );
        let relations = self.owned_wars(&wars);
        match relations {
            Ok(OwnedWars { rows: owned, goals }) => {
                snapshot.record(
                    TableId::WarOverviewCountries,
                    view.and_then(|country| self.war_countries(country, &owned)),
                );
                snapshot.tables.push(TableRows::WarOwnedRelations(owned));
                snapshot.record(
                    TableId::WarRelationGoals,
                    goals.map(TableRows::WarRelationGoals),
                );
            }
            Err(reason) => {
                snapshot.unavailable.extend([
                    (TableId::WarOwnedRelations, reason),
                    (TableId::WarRelationGoals, reason),
                    (TableId::WarOverviewCountries, reason),
                ]);
            }
        }
    }

    fn war_countries(
        &self,
        view: Option<Country>,
        owned: &[WarOwnedRelationRow],
    ) -> Result<TableRows> {
        let mut reachable = HashSet::new();
        let mut enemies = HashSet::new();
        let mut subjects = Vec::new();
        if let Some(player) = view {
            reachable.insert(player.canonical_slot);
            let diplomacy = self.game.diplomacy(player.pointer)?;
            subjects = self.game.slots(diplomacy, super::diplomacy::RELATIONS)?;
            for war in owned.iter().filter(|war| war.owner == player.id) {
                let first = self.slot(war.first_country)?;
                let second = self.slot(war.second_country)?;
                let target = if first == player.canonical_slot {
                    second
                } else {
                    first
                };
                reachable.insert(target);
                if war.retired == 0 {
                    enemies.insert(target);
                }
            }
            for war in owned {
                if enemies.contains(&self.slot(war.owner)?) {
                    reachable.insert(self.slot(war.first_country)?);
                    reachable.insert(self.slot(war.second_country)?);
                }
            }
        }
        let mut rows = Vec::new();
        let mut templates = HashMap::new();
        let mut owners = HashSet::new();
        for war in owned {
            if !owners.insert(war.owner) {
                continue;
            }
            let (country, _) = self.country(war.owner)?;
            let mut row = WarOverviewCountryRow {
                country: country.id,
                major: self.game.field(country.pointer, DYNAMIC_MAJOR)?,
                ..Default::default()
            };
            if let Some(player) = view.filter(|_| reachable.contains(&country.canonical_slot)) {
                row.divisions = self
                    .game
                    .array(country.pointer, ccountry::DIVISIONS, 8)?
                    .count as i32;
                row.factories = self.war_factories(country, &mut templates)?;
                if player.canonical_slot != country.canonical_slot {
                    let &pair = subjects
                        .get(country.canonical_slot as usize)
                        .ok_or("native war viewpoint missing relation")?;
                    self.game.check(
                        pair,
                        super::RELATION_STATUS,
                        "native war viewpoint relation type mismatch",
                    )?;
                    if self.slot(self.game.field(pair, super::status::TARGET_COUNTRY)?)?
                        != country.canonical_slot
                        || self.game.pointer(pair, super::STATUS_OWNER)?
                            != self.game.diplomacy(player.pointer)?
                    {
                        return Err("native war viewpoint relation owner or target mismatch");
                    }
                    let pointer = self.game.pointer(pair, super::relations::STATUS_SUBJECT)?;
                    if pointer != 0 {
                        self.game.check(
                            pointer,
                            super::relations::SUBJECT,
                            "native war viewpoint subject type mismatch",
                        )?;
                        if self.game.field::<u32>(pointer, crelation::TYPE_ID)?
                            != engine_sites::proven(super::FixedToken::SubjectRelation)?
                        {
                            return Err("native war viewpoint subject token mismatch");
                        }
                        let first = self.slot(self.game.field(pointer, FIRST_COUNTRY)?)?;
                        let second = self.slot(self.game.field(pointer, SECOND_COUNTRY)?)?;
                        row.view_subject =
                            u8::from([first, second].contains(&country.canonical_slot));
                    }
                }
                row.score_available = 1;
            }
            rows.push(row);
        }
        Ok(TableRows::WarOverviewCountries(rows))
    }

    fn war_factories(
        &self,
        country: Country,
        definitions: &mut HashMap<usize, bool>,
    ) -> Result<i32> {
        let game = self.game;
        let states = game.slots(country.pointer, ccountry::WAR_OVERVIEW_CORE_STATES)?;
        let mut total = 0_i32;
        for state in states.into_iter().chain(std::iter::once(0)) {
            let status = if state == 0 {
                game.pointer(country.pointer, OFFSITE)?
            } else {
                game.check(state, STATE, "native war core state type mismatch")?;
                let controller = game.field(state, cstate::CONTROLLER)?;
                if controller == 0 || self.slot(controller)? != country.canonical_slot {
                    continue;
                }
                state + cstate::BUILDING_STATUS
            };
            game.check(
                status,
                BUILDING_STATUS,
                "native war building status type mismatch",
            )?;
            for building in game.pointers(status, buildings::ACTIVE_BUILDINGS)? {
                game.check(building, BUILDING, "native war building type mismatch")?;
                let template = game.pointer(building, BUILDING_DEFINITION)?;
                let counts = match definitions.entry(template) {
                    std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        game.check(
                            template,
                            BUILDING_TEMPLATE,
                            "native war building definition type mismatch",
                        )?;
                        let mut weights = [0; 4];
                        let offsets = cbuilding_template::LINUX_WEIGHTS.production;
                        for (weight, offset) in weights.iter_mut().zip(offsets) {
                            *weight = game.field(template, offset)?;
                        }
                        *entry.insert(cbuilding_template::counts_as_war_factory(weights))
                    }
                };
                if counts {
                    total = total.wrapping_add(i32::from(
                        game.field::<i16>(building, engine_native::cbuilding::LEVEL)?,
                    ));
                }
            }
        }
        Ok(total)
    }

    fn viewpoint(&self, state: usize) -> Result<Option<Country>> {
        let playing = self.game.field::<i32>(state, LOCAL_PLAYER)?;
        let raw = if playing > 0 {
            playing as u32
        } else {
            self.game.field(state, OBSERVED_COUNTRY)?
        };
        if raw == 0 {
            return Ok(None);
        }
        self.country(raw).map(|(country, _)| Some(country))
    }

    fn owned_wars(&self, wars: &Wars) -> Result<OwnedWars> {
        let mut owned = Vec::with_capacity(wars.owned.len());
        let mut goals = Ok(Vec::new());
        for &(country, ordinal, object) in &wars.owned {
            let first_country = self.game.field(object, FIRST_COUNTRY)?;
            let second_country = self.game.field(object, SECOND_COUNTRY)?;
            let endpoints = [self.slot(first_country)?, self.slot(second_country)?];
            if endpoints[0] == endpoints[1] || !endpoints.contains(&country.canonical_slot) {
                return Err("native owned war endpoints mismatch");
            }
            let first = self.game.array(object, FIRST_GOALS, 8)?;
            let second = self.game.array(object, SECOND_GOALS, 8)?;
            owned.push(WarOwnedRelationRow {
                owner: country.id,
                ordinal,
                first_country,
                second_country,
                retired: self.game.field(object, crelation::RETIRED)?,
                first_goal_count: first.count,
                second_goal_count: second.count,
            });
            goals = goals.and_then(|mut rows| {
                for (side, list) in [first, second].into_iter().enumerate() {
                    for index in 0..list.count {
                        let address = list
                            .element(index, 8)
                            .ok_or("native war goal outside array")?;
                        let mut goal = WarRelationGoalRow {
                            owner: country.id,
                            relation_ordinal: ordinal,
                            side: side as u32,
                            ordinal: index,
                            handle: self.game.field(address, 0)?,
                            ..Default::default()
                        };
                        self.resolve_war_goal(&mut goal)?;
                        rows.push(goal);
                    }
                }
                Ok(rows)
            });
        }
        Ok(OwnedWars { rows: owned, goals })
    }
}

impl Game {
    fn war_name_rule(&self, view: Option<Country>) -> Result<TableRows> {
        let address = self.site(engine_sites::linux::WAR_NAME_PREFIX)?;
        const LEN: usize = cwar_relation::NAME_PREFIX_LEN;
        let bytes: [u8; LEN + 1] = self.field(address, 0)?;
        if bytes[LEN] != 0 || bytes[..LEN].contains(&0) {
            return Err("invalid native war name prefix");
        }
        Ok(TableRows::WarNameRules(vec![WarNameRuleRow {
            index: 0,
            prefix: bytes[..LEN].to_vec(),
            viewpoint: view.map_or(0, |country| country.id),
        }]))
    }

    fn war_scores(&self, wars: &Wars) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(war_first, war_second, war) in &wars.active {
            for (direction, offset) in LEDGERS.into_iter().enumerate() {
                let score = Block::<{ ledger::CAPTURED_PROVINCES }>::read(self, war + offset)?;
                rows.push(WarParticipationRow {
                    war_first,
                    war_second,
                    direction: direction as u32,
                    first_country: score.field(ledger::FIRST)?,
                    second_country: score.field(ledger::SECOND)?,
                    equipment_damage: score.field(ledger::EQUIPMENT_DAMAGE)?,
                    province_capture: score.field(ledger::PROVINCE_CAPTURE)?,
                    air_damage: score.field(ledger::AIR_DAMAGE)?,
                    strategic_bombing: score.field(ledger::STRATEGIC_BOMBING)?,
                    sunk_ships: score.field(ledger::SUNK_SHIPS)?,
                    sunk_convoys: score.field(ledger::SUNK_CONVOYS)?,
                    casualties: score.field(ledger::CASUALTIES)?,
                    unknown_casualties: score.field(ledger::UNKNOWN_CASUALTIES)?,
                    lend_lease_sent: score.field(ledger::LEND_LEASE_SENT)?,
                    lend_lease_received: score.field(ledger::LEND_LEASE_RECEIVED)?,
                });
            }
        }
        Ok(TableRows::WarParticipation(rows))
    }

    fn captured_provinces(&self, wars: &Wars, state: usize) -> Result<TableRows> {
        let provinces = self.array(state, engine_native::cgame_state::PROVINCES, 8)?;
        let mut rows = Vec::new();
        for &(war_first, war_second, war) in &wars.active {
            for (direction, offset) in LEDGERS.into_iter().enumerate() {
                let address = war + offset + TREE_HEADER;
                let header = Block::<{ SIZE + 8 }>::read(self, address)?;
                let size: u64 = header.field(SIZE)?;
                if size > u64::from(provinces.count) {
                    return Err("native war captures exceed province roster");
                }
                let mut last_key = None;
                ordered::walk::<{ KEY + 4 }, _>(self, address, &header.0, |_, _, node| {
                    let province = node.field::<i32>(KEY)?;
                    if last_key.is_some_and(|key| key >= province)
                        || province as u32 >= provinces.count
                    {
                        return Err("native war capture province or tree order mismatch");
                    }
                    rows.push(WarCapturedProvinceRow {
                        war_first,
                        war_second,
                        direction: direction as u32,
                        province,
                        credited: 1,
                    });
                    last_key = Some(province);
                    Ok(())
                })?;
            }
        }
        Ok(TableRows::WarCapturedProvinces(rows))
    }
}
