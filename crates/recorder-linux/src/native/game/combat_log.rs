mod battles;

use super::{
    Array, Block, Country, Game, LOCAL_PLAYER, Result, Snapshot, equipment::visit_entries,
    read_blocks,
};
use engine_land_inputs::{
    combat_log_events as event, combat_log_history as history, ncombat_log_cequipment_loss as loss,
    ncombat_log_cmanager as manager, ncombat_log_corders_group_logs as group,
};
use engine_native::{cequipment_variant::pool, corders_group, creference_registry};
use engine_sites::Rva;
use game_base::calendar::HOURS_PER_DAY;
use replay_data::rows::{
    CombatLogEnemyEquipmentRow, CombatLogEquipmentRow, CombatLogGroupRow, CombatLogManpowerRow,
    CombatLogMonthRow, CombatLogReferenceRow, CombatLogStateRow, CombatLogTemplateRow,
    SliceReadRow, TableId, TableRows, tables,
};

const COMBAT_LOGS: usize = 0x870;
const MANAGER: Rva = Rva(0x44282c8);
const GROUP: Rva = Rva(0x44281a8);
const EQUIPMENT_LOSS: Rva = Rva(0x4427f08);
const MANPOWER_LOSS: Rva = Rva(0x4427f68);
const PER_TEMPLATE_STATS: Rva = Rva(0x4428268);
pub(super) const OBSERVER: Rva = Rva(0x4428088);
pub(super) const STATS_OBSERVER: usize = 0x1c8;

const LEDGERS: [TableId; 7] = [
    TableId::CombatLogGroups,
    TableId::CombatLogMonths,
    TableId::CombatLogEquipment,
    TableId::CombatLogEnemyEquipment,
    TableId::CombatLogManpower,
    TableId::CombatLogTemplates,
    TableId::CombatLogReferences,
];

#[derive(Default)]
struct Ledgers {
    groups: Vec<CombatLogGroupRow>,
    months: Vec<CombatLogMonthRow>,
    equipment: Vec<CombatLogEquipmentRow>,
    enemy: Vec<CombatLogEnemyEquipmentRow>,
    manpower: Vec<CombatLogManpowerRow>,
    templates: Vec<CombatLogTemplateRow>,
    references: Vec<CombatLogReferenceRow>,
}

struct Group {
    row: CombatLogGroupRow,
    body: Block<{ group::SIZE }>,
}

impl Group {
    fn array(&self, offset: usize) -> Result<Array> {
        Array::from_header(self.body.field(offset)?, 8)
            .ok_or("native combat log group collection invalid")
    }

    fn pointers(&self, game: &Game, offset: usize) -> Result<Vec<usize>> {
        let pointers = game.read_slots(self.array(offset)?)?;
        if pointers.contains(&0) {
            return Err("native combat log group collection contains a null entry");
        }
        Ok(pointers)
    }
}

impl Game {
    pub(super) fn combat_log(
        &self,
        state: usize,
        countries: &[Country],
        hour: i32,
        snapshot: &mut Snapshot,
    ) {
        snapshot.record(
            TableId::CombatLogState,
            self.field(state, LOCAL_PLAYER).map(|viewing_country_raw| {
                TableRows::CombatLogState(vec![CombatLogStateRow {
                    viewing_country_raw,
                    prune_observed: 0,
                }])
            }),
        );
        let ledgers = self.combat_ledgers(state);
        snapshot.group(
            battles::TABLES,
            ledgers
                .as_ref()
                .map_err(|&reason| reason)
                .and_then(|rows| battles::read(self, &rows.references)),
        );
        if ledgers.is_ok() {
            snapshot
                .reads
                .extend(countries.iter().map(|country| SliceReadRow {
                    table: TableId::CombatLogEquipment.index() as u32,
                    owner: country.id,
                    sample_hour: hour,
                }));
        }
        snapshot.group(
            LEDGERS,
            ledgers.map(|rows| {
                [
                    TableRows::CombatLogGroups(rows.groups),
                    TableRows::CombatLogMonths(rows.months),
                    TableRows::CombatLogEquipment(rows.equipment),
                    TableRows::CombatLogEnemyEquipment(rows.enemy),
                    TableRows::CombatLogManpower(rows.manpower),
                    TableRows::CombatLogTemplates(rows.templates),
                    TableRows::CombatLogReferences(rows.references),
                ]
            }),
        );
    }

