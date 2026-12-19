use super::{Block, Country, Game, Result, Rva, Snapshot, TableId, TableRows};
use engine_land_inputs::{country_tactic_unlocks as unlocks, doctrine_state as layout};
use engine_native::{ccombat_tactic as tactic, cgame_state};
use engine_native_memory::cpdx_array::Array;
use replay_data::rows::{
    CountryTacticUnlockRow, DoctrineCostReductionRow, DoctrineCountryRow,
    DoctrineEquipmentBonusRow, DoctrineFolderRow, DoctrineLeaderMasteryRow,
    DoctrineMasteryGrantRow, DoctrineTrackFilter, DoctrineTrackRow, PreferredTacticRow,
};
use std::collections::HashMap;

const SYSTEM: Rva = Rva(0x4496d98);
const STATUS: Rva = Rva(0x43762a8);
const FOLDER: Rva = Rva(0x4376950);
const TRACK: Rva = Rva(0x4377ec8);
const LEADER: Rva = Rva(0x4377f40);
const COST: Rva = Rva(0x4376860);
const GRANT: Rva = Rva(0x43768d8);
const FILTER: Rva = Rva(0x4377fb8);
const EQUIPMENT: Rva = Rva(0x4376230);
const FOLDER_TEMPLATE: Rva = Rva(0x4375f20);
const GRAND_TEMPLATE: Rva = Rva(0x4496ac0);
const SUB_TEMPLATE: Rva = Rva(0x4375fa8);
const TRACK_TEMPLATE: Rva = Rva(0x4496d10);
const DOCTRINE_SYSTEM: usize = 0x3f8;
const TACTIC_DATABASE: Rva = Rva(0x45a1890);
const TACTIC: Rva = Rva(0x4428928);
const NULL_TACTIC: Rva = Rva(0x4428998);
const PREFERRED_TACTIC: usize = 0x1570;
const TABLES: [TableId; 7] = [
    TableId::DoctrineCountries,
    TableId::DoctrineFolders,
    TableId::DoctrineTracks,
    TableId::DoctrineLeaderMastery,
    TableId::DoctrineCostReductions,
    TableId::DoctrineMasteryGrants,
    TableId::DoctrineEquipmentBonuses,
];

type Status = Block<{ unlocks::DOCTRINE_STRIDE }>;

pub(super) fn capture(
    game: &Game,
    state: usize,
    countries: &[Country],
    hour: i32,
    full: bool,
    snapshot: &mut Snapshot,
) {
    let database = tactics(game);
    snapshot.scheduled(TableId::PreferredTactics, hour, full, || {
        let database = database.as_ref().map_err(|&reason| reason)?;
        let mut rows = Vec::with_capacity(countries.len());
        for country in countries {
            let preferred = game.pointer(country.pointer, PREFERRED_TACTIC)?;
            let id = *database
                .get(&preferred)
                .ok_or("native preferred tactic outside database")?;
            rows.push(PreferredTacticRow {
                country: country.id,
                tactic_id: id as i32,
                token: if id == 0 {
                    Vec::new()
                } else {
                    game.text(preferred + tactic::TOKEN)?
                },
            });
        }
        Ok(TableRows::PreferredTactics(rows))
    });
    let statuses = statuses(game, state);
    snapshot.record(
        TableId::CountryTacticUnlocks,
        (|| {
            let database = database?;
            let statuses = statuses.as_ref().map_err(|&reason| reason)?;
            let links = game.array(state, cgame_state::COUNTRY_LINKS, 4)?;
            let mut rows = Vec::with_capacity(countries.len());
            for country in countries {
                let (_, status) = statuses
                    .get(country.canonical_slot as usize)
                    .ok_or("native doctrine slot missing")?;
                let owner = status.field(layout::COUNTRY)?;
                if owner == 0
                    || game
                        .field::<u32>(links.element(owner, 4).ok_or("invalid doctrine owner")?, 0)?
                        != country.canonical_slot
                {
                    return Err("native doctrine country mismatch");
                }
                let entries = list(status, unlocks::TACTICS, 8)?;
                let unlocked_tactic_ids = game
                    .read_slots(entries)?
                    .into_iter()
                    .map(|p| {
                        database
                            .get(&p)
                            .copied()
                            .ok_or("native unlocked tactic outside database")
                    })
                    .collect::<Result<_>>()?;
                rows.push(CountryTacticUnlockRow {
                    country: country.id,
                    unlocked_tactic_ids,
                });
            }
            Ok(TableRows::CountryTacticUnlocks(rows))
        })(),
    );
    snapshot.group(
        TABLES,
        statuses.and_then(|statuses| doctrines(game, &statuses)),
    );
}

fn tactics(game: &Game) -> Result<HashMap<usize, u32>> {
    let database = game.pointer(game.site(TACTIC_DATABASE)?, 0)?;
    let entries = game.pointers(database, tactic::DATABASE_ENTRIES)?;
    if entries.is_empty() {
        return Err("native tactic database missing null entry");
    }
    let mut tactics = HashMap::with_capacity(entries.len());
    for (id, pointer) in entries.into_iter().enumerate() {
        let class = if id == 0 { NULL_TACTIC } else { TACTIC };
        game.check(pointer, class, "native combat tactic type mismatch")?;
        if game.field::<u32>(pointer, tactic::ID)? != id as u32 {
            return Err("native combat tactic index mismatch");
        }
        tactics.insert(pointer, id as u32);
    }
    Ok(tactics)
}

