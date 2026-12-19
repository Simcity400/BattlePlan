use super::{Division, Game, Result, Rules, TableRows, carmy, commander::Commander, cunit, keys};
use crate::native::game::{
    STATE,
    equipment::{EQUIPMENT_POOL, entries},
    land::{PROVINCE_STATE, STATE_ID},
    modifiers::{COUNTRY_MODIFIERS, DEFINITIONS},
};
use engine_native::{
    ccountry, cequipment_variant as variant, equipment_entry as entry, modifier_accumulator,
    modifier_definition::CategoryFilter,
};
use engine_native_memory::modifier_cache::Value;
use engine_native_politics::modifier_breakdown::{SourceNode, SourceValue, source_nodes_filtered_with};
use replay_data::rows::{DivisionPanelSourceRow as Row, SharedDivisionPanelSourceRow};
use std::{cell::OnceCell, collections::HashMap, sync::Arc};

const ARMY_MASK: u32 = 2;
const CONTEXT_KEYS: [u32; 10] = [
    keys::ATTRITION,
    keys::UNIT_UPKEEP_ATTRITION_FACTOR,
    keys::HEAT_ATTRITION_FACTOR,
    keys::WINTER_ATTRITION_FACTOR,
    keys::ARMY_SPEED_FACTOR,
    keys::ARMY_ARMOR_SPEED_FACTOR,
    keys::ARMY_ATTACK_SPEED_FACTOR,
    keys::OUT_OF_SUPPLY_FACTOR,
    keys::SPECIAL_FORCES_OUT_OF_SUPPLY_FACTOR,
    keys::COMBAT_WIDTH_FACTOR,
];

#[derive(Default)]
pub(super) struct Sources {
    filter: OnceCell<Result<CategoryFilter>>,
    seen: HashMap<(u8, u64), usize>,
    rows: Vec<SharedDivisionPanelSourceRow>,
    divisions: usize,
}

fn operand(kind: u8, owner: u64, ordinal: u32, values: Vec<SourceValue>) -> SharedDivisionPanelSourceRow {
    Arc::new(Row {
        kind,
        owner,
        ordinal,
        node: Some(SourceNode {
            values,
            ..SourceNode::default()
        }),
        reason: Vec::new(),
    })
}

fn refusal(kind: u8, owner: u64, reason: &'static str) -> SharedDivisionPanelSourceRow {
    Arc::new(Row {
        kind,
        owner,
        reason: reason.as_bytes().to_vec(),
        ..Row::default()
    })
}

impl Sources {
    pub(super) fn publish(mut self, count: usize) -> Result<TableRows> {
        if self.divisions != count {
            return Err("native division panel roster incomplete");
        }
        self.rows.sort_unstable_by_key(|row| (row.kind, row.owner, row.ordinal));
        Ok(TableRows::DivisionPanelSources(self.rows))
    }

    pub(super) fn capture(
        &mut self,
        game: &Game,
        division: &Division<'_>,
        rules: &Rules,
        owner: usize,
        commander: Option<Commander>,
    ) -> Option<[u64; 3]> {
        self.divisions += 1;
        if let Err(reason) = self.membership(game, division) {
            self.rows.push(refusal(5, division.id, reason));
        }
        let selection = (|| {
            let country = u64::from(game.field::<u32>(owner, ccountry::ID)?);
            self.tree(game, 0, country, owner + COUNTRY_MODIFIERS)?;
            Ok(match commander.map(|entry| entry.source) {
                None => [country, u64::MAX, 0],
                Some(None) => [country, 0, 0],
                Some(Some((kind, handle, accumulator))) => {
                    self.tree(game, kind, handle, accumulator)?;
                    [country, u64::from(kind), handle]
                }
            })
        })();
        if let Err(reason) = selection.and_then(|_| self.context(game, division, rules)) {
            self.rows.push(refusal(6, division.id, reason));
        }
        selection.ok()
    }

    fn first(&mut self, kind: u8, owner: u64, pointer: usize) -> Result<bool> {
        match self.seen.insert((kind, owner), pointer) {
            Some(previous) if previous != pointer => Err("native division panel source changed during capture"),
            Some(_) => Ok(false),
            None => Ok(true),
        }
    }