    fn combat_groups(&self, state: usize) -> Result<Vec<Group>> {
        let managers = self.slots(state, COMBAT_LOGS)?;
        let Some((&0, managers)) = managers.split_first() else {
            return Err("native combat log manager sentinel missing");
        };
        let mut groups = Vec::new();
        read_blocks(
            self.pid,
            managers,
            |_, _, manager: Block<{ manager::SIZE }>| {
                if manager.pointer(0)? != self.site(MANAGER)? {
                    return Err("native combat log manager type mismatch");
                }
                let country = manager.field(manager::COUNTRY)?;
                let array = Array::from_header(manager.field(manager::GROUPS)?, 8)
                    .ok_or("native combat log group array invalid")?;
                if array.count == 0 {
                    return Ok(());
                }
                let pointers = self.read_slots(array)?;
                if pointers.contains(&0) {
                    return Err("native combat log group missing");
                }
                read_blocks(
                    self.pid,
                    &pointers,
                    |ordinal, _, body: Block<{ group::SIZE }>| {
                        let group: u64 = body.field(group::GROUP)?;
                        if body.pointer(0)? != self.site(GROUP)?
                            || group as u32 != corders_group::REFERENCE_TYPE
                        {
                            return Err("native combat log orders group identity mismatch");
                        }
                        groups.push(Group {
                            row: CombatLogGroupRow {
                                country,
                                group,
                                ordinal: ordinal as u32,
                            },
                            body,
                        });
                        Ok(())
                    },
                )
            },
        )?;
        groups.sort_unstable_by_key(|group| group.row.key());
        if groups
            .windows(2)
            .any(|pair| pair[0].row.key() == pair[1].row.key())
        {
            return Err("native combat log group repeated");
        }
        Ok(groups)
    }

    fn combat_ledgers(&self, state: usize) -> Result<Ledgers> {
        let mut rows = Ledgers::default();
        for group in self.combat_groups(state)? {
            rows.months(self, &group)?;
            rows.history(self, &group)?;
            rows.groups.push(group.row);
        }
        Ok(rows)
    }

    pub(super) fn pruned_equipment(&self, state: usize) -> Result<Vec<CombatLogEquipmentRow>> {
        let mut rows = Ledgers::default();
        for group in self.combat_groups(state)? {
            if creference_registry::resolve_linux(self, &self.image, group.row.group)?.is_none() {
                rows.months(self, &group)?;
            }
        }
        Ok(rows.equipment)
    }
}

impl Snapshot {
    pub(in crate::native) fn apply_prune(
        &mut self,
        hour: i32,
        continuous: bool,
        captured: Option<Result<Vec<CombatLogEquipmentRow>>>,
    ) {
        if !continuous {
            return;
        }
        match (hour.rem_euclid(HOURS_PER_DAY), captured) {
            (_, Some(Err(reason))) => {
                eprintln!("Native combat log prune unavailable: {reason}");
                return;
            }
            (0, Some(Ok(mut rows))) => {
                let Some(groups) = self
                    .tables
                    .iter()
                    .find_map(TableRows::rows::<tables::CombatLogGroups>)
                else {
                    return;
                };
                rows.retain(|row| {
                    groups
                        .binary_search_by_key(&(row.country, row.group), |group| {
                            (group.country, (group.group >> 32) as u32)
                        })
                        .is_err()
                });
                if !rows.is_empty() {
                    let Some(amounts) = self
                        .tables
                        .iter_mut()
                        .find_map(TableRows::rows_mut::<tables::CombatLogEquipment>)
                    else {
                        return;
                    };
                    amounts.append(&mut rows);
                    amounts.sort_unstable_by_key(CombatLogEquipmentRow::key);
                }
            }
            (0, None) | (_, Some(Ok(_))) => return,
            (_, None) => {}
        }
        if let Some(state) = self
            .tables
            .iter_mut()
            .find_map(TableRows::rows_mut::<tables::CombatLogState>)
            .and_then(|rows| rows.first_mut())
        {
            state.prune_observed = 1;
        }
    }
}

