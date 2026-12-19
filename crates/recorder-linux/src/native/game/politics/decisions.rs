use super::{Block, Country, Game, Result, Snapshot, TableRows};
use engine_decisions::{
    cdecision_cooldown as cooldown,
    cdecision_status::{self as status, Container},
    ctargeted_decision::{self as targeted, TargetKind},
    ctimed_decision as timed,
};
use engine_native_memory::cpdx_array::Array;
use engine_sites::Rva;
use replay_data::{
    cadence,
    rows::{DecisionCountsRow, DecisionRandomItemRow, DecisionRow, Recorded, TableId},
};

const DECISIONS: usize = 0xf78;
const STATUS: Rva = Rva(0x43abc10);
const COOLDOWN: Rva = Rva(0x43aba70);
const TIMED: Rva = Rva(0x43abad0);
const TARGETED: Rva = Rva(0x43abb70);
const DEFINITION: Rva = Rva(0x43ab938);
const RANDOM_ITEM: Rva = Rva(0x43abe60);
const TOKEN: usize = 0x118;
const FIXED_RANDOM_SEED: usize = 0x94a;

pub(in crate::native::game) struct Member {
    pub row: DecisionRow,
    pub pointer: usize,
    pub definition: usize,
    pub remove_requested: bool,
}

pub(in crate::native::game) struct Decisions {
    pub object: usize,
    counts: DecisionCountsRow,
    pub records: Vec<Member>,
    pub items: Vec<DecisionRandomItemRow>,
}

impl Decisions {
    pub(in crate::native::game) fn publish(
        owners: Vec<Result<Self>>,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        let tables = [
            TableId::DecisionCounts,
            TableId::Decisions,
            TableId::DecisionRandomItems,
        ];
        let result = if cadence::should_walk(TableId::Decisions, hour, full) {
            Self::tables(owners)
        } else {
            Err(cadence::SKIPPED_REASON)
        };
        snapshot.group(tables, result);
    }

    fn tables(owners: Vec<Result<Self>>) -> Result<[TableRows; 3]> {
        let mut counts = Vec::with_capacity(owners.len());
        let mut records = Vec::new();
        let mut items = Vec::new();
        for owner in owners {
            let owner = owner?;
            counts.push(owner.counts);
            records.extend(owner.records.into_iter().map(|record| record.row));
            items.extend(owner.items);
        }
        Ok([
            TableRows::DecisionCounts(counts),
            TableRows::Decisions(records),
            TableRows::DecisionRandomItems(items),
        ])
    }
}

impl Game {
    pub(in crate::native::game) fn decision_token(&self, definition: usize) -> Result<Vec<u8>> {
        self.check(definition, DEFINITION, "native decision definition type mismatch")?;
        self.text(definition + TOKEN)
    }
}

