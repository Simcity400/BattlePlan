use super::{Block, Country, Game, Result, Snapshot, TableRows};
use engine_decisions::{
    border_effect_demand as demand, cdecision_cooldown as cooldown,
    cdecision_status::{self as status, Container},
    ctargeted_decision::{self as targeted, TargetKind},
    ctimed_decision as timed,
};
use engine_native_memory::{Memory, cpdx_array::Array, memory::SliceMemory};
use engine_sites::Rva;
use replay_data::{
    cadence,
    rows::{DecisionCountsRow, DecisionRandomItemRow, DecisionRow, Recorded, TableId},
};

const DECISIONS: usize = 0xf78;
pub(in crate::native::game) const STATUS: Rva = Rva(0x43abc10);
pub(in crate::native::game) const COOLDOWN: Rva = Rva(0x43aba70);
pub(in crate::native::game) const TIMED: Rva = Rva(0x43abad0);
pub(in crate::native::game) const TARGETED: Rva = Rva(0x43abb70);
const DEFINITION: Rva = Rva(0x43ab938);
pub(in crate::native::game) const RANDOM_ITEM: Rva = Rva(0x43abe60);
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
        game: &Game,
        state: usize,
        links: Array,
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
            Self::tables(game, state, links, owners)
        } else {
            Err(cadence::SKIPPED_REASON)
        };
        snapshot.group(tables, result);
    }

    fn tables(
        game: &Game,
        state: usize,
        links: Array,
        owners: Vec<Result<Self>>,
    ) -> Result<[TableRows; 3]> {
        let demanded = demand::walk_linux(game, &game.image, state)?;
        let mut counts = Vec::with_capacity(owners.len());
        let mut records = Vec::new();
        let mut items = Vec::new();
        for owner in owners {
            let owner = owner?;
            counts.push(owner.counts);
            for mut member in owner.records {
                let row = &mut member.row;
                if row.target_kind != TargetKind::None as u8 {
                    for &name in &demanded {
                        if demand::matches(game, name, &row.token)? {
                            description_seed(game, links, member.definition, &owner.items, row)?;
                            break;
                        }
                    }
                }
                records.push(member.row);
            }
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
        self.check(
            definition,
            DEFINITION,
            "native decision definition type mismatch",
        )?;
        self.text(definition + TOKEN)
    }
}

impl Decisions {
    pub(in crate::native::game) fn read(game: &Game, owner: Country) -> Result<Self> {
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
        for (container, offset, class, size, count) in [
            (
                Container::ReEnable,
                status::RE_ENABLE,
                COOLDOWN,
                cooldown::DAYS + 4,
                &mut counts.re_enable,
            ),
            (
                Container::Remove,
                status::REMOVE,
                COOLDOWN,
                cooldown::DAYS + 4,
                &mut counts.remove,
            ),
            (
                Container::Timed,
                status::ACTIVE_TIMED,
                TIMED,
                timed::STATE + 4,
                &mut counts.timed,
            ),
            (
                Container::Targeted,
                status::TARGETED,
                TARGETED,
                targeted::DAYS + 4,
                &mut counts.targeted,
            ),
            (
                Container::TargetedTimed,
                status::TARGETED_TIMED,
                TARGETED,
                targeted::DAYS + 4,
                &mut counts.targeted_timed,
            ),
        ] {
            let pointers = game.pointers(object, offset)?;
            *count = pointers.len() as u32;
            let expected = game.site(class)?;
            for (ordinal, pointer) in pointers.into_iter().enumerate() {
                let mut storage = [0; targeted::DAYS + 4];
                let bytes = &mut storage[..size];
                if !game.copy(pointer, bytes) {
                    return Err("native decision member unreadable");
                }
                let memory = SliceMemory {
                    base: pointer,
                    bytes,
                };
                let (fields, definition) =
                    status::member(&memory, pointer, expected, container, ordinal as u32)?;
                let remove_requested = fields.target_kind != TargetKind::None
                    && bytes[engine_decisions::decision_runtime::REMOVE_REQUESTED] != 0;
                let row = DecisionRow {
                    country,
                    container: container as u8,
                    ordinal: fields.ordinal,
                    token: game.decision_token(definition)?,
                    days: fields.days,
                    lifecycle: fields.lifecycle,
                    ignore: fields.ignore,
                    country_target: fields.country_target,
                    numeric_target: fields.numeric_target,
                    target_kind: fields.target_kind as u8,
                    description_seed: Recorded::Value(None),
                };
                records.push(Member {
                    row,
                    pointer,
                    definition,
                    remove_requested,
                });
            }
        }
        Ok(Self {
            object,
            counts,
            records,
            items: random,
        })
    }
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
        let seed = items
            .iter()
            .find(|item| item.target == target && item.token.eq_ignore_ascii_case(&row.token));
        row.description_seed = Recorded::Value(Some(seed.map(|item| item.count)));
    }
    Ok(())
}