fn slots<const N: usize>(list: Array) -> impl Iterator<Item = Result<usize>> {
    (0..list.count).map(move |idx| {
        list.element(idx, N)
            .ok_or("native doctrine element outside roster")
    })
}

fn statuses(game: &Game, state: usize) -> Result<Vec<(usize, Status)>> {
    let system = game.pointer(state, DOCTRINE_SYSTEM)?;
    game.check(system, SYSTEM, "native doctrine system type mismatch")?;
    let header = game.array(system, unlocks::DOCTRINE_ROWS, unlocks::DOCTRINE_STRIDE)?;
    let mut rows = Vec::new();
    for address in slots::<{ unlocks::DOCTRINE_STRIDE }>(header) {
        let address = address?;
        let row = Status::read(game, address)?;
        if row.pointer(0)? != game.site(STATUS)? {
            return Err("native doctrine status type mismatch");
        }
        rows.push((address, row));
    }
    if game.array(system, unlocks::DOCTRINE_ROWS, unlocks::DOCTRINE_STRIDE)? != header {
        return Err("native doctrine status roster changed");
    }
    Ok(rows)
}

fn list<const N: usize>(body: &Block<N>, offset: usize, stride: usize) -> Result<Array> {
    Array::from_header(body.field(offset)?, stride).ok_or("invalid native doctrine roster")
}

#[derive(Default)]
struct DoctrineRows {
    folders: Vec<DoctrineFolderRow>,
    tracks: Vec<DoctrineTrackRow>,
    leaders: Vec<DoctrineLeaderMasteryRow>,
    templates: HashMap<usize, (Rva, u32)>,
}

fn doctrines(game: &Game, statuses: &[(usize, Status)]) -> Result<[TableRows; 7]> {
    let mut rows = DoctrineRows::default();
    let mut countries = Vec::new();
    let mut costs = Vec::new();
    let mut grants = Vec::new();
    let mut equipment = Vec::new();
    for (slot, (owner, status)) in statuses.iter().enumerate() {
        let slot = slot as u32;
        let country = status.field(layout::COUNTRY)?;
        // Each read captures the current remaining days for every grant.
        // The country and grant therefore share a fresh expiry anchor.
        countries.push(DoctrineCountryRow {
            slot,
            country,
            expiry_events: 0,
        });
        let folders = list(status, layout::FOLDERS, layout::FOLDER_STRIDE)?;
        for (ordinal, address) in slots::<{ layout::FOLDER_STRIDE }>(folders).enumerate() {
            rows.folder(game, slot, ordinal as u32, *owner, address?)?;
        }
        let reductions = list(status, layout::COSTS, layout::COST_STRIDE)?;
        for (ordinal, address) in slots::<{ layout::COST_STRIDE }>(reductions).enumerate() {
            let pointer = address?;
            game.check(pointer, COST, "native doctrine reduction type mismatch")?;
            costs.push(DoctrineCostReductionRow {
                slot,
                ordinal: ordinal as u32,
                uses: game.field(pointer, layout::COST_USES)?,
                name: game.text(pointer + layout::COST_NAME)?,
                cost_factor: game.field(pointer, layout::COST_FACTOR)?,
                folder: rows.token(
                    game,
                    game.pointer(pointer, layout::COST_FOLDER)?,
                    FOLDER_TEMPLATE,
                )?,
            });
        }
        let gains = list(status, layout::GRANTS, layout::GRANT_STRIDE)?;
        for (ordinal, address) in slots::<{ layout::GRANT_STRIDE }>(gains).enumerate() {
            let pointer = address?;
            game.check(pointer, GRANT, "native doctrine grant type mismatch")?;
            let name = game.text(pointer + layout::GRANT_NAME)?;
            grants.push(DoctrineMasteryGrantRow {
                slot,
                ordinal: ordinal as u32,
                name: (!name.is_empty()).then_some(name),
                relevant_tracks: rows.filter(game, pointer + layout::GRANT_FILTER)?,
                daily_mastery: game.field(pointer, layout::GRANT_DAILY)?,
                bonus: game.field(pointer, layout::GRANT_BONUS)?,
                days_at_anchor: game.field(pointer, layout::GRANT_DAYS)?,
                expiry_events_at_anchor: 0,
            });
        }
        let bonuses = list(status, layout::EQUIPMENT, layout::EQUIPMENT_STRIDE)?;
        for (ordinal, address) in slots::<{ layout::EQUIPMENT_STRIDE }>(bonuses).enumerate() {
            let pointer = address?;
            game.check(
                pointer,
                EQUIPMENT,
                "native doctrine equipment type mismatch",
            )?;
            equipment.push(DoctrineEquipmentBonusRow {
                slot,
                ordinal: ordinal as u32,
                id: game.field(pointer, 8)?,
                index: game.field(pointer, 0xc)?,
                equipment_bonus: game.field(pointer, 0x10)?,
            });
        }
    }
    Ok([
        TableRows::DoctrineCountries(countries),
        TableRows::DoctrineFolders(rows.folders),
        TableRows::DoctrineTracks(rows.tracks),
        TableRows::DoctrineLeaderMastery(rows.leaders),
        TableRows::DoctrineCostReductions(costs),
        TableRows::DoctrineMasteryGrants(grants),
        TableRows::DoctrineEquipmentBonuses(equipment),
    ])
}