impl Ledgers {
    fn months(&mut self, game: &Game, source: &Group) -> Result<()> {
        let country = source.row.country;
        let group = (source.row.group >> 32) as u32;
        for kind in 0..=history::ENEMY_KIND {
            let entries = source.pointers(game, event::ARRAYS[kind as usize])?;
            let mut previous = None;
            read_blocks(
                game.pid,
                &entries,
                |ordinal, address, entry: Block<{ loss::SIZE }>| {
                    let reason: i32 = entry.field(loss::REASON)?;
                    if entry.pointer(0)? != game.site(EQUIPMENT_LOSS)?
                        || (kind < manager::RECOVERED_KIND && reason != i32::from(kind))
                    {
                        return Err("native combat log equipment loss type or reason mismatch");
                    }
                    let date = entry.field(loss::DATE)?;
                    let ordinal = ordinal as u32;
                    self.months.push(CombatLogMonthRow {
                        country,
                        group,
                        kind,
                        ordinal,
                        reason,
                        date,
                        allow_zero: entry.field::<u8>(loss::POOL + pool::ALLOW_ZERO)? != 0,
                    });
                    if kind == history::ENEMY_KIND {
                        return game.inventory(
                            address + loss::POOL,
                            |index, variant, amount_raw| {
                                self.enemy.push(CombatLogEnemyEquipmentRow {
                                    country,
                                    group,
                                    month: ordinal,
                                    ordinal: index,
                                    variant,
                                    amount_raw,
                                });
                            },
                        );
                    }
                    let month = u16::try_from(loss::month_bucket(date))
                        .map_err(|_| "native combat log month out of range")?;
                    if previous.is_some_and(|last| last >= month) {
                        return Err("native combat log months repeated or out of order");
                    }
                    previous = Some(month);
                    let start = self.equipment.len();
                    game.inventory(address + loss::POOL, |_, variant, amount_raw| {
                        self.equipment.push(CombatLogEquipmentRow {
                            country,
                            group,
                            kind,
                            month,
                            variant: (variant >> 32) as u32,
                            date,
                            amount_raw,
                        });
                    })?;
                    let amounts = &mut self.equipment[start..];
                    amounts.sort_unstable_by_key(|row| row.variant);
                    if amounts
                        .windows(2)
                        .any(|pair| pair[0].variant == pair[1].variant)
                    {
                        return Err("native combat log month repeats equipment variant");
                    }
                    Ok(())
                },
            )?;
        }
        Ok(())
    }

    fn history(&mut self, game: &Game, source: &Group) -> Result<()> {
        let country = source.row.country;
        let group = (source.row.group >> 32) as u32;
        let manpower = source.pointers(game, history::MANPOWER)?;
        read_blocks(
            game.pid,
            &manpower,
            |ordinal, _, entry: Block<{ history::MANPOWER_SIZE }>| {
                if entry.pointer(0)? != game.site(MANPOWER_LOSS)? {
                    return Err("native combat log manpower loss type mismatch");
                }
                self.manpower.push(CombatLogManpowerRow {
                    country,
                    group,
                    ordinal: ordinal as u32,
                    reason: entry.field(loss::REASON)?,
                    date: entry.field(loss::DATE)?,
                    losses_0: entry.field(history::MANPOWER_LOSSES)?,
                    losses_1: entry.field(history::MANPOWER_LOSSES + 4)?,
                    losses_2: entry.field(history::MANPOWER_LOSSES + 8)?,
                });
                Ok(())
            },
        )?;
        let templates = source.pointers(game, history::TEMPLATES)?;
        read_blocks(
            game.pid,
            &templates,
            |ordinal, _, entry: Block<{ history::TEMPLATE_SIZE }>| {
                if entry.pointer(0)? != game.site(PER_TEMPLATE_STATS)? {
                    return Err("native combat log template statistics type mismatch");
                }
                self.templates.push(CombatLogTemplateRow {
                    country,
                    group,
                    ordinal: ordinal as u32,
                    template: entry.field(history::TEMPLATE_REFERENCE)?,
                    date: entry.field(history::TEMPLATE_DATE)?,
                    wins: entry.field(history::TEMPLATE_WINS)?,
                    total: entry.field(history::TEMPLATE_TOTAL)?,
                });
                Ok(())
            },
        )?;
        let references = source.array(history::REFERENCES)?;
        visit_entries(game, references, |ordinal, entry: Block<8>| {
            self.references.push(CombatLogReferenceRow {
                country,
                group,
                ordinal,
                battle: entry.field(0)?,
                attacker: entry.field::<u8>(4)? != 0,
            });
            Ok(())
        })
    }
}