impl Decisions {
    pub(in crate::native::game) fn read(game: &Game, links: Array, owner: Country) -> Result<Self> {
        let object = game.pointer(owner.pointer, DECISIONS)?;
        game.check(object, STATUS, "native decision status type mismatch")?;
        if game.pointer(object, status::COUNTRY)? != owner.pointer {
            return Err("native decisions belong to a different country");
        }
        let country = owner.id;
        let mut records = Vec::new();
        let mut random = Vec::new();
        let items = game.array(object, status::RANDOM_ITEMS, status::RANDOM_ITEM_STRIDE)?;
        for ordinal in 0..items.count {
            let address = items
                .element(ordinal, status::RANDOM_ITEM_STRIDE)
                .ok_or("invalid native decision random item")?;
            let item = Block::<{ status::RANDOM_ITEM_STRIDE }>::read(game, address)?;
            if item.pointer(0)? != game.site(RANDOM_ITEM)? {
                return Err("native decision random item type mismatch");
            }
            random.push(DecisionRandomItemRow {
                country,
                ordinal,
                token: game.decision_token(item.pointer(status::RANDOM_ITEM_DEFINITION)?)?,
                count: item.field(status::RANDOM_ITEM_SEED)?,
                target: item.field(status::RANDOM_ITEM_TARGET)?,
            });
        }
        let mut counts = DecisionCountsRow {
            country,
            taken: game.array(object, status::DECISIONS_TAKEN, 8)?.count,
            ..Default::default()
        };
        for (container, offset, count) in [
            (Container::ReEnable, status::RE_ENABLE, &mut counts.re_enable),
            (Container::Remove, status::REMOVE, &mut counts.remove),
            (Container::Timed, status::ACTIVE_TIMED, &mut counts.timed),
            (Container::Targeted, status::TARGETED, &mut counts.targeted),
            (
                Container::TargetedTimed,
                status::TARGETED_TIMED,
                &mut counts.targeted_timed,
            ),
        ] {
            let pointers = game.pointers(object, offset)?;
            *count = pointers.len() as u32;
            for (ordinal, pointer) in pointers.into_iter().enumerate() {
                let mut row = DecisionRow {
                    country,
                    container: container as u8,
                    ordinal: ordinal as u32,
                    description_seed: Recorded::Value(None),
                    ..Default::default()
                };
                let (definition, remove_requested) = match container {
                    Container::ReEnable | Container::Remove => {
                        game.check(pointer, COOLDOWN, "native decision cooldown type mismatch")?;
                        row.days = game.field(pointer, cooldown::DAYS)?;
                        (game.pointer(pointer, cooldown::DEFINITION)?, false)
                    }
                    Container::Timed => {
                        game.check(pointer, TIMED, "native timed decision type mismatch")?;
                        row.days = game.field(pointer, timed::DAYS)?;
                        row.lifecycle = game.field(pointer, timed::STATE)?;
                        (game.pointer(pointer, timed::DEFINITION)?, false)
                    }
                    Container::Targeted | Container::TargetedTimed => {
                        read_targeted(game, pointer, &mut row)?
                    }
                };
                row.token = game.decision_token(definition)?;
                if row.target_kind != TargetKind::None as u8 {
                    description_seed(game, links, definition, &random, &mut row)?;
                }
                records.push(Member { row, pointer, definition, remove_requested });
            }
        }
        Ok(Self { object, counts, records, items: random })
    }
}

fn read_targeted(
    game: &Game,
    pointer: usize,
    row: &mut DecisionRow,
) -> Result<(usize, bool)> {
    let record = Block::<{ targeted::DAYS + 4 }>::read(game, pointer)?;
    if record.pointer(0)? != game.site(TARGETED)? {
        return Err("native targeted decision type mismatch");
    }
    let definition = record.pointer(targeted::DEFINITION)?;
    row.days = record.field(targeted::DAYS)?;
    row.lifecycle = record.field(targeted::STATE)?;
    row.ignore = record.field(targeted::IGNORE)?;
    if row.ignore > 1 {
        return Err("invalid native decision ignore flag");
    }
    row.country_target = record.field(targeted::COUNTRY_TARGET)?;
    row.numeric_target = record.field(targeted::NUMERIC_TARGET)?;
    row.target_kind = TargetKind::from_country_reference(row.country_target) as u8;
    let requested = record.field::<u8>(engine_decisions::decision_runtime::REMOVE_REQUESTED)?;
    Ok((definition, requested != 0))
}

fn description_seed(
    game: &Game,
    links: Array,
    definition: usize,
    items: &[DecisionRandomItemRow],
    row: &mut DecisionRow,
) -> Result<()> {
    if game.field::<u8>(definition, FIXED_RANDOM_SEED)? == 0 {
        let target = if row.target_kind == TargetKind::Country as u8 {
            let slot = links
                .element(row.country_target, 4)
                .ok_or("native decision target outside country roster")?;
            game.field(slot, 0)?
        } else {
            row.numeric_target
        };
        // The native reader has the complete random-item list for this country,
        // so it can preserve every targeted lookup, including a missing match.
        let seed = items
            .iter()
            .find(|item| item.target == target && item.token.eq_ignore_ascii_case(&row.token));
        row.description_seed = Recorded::Value(Some(seed.map(|item| item.count)));
    }
    Ok(())
}