impl DoctrineRows {
    fn token(&mut self, game: &Game, pointer: usize, class: Rva) -> Result<Option<u32>> {
        if pointer == 0 {
            return Ok(None);
        }
        let entry = self.templates.entry(pointer);
        let (actual, token) = *match entry {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                game.check(pointer, class, "native doctrine template type mismatch")?;
                e.insert((class, game.field(pointer, layout::TEMPLATE_TOKEN)?))
            }
        };
        if class != actual {
            return Err("native doctrine template reused with incompatible type");
        }
        Ok(Some(token))
    }

    fn filter(&mut self, game: &Game, pointer: usize) -> Result<DoctrineTrackFilter> {
        game.check(pointer, FILTER, "native doctrine filter type mismatch")?;
        let index = game.field(pointer, layout::FILTER_TRACK_INDEX)?;
        Ok(DoctrineTrackFilter {
            track: self.token(
                game,
                game.pointer(pointer, layout::FILTER_TRACK)?,
                TRACK_TEMPLATE,
            )?,
            folder: self.token(
                game,
                game.pointer(pointer, layout::FILTER_FOLDER)?,
                FOLDER_TEMPLATE,
            )?,
            grand_doctrine: self.token(
                game,
                game.pointer(pointer, layout::FILTER_GRAND)?,
                GRAND_TEMPLATE,
            )?,
            sub_doctrine: self.token(
                game,
                game.pointer(pointer, layout::FILTER_SUB)?,
                SUB_TEMPLATE,
            )?,
            track_index: (index != -1).then_some(index),
        })
    }

    fn folder(
        &mut self,
        game: &Game,
        slot: u32,
        ordinal: u32,
        owner: usize,
        pointer: usize,
    ) -> Result<()> {
        let body = Block::<{ layout::FOLDER_STRIDE }>::read(game, pointer)?;
        if body.pointer(0)? != game.site(FOLDER)? || body.pointer(layout::FOLDER_OWNER)? != owner {
            return Err("native doctrine folder type mismatch");
        }
        let folder = self
            .token(
                game,
                body.pointer(layout::FOLDER_TEMPLATE)?,
                FOLDER_TEMPLATE,
            )?
            .ok_or("native doctrine folder missing template")?;
        let grand_doctrine =
            self.token(game, body.pointer(layout::GRAND_TEMPLATE)?, GRAND_TEMPLATE)?;
        let completed_subdoctrines = game
            .read_slots(list(&body, layout::COMPLETED, 8)?)?
            .into_iter()
            .map(|p| {
                self.token(game, p, SUB_TEMPLATE)?
                    .ok_or("native completed doctrine missing")
            })
            .collect::<Result<_>>()?;
        self.folders.push(DoctrineFolderRow {
            slot,
            ordinal,
            folder,
            grand_doctrine,
            completed_subdoctrines,
        });
        let tracks = list(&body, layout::TRACKS, layout::TRACK_STRIDE)?;
        for (index, address) in slots::<{ layout::TRACK_STRIDE }>(tracks).enumerate() {
            let track = Block::<{ layout::TRACK_STRIDE }>::read(game, address?)?;
            if track.pointer(0)? != game.site(TRACK)?
                || track.pointer(layout::TRACK_OWNER)? != owner
                || track.pointer(layout::TRACK_FOLDER)? != pointer
            {
                return Err("native doctrine track identity mismatch");
            }
            let sub_doctrine =
                self.token(game, track.pointer(layout::SUB_TEMPLATE)?, SUB_TEMPLATE)?;
            self.tracks.push(DoctrineTrackRow {
                slot,
                folder: ordinal,
                ordinal: index as u32,
                sub_doctrine,
                rewards: track.field(layout::REWARDS)?,
                mastery: track.field(layout::MASTERY)?,
                mastery_bank: track.field(layout::BANK)?,
                daily_mastery: track.field(layout::DAILY)?,
                effective_daily_mastery: track.field(layout::EFFECTIVE_DAILY)?,
            });
            let leaders = list(&track, layout::LEADERS, layout::LEADER_STRIDE)?;
            for (leader, address) in slots::<{ layout::LEADER_STRIDE }>(leaders).enumerate() {
                let address = address?;
                game.check(address, LEADER, "native doctrine leader type mismatch")?;
                self.leaders.push(DoctrineLeaderMasteryRow {
                    slot,
                    folder: ordinal,
                    track: index as u32,
                    ordinal: leader as u32,
                    leader: game.field(address, 8)?,
                    mastery: game.field(address, 0x10)?,
                });
            }
        }
        Ok(())
    }
}