    fn tree(&mut self, game: &Game, kind: u8, owner: u64, root: usize) -> Result<()> {
        if !self.first(kind, owner, root)? {
            return Ok(());
        }
        let filter = self
            .filter
            .get_or_init(|| CategoryFilter::read_at(game, game.site(DEFINITIONS)?, ARMY_MASK, &CONTEXT_KEYS))
            .as_ref()
            .map_err(|&reason| reason)?;
        let start = self.rows.len();
        let capture = source_nodes_filtered_with(
            game,
            root,
            |key| filter.keep(key),
            |address| game.text(address),
            |ordinal, node| {
                self.rows.push(Arc::new(Row {
                    kind,
                    owner,
                    ordinal,
                    node: Some(node),
                    reason: Vec::new(),
                }));
                Ok(())
            },
        );
        if let Err(reason) = capture {
            self.rows.truncate(start);
            self.rows.push(refusal(kind, owner, reason));
        }
        Ok(())
    }

    fn membership(&mut self, game: &Game, division: &Division<'_>) -> Result<()> {
        if division.body.pointer(carmy::EQUIPMENT_POOL)? != game.site(EQUIPMENT_POOL)? {
            return Err("native division panel equipment pool mismatch");
        }
        let list = engine_native_memory::cpdx_array::Array::from_header(
            division.body.field(carmy::EQUIPMENT_DATA)?,
            entry::STRIDE,
        )
        .ok_or("invalid native division panel equipment list")?;
        let held = entries::<{ entry::STRIDE }, _>(game, list, |item| {
            if item.field::<i64>(entry::AMOUNT)? == 0 {
                return Ok(None);
            }
            let pointer = item.pointer(entry::VARIANT)?;
            Ok(Some((game.variant(pointer)?, pointer)))
        })?;
        let mut membership = vec![operand(5, division.id, 0, Vec::new())];
        for (ordinal, item) in held.into_iter().enumerate() {
            let Some((variant, pointer)) = item else { continue };
            membership.push(operand(
                5,
                division.id,
                ordinal as u32 + 1,
                vec![SourceValue {
                    key: 0,
                    raw: variant as i64,
                }],
            ));
            if !self.first(3, variant, pointer)? {
                continue;
            }
            let terrain = game
                .array(pointer, engine_sites::after_strength(variant::TERRAIN_ATTRITION), 8)
                .and_then(|list| entries::<8, i64>(game, list, |entry| entry.field(0)));
            match terrain {
                Ok(values) => self.rows.extend(
                    values
                        .into_iter()
                        .enumerate()
                        .map(|(index, raw)| operand(3, variant, index as u32, vec![SourceValue { key: 0, raw }])),
                ),
                Err(reason) => self.rows.push(refusal(3, variant, reason)),
            }
        }
        self.rows.extend(membership);
        Ok(())
    }

    fn context(&mut self, game: &Game, division: &Division<'_>, rules: &Rules) -> Result<()> {
        let movement = division.movement.ok_or("native division panel movement missing")?;
        let province = match movement.path.first() {
            Some(&id) => division.route_province(game, id)?,
            None => division.body.pointer(cunit::LOCATION)?,
        };
        let state = game.pointer(province, PROVINCE_STATE)?;
        if state == 0 {
            return Ok(());
        }
        game.check(state, STATE, "native division panel state mismatch")?;
        let id = game.field::<u32>(state, STATE_ID)?;
        for offset in [cunit::ROSTER_OWNER, cunit::LOGICAL_OWNER] {
            let country = division.body.field::<u32>(offset)?;
            let owner = (u64::from(id) << 32) | u64::from(country);
            if !self.first(4, owner, state)? {
                continue;
            }
            let result = (|| {
                let root = game.state_modifiers(state, country, division.links)?;
                let keys = [keys::ATTRITION, keys::ATTRITION_FOR_CONTROLLER, keys::ENEMY_ATTRITION];
                let mut values = [Value::default(); 3];
                modifier_accumulator::lookup_many_at(game, root, &keys, &mut values)?;
                keys.into_iter()
                    .zip(values)
                    .map(|(key, value)| {
                        let raw = rules.modifiers.registered_operands(game, key)?.effective(value.raw);
                        Ok(SourceValue { key, raw })
                    })
                    .collect::<Result<Vec<_>>>()
            })();
            self.rows.push(match result {
                Ok(values) => operand(4, owner, 0, values),
                Err(reason) => refusal(4, owner, reason),
            });
        }
        Ok(())
    }
}
