use crate::spool_writer::{Schedule, Unrestricted};
use crate::history::PreparedCampaigns;
use collector_capture::pack_conversion::{HelperSplit, SpoolConversion};
use collector_capture::sampling::{Captured, LossBatch, LostObservation};
use collector_characters::extended::characters::{CharacterConversion, CharacterShadow};
use collector_intel::intel::{IntelConversion, IntelShadow, ScriptVariableComparison};
use collector_lexical::lexical::{LexicalConversion, LexicalConversionStats};
use collector_projection::projection::{
    Projection, ProjectionScratch, project_table, scalar_table,
};
use collector_status::status::status;
use collector_workers::spool_phases::{HELPER, PhaseObserver, Steps, retry_cause};
use engine_native::cgame_state::Clock;
use engine_native_memory::walk::Outcome;
use replay_recording::control::ControlRecord;
use replay_capture_spool::spool::{FileBackend, Record, SegmentBackend};
use replay_data::rows::TABLE_COUNT;
use replay_data::{
    BranchId, codec::invalid_static as invalid, identity::SessionStart, identity::is_campaign_uuid,
    rows::BorderConflictRow, rows::CampaignRow, rows::ClockRow, rows::CountryLinkRow,
    rows::CountryRow, rows::DivisionRow, rows::FactionMemberRow, rows::FactionRow,
    rows::ProvinceRow, rows::StateRow, rows::TableId, rows::TableRows, rows::WarRelationRow,
    rows::tables,
};
use replay_frame::{
    branches::BranchStart, branches::BranchTracker, branches::Gap, frame::BaselineToken,
    frame::FrameEncoder, frame::FrameInput, frame::Metrics, frame::TableInput, frame::TableView,
};
use serde::Serialize;
use std::sync::Arc;
use std::{
    borrow::Cow,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

enum Merged {
    Rows(TableRows),
    Update(BaselineToken, replay_data::sliced::SliceUpdate),
}

struct TableCache<T>([Option<T>; TABLE_COUNT]);
impl<T> TableCache<T> {
    fn new() -> Self {
        Self(std::array::from_fn(|_| None))
    }
    fn get(&self, table: &TableId) -> Option<&T> {
        self.0[table.index()].as_ref()
    }
    fn insert(&mut self, table: TableId, value: T) -> Option<T> {
        self.0[table.index()].replace(value)
    }
    fn remove(&mut self, table: &TableId) -> Option<T> {
        self.0[table.index()].take()
    }
    fn clear(&mut self) {
        self.0.iter_mut().for_each(|slot| *slot = None);
    }
}

struct ReadHoursState {
    dirty: [bool; TABLE_COUNT],
    dirty_any: bool,
    layout_dirty: bool,
    synced: Option<(BranchId, i32)>,
    pending_commit: Option<(BranchId, i32)>,
}

impl ReadHoursState {
    fn new() -> Self {
        Self {
            dirty: [false; TABLE_COUNT],
            dirty_any: false,
            layout_dirty: true,
            synced: None,
            pending_commit: None,
        }
    }
}

struct ReadHours([Vec<(u32, i32)>; TABLE_COUNT], ReadHoursState);
impl ReadHours {
    fn new() -> Self {
        Self(
            std::array::from_fn(|_| Vec::new()),
            ReadHoursState::new(),
        )
    }
    fn clear(&mut self) {
        self.0.iter_mut().for_each(Vec::clear);
        self.1 = ReadHoursState::new();
    }
    fn unsync(&mut self) {
        self.1.synced = None;
        self.1.pending_commit = None;
        self.1.layout_dirty = true;
    }
    fn commit_pending(&mut self, branch: BranchId, hour: i32) {
        if self.1.pending_commit.take() == Some((branch, hour)) {
            if self.1.dirty_any {
                self.1.dirty.fill(false);
                self.1.dirty_any = false;
            }
            self.1.layout_dirty = false;
            self.1.synced = Some((branch, hour));
        } else {
            self.1.synced = None;
            self.1.layout_dirty = true;
        }
    }
    fn merge(
        &mut self,
        table: TableId,
        owners: &[u32],
        selection: &collector_certificates::slicing::SliceSelection,
        hour: i32,
    ) -> io::Result<()> {
        if !selection.force_full {
            let previous = &mut self.0[table.index()];
            let sorted = owners.windows(2).all(|pair| pair[0] < pair[1]);
            let kept = sorted
                && previous.iter().all(|&(o, _)| {
                    selection.live(o)
                        && (!selection.contains(o)
                            || owners.binary_search(&o).is_ok()
                            || selection.reads(o))
                });
            if kept {
                let mut can_update_in_place = true;
                for &o in owners {
                    if selection.contains(o)
                        && previous.binary_search_by_key(&o, |e| e.0).is_err()
                    {
                        can_update_in_place = false;
                        break;
                    }
                }
                if can_update_in_place {
                    for o in selection.read_owners() {
                        if previous.binary_search_by_key(&o, |e| e.0).is_err() {
                            can_update_in_place = false;
                            break;
                        }
                    }
                }
                if can_update_in_place {
                    let mut changed = false;
                    for &o in owners {
                        if selection.contains(o)
                            && let Ok(idx) = previous.binary_search_by_key(&o, |e| e.0)
                            && previous[idx].1 != hour
                        {
                            previous[idx].1 = hour;
                            changed = true;
                        }
                    }
                    for o in selection.read_owners() {
                        if let Ok(idx) = previous.binary_search_by_key(&o, |e| e.0)
                            && previous[idx].1 != hour
                        {
                            previous[idx].1 = hour;
                            changed = true;
                        }
                    }
                    if changed {
                        self.1.dirty[table.index()] = true;
                        self.1.dirty_any = true;
                    }
                    return Ok(());
                }
            }
        }
        let mut ordered;
        let owners = if owners.windows(2).any(|pair| pair[0] >= pair[1]) {
            ordered = engine_allocation::vec(owners.len())?;
            ordered.extend_from_slice(owners);
            ordered.sort_unstable();
            ordered.dedup();
            ordered.as_slice()
        } else {
            owners
        };
        let previous = &self.0[table.index()];
        let capacity = owners
            .len()
            .checked_add(selection.read_owners().count())
            .and_then(|count| count.checked_add(previous.len()))
            .ok_or_else(engine_allocation::oom)?;
        let mut reads = engine_allocation::vec(capacity)?;
        let mut returned = owners.iter().copied().peekable();
        let mut selected = selection.read_owners().peekable();
        let mut old = previous.iter().copied().peekable();
        while let Some(owner) = returned
            .peek()
            .copied()
            .into_iter()
            .chain(selected.peek().copied())
            .chain(old.peek().map(|entry| entry.0))
            .min()
        {
            let returned = returned.next_if(|&value| value == owner).is_some();
            let selected = selected.next_if(|&value| value == owner).is_some();
            let previous = old.next_if(|entry| entry.0 == owner);
            let captured = selection.contains(owner);
            let read = if returned {
                if selection.force_full || captured {
                    Some(hour)
                } else {
                    previous.map(|entry| entry.1)
                }
            } else if selected {
                Some(hour)
            } else if !selection.force_full && !captured && selection.live(owner) {
                previous.map(|entry| entry.1)
            } else {
                None
            };
            if let Some(read) = read {
                reads.push((owner, read));
            }
        }
        self.0[table.index()] = reads;
        self.1.dirty[table.index()] = true;
        self.1.dirty_any = true;
        self.1.layout_dirty = true;
        Ok(())
    }

    fn input(
        &mut self,
        frame_reads: &[Option<Vec<(u32, i32)>>; TABLE_COUNT],
        encoder: &FrameEncoder,
        branch: BranchId,
        hour: i32,
        force: bool,
    ) -> io::Result<TableInput> {
        let has_frame_reads = frame_reads.iter().any(Option::is_some);
        if has_frame_reads {
            self.1.synced = None;
            self.1.pending_commit = None;
        } else {
            self.1.pending_commit = Some((branch, hour));
        }
        let count = frame_reads
            .iter()
            .zip(&self.0)
            .try_fold(0_usize, |count, (view, base)| {
                count.checked_add(view.as_ref().unwrap_or(base).len())
            })
            .ok_or_else(engine_allocation::oom)?;
        if let Some((token, baseline)) =
            encoder.comparison_baseline::<tables::SliceReads>(branch, hour, force)
            && token.allows_row_updates()
            && baseline.len() == count
        {
            if !has_frame_reads
                && !self.1.layout_dirty
                && self
                    .1
                    .synced
                    .is_some_and(|(b, h)| b == branch && h.checked_add(1) == Some(hour))
            {
                if !self.1.dirty_any {
                    return Ok(TableInput::ComparedEqual(token));
                }
                let mut same_keys = true;
                let mut indices = Vec::new();
                let mut current = Vec::new();
                let mut offset = 0_usize;
                'tables: for table in 0..TABLE_COUNT {
                    let entries = &self.0[table];
                    if self.1.dirty[table] {
                        let table_id = table as u32;
                        for (pos, &(owner, sample_hour)) in entries.iter().enumerate() {
                            let idx = offset + pos;
                            let previous = &baseline[idx];
                            if table_id != previous.table || owner != previous.owner {
                                same_keys = false;
                                break 'tables;
                            }
                            if sample_hour != previous.sample_hour {
                                if indices.len() == indices.capacity() {
                                    engine_allocation::reserve(&mut indices, 1)?;
                                }
                                if current.len() == current.capacity() {
                                    engine_allocation::reserve(&mut current, 1)?;
                                }
                                indices.push(idx);
                                current.push(replay_data::rows::SliceReadRow {
                                    table: table_id,
                                    owner,
                                    sample_hour,
                                });
                            }
                        }
                    }
                    offset += entries.len();
                }
                if same_keys {
                    if indices.is_empty() {
                        return Ok(TableInput::ComparedEqual(token));
                    }
                    return Ok(TableInput::ComparedChanges {
                        token,
                        indices,
                        rows: TableRows::SliceReads(current),
                    });
                }
            }
            let rows = frame_reads
                .iter()
                .zip(&self.0)
                .enumerate()
                .flat_map(|(table, (view, base))| {
                    view.as_ref()
                        .unwrap_or(base)
                        .iter()
                        .map(
                            move |&(owner, sample_hour)| replay_data::rows::SliceReadRow {
                                table: table as u32,
                                owner,
                                sample_hour,
                            },
                        )
                });
            let mut same_keys = true;
            let mut indices = Vec::new();
            let mut current = Vec::new();
            for (index, (row, previous)) in rows.zip(baseline).enumerate() {
                if row.table != previous.table || row.owner != previous.owner {
                    same_keys = false;
                    break;
                }
                if row.sample_hour != previous.sample_hour {
                    if indices.len() == indices.capacity() {
                        engine_allocation::reserve(&mut indices, 1)?;
                    }
                    if current.len() == current.capacity() {
                        engine_allocation::reserve(&mut current, 1)?;
                    }
                    indices.push(index);
                    current.push(row);
                }
            }
            if same_keys {
                if indices.is_empty() {
                    return Ok(TableInput::ComparedEqual(token));
                }
                return Ok(TableInput::ComparedChanges {
                    token,
                    indices,
                    rows: TableRows::SliceReads(current),
                });
            }
        }
        let rows = frame_reads
            .iter()
            .zip(&self.0)
            .enumerate()
            .flat_map(|(table, (view, base))| {
                view.as_ref()
                    .unwrap_or(base)
                    .iter()
                    .map(
                        move |&(owner, sample_hour)| replay_data::rows::SliceReadRow {
                            table: table as u32,
                            owner,
                            sample_hour,
                        },
                    )
            });
        let mut complete = engine_allocation::vec(count)?;
        complete.extend(rows);
        Ok(TableView::Complete(TableRows::SliceReads(complete)).into())
    }
}

fn set_aside_in_context<S: Schedule>(
    id: &str,
    campaign: &mut Campaign<FileBackend, S>,
    storage: Option<crate::spool_writer::ReceiptStorage>,
) -> io::Result<()> {
    let caller = collector_memory::terminal::context();
    collector_memory::terminal::set_context(collector_memory::terminal::Context {
        campaign_id: id.as_bytes().try_into().ok(),
        branch: campaign.tracker.current_branch(),
        load_signal: None,
        failed_hour: None,
    });
    let result = campaign.set_aside(storage);
    collector_memory::terminal::set_context(caller);
    if result.is_err() {
        campaign.disk_branch = None;
        campaign.encoder = FrameEncoder::new();
    }
    result
}

struct Campaigns<S: Schedule>(Vec<(String, Campaign<FileBackend, S>)>);
impl<S: Schedule> Campaigns<S> {
    fn new() -> Self {
        Self(Vec::new())
    }
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    fn position(&self, id: &str) -> Result<usize, usize> {
        self.0.binary_search_by(|entry| entry.0.as_str().cmp(id))
    }
    fn contains_key(&self, id: &str) -> bool {
        self.position(id).is_ok()
    }
    fn get_mut(&mut self, id: &str) -> Option<&mut Campaign<FileBackend, S>> {
        let index = self.position(id).ok()?;
        Some(&mut self.0[index].1)
    }
    fn insert(&mut self, id: String, campaign: Campaign<FileBackend, S>) -> io::Result<()> {
        match self.position(&id) {
            Ok(index) => self.0[index].1 = campaign,
            Err(index) => {
                engine_allocation::reserve(&mut self.0, 1)?;
                self.0.insert(index, (id, campaign));
            }
        }
        Ok(())
    }
    fn values(&self) -> impl Clone + Iterator<Item = &Campaign<FileBackend, S>> {
        self.0.iter().map(|(_, campaign)| campaign)
    }
    fn keys(&self) -> impl DoubleEndedIterator<Item = &String> {
        self.0.iter().map(|(id, _)| id)
    }
}
impl<'a, S: Schedule> IntoIterator for &'a mut Campaigns<S> {
    type Item = (&'a String, &'a mut Campaign<FileBackend, S>);
    type IntoIter = std::iter::Map<
        std::slice::IterMut<'a, (String, Campaign<FileBackend, S>)>,
        fn(&mut (String, Campaign<FileBackend, S>)) -> (&String, &mut Campaign<FileBackend, S>),
    >;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter_mut().map(|(id, campaign)| (&*id, campaign))
    }
}

fn error_reason(error: &io::Error) -> Cow<'static, str> {
    match error.kind() {
        io::ErrorKind::OutOfMemory => Cow::Borrowed("collector allocation failed"),
        io::ErrorKind::InvalidData => {
            replay_data::codec::try_format(format_args!("spool validation failed: {error}"))
                .map(Cow::Owned)
                .unwrap_or(Cow::Borrowed("collector allocation failed"))
        }
        _ => Cow::Borrowed("spool I/O failed"),
    }
}

pub(crate) fn committed_spool_record(segment: u32, bytes: u64, complete_hour: bool) {
    collector_memory::terminal::committed_record(segment, bytes, complete_hour);
    if complete_hour {
        collector_memory::terminal::attempted_hour(None);
    }
}

pub(crate) use collector_extended_support::distribution::Distribution;

struct PendingBranch {
    start: BranchStart,
    gaps: Vec<Gap>,
    event_loss: Option<(i32, i32)>,
}

#[derive(Default)]
struct WorkSample {
    staged: Option<crate::spool_writer::StagedFrame>,
    validation_refused: bool,
    validation_families: u32,
    viewed: Option<ViewedFlag>,
    line_output_receipt: collector_output::line_tables::Receipt,
    construction_ic_receipt: collector_output::construction_tables::Receipt,
}

enum CachedTable {
    Complete(Arc<TableRows>),
    Truncated { rows: TableRows, missing: u32 },
    Unavailable { reason: String },
}

impl CachedTable {
    fn input(&self) -> io::Result<TableInput> {
        Ok(match self {
            Self::Complete(rows) => TableInput::SharedComplete(Arc::clone(rows)),
            Self::Truncated { rows, missing } => TableInput::Sampled(TableView::Truncated {
                rows: rows.try_clone()?,
                missing: *missing,
            }),
            Self::Unavailable { reason } => TableInput::Sampled(TableView::Unavailable {
                reason: engine_allocation::string(reason)?,
            }),
        })
    }
}

fn lexical_cache(
    cache: &TableCache<CachedTable>,
    cached_branch: Option<BranchId>,
    branch: BranchId,
) -> Option<&Arc<TableRows>> {
    if cached_branch != Some(branch) {
        return None;
    }
    match cache.get(&replay_data::rows::TableId::LexicalTokens) {
        Some(CachedTable::Complete(rows)) => Some(rows),
        _ => None,
    }
}

const SPOOL_TABLES: [TableId; 12] = [
    TableId::Clock,
    TableId::Campaign,
    TableId::Players,
    TableId::LocalPlayer,
    TableId::LexicalTokens,
    TableId::Countries,
    TableId::CountryLinks,
    TableId::CountryAppearance,
    TableId::Politics,
    TableId::PoliticalParties,
    TableId::Autonomy,
    TableId::ReservedCountryNaming,
];

fn spooled(table: TableId) -> bool {
    SPOOL_TABLES.contains(&table) || crate::history::reads(table)
}

fn baseline_retention(
    table: TableId,
    live_columnar: bool,
) -> replay_frame::frame::BaselineRetention {
    use replay_data::cadence::Cadence;
    use replay_frame::frame::BaselineRetention;
    if !live_columnar || spooled(table) {
        return BaselineRetention::Full;
    }
    if !cfg!(feature = "conversion_check") && table == TableId::ScriptVariableValues {
        return BaselineRetention::Meta;
    }
    if matches!(
        table,
        TableId::DivisionTemplateIcons
            | TableId::CountryTemplateState
            | TableId::CharacterPortraits
            | TableId::HiredAdvisors
            | TableId::CountryCharacters
            | TableId::CountryRetiredCharacters
            | TableId::ShipModels
            | TableId::RailEdges
            | TableId::DivisionMovement
            | TableId::DivisionStatus
            | TableId::DivisionPanelStats
            | TableId::DivisionPanelSources
            | TableId::DivisionLandInputs
            | TableId::DivisionRetreatBans
            | TableId::DivisionHistory
            | TableId::UnitIntel
            | TableId::FuelDemandParts
            | TableId::CharacterRoleTraits
            | TableId::StateResistance
            | TableId::ProvinceUnitOrder
            | TableId::ActiveIdeas
            | TableId::Projects
            | TableId::SubunitDesigns
            | TableId::IntelContributions
            | TableId::CombatLogGroups
            | TableId::CombatLogMonths
            | TableId::CombatLogManpower
            | TableId::CombatLogTemplates
            | TableId::CombatLogReferences
            | TableId::CombatLogBattles
            | TableId::CombatLogEnemyEquipment
            | TableId::CombatLogBattleSides
            | TableId::CombatLogBattleEquipment
            | TableId::CombatLogBattleModifiers
            | TableId::CombatLogBattleCountries
            | TableId::WeatherProvinces
    ) {
        return BaselineRetention::Meta;
    }
    if spooled(table)
        || table == TableId::SliceReads
        || collector_characters::extended::characters::SHADOW_TABLES.contains(&table)
        || matches!(
            table,
            TableId::Players
                | TableId::LandCombats
                | TableId::Ships
                | TableId::AirWings
                | TableId::ArmyOrders
                | TableId::Countries
                | TableId::CountryMarket
                | TableId::MarketContractTerms
                | TableId::LendLeaseAgreements
                | TableId::AdvisorTokens
                | TableId::DivisionTemplates
                | TableId::CombatLogObservers
                | TableId::RailCooldowns
                | TableId::VariantDefinitions
                | TableId::VariantModules
                | TableId::VariantStats
                | TableId::VariantUpgrades
                | TableId::ScriptVariables
                | TableId::ScriptVariableNames
                | TableId::ScriptVariableValues
                | TableId::Provinces
                | TableId::States
                | TableId::ResearchInputs
        )
    {
        return BaselineRetention::Full;
    }
    if matches!(
        table,
        TableId::EventFeedHistory
            | TableId::LandCombatResults
            | TableId::LandCombatResultObservers
            | TableId::NavalResults
            | TableId::AirLossEvents
            | TableId::BuildingBombingDamage
            | TableId::CountryPowerChanges
            | TableId::GovernmentChanges
            | TableId::MarketEvents
            | TableId::EquipmentDestruction
            | TableId::OperationCompletions
            | TableId::NuclearStrikes
            | TableId::CombatEngagementRefreshes
            | TableId::CountryExperienceGains
            | TableId::DivisionEquipmentDeletions
            | TableId::PeaceBids
            | TableId::PeaceSettlements
            | TableId::VariantChanges
            | TableId::VariantBonusSnapshots
            | TableId::DesignCountryModifiers
            | TableId::DesignCountryTemplates
            | TableId::DesignObserverContext
            | TableId::DesignOrganisationLiveness
            | TableId::MapEvents
            | TableId::CountryPowerDaily
            | TableId::CountryPowerDailyCosts
            | TableId::FactionGoalStatus
            | TableId::FactionGoalEntries
            | TableId::FactionRules
            | TableId::FactionPrograms
            | TableId::FactionManpower
            | TableId::FactionUnlocks
            | TableId::FactionVariables
            | TableId::FactionAccounts
            | TableId::FactionResearch
            | TableId::FactionMinimumUpgrades
            | TableId::FactionDoctrine
            | TableId::FactionProjection
            | TableId::FactionResources
            | TableId::FactionAdvisorModifiers
    ) {
        return BaselineRetention::Drop;
    }
    if replay_data::cadence::is_sliced(table) && !replay_data::sliced::is_keyed(table) {
        return BaselineRetention::Meta;
    }
    if replay_data::cadence::cadence(table) == Cadence::Hourly {
        BaselineRetention::Full
    } else {
        BaselineRetention::Drop
    }
}

const REPUBLISHING: [(&str, TableId); 15] = [
    ("division_templates", TableId::DivisionTemplates),
    ("division_templates", TableId::DivisionTemplateIcons),
    ("division_templates", TableId::CountryTemplateState),
    ("character_portraits", TableId::CharacterPortraits),
    ("character_inputs", TableId::CharacterRoleTraits),
    ("characters", TableId::UnitLeaders),
    ("hired_advisors", TableId::HiredAdvisors),
    ("hired_advisors", TableId::CountryCharacters),
    ("hired_advisors", TableId::AdvisorTokens),
    ("hired_advisors", TableId::CountryRetiredCharacters),
    ("ship_models", TableId::ShipModels),
    ("states", TableId::StateResistance),
    ("province_unit_order", TableId::ProvinceUnitOrder),
    ("governance", TableId::ActiveIdeas),
    ("governance", TableId::DynamicModifiers),
];

fn character_cache(
    cache: &TableCache<CachedTable>,
    cached_branch: Option<BranchId>,
    branch: BranchId,
) -> [Option<&Arc<TableRows>>; 4] {
    collector_characters::extended::characters::SHADOW_TABLES.map(|table| {
        if cached_branch != Some(branch) {
            return None;
        }
        match cache.get(&table) {
            Some(CachedTable::Complete(rows)) => Some(rows),
            _ => None,
        }
    })
}

struct ValidationRefusal {
    table: String,
    column: Option<String>,
    reason: String,
}

#[derive(Clone, Default)]
pub(crate) struct ValidationRefusals(Arc<std::sync::Mutex<Vec<ValidationRefusal>>>);

fn validation_refusal(
    failures: &mut Vec<ValidationRefusal>,
    directory: &Path,
    table: TableId,
    hour: i32,
    error: io::Error,
) -> io::Result<String> {
    let detail = replay_data::codec::try_format(format_args!("{error}"))?;
    let (column, reason) = detail
        .split_once(" column ")
        .and_then(|(_, rest)| rest.split_once(": "))
        .map_or(
            (
                None,
                detail.split_once(": ").map_or(detail.as_str(), |(_, r)| r),
            ),
            |(column, reason)| (Some(column), reason),
        );
    let table_name = replay_data::codec::try_format(format_args!("{table:?}"))?;
    if !failures
        .iter()
        .any(|f| f.table == table_name && f.column.as_deref() == column && f.reason == reason)
    {
        engine_allocation::reserve(failures, 1)?;
        failures.push(ValidationRefusal {
            table: table_name,
            column: column.map(engine_allocation::string).transpose()?,
            reason: engine_allocation::string(reason)?,
        });
        collector_hook_failures::log(
            directory.parent().unwrap_or(directory),
            format_args!("spool validation refused at hour {hour}: {detail}"),
        )?;
    }
    replay_data::codec::try_format(format_args!("spool validation failed: {detail}"))
}

struct Campaign<B: SegmentBackend = FileBackend, S: Schedule = Unrestricted> {
    validation_refusals: ValidationRefusals,
    world_generation: Option<u64>,
    directory: PathBuf,
    session: SessionStart,
    tracker: BranchTracker,
    resumed: Option<(BranchId, i32)>,
    encoder: FrameEncoder,
    spool: crate::spool_writer::Output<B, S>,
    disk_branch: Option<BranchId>,
    last_written: Option<i32>,
    pending: Vec<PendingBranch>,
    submitted_context: Vec<PendingBranch>,
    closing: Vec<(
        crate::spool_writer::CloseReceipt,
        Vec<PendingBranch>,
        Option<crate::spool_writer::ReceiptStorage>,
    )>,
    staggered_cache: TableCache<CachedTable>,
    staggered_complete: [bool; TABLE_COUNT],
    staggered_branch: Option<BranchId>,
    country_intel_sample: Option<replay_data::rows::ReservedCountryIntelSample>,
    country_intel_hour: Option<i32>,
    sliced_cache: TableCache<Arc<TableRows>>,
    sliced_owners: [Option<Vec<u32>>; TABLE_COUNT],
    sliced_reads: ReadHours,
    sliced_branch: Option<BranchId>,
    pending_slices: Vec<(TableId, Arc<replay_data::sliced::SliceUpdate>)>,
    pending_lexical: bool,
    retired: Vec<replay_frame::frame::Retired>,
    line_output: collector_output::line_tables::Totals,
    operation_outcomes: collector_operation_outcomes::extended::operation_outcomes::Ledger,
    map_events: collector_capture::extended::map_events::Ledger,
    politics: collector_politics::politics::Ledger,
    construction_ic: collector_output::construction_tables::Totals,
    fuel_awards: collector_fuel_awards::tables::Windows,
    variables_scratch: ScriptVariableComparison,
    character_shadow: CharacterShadow,
    intel_shadow: IntelShadow,
    projection_scratch: ProjectionScratch,
    lexical_conversion: LexicalConversionStats,
    last_daily_retry: Option<(BranchId, TableId, usize)>,
    history_lease: Option<File>,
    columnar: crate::columnar::Columnar,
    encoder_quiet: [u16; TABLE_COUNT],
    encoder_thaws: [u8; TABLE_COUNT],
}

impl<S: Schedule> Campaign<FileBackend, S> {
    fn open(
        root: &Path,
        history: &mut PreparedCampaigns,
        id: &str,
        session: &SessionStart,
        spool: crate::spool_writer::Output<FileBackend, S>,
        journal_thread: &std::sync::Arc<crate::columnar::JournalThread>,
    ) -> io::Result<Self> {
        let directory = root.join(id);
        if directory.exists()
            && fs::read_dir(&directory)
                .map_err(engine_allocation::allocation_error)?
                .any(|entry| {
                    entry.is_ok_and(|entry| {
                        entry.file_name().to_string_lossy().starts_with("spool.")
                    })
                })
        {
            return Err(invalid(
                "attach output already contains spool segments; use a fresh attach directory",
            ));
        }
        let world_generation = history.campaign_world_generation(id);
        let (tracker, history_file) = history.take(id, session)?;
        let columnar = crate::columnar::Columnar::open(&directory, id, session, journal_thread);
        Ok(Self {
            validation_refusals: ValidationRefusals::default(),
            directory,
            session: session.try_clone()?,
            resumed: tracker.current_branch().and_then(|branch| {
                tracker
                    .recorded_hours(branch)
                    .and_then(|hours| hours.last().map(|hour| (branch, *hour)))
            }),
            tracker,
            encoder: FrameEncoder::new(),
            spool,
            disk_branch: None,
            world_generation,
            last_written: None,
            pending: Vec::new(),
            submitted_context: Vec::new(),
            closing: Vec::new(),
            staggered_cache: TableCache::new(),
            staggered_complete: [false; TABLE_COUNT],
            staggered_branch: None,
            country_intel_sample: None,
            country_intel_hour: None,
            sliced_cache: TableCache::new(),
            sliced_owners: std::array::from_fn(|_| None),
            sliced_reads: ReadHours::new(),
            sliced_branch: None,
            pending_slices: Vec::new(),
            pending_lexical: false,
            retired: Vec::new(),
            line_output: Default::default(),
            operation_outcomes: Default::default(),
            map_events: Default::default(),
            politics: Default::default(),
            construction_ic: Default::default(),
            fuel_awards: Default::default(),
            variables_scratch: ScriptVariableComparison::default(),
            character_shadow: CharacterShadow::default(),
            intel_shadow: IntelShadow::default(),
            projection_scratch: ProjectionScratch::default(),
            lexical_conversion: LexicalConversionStats::default(),
            last_daily_retry: None,
            history_lease: history_file,
            columnar,
            encoder_quiet: [0; TABLE_COUNT],
            encoder_thaws: [0; TABLE_COUNT],
        })
    }
}

impl<B: SegmentBackend, S: Schedule> Campaign<B, S> {
    fn reset_after_write_failure(&mut self) {
        self.columnar.interrupt();
        self.spool.invalidate();
        self.disk_branch = None;
        self.encoder = FrameEncoder::new();
        self.encoder_quiet.fill(0);
        self.encoder_thaws.fill(0);
        self.pending_slices.clear();
        self.pending_lexical = false;
        self.staggered_cache.clear();
        self.staggered_complete.fill(false);
        self.staggered_branch = None;
        self.sliced_cache.clear();
        self.sliced_owners.fill(None);
        self.sliced_reads.clear();
        self.last_daily_retry = None;
        self.sliced_branch = None;
        self.country_intel_sample = None;
        self.country_intel_hour = None;
        self.character_shadow = CharacterShadow::default();
        self.intel_shadow = IntelShadow::default();
        self.projection_scratch = ProjectionScratch::default();
    }

    fn pending_branch(&mut self, branch: BranchId) -> io::Result<&mut PendingBranch> {
        let index = self
            .pending
            .partition_point(|pending| pending.start.id < branch);
        if self
            .pending
            .get(index)
            .is_none_or(|pending| pending.start.id != branch)
        {
            let start = self
                .tracker
                .branch_start(branch)
                .expect("observed branch exists")
                .clone();
            engine_allocation::reserve(&mut self.pending, 1)?;
            self.pending.insert(
                index,
                PendingBranch {
                    start,
                    gaps: Vec::new(),
                    event_loss: None,
                },
            );
        }
        Ok(&mut self.pending[index])
    }

    fn gap(
        &mut self,
        branch: BranchId,
        first_hour: i32,
        last_hour: i32,
        reason: String,
    ) -> io::Result<()> {
        let gaps = &mut self.pending_branch(branch)?.gaps;
        if let Some(previous) = gaps.last_mut()
            && previous.reason == reason
            && previous.last_hour.checked_add(1) == Some(first_hour)
        {
            previous.last_hour = last_hour;
        } else {
            engine_allocation::reserve(gaps, 1)?;
            gaps.push(Gap {
                branch,
                first_hour,
                last_hour,
                reason,
            });
        }
        Ok(())
    }

    fn observe(
        &mut self,
        loaded: Option<i32>,
        hour: i32,
        signal: Option<i64>,
    ) -> io::Result<BranchId> {
        let gaps = self
            .pending
            .last()
            .filter(|pending| Some(pending.start.id) == self.tracker.current_branch())
            .map_or(&[][..], |pending| pending.gaps.as_slice());
        let observation = self.tracker.observe(loaded, hour, signal, gaps)?;
        let event_loss = self
            .resumed
            .take()
            .filter(|&(branch, _)| observation.start.is_none() && observation.branch == branch)
            .map(|(_, after)| (after, hour));
        let pending = self.pending_branch(observation.branch)?;
        if event_loss.is_some() {
            pending.event_loss = event_loss;
        }
        Ok(observation.branch)
    }

    fn owner_sliced(&self, table: TableId) -> bool {
        replay_data::cadence::is_sliced(table)
            && !replay_data::sliced::is_keyed(table)
            && !spooled(table)
            && self.columnar.is_live()
    }

    fn try_merge_sliced_inputs<'a>(
        &mut self,
        source: &mut FrameInput,
        selection: impl Fn(TableId) -> Option<&'a collector_certificates::slicing::SliceSelection>,
        walked: impl Fn(TableId) -> bool,
        carried_owner: impl Fn(TableId, u32) -> bool,
        masked_owners: impl Fn(TableId) -> io::Result<Option<Vec<u32>>>,
    ) -> io::Result<(bool, u32)> {
        self.settle_failed_slices();
        if self.sliced_branch != Some(source.branch) {
            self.sliced_cache.clear();
            self.sliced_owners.fill(None);
            self.sliced_reads.clear();
            self.projection_scratch.forget(TableId::Projects);
            self.sliced_branch = Some(source.branch);
        }
        let force = !self.spool.is_open();
        let mut retry = false;
        let mut unpublished = 0_u32;
        let mut frame_reads: [Option<Vec<(u32, i32)>>; TABLE_COUNT] = std::array::from_fn(|_| None);
        let hour = source.hour;
        for table in TableId::ALL {
            if !replay_data::cadence::is_sliced(table) {
                continue;
            }
            let input = &mut source.tables[table.index()];
            if walked(table)
                && matches!(input, TableInput::Sampled(TableView::Unavailable { reason })
                    if *reason != replay_data::cadence::SKIPPED_REASON)
                && let Some(family) = collector_certificates::slicing::family_of(table)
            {
                unpublished |= 1 << family;
            }
            let Some(selection) = selection(table) else {
                *input = TableInput::Sampled(unavailable("sliced table has no owner selection"));
                continue;
            };
            let captured = |owner| selection.contains(owner);
            let live = |owner| selection.live(owner);
            match input {
                TableInput::SliceUpdate { token, .. }
                    if token.is_untracked() && self.owner_sliced(table) =>
                {
                    if let Some(fresh_owners) = masked_owners(table)? {
                        self.sliced_reads
                            .merge(table, &fresh_owners, selection, hour)?;
                        if selection.force_full {
                            self.sliced_owners[table.index()] = Some(fresh_owners);
                        } else if let Some(previous_owners) =
                            self.sliced_owners[table.index()].as_deref()
                        {
                            let mut next = engine_allocation::vec(
                                previous_owners.len().saturating_add(fresh_owners.len()),
                            )?;
                            let mut old = previous_owners
                                .iter()
                                .copied()
                                .filter(|&owner| !captured(owner) && live(owner))
                                .peekable();
                            for &owner in &fresh_owners {
                                while let Some(kept) = old.next_if(|&kept| kept < owner) {
                                    next.push(kept);
                                }
                                if old.peek() == Some(&owner) {
                                    old.next();
                                }
                                next.push(owner);
                            }
                            next.extend(old);
                            self.sliced_owners[table.index()] = Some(next);
                        }
                    }
                }
                TableInput::Sampled(TableView::Complete(rows)) if self.owner_sliced(table) => {
                    let fresh = std::mem::replace(rows, TableRows::empty(table));
                    if selection.force_full || replay_data::sliced::replaces_whole(&fresh) {
                        let owners = replay_data::sliced::try_owners(&fresh)?;
                        self.sliced_reads.merge(table, &owners, selection, hour)?;
                        self.sliced_cache.remove(&table);
                        self.sliced_owners[table.index()] = Some(owners);
                        *input = TableInput::SharedComplete(Arc::new(fresh));
                    } else if let Some(previous) = self.sliced_cache.remove(&table) {
                        match replay_data::sliced::merge_slice(
                            &previous,
                            fresh,
                            |owner| captured(owner) && !carried_owner(table, owner),
                            live,
                        ) {
                            Ok(merged) => {
                                let owners = replay_data::sliced::try_owners(&merged)?;
                                self.sliced_reads.merge(table, &owners, selection, hour)?;
                                self.sliced_owners[table.index()] = Some(owners);
                                *input = TableInput::SharedComplete(Arc::new(merged));
                            }
                            Err(error) if error.kind() == io::ErrorKind::OutOfMemory => {
                                return Err(error);
                            }
                            Err(_) => {
                                *input =
                                    TableInput::Sampled(unavailable("sliced table merge failed"));
                                if let Some(family) =
                                    collector_certificates::slicing::family_of(table)
                                {
                                    unpublished |= 1 << family;
                                }
                                retry = true;
                            }
                        }
                    } else if let (Some(previous_owners), Some(token)) = (
                        self.sliced_owners[table.index()].as_deref(),
                        self.encoder
                            .untracked_slice_token(table, source.branch, hour, force),
                    ) {
                        let fresh_owners = replay_data::sliced::try_owners(&fresh)?;
                        match replay_data::sliced::SliceUpdate::for_owners_and_carried(
                            previous_owners,
                            fresh,
                            captured,
                            |owner| carried_owner(table, owner),
                            live,
                        ) {
                            Ok((update, next_owners)) => {
                                self.sliced_reads
                                    .merge(table, &fresh_owners, selection, hour)?;
                                self.sliced_owners[table.index()] = Some(next_owners);
                                *input = TableInput::SliceUpdate {
                                    token,
                                    update: Arc::new(update),
                                };
                            }
                            Err(error) if error.kind() == io::ErrorKind::OutOfMemory => {
                                return Err(error);
                            }
                            Err(_) => {
                                *input =
                                    TableInput::Sampled(unavailable("sliced table merge failed"));
                                if let Some(family) =
                                    collector_certificates::slicing::family_of(table)
                                {
                                    unpublished |= 1 << family;
                                }
                                retry = true;
                            }
                        }
                    } else {
                        *input = TableInput::Sampled(unavailable(
                            "sliced table has no earlier complete rows on this branch; full refresh requested",
                        ));
                        retry = true;
                    }
                }
                TableInput::Sampled(TableView::Complete(rows)) => {
                    let fresh = std::mem::replace(rows, TableRows::empty(table));
                    let update = (!selection.force_full
                        && !replay_data::sliced::is_keyed(table)
                        && !replay_data::sliced::replaces_whole(&fresh))
                    .then(|| self.sliced_cache.get(&table))
                    .flatten()
                    .and_then(|previous| {
                        self.encoder
                            .slice_baseline(table, source.branch, hour, force)
                            .filter(|(_, baseline)| Arc::ptr_eq(baseline, previous))
                            .map(|(token, _)| (token, previous))
                    });
                    let mut fresh_owners = None;
                    let merged = if let Some((token, previous)) = update {
                        if !replay_data::sliced::is_keyed(table) {
                            fresh_owners = Some(replay_data::sliced::try_owners(&fresh)?);
                        }
                        match replay_data::sliced::SliceUpdate::diff_owners(
                            previous,
                            fresh,
                            |owner| captured(owner) && !carried_owner(table, owner),
                            live,
                        ) {
                            Ok(update) => Merged::Update(token, update),
                            Err(error) if error.kind() == io::ErrorKind::OutOfMemory => {
                                return Err(error);
                            }
                            Err(_) => {
                                *input =
                                    TableInput::Sampled(unavailable("sliced table merge failed"));
                                if let Some(family) =
                                    collector_certificates::slicing::family_of(table)
                                {
                                    unpublished |= 1 << family;
                                }
                                retry = true;
                                continue;
                            }
                        }
                    } else if selection.force_full || replay_data::sliced::replaces_whole(&fresh) {
                        Merged::Rows(fresh)
                    } else if let Some(previous) = self.sliced_cache.get(&table) {
                        match replay_data::sliced::merge_slice(
                            previous,
                            fresh,
                            |owner| captured(owner) && !carried_owner(table, owner),
                            live,
                        ) {
                            Ok(merged) => Merged::Rows(merged),
                            Err(error) if error.kind() == io::ErrorKind::OutOfMemory => {
                                return Err(error);
                            }
                            Err(_) => {
                                *input =
                                    TableInput::Sampled(unavailable("sliced table merge failed"));
                                if let Some(family) =
                                    collector_certificates::slicing::family_of(table)
                                {
                                    unpublished |= 1 << family;
                                }
                                retry = true;
                                continue;
                            }
                        }
                    } else {
                        *input = TableInput::Sampled(unavailable(
                            "sliced table has no earlier complete rows on this branch; full refresh requested",
                        ));
                        retry = true;
                        continue;
                    };
                    if !replay_data::sliced::is_keyed(table) {
                        let owners = match (&merged, fresh_owners) {
                            (_, Some(owners)) => owners,
                            (Merged::Rows(rows), None) => replay_data::sliced::try_owners(rows)?,
                            (Merged::Update(_, update), None) => {
                                replay_data::sliced::try_owners(update.rows())?
                            }
                        };
                        self.sliced_reads.merge(table, &owners, selection, hour)?;
                    }
                    match merged {
                        Merged::Rows(merged) => {
                            let merged = Arc::new(merged);
                            self.sliced_cache.insert(table, Arc::clone(&merged));
                            *input = TableInput::SharedComplete(merged);
                        }
                        Merged::Update(token, update) => {
                            let update = Arc::new(update);
                            engine_allocation::reserve(&mut self.pending_slices, 1)?;
                            self.pending_slices.push((table, Arc::clone(&update)));
                            *input = TableInput::SliceUpdate { token, update };
                        }
                    }
                }
                TableInput::Sampled(TableView::Truncated { rows, missing }) => {
                    let missing = *missing;
                    let fresh = std::mem::replace(rows, TableRows::empty(table));
                    let returned = replay_data::sliced::try_owners(&fresh)?;
                    let replaced =
                        |owner: u32| captured(owner) && returned.binary_search(&owner).is_ok();
                    if !replay_data::sliced::is_keyed(table) {
                        let previous = &self.sliced_reads.0[table.index()];
                        let capacity = previous
                            .len()
                            .checked_add(returned.len())
                            .ok_or_else(engine_allocation::oom)?;
                        let mut reads = engine_allocation::vec(capacity)?;
                        let mut old = previous.iter().peekable();
                        for &owner in returned.iter().filter(|&&owner| captured(owner)) {
                            while old.peek().is_some_and(|entry| entry.0 < owner) {
                                reads.push(*old.next().unwrap());
                            }
                            if old.peek().is_some_and(|entry| entry.0 == owner) {
                                old.next();
                            }
                            reads.push((owner, hour));
                        }
                        reads.extend(old.copied());
                        frame_reads[table.index()] = Some(reads);
                    }
                    if self.sliced_cache.get(&table).is_none()
                        && self.owner_sliced(table)
                        && self.sliced_owners[table.index()].is_some()
                        && let Some(native_previous) =
                            self.columnar.materialize_complete(table, source.branch)?
                    {
                        self.sliced_cache.insert(table, Arc::new(native_previous));
                        retry = true;
                    }
                    if let Some(previous) = self.sliced_cache.get(&table) {
                        *input = TableInput::Sampled(
                            match replay_data::sliced::merge_slice(previous, fresh, replaced, live)
                            {
                                Ok(rows) => TableView::Truncated { rows, missing },
                                Err(error) if error.kind() == io::ErrorKind::OutOfMemory => {
                                    return Err(error);
                                }
                                Err(_) => {
                                    if let Some(family) =
                                        collector_certificates::slicing::family_of(table)
                                    {
                                        unpublished |= 1 << family;
                                    }
                                    unavailable("sliced table merge failed")
                                }
                            },
                        );
                    } else {
                        *input = TableInput::Sampled(unavailable(
                            "sliced table has no earlier complete rows on this branch; full refresh requested",
                        ));
                        retry = true;
                    }
                }
                _ => {}
            }
        }
        if unpublished != 0 {
            self.sliced_reads.unsync();
            for table in TableId::ALL {
                if collector_certificates::slicing::family_of(table)
                    .is_some_and(|family| unpublished & (1 << family) != 0)
                {
                    self.sliced_cache.remove(&table);
                    self.sliced_owners[table.index()] = None;
                    self.projection_scratch.forget(table);
                    self.pending_slices.retain(|(pending, _)| *pending != table);
                    let previous = std::mem::take(&mut self.sliced_reads.0[table.index()]);
                    if frame_reads[table.index()].is_none() {
                        frame_reads[table.index()] = Some(previous);
                    }
                }
            }
            retry = true;
        }
        source.tables[TableId::SliceReads.index()] =
            self.sliced_reads
                .input(&frame_reads, &self.encoder, source.branch, hour, force)?;
        Ok((retry, unpublished))
    }

    fn release_slices(&mut self) -> [bool; TABLE_COUNT] {
        let mut released = [false; TABLE_COUNT];
        for (table, _) in self.pending_slices.drain(..) {
            self.sliced_cache.remove(&table);
            released[table.index()] = true;
        }
        if self.pending_lexical {
            self.staggered_cache.remove(&TableId::LexicalTokens);
        }
        released
    }

    fn adopt_slices(&mut self, released: [bool; TABLE_COUNT]) {
        for table in TableId::ALL
            .into_iter()
            .filter(|table| released[table.index()])
        {
            if let Some(rows) = self.encoder.shared_baseline(table) {
                self.sliced_cache.insert(table, Arc::clone(rows));
            }
        }
        if self.pending_lexical {
            self.pending_lexical = false;
            if let Some(rows) = self.encoder.shared_baseline(TableId::LexicalTokens) {
                self.staggered_cache
                    .insert(TableId::LexicalTokens, CachedTable::Complete(Arc::clone(rows)));
            }
        }
    }

    fn settle_failed_slices(&mut self) {
        for (table, update) in std::mem::take(&mut self.pending_slices) {
            let Some(previous) = self.sliced_cache.get(&table) else {
                continue;
            };
            match update.merged(previous) {
                Ok(merged) => {
                    self.sliced_cache.insert(table, Arc::new(merged));
                }
                Err(_) => {
                    self.sliced_cache.remove(&table);
                }
            }
        }
    }

    fn assemble_line_output(&mut self, source: &mut FrameInput, captured: &Captured) {
        self.line_output.assemble(
            source.branch,
            source.hour,
            captured.extended.line_output(),
            &mut source.tables,
        );
    }

    fn assemble_construction_ic(&mut self, source: &mut FrameInput, captured: &Captured) {
        self.construction_ic.assemble(
            source.branch,
            source.hour,
            captured.extended.construction_ic(),
            &mut source.tables,
        );
    }

    fn try_apply_staggered_inputs(
        &mut self,
        source: &mut FrameInput,
        intel_sample: Option<Result<replay_data::rows::ReservedCountryIntelSample, &'static str>>,
    ) -> io::Result<[bool; TABLE_COUNT]> {
        if self.staggered_branch != Some(source.branch) {
            self.staggered_cache.clear();
            self.staggered_complete.fill(false);
            self.country_intel_sample = None;
            self.country_intel_hour = None;
            self.staggered_branch = Some(source.branch);
        }
        let mut skipped = [false; TABLE_COUNT];
        for table in replay_data::rows::TableId::ALL {
            let index = table.index();
            let may_carry = replay_data::cadence::is_staggered(table);
            let conversion_cache = table == TableId::LexicalTokens
                || collector_characters::extended::characters::SHADOW_TABLES.contains(&table);
            if !may_carry && !conversion_cache {
                continue;
            }
            let input = &mut source.tables[index];
            let is_skip = matches!(
                &*input,
                TableInput::Sampled(TableView::Unavailable { reason })
                if reason == replay_data::cadence::SKIPPED_REASON
            );
            let cache_staggered = !self.columnar.is_live() || spooled(table) || conversion_cache;
            if is_skip {
                skipped[index] = true;
                if !may_carry {
                    *input = TableInput::Sampled(unavailable("hourly table was not acquired"));
                    self.staggered_cache.insert(
                        table,
                        CachedTable::Unavailable {
                            reason: engine_allocation::string("hourly table was not acquired")?,
                        },
                    );
                    continue;
                }
                let restarting = !self.spool.is_open();
                if !cache_staggered {
                    if let Some(cached) = self.staggered_cache.get(&table) {
                        *input = cached.input()?;
                    } else if !self.staggered_complete[index]
                        || !self
                            .columnar
                            .has_complete(table, source.branch, source.hour)
                    {
                        *input = TableInput::Sampled(TableView::Unavailable {
                            reason: engine_allocation::string(
                                "staggered cache empty on new branch; full refresh required",
                            )?,
                        });
                    }
                    continue;
                }
                let cached = self.staggered_cache.get(&table);
                if self
                    .encoder
                    .can_carry(table, source.branch, source.hour, restarting)
                {
                } else if let Some(cached @ CachedTable::Complete(_)) = cached {
                    *input = cached.input()?;
                } else if let Some(rows) =
                    self.encoder
                        .keyframe_carry(table, source.branch, source.hour, restarting)
                {
                    let rows = Arc::new(rows.try_clone()?);
                    self.staggered_cache
                        .insert(table, CachedTable::Complete(Arc::clone(&rows)));
                    *input = TableInput::SharedComplete(rows);
                } else if let Some(cached) = cached {
                    *input = cached.input()?;
                } else {
                    *input = TableInput::Sampled(TableView::Unavailable {
                        reason: engine_allocation::string(
                            "staggered cache empty on new branch; full refresh required",
                        )?,
                    });
                }
            } else {
                if !cache_staggered {
                    let compared_complete = matches!(
                        input,
                        TableInput::ComparedEqual(_)
                            | TableInput::ComparedChanges { .. }
                            | TableInput::SliceUpdate { .. }
                    ) && self.staggered_complete[index]
                        && self
                            .columnar
                            .has_complete(table, source.branch, source.hour);
                    let complete = matches!(
                        input,
                        TableInput::Sampled(TableView::Complete(_))
                            | TableInput::SharedComplete(_)
                    ) || compared_complete;
                    if table == TableId::CountryIntel {
                        self.country_intel_hour = complete.then_some(source.hour);
                        self.country_intel_sample = if complete {
                            intel_sample
                                .and_then(Result::ok)
                                .filter(|sample| sample.sample_hour == source.hour)
                        } else {
                            None
                        };
                    }
                    match input {
                        TableInput::Sampled(TableView::Complete(_))
                        | TableInput::SharedComplete(_) => {
                            self.staggered_complete[index] = true;
                            self.staggered_cache.remove(&table);
                        }
                        TableInput::ComparedEqual(_)
                        | TableInput::ComparedChanges { .. }
                        | TableInput::SliceUpdate { .. }
                            if compared_complete =>
                        {
                            self.staggered_complete[index] = true;
                            self.staggered_cache.remove(&table);
                        }
                        TableInput::Sampled(TableView::Truncated { rows, missing }) => {
                            self.staggered_complete[index] = false;
                            self.staggered_cache.insert(
                                table,
                                CachedTable::Truncated {
                                    rows: rows.try_clone()?,
                                    missing: *missing,
                                },
                            );
                        }
                        TableInput::Sampled(TableView::Unavailable { reason }) => {
                            self.staggered_complete[index] = false;
                            self.staggered_cache.insert(
                                table,
                                CachedTable::Unavailable {
                                    reason: engine_allocation::string(reason)?,
                                },
                            );
                        }
                        TableInput::Sampled(TableView::NotRecorded { .. }) => {
                            self.staggered_complete[index] = false;
                            self.staggered_cache.remove(&table);
                        }
                        TableInput::ComparedEqual(_)
                        | TableInput::ComparedChanges { .. }
                        | TableInput::SliceUpdate { .. }
                        | TableInput::UniformOptionalI32 { .. } => {
                            self.staggered_complete[index] = false;
                            self.staggered_cache.insert(
                                table,
                                CachedTable::Unavailable {
                                    reason: engine_allocation::string(
                                        "a native comparison cannot supply a shared recovery snapshot",
                                    )?,
                                },
                            );
                        }
                    }
                    continue;
                }
                let cached = match input {
                    TableInput::Sampled(TableView::Complete(rows)) => {
                        let rows = Arc::new(std::mem::replace(rows, TableRows::empty(table)));
                        *input = TableInput::SharedComplete(Arc::clone(&rows));
                        CachedTable::Complete(rows)
                    }
                    TableInput::SharedComplete(rows) => CachedTable::Complete(Arc::clone(rows)),
                    TableInput::Sampled(TableView::Truncated { rows, missing }) => {
                        CachedTable::Truncated {
                            rows: rows.try_clone()?,
                            missing: *missing,
                        }
                    }
                    TableInput::Sampled(TableView::Unavailable { reason }) => {
                        CachedTable::Unavailable {
                            reason: engine_allocation::string(reason)?,
                        }
                    }
                    TableInput::Sampled(TableView::NotRecorded { .. }) => continue,
                    TableInput::SliceUpdate { .. } if table == TableId::LexicalTokens => {
                        self.pending_lexical = true;
                        continue;
                    }
                    TableInput::ComparedEqual(_)
                    | TableInput::ComparedChanges { .. }
                    | TableInput::SliceUpdate { .. }
                    | TableInput::UniformOptionalI32 { .. } => CachedTable::Unavailable {
                        reason: engine_allocation::string(
                            "a native comparison cannot supply a shared recovery snapshot",
                        )?,
                    },
                };
                if table == TableId::CountryIntel {
                    self.country_intel_hour =
                        matches!(&cached, CachedTable::Complete(_)).then_some(source.hour);
                    self.country_intel_sample = if matches!(&cached, CachedTable::Complete(_)) {
                        intel_sample
                            .and_then(Result::ok)
                            .filter(|sample| sample.sample_hour == source.hour)
                    } else {
                        None
                    };
                }
                self.staggered_cache.insert(table, cached);
            }
        }
        mark_reads(source, &skipped);
        Ok(skipped)
    }

    fn assemble_reserved_intel_sample(&self, source: &mut FrameInput) {
        let TableInput::Sampled(TableView::Complete(TableRows::ReservedCountryNaming(rows))) =
            &mut source.tables[TableId::ReservedCountryNaming.index()]
        else {
            return;
        };
        if let [row] = rows.as_mut_slice() {
            row.country_intel_sample =
                replay_data::rows::Recorded::Value(self.country_intel_sample);
        }
    }

    fn lost(&mut self, loss: &LostObservation, suppress_origin: bool) -> io::Result<()> {
        if loss.first_hour > loss.last_hour
            || i64::from(loss.last_hour) - i64::from(loss.first_hour) + 1
                != i64::try_from(loss.count).unwrap_or(-1)
        {
            return Err(invalid(
                "queue loss witness has inconsistent hours and count",
            ));
        }
        let origin = if suppress_origin || self.tracker.current_branch().is_none() {
            None
        } else {
            loss.loaded_hour
        };
        collector_memory::terminal::set_context(collector_memory::terminal::Context {
            campaign_id: loss.campaign_id.as_bytes().try_into().ok(),
            branch: None,
            load_signal: loss.load_signal,
            failed_hour: Some(loss.first_hour),
        });
        let branch = self.observe(origin, loss.first_hour, loss.load_signal)?;
        collector_memory::terminal::set_context(collector_memory::terminal::Context {
            campaign_id: loss.campaign_id.as_bytes().try_into().ok(),
            branch: Some(branch),
            load_signal: loss.load_signal,
            failed_hour: Some(loss.first_hour),
        });
        if loss.first_hour != loss.last_hour {
            self.gap(
                branch,
                loss.first_hour,
                loss.last_hour - 1,
                engine_allocation::string("collector queue overflow")?,
            )?;
            collector_memory::terminal::set_context(collector_memory::terminal::Context {
                campaign_id: loss.campaign_id.as_bytes().try_into().ok(),
                branch: None,
                load_signal: loss.load_signal,
                failed_hour: Some(loss.last_hour),
            });
            self.observe(None, loss.last_hour, loss.load_signal)?;
            collector_memory::terminal::set_context(collector_memory::terminal::Context {
                campaign_id: loss.campaign_id.as_bytes().try_into().ok(),
                branch: Some(branch),
                load_signal: loss.load_signal,
                failed_hour: Some(loss.last_hour),
            });
            self.gap(
                branch,
                loss.last_hour,
                loss.last_hour,
                engine_allocation::string("collector queue overflow")?,
            )?;
        } else {
            self.gap(
                branch,
                loss.first_hour,
                loss.last_hour,
                engine_allocation::string("collector queue overflow")?,
            )?;
        }
        Ok(())
    }

    fn context(&self, restarting: bool, extra: usize) -> io::Result<Vec<Record>> {
        let count = self
            .pending
            .iter()
            .try_fold(usize::from(restarting) + extra, |count, pending| {
                count
                    .checked_add(1)?
                    .checked_add(pending.gaps.len())?
                    .checked_add(usize::from(pending.event_loss.is_some()))
            })
            .ok_or_else(engine_allocation::oom)?;
        let mut records = engine_allocation::vec(count)?;
        let mut active = self.disk_branch;
        if restarting {
            records.push(Record::SessionStart(self.session.try_clone()?));
            active = None;
        }
        for pending in &self.pending {
            if active != Some(pending.start.id) {
                records.push(Record::BranchStart(pending.start.clone()));
                active = Some(pending.start.id);
            }
            for gap in &pending.gaps {
                records.push(Record::Gap(gap.try_clone()?));
            }
            if let Some((after_hour, hour)) = pending.event_loss {
                records.push(Record::Control(ControlRecord::EventLoss {
                    session: self.session.id,
                    branch: pending.start.id,
                    after_hour,
                    hour,
                }));
            }
        }
        Ok(records)
    }

    fn write_with(
        &mut self,
        mut source: FrameInput,
        witness: (i64, Option<i64>),
        unknown: u64,
        work: &mut WorkSample,
        helpers: Option<collector_workers::spool_helper::Helpers<'_>>,
        before_publication: impl FnOnce(),
    ) -> io::Result<()> {
        source.scope_to(self.session.capture_mode);
        let _details = replay_data::codec::error_details_scope();
        let (branch, hour) = (source.branch, source.hour);
        work.line_output_receipt = self
            .line_output
            .receipt(&source.tables[TableId::ProductionLineOutput.index()]);
        work.construction_ic_receipt = self
            .construction_ic
            .receipt(&source.tables[TableId::ConstructionLineOutput.index()]);
        let result = self.write_inner(source, witness, unknown, work, helpers, before_publication);
        if result.is_ok() && !self.spool.is_queued() {
            self.line_output.written(work.line_output_receipt);
            self.construction_ic.written(work.construction_ic_receipt);
        }
        if let Err(error) = &result {
            self.sliced_reads.unsync();
            let _span =
            // SAFETY: This worker records phases on the counters assigned to its spool role.
            unsafe { collector_workers::spool_phases::SPOOL
                .span(collector_workers::spool_phases::Phase::Write) };
            let _ = self.spool.finish_segment();
            self.disk_branch = None;
            self.staggered_complete.fill(false);
            self.sliced_owners.fill(None);
            if !self.spool.is_queued()
                && error.kind() != io::ErrorKind::OutOfMemory
                && !collector_memory::terminal::failed()
            {
                self.encoder = FrameEncoder::new();
                self.columnar.interrupt();
                self.settle_failed_slices();
                self.gap(
                    branch,
                    hour,
                    hour,
                    engine_allocation::string("spool write failed")?,
                )?;
            }
        }
        result
    }

    fn write_inner(
        &mut self,
        source: FrameInput,
        witness: (i64, Option<i64>),
        unknown: u64,
        work: &mut WorkSample,
        helpers: Option<collector_workers::spool_helper::Helpers<'_>>,
        before_publication: impl FnOnce(),
    ) -> io::Result<()> {
        let (qpc, signal) = witness;
        let (branch, hour) = (source.branch, source.hour);
        let restarting = !self.spool.is_open();
        if restarting && !self.encoder.is_fresh() {
            self.encoder = FrameEncoder::new();
            self.encoder_quiet.fill(0);
            self.encoder_thaws.fill(0);
            self.sliced_reads.unsync();
        } else if !restarting {
            let keyframe = self.encoder.will_keyframe(branch, hour, false);
            let periodic_keyframe = keyframe
                && self.columnar.is_live()
                && self
                    .encoder
                    .last_committed()
                    .is_some_and(|(last_branch, last_hour)| {
                        last_branch == branch && hour > last_hour
                    });
            if keyframe && !periodic_keyframe {
                let lexical_was_cold = self.encoder.is_cold(TableId::LexicalTokens);
                self.encoder.thaw_all()?;
                if lexical_was_cold
                    && self.staggered_branch == Some(branch)
                    && let Some(rows) = self.encoder.shared_baseline(TableId::LexicalTokens)
                {
                    self.staggered_cache.insert(
                        TableId::LexicalTokens,
                        CachedTable::Complete(Arc::clone(rows)),
                    );
                }
                self.encoder_quiet.fill(0);
            } else {
                for table in TableId::ALL {
                    let keyframe_spooled = periodic_keyframe && spooled(table);
                    if self.encoder.is_cold(table)
                        && (keyframe_spooled
                            || !matches!(
                                &source.tables[table.index()],
                                TableInput::ComparedEqual(_)
                                    | TableInput::Sampled(TableView::Unavailable { .. })
                            ))
                    {
                        self.encoder.thaw_table(table)?;
                        if table == TableId::LexicalTokens
                            && self.staggered_branch == Some(branch)
                            && let Some(rows) = self.encoder.shared_baseline(TableId::LexicalTokens)
                        {
                            self.staggered_cache.insert(
                                TableId::LexicalTokens,
                                CachedTable::Complete(Arc::clone(rows)),
                            );
                        }
                        self.encoder_quiet[table.index()] = 0;
                        if !keyframe_spooled && !replay_data::cadence::is_staggered(table) {
                            self.encoder_thaws[table.index()] =
                                self.encoder_thaws[table.index()].saturating_add(1);
                        }
                    }
                }
            }
        }
        let span =
        // SAFETY: This worker records phases on the counters assigned to its spool role.
        unsafe { collector_workers::spool_phases::SPOOL
            .span(collector_workers::spool_phases::Phase::Encode) };
        let frame = {
            let _phase =
                collector_memory::terminal::enter(collector_memory::terminal::Phase::Encode);
            let mut segments = match helpers {
                Some(helpers) => crate::spool_segments::encode_keeping(
                    &self.encoder,
                    &source,
                    (branch, hour, restarting),
                    spooled,
                    helpers,
                ),
                None => std::array::from_fn(|_| None),
            };
            self.encoder.prepare_rounded_contained_keeping(
                source,
                restarting,
                &mut segments,
                spooled,
                |table, error| {
                    let reason = validation_refusal(
                        &mut self
                            .validation_refusals
                            .0
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner),
                        &self.directory,
                        table,
                        hour,
                        error,
                    )?;
                    self.staggered_cache.remove(&table);
                    self.staggered_complete[table.index()] = false;
                    self.sliced_cache.remove(&table);
                    self.sliced_owners[table.index()] = None;
                    self.projection_scratch.forget(table);
                    self.intel_shadow.forget(table);
                    self.pending_slices.retain(|(id, _)| *id != table);
                    match table {
                        TableId::ProductionLineOutput => {
                            work.line_output_receipt = Default::default()
                        }
                        TableId::ConstructionLineOutput => {
                            work.construction_ic_receipt = Default::default()
                        }
                        _ => {}
                    }
                    if table == TableId::SliceReads {
                        self.sliced_reads.unsync();
                    }
                    work.validation_refused = true;
                    if let Some(family) = collector_certificates::slicing::family_of(table) {
                        work.validation_families |= 1 << family;
                    }
                    Ok(reason)
                })
        };
        let mut prepared = frame?;
        let span = span.switch(collector_workers::spool_phases::Phase::Columnar);
        let lanes = crate::columnar::Lanes::new(helpers);
        let row = replay_journal::native_frame::RowFrame {
            baselines: Some(&self.encoder),
            keyframe: prepared.frame().keyframe(),
            changed: prepared.changed_rows(),
        };
        let columnar = self.columnar.prepare(prepared.input(), row, &lanes)?;
        let mut span = span.switch(collector_workers::spool_phases::Phase::Write);
        let encoded = prepared.take_frame_keeping(spooled)?;
        let rotate = restarting || encoded.keyframe();
        let mut context = self.context(rotate, 2)?;
        if unknown != 0 {
            context.push(Record::Control(ControlRecord::GapSummary {
                session: self.session.id,
                dropped_frames: unknown,
                reason: engine_allocation::string(
                    "collector lost clock metadata; campaign and hour range are unknown",
                )?,
            }));
        }
        context.push(Record::Control(ControlRecord::ClockWitness {
            session: self.session.id,
            qpc: u64::try_from(qpc).map_err(|_| invalid("negative callback QPC"))?,
            hour,
            load_signal: signal,
        }));
        self.columnar.stage(&context);
        let queued = self.spool.is_queued();
        before_publication();
        if collector_memory::terminal::failed() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        if queued {
            self.commit_baseline(prepared)?;
            if let Some(hour) = columnar {
                span = span.switch(collector_workers::spool_phases::Phase::Columnar);
                self.columnar.commit(hour, true, &lanes)?;
                span = span.switch(collector_workers::spool_phases::Phase::Write);
            }
            set_viewed(&mut work.viewed, viewed_flag(&self.encoder))?;
            work.staged = Some(crate::spool_writer::Output::<B, S>::stage_frame(
                context, encoded, rotate,
            )?);
            self.columnar.queued(branch, hour);
        } else {
            if let Some(hour) = columnar {
                span = span.switch(collector_workers::spool_phases::Phase::Columnar);
                self.columnar.commit(hour, true, &lanes)?;
                span = span.switch(collector_workers::spool_phases::Phase::Write);
            }
            let staged = crate::spool_writer::Output::<B, S>::stage_frame(context, encoded, rotate)?;
            self.spool.write_frame(staged, 0)?;
            self.columnar.written();
            if collector_memory::terminal::failed() {
                return Err(io::ErrorKind::OutOfMemory.into());
            }
            self.commit_baseline(prepared)?;
            self.columnar.complete(branch, hour);
            self.tracker.record_hour(branch, hour)?;
            collector_memory::terminal::committed_hour();
        }
        let _span = span.switch(collector_workers::spool_phases::Phase::Commit);
        self.sliced_reads.commit_pending(branch, hour);
        self.disk_branch = Some(branch);
        self.last_written = Some(hour);
        self.submitted_context = std::mem::take(&mut self.pending);
        if !queued {
            collector_memory::terminal::attempted_hour(None);
        }
        Ok(())
    }

    fn commit_baseline(&mut self, prepared: replay_frame::frame::PreparedFrame) -> io::Result<()> {
        const COLD_ELIGIBLE: [TableId; 9] = [
            TableId::LexicalTokens,
            TableId::Provinces,
            TableId::VariantDefinitions,
            TableId::VariantStats,
            TableId::VariantUpgrades,
            TableId::VariantModules,
            TableId::AirBaseRegistrations,
            TableId::IntelSources,
            TableId::DynamicModifiers,
        ];
        let unchanged = *prepared.unchanged_tables();
        engine_allocation::reserve(&mut self.retired, 1)?;
        let released = self.release_slices();
        let live_columnar = self.columnar.is_live();
        let retired = self
            .encoder
            .commit_retiring_mode(prepared, |table| baseline_retention(table, live_columnar))?;
        self.adopt_slices(released);
        const ENCODER_FREEZE_FROZEN: u16 = u16::MAX - 1;
        const ENCODER_FREEZE_REJECTED: u16 = u16::MAX;
        if live_columnar {
            let mut frozen = 0usize;
            for table in COLD_ELIGIBLE {
                let idx = table.index();
                if unchanged[idx] {
                    if self.encoder_quiet[idx] < ENCODER_FREEZE_FROZEN {
                        self.encoder_quiet[idx] = self.encoder_quiet[idx]
                            .saturating_add(1)
                            .min(ENCODER_FREEZE_FROZEN - 1);
                        let thaws = self.encoder_thaws[idx];
                        let freeze_after = if thaws == 0 {
                            6u16
                        } else {
                            12u16
                        };
                        let budget = 3usize;
                        if self.encoder_quiet[idx] >= freeze_after
                            && frozen < budget
                            && !self.encoder.is_cold(table)
                        {
                            let had_cached = self.staggered_cache.remove(&table).is_some();
                            self.columnar.clear_shared(table);
                            if self.encoder.freeze_cold(table)? {
                                self.encoder_quiet[idx] = ENCODER_FREEZE_FROZEN;
                                frozen += 1;
                            } else {
                                self.encoder_quiet[idx] = ENCODER_FREEZE_REJECTED;
                                if had_cached
                                    && let Some(rows) = self.encoder.shared_baseline(table)
                                {
                                    self.staggered_cache.insert(
                                        table,
                                        CachedTable::Complete(Arc::clone(rows)),
                                    );
                                }
                            }
                        }
                    }
                } else {
                    self.encoder_quiet[idx] = 0;
                }
            }
        }
        if !retired.is_empty() {
            self.retired.push(retired);
        }
        Ok(())
    }

    fn detach(&mut self, unknown: u64) -> io::Result<()> {
        if !self.spool.is_open() {
            if self.pending.is_empty() && unknown == 0 {
                return Ok(());
            }
            if self
                .pending
                .last()
                .is_some_and(|pending| !pending.gaps.is_empty())
            {
                let mut context = self.context(true, usize::from(unknown != 0))?;
                if unknown != 0 {
                    context.push(Record::Control(ControlRecord::GapSummary {
                        session: self.session.id,
                        dropped_frames: unknown,
                        reason: engine_allocation::string(
                            "collector lost clock metadata; campaign and hour range are unknown",
                        )?,
                    }));
                }
                self.columnar.note(&context);
                self.spool.start_context(context)?;
                self.spool.finish_stopped_segment()?;
                self.pending.clear();
                return Ok(());
            }
            return Err(invalid(
                "spool unavailable at detach; pending context needs another observed keyframe",
            ));
        }
        let context = self.context(false, 0)?;
        self.columnar.note(&context);
        self.spool.append_context(context)?;
        if unknown != 0 {
            let summary = Record::Control(ControlRecord::GapSummary {
                session: self.session.id,
                dropped_frames: unknown,
                reason: engine_allocation::string(
                    "collector lost clock metadata; campaign and hour range are unknown",
                )?,
            });
            self.columnar.note(std::slice::from_ref(&summary));
            self.spool.append(summary)?;
        }
        let detach = Record::Control(ControlRecord::Detach {
            session: self.session.id,
            last_hour: self.last_written,
        });
        self.columnar.note(std::slice::from_ref(&detach));
        self.spool.append(detach)?;
        self.spool.finish_stopped_segment()?;
        self.pending.clear();
        Ok(())
    }

    fn close_storage_bytes(&self) -> usize {
        if self.spool.is_queued()
            && (self.spool.is_open()
                || self
                    .pending
                    .last()
                    .is_some_and(|pending| !pending.gaps.is_empty()))
        {
            pending_storage(&self.pending, self.pending.capacity())
        } else {
            0
        }
    }

    fn queue_close(
        &mut self,
        storage: Option<crate::spool_writer::ReceiptStorage>,
    ) -> io::Result<crate::spool_writer::CloseReceipt> {
        let context_submitted = self.spool.is_open()
            || self
                .pending
                .last()
                .is_some_and(|pending| !pending.gaps.is_empty());
        if context_submitted && !self.pending.is_empty() && self.spool.is_queued() {
            engine_allocation::reserve(&mut self.closing, 1)?;
        }
        if self.spool.is_open() {
            let context = self.context(false, 0)?;
            self.columnar.note(&context);
            self.spool.append_context(context)?;
        } else if self
            .pending
            .last()
            .is_some_and(|pending| !pending.gaps.is_empty())
        {
            let context = self.context(true, 0)?;
            self.columnar.note(&context);
            self.spool.start_context(context)?;
        }
        let receipt = self.spool.close_segment()?;
        if context_submitted && !self.pending.is_empty() {
            if self.spool.is_queued() {
                let pending = std::mem::take(&mut self.pending);
                self.closing.push((receipt.clone(), pending, storage));
            } else {
                self.pending.clear();
            }
        }
        Ok(receipt)
    }

    fn set_aside(
        &mut self,
        storage: Option<crate::spool_writer::ReceiptStorage>,
    ) -> io::Result<()> {
        if !self.spool.is_open()
            && self
                .pending
                .last()
                .is_none_or(|pending| pending.gaps.is_empty())
        {
            return Ok(());
        }
        self.queue_close(storage).map(|_| ())
    }

    fn restore_context(&mut self, context: Vec<PendingBranch>) -> io::Result<()> {
        for pending in context {
            let restored = self.pending_branch(pending.start.id)?;
            engine_allocation::reserve(&mut restored.gaps, pending.gaps.len())?;
            restored.gaps.splice(..0, pending.gaps);
            restored.event_loss = restored.event_loss.or(pending.event_loss);
        }
        Ok(())
    }

    fn lose_hour(&mut self, branch: BranchId, hour: i32) -> io::Result<()> {
        self.tracker.lose_hour(branch, hour)?;
        for pending in &mut self.pending {
            pending.start = self
                .tracker
                .branch_start(pending.start.id)
                .expect("pending branch exists")
                .clone();
        }
        Ok(())
    }

    fn daily_retry_stalled(&self, branch: BranchId, table: TableId, input: &TableInput) -> bool {
        let Some((prev_branch, prev_table, prev_len)) = self.last_daily_retry else {
            return false;
        };
        if prev_branch != branch || prev_table != table {
            return false;
        }
        matches!(
            input,
            TableInput::Sampled(TableView::Truncated { rows, .. }) if rows.len() <= prev_len
        )
    }
}

pub(crate) const RETRY_SLICED: u16 = u16::MAX;
pub(crate) const RETRY_VALIDATION: u16 = u16::MAX - 1;

fn retry_table_with(
    tables: &[TableInput; TABLE_COUNT],
    suppress: impl Fn(TableId, &TableInput) -> bool,
) -> Option<TableId> {
    TableId::ALL.into_iter().find(|&table| {
        let input = &tables[table.index()];
        if suppress(table, input) {
            return false;
        }
        match replay_data::cadence::cadence(table) {
            replay_data::cadence::Cadence::Static => !matches!(
                input,
                TableInput::Sampled(TableView::Complete(_))
                    | TableInput::SharedComplete(_)
                    | TableInput::SliceUpdate { .. }
            ) && !matches!(input, TableInput::Sampled(TableView::Unavailable { reason }) if reason == replay_data::cadence::SKIPPED_REASON),
            replay_data::cadence::Cadence::Daily(_) => {
                matches!(input, TableInput::Sampled(TableView::Truncated { .. }))
            }
            replay_data::cadence::Cadence::Hourly | replay_data::cadence::Cadence::Sliced => false,
        }
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
struct ViewedFlag {
    tag: String,
    cosmetic: String,
    original: Option<String>,
    group: String,
}

impl ViewedFlag {
    fn same(&self, operands: &replay_data::country_flags::FlagOperands<'_>) -> bool {
        self.tag == operands.tag
            && self.cosmetic == operands.cosmetic
            && self.original.as_deref() == operands.original
            && self.group == operands.group
    }

    fn copy(operands: &replay_data::country_flags::FlagOperands<'_>) -> io::Result<Self> {
        Ok(Self {
            tag: engine_allocation::string(operands.tag)?,
            cosmetic: engine_allocation::string(operands.cosmetic)?,
            original: operands
                .original
                .map(engine_allocation::string)
                .transpose()?,
            group: engine_allocation::string(operands.group)?,
        })
    }
}

fn viewed_flag(encoder: &FrameEncoder) -> Option<replay_data::country_flags::FlagOperands<'_>> {
    replay_data::country_flags::viewed_country(
        encoder.committed::<tables::LocalPlayer>()?.1,
        encoder.committed::<tables::CountryLinks>()?.1,
        encoder.committed::<tables::Countries>()?.1,
        encoder.committed::<tables::CountryAppearance>()?.1,
        encoder.committed::<tables::Politics>()?.1,
        encoder.committed::<tables::PoliticalParties>()?.1,
    )
    .ok()
}

fn set_viewed(
    slot: &mut Option<ViewedFlag>,
    operands: Option<replay_data::country_flags::FlagOperands<'_>>,
) -> io::Result<()> {
    match operands {
        None => *slot = None,
        Some(operands) if slot.as_ref().is_some_and(|current| current.same(&operands)) => {}
        Some(operands) => *slot = Some(ViewedFlag::copy(&operands)?),
    }
    Ok(())
}

struct Statistics {
    validation_refusals: ValidationRefusals,
    hours: u64,
    campaign: Option<String>,
    last_hour: Option<i32>,
    player: Option<ViewedFlag>,
    total_ns: u64,
    callback: Distribution,
    callback_tail: crate::slow_hours::Recorder,
    conversion: collector_capture::pack_conversion::Conversion,
    dropped_frames: u64,
    truncated_tables: usize,
    pool_bytes: u64,
    previous: Option<(String, BranchId, i32, i64)>,
    interval_hours: u64,
    interval_qpc: u64,
    errors: u64,
    last_error: Option<Cow<'static, str>>,
    input_demand_errors: u64,
    input_demand_last_error: Option<&'static str>,
}

impl Default for Statistics {
    fn default() -> Self {
        Self {
            validation_refusals: ValidationRefusals::default(),
            hours: 0,
            campaign: None,
            last_hour: None,
            player: None,
            total_ns: 0,
            callback: Distribution::default(),
            callback_tail: crate::slow_hours::Recorder::default(),
            conversion: collector_capture::pack_conversion::Conversion::default(),
            dropped_frames: 0,
            truncated_tables: 0,
            pool_bytes: 0,
            previous: None,
            interval_hours: 0,
            interval_qpc: 0,
            errors: 0,
            last_error: None,
            input_demand_errors: 0,
            input_demand_last_error: None,
        }
    }
}

#[must_use = "prepared observations must be written before processing another hour"]
pub struct PreparedFrame {
    writer_epoch: u64,
    source: FrameInput,
    id: String,
    clock: Clock,
    qpc: i64,
    unknown: u64,
    retry_full: bool,
    unpublished_families: u32,
    work: WorkSample,
    sampled: CapturedStatistics,
    operation_publication:
        Option<collector_operation_outcomes::extended::operation_outcomes::Publication>,
    map_event_publication: Option<collector_capture::extended::map_events::Publication>,
    event_feed_publication: Option<collector_observers::event_feed_history::PublicationReceipt>,
}

impl PreparedFrame {
    pub(crate) fn needs_retry(&self) -> bool {
        self.retry_full
    }

    pub fn allows_early_recycle(&self) -> bool {
        !self.needs_retry()
    }
}

struct CapturedStatistics {
    total_ns: u64,
    hour: Option<i32>,
    seq: u64,
    phases: collector_capture::sampling::HourPhases,
    tables: Option<[(TableId, u64); 4]>,
    pool_bytes: u64,
    dropped_frames: u64,
    truncated_tables: usize,
}

impl CapturedStatistics {
    fn capture(captured: &Captured) -> io::Result<Self> {
        let extended_outcomes = captured.extended.outcomes();
        let truncated_tables = [
            captured.countries_result,
            captured.links_result,
            captured.provinces_result,
            captured.provinces.conflict_walk.outcome,
            captured.states_result,
            captured.divisions_result,
            captured.wars_result,
            captured.factions_result,
            captured.faction_members_result,
        ]
        .into_iter()
        .chain(captured.map.outcomes())
        .chain(collector_capture::extended::PACK_TABLES.map(|table| {
            if table == TableId::StateResistance {
                captured.state_inputs.occupation.outcome()
            } else {
                extended_outcomes[table.index()]
            }
        }))
        .filter(|outcome| matches!(outcome, Outcome::Truncated { .. }))
        .count();
        #[cfg(feature = "phase_cpu")]
        // SAFETY: The sole spool publishes timing for the completed frame.
        unsafe {
            collector_workers::spool_phases::add_table_ns(&captured.table_ns)
        };
        Ok(Self {
            total_ns: captured.total_ns,
            hour: captured.clock.as_ref().map(|clock| clock.hour),
            seq: captured.capture_seq,
            phases: captured.phases,
            tables: crate::slow_hours::over_budget(captured.total_ns, &captured.phases)
                .then(|| crate::slow_hours::top_tables(&captured.table_ns)),
            pool_bytes: captured.pool_bytes,
            dropped_frames: captured.dropped_frames,
            truncated_tables,
        })
    }

    fn record(self, stats: &mut Statistics) -> io::Result<()> {
        stats.total_ns = self.total_ns;
        stats.callback.record_ns(self.total_ns);
        stats.callback_tail.record(
            self.total_ns,
            self.hour,
            self.seq,
            &self.phases,
            self.tables,
        )?;
        stats.pool_bytes = self.pool_bytes;
        stats.dropped_frames = self.dropped_frames;
        stats.truncated_tables = self.truncated_tables;
        Ok(())
    }
}

struct PublicationReceipt(Option<collector_observers::event_feed_history::PublicationReceipt>);
impl Drop for PublicationReceipt {
    fn drop(&mut self) {
        if let Some(publication) = self.0 {
            // SAFETY: Dropping an uncommitted spool receipt discards its publication once.
            unsafe {
                collector_observers::event_feed_observer::discarded(
                    publication.publication(),
                    publication.generation(),
                );
            }
        }
    }
}

struct QueuedFrame {
    storage: Option<crate::spool_writer::ReceiptStorage>,
    ticket: u64,
    context: Vec<PendingBranch>,
    unknown: u64,
    id: String,
    branch: BranchId,
    clock: Clock,
    qpc: i64,
    sampled: CapturedStatistics,
    operation_publication:
        Option<collector_operation_outcomes::extended::operation_outcomes::Publication>,
    map_event_publication: Option<collector_capture::extended::map_events::Publication>,
    event_feed_publication: PublicationReceipt,
    viewed: Option<ViewedFlag>,
    line_output_receipt: collector_output::line_tables::Receipt,
    construction_ic_receipt: collector_output::construction_tables::Receipt,
}

fn pending_storage(context: &[PendingBranch], capacity: usize) -> usize {
    capacity * size_of::<PendingBranch>()
        + context
            .iter()
            .map(|pending| {
                pending.gaps.capacity() * size_of::<Gap>()
                    + pending
                        .gaps
                        .iter()
                        .map(|gap| gap.reason.capacity())
                        .sum::<usize>()
            })
            .sum::<usize>()
}
impl QueuedFrame {
    fn test_payload_bytes(&self) -> usize {
        0
    }

    fn storage_bytes(&self) -> usize {
        size_of::<Self>()
            + self.id.capacity()
            + self.clock.campaign_id.allocated_bytes()
            + pending_storage(&self.context, self.context.capacity())
            + self
                .operation_publication
                .as_ref()
                .map_or(0, |publication| publication.allocated_bytes())
            + self
                .map_event_publication
                .as_ref()
                .map_or(0, |publication| publication.allocated_bytes())
            + self.viewed.as_ref().map_or(0, |viewed| {
                viewed.tag.capacity()
                    + viewed.cosmetic.capacity()
                    + viewed.original.as_ref().map_or(0, String::capacity)
                    + viewed.group.capacity()
            })
            + self.test_payload_bytes()
    }
}

pub enum HistoryReply {
    Ready(String),
    Closing {
        token: String,
        receipt: crate::spool_writer::CloseReceipt,
    },
}

struct CommandWrite {
    id: String,
    world: u64,
    ordinal: u64,
    record: Record,
    attempted: bool,
    storage: Option<crate::spool_writer::ReceiptStorage>,
}

pub struct Processor<S: Schedule = Unrestricted> {
    root: PathBuf,
    history: PreparedCampaigns,
    session: SessionStart,
    session_verified: bool,
    campaigns: Campaigns<S>,
    stats: Statistics,
    unknown_pending: u64,
    suppress_origin: bool,
    retry_full: bool,
    unpublished_families: u32,
    helpers: Vec<collector_workers::spool_helper::SpoolHelper>,
    backlogged: bool,
    last_hour_ns: u64,
    comparison: Box<crate::spool_compare::Counters>,
    writer: crate::spool_writer::Writer<S>,
    journal_thread: std::sync::Arc<crate::columnar::JournalThread>,
    queued: std::collections::VecDeque<Box<QueuedFrame>>,
    flight: Option<(String, BranchId)>,
    writer_error: Option<io::ErrorKind>,
    command_drain: collector_player_commands::player_commands::Drain,
    command_pending: Vec<collector_player_commands::player_commands::Drained>,
    command_contexts: std::collections::BTreeMap<u64, (String, BranchId)>,
    command_anchors: std::collections::BTreeMap<(u64, BranchId), (u64, i32, i64)>,
    command_ordinals: std::collections::BTreeMap<u64, u64>,
    command_definitions: std::collections::BTreeSet<(u64, BranchId)>,
    command_last_flush: std::time::Instant,
    command_ready: std::collections::BTreeMap<(u64, u64), CommandWrite>,
    command_inflight: std::collections::BTreeMap<u64, CommandWrite>,
}

impl<S: Schedule> Drop for Processor<S> {
    fn drop(&mut self) {
        self.writer.shutdown();
        while let Some(completion) = self.writer.completion() {
            if completion.frame
                && let Some(at) = self
                    .queued
                    .iter()
                    .position(|frame| frame.ticket == completion.ticket)
            {
                let mut frame = self.queued.remove(at).unwrap();
                if completion.committed
                    && let Some(publication) = frame.event_feed_publication.0.take()
                {
                    // SAFETY: Originating spool resolves a writer-confirmed publication receipt.
                    let _ = unsafe {
                        collector_observers::event_feed_observer::accepted_receipt(publication)
                    };
                }
            }
        }
        self.queued.clear();
        self.writer.ledger_storage(0);
    }
}

impl Processor {
    /// # Safety
    /// Only the runtime's spool startup may construct the processor for this session's directory
    /// and history leases. It must join its writer before releasing those leases or unloading
    /// collector code.
    pub unsafe fn new(
        root: &Path,
        history: PreparedCampaigns,
        session: SessionStart,
    ) -> io::Result<Self> {
        Self::new_scheduled(root, history, session, crate::spool_writer::Writer::start)
    }
}

impl<S: Schedule> Processor<S> {
    pub fn account_writer(
        &self,
        counter: engine_allocation::SharedBox<std::sync::atomic::AtomicU64>,
    ) {
        self.writer.account_to(counter);
        self.account_ledger();
    }
    fn account_ledger(&self) {
        let bytes = self.queued.capacity() * size_of::<Box<QueuedFrame>>()
            + self
                .campaigns
                .values()
                .map(|campaign| {
                    campaign.closing.capacity()
                        * size_of::<(
                            crate::spool_writer::CloseReceipt,
                            Vec<PendingBranch>,
                            Option<crate::spool_writer::ReceiptStorage>,
                        )>()
                })
                .sum::<usize>();
        self.writer.ledger_storage(bytes);
    }
    fn close_storage(
        &mut self,
        id: &str,
    ) -> io::Result<Option<crate::spool_writer::ReceiptStorage>> {
        loop {
            self.poll_writer()?;
            let bytes = self
                .campaigns
                .get_mut(id)
                .map_or(0, |campaign| campaign.close_storage_bytes());
            if bytes == 0 {
                return Ok(None);
            }
            if let Some(storage) = self.writer.try_receipt_storage(
                bytes,
                size_of::<(
                    crate::spool_writer::CloseReceipt,
                    Vec<PendingBranch>,
                    Option<crate::spool_writer::ReceiptStorage>,
                )>(),
                0,
            )? {
                return Ok(Some(storage));
            }
            self.writer.wait_receipt_progress()?;
        }
    }

    fn set_aside_campaign(&mut self, id: &str) -> io::Result<()> {
        let storage = self.close_storage(id)?;
        if let Some(campaign) = self.campaigns.get_mut(id) {
            set_aside_in_context(id, campaign, storage)?;
        }
        self.account_ledger();
        Ok(())
    }

    fn receipt_storage(
        &mut self,
        bytes: usize,
        epoch: u64,
        write_bytes: usize,
    ) -> io::Result<crate::spool_writer::ReceiptStorage> {
        loop {
            self.poll_writer()?;
            if self.writer.failure_epoch() != epoch {
                return Err(io::Error::other(
                    "spool write failed during receipt admission",
                ));
            }
            if let Some(storage) = self.writer.try_receipt_storage(
                bytes,
                size_of::<Box<QueuedFrame>>(),
                write_bytes,
            )? {
                return Ok(storage);
            }
            self.writer.wait_receipt_progress()?;
        }
    }
    fn new_scheduled(
        root: &Path,
        history: PreparedCampaigns,
        session: SessionStart,
        make_writer: impl FnOnce(PathBuf) -> io::Result<crate::spool_writer::Writer<S>>,
    ) -> io::Result<Self> {
        let _details = replay_data::codec::error_details_scope();
        session.validate()?;
        fs::create_dir_all(root).map_err(engine_allocation::allocation_error)?;
        let writer = make_writer(root.into())?;
        let journal_thread = crate::columnar::JournalThread::start()?;
        Ok(Self {
            root: root.into(),
            history,
            session,
            session_verified: false,
            campaigns: Campaigns::new(),
            stats: Statistics::default(),
            unknown_pending: 0,
            suppress_origin: false,
            retry_full: false,
            unpublished_families: 0,
            helpers: Vec::new(),
            backlogged: false,
            last_hour_ns: 0,
            comparison: Box::default(),
            writer,
            journal_thread,
            queued: std::collections::VecDeque::new(),
            flight: None,
            writer_error: None,
            command_drain: Default::default(),
            command_pending: Vec::new(),
            command_contexts: Default::default(),
            command_anchors: Default::default(),
            command_ordinals: Default::default(),
            command_definitions: Default::default(),
            command_last_flush: std::time::Instant::now(),
            command_ready: Default::default(),
            command_inflight: Default::default(),
        })
    }

    pub fn set_helper(&mut self, helper: collector_workers::spool_helper::SpoolHelper) -> bool {
        if engine_allocation::reserve(&mut self.helpers, 1).is_err() {
            return false;
        }
        self.helpers.push(helper);
        true
    }

    pub fn attach_priority(
        &self,
        pipeline: engine_allocation::SharedBox<collector_workers::frame_priority::Pipeline>,
    ) {
        self.writer.attach_priority(pipeline.clone());
        self.journal_thread.attach_priority(pipeline);
    }

    pub fn writer_thread_ids(&self) -> [Option<u32>; 2] {
        [self.writer.thread_id(), self.journal_thread.thread_id()]
    }

    pub fn set_backlogged(&mut self, backlogged: bool) {
        self.backlogged = backlogged;
    }

    pub fn set_verified_session(&mut self, session: SessionStart) -> io::Result<()> {
        if !self.campaigns.is_empty()
            || !matches!(
                session.identity.verification,
                replay_data::identity::Verification::Verified { .. }
                    | replay_data::identity::Verification::Partial { .. }
            )
        {
            return Err(invalid(
                "session verification must precede campaign publication",
            ));
        }
        self.session = session;
        self.session_verified = true;
        Ok(())
    }

    fn campaign(&mut self, id: &str) -> io::Result<&mut Campaign<FileBackend, S>> {
        if !self.campaigns.contains_key(id) {
            let campaign_id = id
                .as_bytes()
                .try_into()
                .map_err(|_| invalid("invalid campaign identity"))?;
            let output = self.writer.output(campaign_id);
            let mut campaign = Campaign::open(
                &self.root,
                &mut self.history,
                id,
                &self.session,
                output,
                &self.journal_thread,
            )?;
            campaign.validation_refusals = self.stats.validation_refusals.clone();
            self.campaigns
                .insert(engine_allocation::string(id)?, campaign)?;
        }
        Ok(self.campaigns.get_mut(id).unwrap())
    }

    fn error(&mut self, error: &io::Error) {
        self.stats.errors += 1;
        self.stats
            .last_error
            .get_or_insert_with(|| error_reason(error));
    }

    pub fn observe_input_demand_error(&mut self, reason: &'static str) {
        self.observe_input_demand_errors(1, reason);
    }

    pub fn observe_input_demand_errors(&mut self, count: u64, last: &'static str) {
        self.stats.input_demand_errors = self.stats.input_demand_errors.saturating_add(count);
        self.stats.input_demand_last_error = Some(last);
    }

    pub fn observe_input_demand<T>(&mut self, result: Result<T, &'static str>) -> Option<T> {
        match result {
            Ok(demand) => Some(demand),
            Err(reason) => {
                self.observe_input_demand_error(reason);
                None
            }
        }
    }

    /// # Safety
    /// Only the active spool may prepare its own capture frame. Use a frame from this session and
    /// complete preparation before recording it or returning its slot.
    pub unsafe fn prepare(&mut self, captured: &Captured) -> io::Result<()> {
        let _details = replay_data::codec::error_details_scope();
        let _phase = collector_memory::terminal::enter(collector_memory::terminal::Phase::Spool);
        if collector_memory::terminal::failed() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        collector_memory::terminal::set_context(Default::default());
        let clock = captured.clock.as_ref();
        let ids = captured
            .dropped_before
            .iter()
            .map(|loss| {
                collector_memory::terminal::set_context(collector_memory::terminal::Context {
                    campaign_id: loss.campaign_id.as_bytes().try_into().ok(),
                    branch: None,
                    load_signal: loss.load_signal,
                    failed_hour: Some(loss.first_hour),
                });
                loss.campaign_id.as_bytes()
            })
            .chain(clock.into_iter().map(|clock| {
                collector_memory::terminal::set_context(collector_memory::terminal::Context {
                    campaign_id: clock.campaign_id.as_bytes().try_into().ok(),
                    branch: None,
                    load_signal: Some(clock.play_session_started_at),
                    failed_hour: Some(clock.hour),
                });
                clock.campaign_id.as_bytes()
            }));
        let result = prepare_campaigns(ids, |id| self.campaign(id).map(|_| ()));
        if let Err(error) = &result {
            self.error(error);
        }
        result
    }

    pub fn prepare_losses(&mut self, losses: &LossBatch) -> io::Result<()> {
        let _details = replay_data::codec::error_details_scope();
        let _phase = collector_memory::terminal::enter(collector_memory::terminal::Phase::Teardown);
        if collector_memory::terminal::failed() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        collector_memory::terminal::set_context(Default::default());
        let result = prepare_campaigns(
            losses.iter().map(|loss| {
                collector_memory::terminal::set_context(collector_memory::terminal::Context {
                    campaign_id: loss.campaign_id.as_bytes().try_into().ok(),
                    branch: None,
                    load_signal: loss.load_signal,
                    failed_hour: Some(loss.first_hour),
                });
                loss.campaign_id.as_bytes()
            }),
            |id| self.campaign(id).map(|_| ()),
        );
        if let Err(error) = &result {
            self.error(error);
        }
        result
    }

    /// # Safety
    /// Only the originating spool may submit a loss. The loss or count must come from that
    /// session's capture, and the spool must submit it in capture order and before releasing the
    /// recording.
    pub unsafe fn lost(&mut self, loss: &LostObservation) -> io::Result<()> {
        self.poll_writer()?;
        let _details = replay_data::codec::error_details_scope();
        if collector_memory::terminal::failed() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        collector_memory::terminal::set_context(collector_memory::terminal::Context {
            campaign_id: loss.campaign_id.as_bytes().try_into().ok(),
            branch: None,
            load_signal: loss.load_signal,
            failed_hour: Some(loss.first_hour),
        });
        let result = (|| {
            let id = match campaign_name(loss.campaign_id.as_bytes()) {
                Ok(id) => id,
                Err(error) => {
                    // SAFETY: The originating spool accounts for this session's own missing
                    // capture.
                    unsafe { self.unknown_loss(loss.count) };
                    return Err(error);
                }
            };
            let suppress = self.suppress_origin;
            self.campaign(&id)?.lost(loss, suppress)
        })();
        if let Err(error) = &result {
            self.error(error);
        }
        result
    }

    /// # Safety
    /// Only the originating spool may submit a loss. The loss or count must come from that
    /// session's capture, and the spool must submit it in capture order and before releasing the
    /// recording.
    pub unsafe fn unknown_loss(&mut self, count: u64) {
        self.unknown_pending = self.unknown_pending.saturating_add(count);
        self.suppress_origin |= count != 0;
    }



    /// # Safety
    /// Only the session's spool may submit a frame. It must be the matching hour's fully decoded
    /// frame, owned by this spool until conversion is complete.
    pub unsafe fn prepare_frame(&mut self, captured: &Captured) -> io::Result<PreparedFrame> {
        self.poll_writer()?;
        if let Some(clock) = captured.clock.as_ref()
            && let Ok(id) = campaign_name(clock.campaign_id.as_bytes())
        {
            let boundary = self
                .flight
                .as_ref()
                .is_some_and(|(previous, _)| previous != &id)
                || self.campaigns.get_mut(&id).is_some_and(|campaign| {
                    !campaign.spool.is_open()
                        || campaign
                            .world_generation
                            .is_some_and(|previous| previous != captured.world_generation)
                        || campaign
                            .tracker
                            .last_load_signal()
                            .is_some_and(|load| load != clock.play_session_started_at)
                        || campaign
                            .tracker
                            .last_observation()
                            .is_some_and(|(_, hour)| hour.checked_add(1) != Some(clock.hour))
                });
            if boundary {
                self.set_aside_others(&id);
                if let Err(error) = self.set_aside_campaign(&id) {
                    self.error(&error);
                }
                self.poll_writer()?;
            }
        }
        let writer_epoch = loop {
            self.poll_writer()?;
            if let Some(epoch) = self.writer.ready_epoch()? {
                break epoch;
            }
        };
        let _details = replay_data::codec::error_details_scope();
        let _phase = collector_memory::terminal::enter(collector_memory::terminal::Phase::Spool);
        if collector_memory::terminal::failed() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        let span =
        // SAFETY: This worker records phases on the counters assigned to its spool role.
        unsafe { collector_workers::spool_phases::SPOOL
            .span(collector_workers::spool_phases::Phase::Observe) };
        if let Some(clock) = captured.clock.as_ref() {
            collector_memory::terminal::set_context(collector_memory::terminal::Context {
                campaign_id: clock.campaign_id.as_bytes().try_into().ok(),
                load_signal: Some(clock.play_session_started_at),
                failed_hour: Some(clock.hour),
                ..Default::default()
            });
        } else {
            collector_memory::terminal::set_context(Default::default());
        }
        let mut branch = None;
        let result = self
            .prepare_frame_inner(captured, &mut branch, span)
            .map(|mut prepared| {
                prepared.writer_epoch = writer_epoch;
                prepared
            });
        self.finish_preparation(captured, branch, result)
    }

    fn finish_preparation(
        &mut self,
        captured: &Captured,
        branch: Option<BranchId>,
        result: io::Result<PreparedFrame>,
    ) -> io::Result<PreparedFrame> {
        if let Err(error) = &result {
            self.error(error);
            self.drain_writer()?;
            if error.kind() != io::ErrorKind::OutOfMemory
                && !collector_memory::terminal::failed()
                && let (Some(branch), Some(clock)) = (branch, &captured.clock)
            {
                let id = std::str::from_utf8(clock.campaign_id.as_bytes())
                    .map_err(|_| invalid("prepared campaign has invalid identity"))?;
                let campaign = self.campaigns.get_mut(id).unwrap();
                if campaign.spool.is_open() {
                    let _ = campaign.spool.finish_segment();
                }
                self.poll_writer()?;
                let campaign = self.campaigns.get_mut(id).unwrap();
                campaign.reset_after_write_failure();
                campaign.gap(
                    branch,
                    clock.hour,
                    clock.hour,
                    engine_allocation::string("spool frame preparation failed")?,
                )?;
                self.retry_full = true;
            }
        }
        result
    }

    fn prepare_frame_inner(
        &mut self,
        captured: &Captured,
        bound_branch: &mut Option<BranchId>,
        span: collector_workers::spool_phases::Span<'static>,
    ) -> io::Result<PreparedFrame> {
        let Some(clock) = captured.clock.as_ref() else {
            // SAFETY: The originating spool accounts for this session's own missing capture.
            unsafe { self.unknown_loss(1) };
            return Err(invalid(
                "entry clock unreadable; campaign and hour cannot be recorded",
            ));
        };
        let id = match campaign_name(clock.campaign_id.as_bytes()) {
            Ok(id) => id,
            Err(error) => {
                // SAFETY: The originating spool accounts for this session's own missing capture.
                unsafe { self.unknown_loss(1) };
                return Err(error);
            }
        };
        let suppress = self.suppress_origin;
        let unknown = self.unknown_pending;
        self.campaign(&id)?;
        let campaign = self
            .campaigns
            .get_mut(&id)
            .expect("an opened campaign remains admitted");
        let heavy = self.last_hour_ns >= 80_000_000;
        let use_helpers = !self.helpers.is_empty()
            && (self.backlogged
                || heavy
                || !campaign.spool.is_open()
                || captured.force_full
                || self.stats.hours < 4);
        let helper = use_helpers.then(|| HelperSplit {
            helpers: collector_workers::spool_helper::Helpers {
                pool: &self.helpers,
                backlogged: self.backlogged
                    || heavy
                    || !campaign.spool.is_open()
                    || captured.force_full
                    || self.stats.hours < 4,
            },
            plan: self.stats.conversion.plan(self.helpers.len()),
        });
        collector_memory::terminal::set_context(collector_memory::terminal::Context {
            campaign_id: clock.campaign_id.as_bytes().try_into().ok(),
            branch: None,
            load_signal: Some(clock.play_session_started_at),
            failed_hour: Some(clock.hour),
        });
        let origin = if suppress || campaign.tracker.current_branch().is_none() {
            None
        } else {
            Some(clock.hour)
        };
        if campaign
            .world_generation
            .is_some_and(|previous| previous != captured.world_generation)
        {
            campaign.tracker.world_changed();
        }
        campaign.world_generation = Some(captured.world_generation);
        let branch = campaign.observe(origin, clock.hour, Some(clock.play_session_started_at))?;
        collector_memory::terminal::set_context(collector_memory::terminal::Context {
            campaign_id: clock.campaign_id.as_bytes().try_into().ok(),
            branch: Some(branch),
            load_signal: Some(clock.play_session_started_at),
            failed_hour: Some(clock.hour),
        });
        *bound_branch = Some(branch);
        self.command_contexts.insert(
            captured.world_generation,
            (engine_allocation::string(&id)?, branch),
        );
        if let Ok(qpc) = u64::try_from(captured.qpc)
            && qpc != 0
        {
            self.command_anchors.insert(
                (captured.world_generation, branch),
                (qpc, clock.hour, clock.play_session_started_at),
            );
        }
        let force = !campaign.spool.is_open();
        if force && !campaign.encoder.is_fresh() {
            campaign.encoder = FrameEncoder::new();
            campaign.encoder_quiet.fill(0);
            campaign.encoder_thaws.fill(0);
        }
        let outcomes = captured.extended.outcomes();
        let will_keyframe = campaign.encoder.will_keyframe(branch, clock.hour, force);
        let periodic_keyframe = will_keyframe
            && campaign.columnar.is_live()
            && !force
            && !captured.force_full
            && campaign
                .encoder
                .last_committed()
                .is_some_and(|(last_branch, last_hour)| {
                    last_branch == branch && clock.hour > last_hour
                });
        if force || captured.force_full || (will_keyframe && !periodic_keyframe) {
            let lexical_was_cold = campaign.encoder.is_cold(TableId::LexicalTokens);
            campaign.encoder.thaw_all()?;
            if lexical_was_cold
                && campaign.staggered_branch == Some(branch)
                && let Some(rows) = campaign.encoder.shared_baseline(TableId::LexicalTokens)
            {
                campaign.staggered_cache.insert(
                    TableId::LexicalTokens,
                    CachedTable::Complete(Arc::clone(rows)),
                );
            }
            campaign.encoder_quiet.fill(0);
        } else {
            let has_rows = |outcome: Outcome| {
                matches!(outcome, Outcome::Rows { len } if len > 0)
                    || matches!(outcome, Outcome::Truncated { len, .. } if len > 0)
            };
            let variant_defs_active = captured.extended.has_non_organisation_variant_changes()
                || has_rows(outcomes[TableId::VariantDefinitions.index()]);
            let variant_details_active = captured.extended.has_full_variant_changes();
            for table in TableId::ALL {
                if !campaign.encoder.is_cold(table) {
                    continue;
                }
                let keyframe_spooled = periodic_keyframe && spooled(table);
                let need = keyframe_spooled
                    || match table {
                        TableId::VariantDefinitions => variant_defs_active,
                        TableId::VariantStats
                        | TableId::VariantUpgrades
                        | TableId::VariantModules => {
                            variant_details_active || has_rows(outcomes[table.index()])
                        }
                        TableId::DivisionTemplates
                        | TableId::AdvisorTokens
                        | TableId::UnitLeaders
                        | TableId::DynamicModifiers
                        | TableId::States => false,
                        _ => has_rows(outcomes[table.index()]),
                    };
                if need {
                    campaign.encoder.thaw_table(table)?;
                    if table == TableId::LexicalTokens
                        && campaign.staggered_branch == Some(branch)
                        && let Some(rows) =
                            campaign.encoder.shared_baseline(TableId::LexicalTokens)
                    {
                        campaign.staggered_cache.insert(
                            TableId::LexicalTokens,
                            CachedTable::Complete(Arc::clone(rows)),
                        );
                    }
                    campaign.encoder_quiet[table.index()] = 0;
                    if !keyframe_spooled
                        && (!replay_data::cadence::is_staggered(table)
                            || table == TableId::LexicalTokens)
                    {
                        campaign.encoder_thaws[table.index()] =
                            campaign.encoder_thaws[table.index()].saturating_add(1);
                    }
                }
            }
        }
        let unencoded_filter: Option<fn(TableId) -> bool> =
            campaign.columnar.is_live().then_some(|table| !spooled(table));
        campaign.encoder.set_unencoded_filter(unencoded_filter);
        let variables_baseline = collector_intel::intel::VariableBaselines {
            scopes: campaign
                .encoder
                .slice_baseline(TableId::ScriptVariables, branch, clock.hour, force)
                .and_then(|(token, rows)| Some((token, rows.rows::<tables::ScriptVariables>()?))),
            names: campaign
                .encoder
                .slice_baseline(TableId::ScriptVariableNames, branch, clock.hour, force)
                .and_then(|(token, rows)| {
                    Some((token, rows.rows::<tables::ScriptVariableNames>()?))
                }),
            values: campaign
                .encoder
                .slice_baseline(TableId::ScriptVariableValues, branch, clock.hour, force)
                .and_then(|(token, rows)| {
                    Some((token, rows.rows::<tables::ScriptVariableValues>()?))
                }),
            values_token: campaign.encoder.untracked_slice_token(
                TableId::ScriptVariableValues,
                branch,
                clock.hour,
                force,
            ),
        };
        if captured.force_full {
            for (_, table) in REPUBLISHING {
                campaign.projection_scratch.forget(table);
            }
        }
        let sliced_skip = {
            let can_skip_carried = |table: TableId| {
                campaign.owner_sliced(table)
                    && campaign.sliced_branch == Some(branch)
                    && campaign.sliced_cache.get(&table).is_none()
                    && campaign.sliced_owners[table.index()].is_some()
                    && campaign.columnar.has_complete(table, branch, clock.hour)
                    && captured
                        .extended
                        .slice_selection(table)
                        .is_some_and(|selection| !selection.force_full)
                    && campaign
                        .encoder
                        .untracked_slice_token(table, branch, clock.hour, force)
                        .is_some()
            };
            let can_mask_projects = campaign.owner_sliced(TableId::Projects)
                && campaign.sliced_branch == Some(branch)
                && campaign.sliced_cache.get(&TableId::Projects).is_none()
                && campaign.sliced_owners[TableId::Projects.index()].is_some()
                && campaign
                    .columnar
                    .has_complete(TableId::Projects, branch, clock.hour)
                && captured
                    .extended
                    .slice_selection(TableId::Projects)
                    .is_some()
                && campaign
                    .encoder
                    .untracked_slice_token(TableId::Projects, branch, clock.hour, force)
                    .is_some();
            let has_research_carried = captured.extended.research_carried_owners().is_some();
            let has_technology_carried = captured.extended.technology_carried_owners().is_some();
            collector_projection::projection::SlicedSkip {
                research_bonuses_carried: has_research_carried
                    && can_skip_carried(TableId::ResearchAppliedBonuses),
                research_modifiers_carried: has_research_carried
                    && can_skip_carried(TableId::ResearchModifiers),
                technologies_carried: has_technology_carried
                    && can_skip_carried(TableId::ResearchTechnologies),
                projects_masked: can_mask_projects,
            }
        };
        let mut characters = CharacterConversion::new(
            branch,
            &mut campaign.character_shadow,
            character_cache(&campaign.staggered_cache, campaign.staggered_branch, branch),
        );
        let mut lexical = LexicalConversion::new(
            lexical_cache(&campaign.staggered_cache, campaign.staggered_branch, branch),
            &mut campaign.lexical_conversion,
        )
        .with_slice_meta(campaign.encoder.slice_meta(
            TableId::LexicalTokens,
            branch,
            clock.hour,
            force,
        ));
        let mut intel = IntelConversion::new(branch, clock.hour, &mut campaign.intel_shadow);
        let mut projection = Projection::new(
            &campaign.encoder,
            branch,
            clock.hour,
            force,
            &campaign.projection_scratch,
        )
        .with_sliced_skip(sliced_skip);
        span.finish();
        let conv_hours = self.stats.conversion.hours();
        let sample_tables = conv_hours < 4 || conv_hours.is_multiple_of(11);
        let (mut source, mut costs) = decoded_with_costs_sampled(
            captured,
            clock.borrowed(),
            branch,
            &mut SpoolConversion {
                variables_baseline,
                variables_scratch: &mut campaign.variables_scratch,
                characters: Some(&mut characters),
                lexical: Some(&mut lexical),
                intel: Some(&mut intel),
                projection: Some(&mut projection),
                helper,
            },
            sample_tables,
        );
        costs.script_variables = campaign.variables_scratch.take_work();
        self.stats.conversion.record(&costs);
        let span =
        // SAFETY: This worker records phases on the counters assigned to its spool role.
        unsafe { collector_workers::spool_phases::SPOOL
            .span(collector_workers::spool_phases::Phase::Merge) };
        if collector_memory::terminal::failed() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        let (sliced_retry, unpublished_families) = campaign.try_merge_sliced_inputs(
            &mut source,
            |table| captured.extended.slice_selection(table),
            |table| {
                matches!(
                    outcomes[table.index()],
                    Outcome::Rows { .. } | Outcome::Truncated { .. }
                )
            },
            |table, owner| match table {
                TableId::ResearchAppliedBonuses => {
                    sliced_skip.research_bonuses_carried
                        && captured
                            .extended
                            .research_carried_owners()
                            .is_some_and(|owners| owners.binary_search(&owner).is_ok())
                }
                TableId::ResearchModifiers => {
                    sliced_skip.research_modifiers_carried
                        && captured
                            .extended
                            .research_carried_owners()
                            .is_some_and(|owners| owners.binary_search(&owner).is_ok())
                }
                TableId::ResearchTechnologies => {
                    sliced_skip.technologies_carried
                        && captured
                            .extended
                            .technology_carried_owners()
                            .is_some_and(|owners| owners.binary_search(&owner).is_ok())
                }
                TableId::CountryStabilityLines => captured
                    .extended
                    .stability_lines_carried_owners()
                    .is_some_and(|owners| owners.binary_search(&owner).is_ok()),
                _ => false,
            },
            |table| match table {
                TableId::Projects => captured.extended.project_row_owners().map(Some),
                _ => Ok(None),
            },
        )?;
        campaign.assemble_line_output(&mut source, captured);
        let event_feed_publication =
            if let Some(publication) = captured.extended.event_feed().prepare_pack()? {
                let (row, receipt) = publication.into_parts();
                let mut rows = engine_allocation::vec(1)?;
                rows.push(row);
                source.tables[TableId::EventFeedHistory.index()] = TableInput::Sampled(
                    TableView::Complete(replay_data::rows::TableRows::EventFeedHistory(rows)),
                );
                Some(receipt)
            } else {
                None
            };
        let operation_publication =
        // SAFETY: The spool assembles its own frame's interval while the originating observer is
        // live.
        unsafe { campaign
            .operation_outcomes
            .assemble_owned(
            // SAFETY: The spool borrows its own frame and keeps the operation log live to
            // publication.
             captured.extended.operation_outcomes() , &mut source.tables) };
        let map_event_publication =
        // SAFETY: The spool assembles its own frame's interval while the originating observer is
        // live.
        unsafe { campaign
            .map_events
            .assemble_owned(
            // SAFETY: The spool borrows its own frame for assembly before releasing event storage.
             captured.extended.map_events() , &mut source.tables) };
        if collector_memory::terminal::failed() {
            return Err(collector_memory::terminal::oom());
        }
        // SAFETY: The spool assembles its own frame's interval while the originating observer is
        // live.
        unsafe {
            campaign.politics.assemble_owned(
                source.branch,
                source.hour,
                // SAFETY: The spool borrows the political interval belonging to its decoded frame.
                captured.extended.politics(),
                &captured.countries,
                captured.countries_result,
                &mut source.tables,
            )
        }?;
        campaign.assemble_construction_ic(&mut source, captured);
        campaign.fuel_awards.assemble(
            source.branch,
            source.hour,
            captured.extended.fuel_awards(),
            &mut source.tables,
        )?;
        let retry = retry_table_with(&source.tables, |table, input| {
            captured.extended.intel_retry_blocked(table)
                || campaign.daily_retry_stalled(branch, table, input)
        });
        campaign.last_daily_retry = retry.and_then(|table| {
            matches!(
                replay_data::cadence::cadence(table),
                replay_data::cadence::Cadence::Daily(_)
            )
            .then(|| match &source.tables[table.index()] {
                TableInput::Sampled(TableView::Truncated { rows, .. }) => {
                    Some((branch, table, rows.len()))
                }
                _ => None,
            })
            .flatten()
        });
        if let Some(table) = retry {
            // SAFETY: The sole spool publishes the retry cause for its own frame.
            unsafe { retry_cause() }.store(
                table.index() as u16 + 1,
                std::sync::atomic::Ordering::Relaxed,
            );
        } else if sliced_retry {
            // SAFETY: The sole spool publishes the retry cause for its own frame.
            unsafe { retry_cause() }.store(RETRY_SLICED, std::sync::atomic::Ordering::Relaxed);
        }
        let retry_full = retry.is_some() || sliced_retry;
        campaign
            .try_apply_staggered_inputs(&mut source, captured.extended.country_intel_sample())?;
        campaign.assemble_reserved_intel_sample(&mut source);
        for table in [
            TableId::ProductionLineOutput,
            TableId::OperationCompletions,
            TableId::MapEvents,
            TableId::ConstructionLineOutput,
            TableId::CountryFuel,
            TableId::ReservedCountryNaming,
        ]
        .into_iter()
        .chain(collector_politics::politics::TABLES)
        {
            source.tables[table.index()].round_to_display();
        }
        if let Some(layout) = &captured.fixed_layout {
            collector_metadata::fixed_layout::apply(&mut source.tables, layout)?;
        }
        let work = WorkSample::default();
        let span = span.switch(collector_workers::spool_phases::Phase::Statistics);
        let sampled = CapturedStatistics::capture(captured)?;
        if collector_memory::terminal::failed() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        let clock = clock.copy_owned()?;
        span.finish();
        Ok(PreparedFrame {
            writer_epoch: 0,
            source,
            id,
            clock,
            qpc: captured.qpc,
            unknown,
            retry_full,
            unpublished_families,
            work,
            sampled,
            operation_publication,
            map_event_publication,
            event_feed_publication,
        })
    }

    /// # Safety
    /// Submit exactly once to the same processor that prepared the frame, in capture order and
    /// before the associated observer logs are released.
    pub unsafe fn write_prepared(&mut self, prepared: PreparedFrame) -> io::Result<()> {
        self.write_prepared_with(prepared, || {})
    }

    fn write_prepared_with(
        &mut self,
        prepared: PreparedFrame,
        before_publication: impl FnOnce(),
    ) -> io::Result<()> {
        let _details = replay_data::codec::error_details_scope();
        let _phase = collector_memory::terminal::enter(collector_memory::terminal::Phase::Spool);
        if collector_memory::terminal::failed() {
            if let Some(publication) = prepared.event_feed_publication {
                // SAFETY: Originating spool discards an uncommitted publication on terminal OOM.
                unsafe {
                    collector_observers::event_feed_observer::discarded(
                        publication.publication(),
                        publication.generation(),
                    );
                }
            }
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        let PreparedFrame {
            writer_epoch: epoch,
            mut source,
            id,
            clock,
            qpc,
            unknown,
            retry_full,
            unpublished_families,
            mut work,
            sampled,
            operation_publication,
            map_event_publication,
            event_feed_publication,
        } = prepared;
        let event_feed_publication = PublicationReceipt(event_feed_publication);
        self.unpublished_families |= unpublished_families;
        let branch = source.branch;
        self.queued
            .try_reserve(1)
            .map_err(|_| engine_allocation::oom())?;
        self.account_ledger();
        let flight_id = engine_allocation::string(&id)?;
        collector_memory::terminal::set_context(collector_memory::terminal::Context {
            campaign_id: clock.campaign_id.as_bytes().try_into().ok(),
            branch: Some(branch),
            load_signal: Some(clock.play_session_started_at),
            failed_hour: Some(clock.hour),
        });
        let campaign = self
            .campaigns
            .get_mut(&id)
            .expect("prepared campaign remains admitted");
        if let Some(reason) = campaign.columnar.halted() {
            let reason = engine_allocation::string(reason)?;
            campaign.gap(branch, clock.hour, clock.hour, reason)?;
            return self.drain_writer();
        }
        let heavy = self.last_hour_ns >= 80_000_000;
        let use_helpers = !self.helpers.is_empty()
            && (self.backlogged || heavy || !campaign.spool.is_open() || self.stats.hours < 4);
        let helpers = use_helpers.then(|| {
            collector_workers::spool_helper::Helpers {
                pool: &self.helpers,
                backlogged: self.backlogged
                    || heavy
                    || !campaign.spool.is_open()
                    || self.stats.hours < 4,
            }
        });
        let write_started = std::time::Instant::now();
        collector_hook_failures::apply(&mut source)?;
        crate::site_withholding::apply(&mut source)?;
        crate::spool_compare::compare_frame(
            &campaign.encoder,
            crate::spool_compare::Target {
                branch,
                hour: source.hour,
                restarting: !campaign.spool.is_open(),
            },
            &mut source,
            helpers,
            &self.comparison,
        );
        let result = campaign.write_with(
            source,
            (qpc, Some(clock.play_session_started_at)),
            unknown,
            &mut work,
            helpers,
            before_publication,
        );
        self.last_hour_ns = write_started.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
        let _span =
        // SAFETY: This worker records phases on the counters assigned to its spool role.
        unsafe { collector_workers::spool_phases::SPOOL
            .span(collector_workers::spool_phases::Phase::Commit) };

        if let Err(error) = &result {
            self.error(error);
        }
        if result.is_err() {
            if collector_memory::terminal::failed() {
                return result;
            }
            self.drain_writer()?;
            let campaign = self.campaigns.get_mut(&id).unwrap();
            campaign.reset_after_write_failure();
            if !collector_memory::terminal::failed() {
                campaign.gap(
                    branch,
                    clock.hour,
                    clock.hour,
                    engine_allocation::string("spool write failed")?,
                )?;
                self.retry_full = true;
            }
            return result;
        }
        let campaign = self.campaigns.get_mut(&id).unwrap();
        let mut frame = engine_allocation::boxed(QueuedFrame {
            storage: None,
            ticket: 0,
            context: std::mem::take(&mut campaign.submitted_context),
            unknown,
            id,
            branch,
            clock,
            qpc,
            sampled,
            operation_publication,
            map_event_publication,
            event_feed_publication,
            viewed: work.viewed.take(),
            line_output_receipt: work.line_output_receipt,
            construction_ic_receipt: work.construction_ic_receipt,
        })?;
        let receipt_bytes = frame.storage_bytes();
        let write_bytes = work
            .staged
            .as_ref()
            .expect("queued frame was staged")
            .admission_bytes()?;
        let result = (|| {
            frame.storage = Some(self.receipt_storage(receipt_bytes, epoch, write_bytes)?);
            let campaign = self.campaigns.get_mut(&frame.id).unwrap();
            campaign
                .tracker
                .admit_hour(frame.branch, frame.clock.hour)?;
            campaign.spool.write_frame(
                work.staged.take().expect("queued frame was staged"),
                receipt_bytes,
            )
        })();
        if let Err(error) = &result {
            if collector_memory::terminal::failed() {
                return result;
            }
            self.error(error);
            self.drain_writer()?;
            let campaign = self.campaigns.get_mut(&frame.id).unwrap();
            campaign.lose_hour(frame.branch, frame.clock.hour)?;
            campaign.restore_context(std::mem::take(&mut frame.context))?;
            campaign.reset_after_write_failure();
            campaign.gap(
                frame.branch,
                frame.clock.hour,
                frame.clock.hour,
                engine_allocation::string("spool write failed")?,
            )?;
            self.retry_full = true;
            return result;
        }
        collector_memory::terminal::attempted_hour(None);
        if work.validation_refused {
            // SAFETY: The sole spool publishes the retry cause for its own frame.
            unsafe { retry_cause() }.store(RETRY_VALIDATION, std::sync::atomic::Ordering::Relaxed);
        }
        self.retry_full |= retry_full || work.validation_refused;
        self.unpublished_families |= work.validation_families;
        self.unknown_pending = 0;
        self.suppress_origin = false;
        frame.ticket = self
            .campaigns
            .get_mut(&frame.id)
            .unwrap()
            .spool
            .last_ticket()
            .expect("processor always uses its collector writer");
        if let Some(publication) = &frame.operation_publication {
            // SAFETY: This is the spool's actual queue admission while its originating observer
            // remains live.
            unsafe { publication.admitted() };
        }
        if let Some(publication) = &frame.map_event_publication {
            // SAFETY: This is the spool's actual queue admission while its originating observer
            // remains live.
            unsafe { publication.admitted() };
        }
        self.queued.push_back(frame);
        self.flight = Some((flight_id, branch));
        Ok(())
    }

    fn complete_frame(&mut self, frame: Box<QueuedFrame>) -> io::Result<()> {
        let QueuedFrame {
            storage: _storage,
            id,
            branch,
            clock,
            qpc,
            sampled,
            operation_publication,
            map_event_publication,
            mut event_feed_publication,
            viewed,
            line_output_receipt,
            construction_ic_receipt,
            ..
        } = *frame;
        if let Some(publication) = event_feed_publication.0.take() {
            // SAFETY: Originating spool resolves a writer-confirmed event-feed publication receipt.
            unsafe { collector_observers::event_feed_observer::accepted_receipt(publication)? };
        }
        if let Some(publication) = operation_publication {
            // SAFETY: The originating spool has the writer receipt and still owns the observers.
            unsafe { publication.commit() };
        }
        if let Some(publication) = map_event_publication {
            // SAFETY: The originating spool has the writer receipt and still owns the observers.
            unsafe { publication.commit() };
        }
        let campaign = self.campaigns.get_mut(&id).unwrap();
        campaign.line_output.written(line_output_receipt);
        campaign.construction_ic.written(construction_ic_receipt);
        campaign.tracker.record_hour(branch, clock.hour)?;
        campaign.columnar.complete(branch, clock.hour);
        collector_memory::terminal::committed_hour();
        let stats = &mut self.stats;
        stats.hours += 1;
        stats.campaign = Some(engine_allocation::string(&id)?);
        stats.last_hour = Some(clock.hour);
        stats.player = viewed;
        sampled.record(stats)?;
        if let Some((old_id, old_branch, hour, previous_qpc)) = &stats.previous
            && old_id == &id
            && *old_branch == branch
            && hour.checked_add(1) == Some(clock.hour)
            && qpc > *previous_qpc
        {
            stats.interval_hours += 1;
            stats.interval_qpc += (qpc - previous_qpc) as u64;
        }
        stats.previous = Some((id, branch, clock.hour, qpc));
        Ok(())
    }

    fn poll_writer(&mut self) -> io::Result<()> {
        let caller = collector_memory::terminal::context();
        let result = self.poll_writer_inner();
        self.account_ledger();
        if result.is_err() && !collector_memory::terminal::failed() {
            collector_memory::terminal::fail(
                collector_memory::terminal::Phase::Spool,
                collector_memory::terminal::Code::Thread,
            );
        }
        collector_memory::terminal::set_context(caller);
        result
    }

    fn poll_writer_inner(&mut self) -> io::Result<()> {
        let mut lost = false;
        let mut failed = false;
        while let Some(completion) = self.writer.completion() {
            collector_memory::terminal::set_context(completion.context);
            if let Some(mut write) = self.command_inflight.remove(&completion.ticket) {
                if completion.result.is_ok() {
                    if let Some(campaign) = self.campaigns.get_mut(&write.id) {
                        campaign.columnar.note(std::slice::from_ref(&write.record));
                    }
                } else {
                    write.storage.take();
                    self.command_ready
                        .insert((write.world, write.ordinal), write);
                }
            }
            if completion.frame {
                if self
                    .queued
                    .front()
                    .is_none_or(|frame| frame.ticket != completion.ticket)
                {
                    return Err(invalid("writer completions are out of order"));
                }
                let mut frame = self.queued.pop_front().unwrap();
                if completion.committed {
                    collector_memory::terminal::attempted_hour(None);
                    self.complete_frame(frame)?;
                } else {
                    lost = true;
                    self.unknown_pending = self.unknown_pending.saturating_add(frame.unknown);
                    self.suppress_origin |= frame.unknown != 0;
                    let campaign = self.campaigns.get_mut(&frame.id).unwrap();
                    campaign.lose_hour(frame.branch, frame.clock.hour)?;
                    campaign.restore_context(std::mem::take(&mut frame.context))?;
                    campaign.gap(
                        frame.branch,
                        frame.clock.hour,
                        frame.clock.hour,
                        engine_allocation::string("spool write failed")?,
                    )?;
                }
            }
            if let Some(id) = completion.context.campaign_id {
                let id = std::str::from_utf8(&id)
                    .map_err(|_| invalid("writer completion has invalid campaign identity"))?;
                if let Some(campaign) = self.campaigns.get_mut(id)
                    && let Some(index) = campaign
                        .closing
                        .iter()
                        .position(|(receipt, _, _)| receipt.ticket == completion.ticket)
                {
                    let (_, context, _storage) = campaign.closing.remove(index);
                    if completion.result.is_err() {
                        campaign.restore_context(context)?;
                    }
                }
            }
            if let Err(error) = completion.result {
                failed = true;
                self.error(&error);
                self.writer_error.get_or_insert(error.kind());
                if let Some(id) = completion.context.campaign_id {
                    let id = std::str::from_utf8(&id)
                        .map_err(|_| invalid("writer completion has invalid campaign identity"))?;
                    if let Some(campaign) = self.campaigns.get_mut(id) {
                        campaign.reset_after_write_failure();
                    }
                }
                self.retry_full = true;
            }
        }
        if lost {
            // SAFETY: The sole spool has invalidated pending writes and still owns its observer
            // frontier.
            unsafe { collector_operation_outcomes::extended::operation_outcomes::reset_admitted() };
            // SAFETY: The sole spool has invalidated pending writes and still owns its observer
            // frontier.
            unsafe { collector_capture::extended::map_events::reset_admitted() };
        }
        if failed {
            self.writer.resume_after_failure();
        }
        Ok(())
    }

    fn drain_writer(&mut self) -> io::Result<()> {
        self.writer.drain()?;
        self.poll_writer()
    }

    fn set_aside_others(&mut self, current: &str) {
        if collector_memory::terminal::failed() {
            return;
        }
        let mut first_error = None;
        for index in 0..self.campaigns.0.len() {
            if self.campaigns.0[index].0 == current {
                continue;
            }
            let result = engine_allocation::string(&self.campaigns.0[index].0)
                .and_then(|id| self.set_aside_campaign(&id));
            if let Err(error) = result {
                first_error.get_or_insert(error);
            }
        }
        self.account_ledger();
        if let Some(error) = first_error {
            self.error(&error);
        }
    }

    /// # Safety
    /// Only the session's spool may move the lease for a campaign, after its matching history
    /// request is clear of capture and writer work.
    pub unsafe fn exchange_history_lease(
        &mut self,
        id: &str,
        mut file: Option<File>,
    ) -> Option<File> {
        match self.campaigns.get_mut(id) {
            Some(campaign) => {
                std::mem::swap(&mut campaign.history_lease, &mut file);
                file
            }
            None => self.history.exchange_lease(id, file),
        }
    }

    /// # Safety
    /// The sole spool must supply the originating session's history fence and matching pool slots.
    /// A close or release must wait for all captures through that fence and their publications.
    pub unsafe fn try_history_request(
        &mut self,
        request: &str,
    ) -> io::Result<Option<(HistoryReply, Option<File>)>> {
        let mut words = request.split_whitespace();
        let (Some(token), Some(action), Some(id)) = (words.next(), words.next(), words.next())
        else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        let id = campaign_name(id.as_bytes())?;
        let mut lease = None;
        let refusal = match action {
            "release"
                if self
                    .campaigns
                    .get_mut(&id)
                    .is_some_and(|campaign| campaign.spool.is_open()) =>
            {
                Some("the campaign is recording")
            }
            "release" | "lend" => {
                lease =
                // SAFETY: The originating spool has cleared this request through its capture and
                // writer fence.
                unsafe { self.exchange_history_lease(&id, None) };
                None
            }
            "close" => {
                let load = words.next().and_then(|word| word.parse::<i64>().ok());
                let receipt = match self.try_close_campaign(&id, load) {
                    Ok(Some(receipt)) => receipt,
                    Ok(None) => return Ok(None),
                    Err(error) => {
                        return Ok(Some((
                            HistoryReply::Ready(format!("{token} refused {error}")),
                            None,
                        )));
                    }
                };
                return Ok(Some((
                    HistoryReply::Closing {
                        token: token.to_owned(),
                        receipt,
                    },
                    None,
                )));
            }
            _ => Some("unknown request"),
        };
        let reply = match refusal {
            Some(reason) => format!("{token} refused {reason}"),
            None => format!("{token} ok"),
        };
        Ok(Some((HistoryReply::Ready(reply), lease)))
    }

    fn try_close_campaign(
        &mut self,
        id: &str,
        load: Option<i64>,
    ) -> io::Result<Option<crate::spool_writer::CloseReceipt>> {
        let Some(campaign) = self.campaigns.get_mut(id) else {
            let receipt = crate::spool_writer::CloseReceipt::default();
            // SAFETY: This is the close result from its originating writer, or an isolated receipt
            // owned by the fixture.
            unsafe { receipt.complete(Ok(())) };
            return Ok(Some(receipt));
        };
        if load.is_some_and(|load| {
            campaign
                .tracker
                .last_load_signal()
                .is_some_and(|now| now != load)
        }) {
            return Err(invalid("the campaign was loaded again"));
        }
        let storage = if campaign.close_storage_bytes() != 0 {
            let Some(storage) = self.writer.try_receipt_storage(
                campaign.close_storage_bytes(),
                size_of::<(
                    crate::spool_writer::CloseReceipt,
                    Vec<PendingBranch>,
                    Option<crate::spool_writer::ReceiptStorage>,
                )>(),
                0,
            )?
            else {
                return Ok(None);
            };
            Some(storage)
        } else {
            None
        };
        let restarting = !campaign.spool.is_open()
            && campaign
                .pending
                .last()
                .is_some_and(|pending| !pending.gaps.is_empty());
        let context_submitted = campaign.spool.is_open() || restarting;
        let context = if context_submitted {
            campaign.context(restarting, 0)?
        } else {
            Vec::new()
        };
        if context_submitted && !campaign.pending.is_empty() {
            engine_allocation::reserve(&mut campaign.closing, 1)?;
        }
        let caller = collector_memory::terminal::context();
        collector_memory::terminal::set_context(collector_memory::terminal::Context {
            campaign_id: id.as_bytes().try_into().ok(),
            branch: campaign.tracker.current_branch(),
            load_signal: campaign.tracker.last_load_signal(),
            failed_hour: None,
        });
        campaign.columnar.note(&context);
        let result = campaign.spool.try_close_context(context, restarting);
        collector_memory::terminal::set_context(caller);
        let receipt = match result {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(None),
            result => result?,
        };
        if context_submitted && !campaign.pending.is_empty() {
            campaign.closing.push((
                receipt.clone(),
                std::mem::take(&mut campaign.pending),
                storage,
            ));
        }
        self.account_ledger();
        Ok(Some(receipt))
    }

    /// # Safety
    /// Only the session's spool may drain its live command installation. Request the final drain
    /// only after hooks are restored and their callbacks are quiet.
    pub unsafe fn flush_commands(&mut self, final_drain: bool) -> io::Result<()> {
        if !final_drain
            && self.command_last_flush.elapsed() < std::time::Duration::from_secs(5)
            && !
            // SAFETY: The spool queries its command installation before runtime releases the
            // store.
            unsafe { collector_player_commands::player_commands::urgent() }
        {
            return Ok(());
        }
        // SAFETY: The sole spool drains its current installation, with hooks quiet for a final
        // drain.
        unsafe {
            self.command_drain
                .take_into(final_drain, &mut self.command_pending)
        }?;
        self.command_last_flush = std::time::Instant::now();
        if !self.session_verified {
            return if final_drain && !self.command_pending.is_empty() {
                Err(invalid("command capture session content was not verified"))
            } else {
                Ok(())
            };
        }
        let mut index = 0;
        while index < self.command_pending.len() {
            let pending = &self.command_pending[index];
            if !self.command_contexts.contains_key(&pending.world)
                && let Some(context) = pending.context
            {
                let world = pending.world;
                let id = campaign_name(&context.campaign)?;
                let campaign = self.campaign(&id)?;
                let branch = if campaign
                    .world_generation
                    .is_some_and(|current| current > world)
                {
                    campaign.tracker.past_commands(context.hour)?
                } else {
                    if campaign
                        .world_generation
                        .is_some_and(|previous| previous != world)
                    {
                        campaign.tracker.world_changed();
                    }
                    let branch = campaign
                        .tracker
                        .observe_commands(
                            context.hour,
                            replay_recording::command_packet::load_marker(context.load_signal),
                        )?
                        .branch;
                    campaign.world_generation = Some(world);
                    branch
                };
                self.command_contexts.insert(world, (id, branch));
                self.command_anchors.insert(
                    (world, branch),
                    (context.qpc, context.hour, context.load_signal),
                );
            }
            let drained = &mut self.command_pending[index];
            let Some((id, branch)) = self.command_contexts.get(&drained.world) else {
                index += 1;
                continue;
            };
            let campaign = self
                .campaigns
                .get_mut(id)
                .ok_or_else(|| invalid("command campaign context disappeared"))?;
            let ordinal = self.command_ordinals.entry(drained.world).or_default();
            if *ordinal == 0 {
                drained.batch.kinds =
                // SAFETY: This catalog belongs to the command installation the spool is still
                // draining.
                unsafe { collector_player_commands::player_commands::Drain::catalog() }?;
            }
            let mut packet = replay_recording::command_packet::Packet::pack(
                *branch,
                drained.capture,
                drained.world,
                *ordinal,
                drained.from,
                drained.to,
                drained.lost,
                &drained.batch,
            )?;
            if !self.command_definitions.contains(&(drained.world, *branch))
                && let Some(context) = drained.context
            {
                let (qpc, hour, load_signal) = self
                    .command_anchors
                    .get(&(drained.world, *branch))
                    .copied()
                    .unwrap_or((context.qpc, context.hour, context.load_signal));
                packet.phase = Some(replay_recording::command_packet::Phase {
                    start: campaign
                        .tracker
                        .branch_start(*branch)
                        .ok_or_else(|| invalid("command branch context is missing"))?
                        .clone(),
                    campaign: context.campaign,
                    qpc,
                    hour,
                    load_signal,
                });
            }
            let write = CommandWrite {
                id: engine_allocation::string(id)?,
                world: drained.world,
                ordinal: *ordinal,
                record: Record::Control(ControlRecord::PlayerCommands {
                    session: self.session.id,
                    packet: engine_allocation::boxed(packet)?,
                }),
                attempted: false,
                storage: None,
            };
            *ordinal = ordinal
                .checked_add(1)
                .ok_or_else(|| invalid("command packet ordinal exhausted"))?;
            self.command_ready
                .insert((write.world, write.ordinal), write);
            self.command_definitions.insert((drained.world, *branch));
            self.command_pending.remove(index);
        }
        if final_drain {
            self.drain_writer()?;
        }
        self.submit_commands()?;
        if final_drain {
            self.drain_writer()?;
            if !self.command_pending.is_empty()
                || !self.command_ready.is_empty()
                || !self.command_inflight.is_empty()
            {
                return Err(invalid(
                    "command capture could not publish every packet before detach",
                ));
            }
        }
        Ok(())
    }

    fn submit_commands(&mut self) -> io::Result<()> {
        let keys = engine_allocation::collect_vec(self.command_ready.keys().copied())?;
        for key in keys {
            let Some(write) = self.command_ready.get(&key) else {
                continue;
            };
            if !self.campaigns.contains_key(&write.id) {
                return Err(invalid("command campaign context disappeared"));
            }
            if !write.attempted
                && let Record::Control(ControlRecord::PlayerCommands { packet, .. }) = &write.record
                && let Some(phase) = &packet.phase
                && let Some(hour) = phase.start.loaded_hour
                && self.queued.iter().any(|frame| {
                    frame.id == write.id
                        && frame.branch < phase.start.id
                        && frame.clock.hour == hour
                })
            {
                continue;
            }
            let bytes = match &write.record {
                Record::Control(ControlRecord::PlayerCommands { packet, .. }) => {
                    packet.storage_bytes().checked_add(size_of_val(packet.as_ref()))
                }
                _ => unreachable!(),
            }
            .and_then(|n| n.checked_add(size_of::<CommandWrite>()))
            .and_then(|n| n.checked_add(write.id.capacity()))
            .ok_or_else(engine_allocation::oom)?;
            let storage = self.receipt_storage(bytes, self.writer.failure_epoch(), bytes)?;
            if self
                .command_ready
                .range(..key)
                .any(|(&(world, _), _)| world == key.0)
            {
                continue;
            }
            let write = self
                .command_ready
                .get(&key)
                .ok_or_else(|| invalid("command write disappeared"))?;
            collector_memory::terminal::set_context(collector_memory::terminal::Context {
                campaign_id: write.id.as_bytes().try_into().ok(),
                ..Default::default()
            });
            let campaign_id = engine_allocation::string(&write.id)?;
            let branch_start = if !write.attempted
                && let Record::Control(ControlRecord::PlayerCommands { packet, .. }) = &write.record
                && packet.phase.is_some()
            {
                Some(
                    self.campaigns
                        .get_mut(&write.id)
                        .ok_or_else(|| invalid("command campaign context disappeared"))?
                        .tracker
                        .branch_start(packet.branch)
                        .ok_or_else(|| invalid("command branch context is missing"))?
                        .clone(),
                )
            } else {
                None
            };
            let mut write = self
                .command_ready
                .remove(&key)
                .ok_or_else(|| invalid("command write disappeared"))?;
            let campaign = self.campaigns.get_mut(&write.id).unwrap();
            if !write.attempted {
                if let Some(start) = branch_start
                    && let Record::Control(ControlRecord::PlayerCommands { packet, .. }) =
                        &mut write.record
                    && let Some(phase) = &mut packet.phase
                {
                    phase.start = start;
                }
                write.attempted = true;
            }
            let standalone = !campaign.spool.is_open();
            let result = (|| {
                if standalone {
                    let mut context = engine_allocation::vec(1)?;
                    context.push(Record::SessionStart(campaign.session.try_clone()?));
                    campaign.spool.start_context(context)?;
                }
                campaign.spool.append_tracked(write.record.clone(), bytes)
            })();
            match result {
                Ok(Some(ticket)) => {
                    write.storage = Some(storage);
                    self.command_inflight.insert(ticket, write);
                }
                Ok(None) => self
                    .campaigns
                    .get_mut(&write.id)
                    .unwrap()
                    .columnar
                    .note(std::slice::from_ref(&write.record)),
                Err(error) => {
                    self.campaigns
                        .get_mut(&write.id)
                        .unwrap()
                        .reset_after_write_failure();
                    self.command_ready.insert(key, write);
                    return Err(error);
                }
            }
            if standalone {
                self.campaigns
                    .get_mut(&campaign_id)
                    .unwrap()
                    .spool
                    .finish_segment()?;
            }
        }
        Ok(())
    }

    /// # Safety
    /// Only the active spool or detach sequence may flush the originating writer and settle its
    /// publication receipts.
    pub unsafe fn flush(&mut self) -> io::Result<()> {
        self.poll_writer()?;
        // SAFETY: The session's spool owns this command drain and detachment has quieted callbacks
        // for the final drain.
        unsafe { self.flush_commands(false) }?;
        match self.writer_error.take() {
            Some(kind) => Err(kind.into()),
            None => Ok(()),
        }
    }

    /// # Safety
    /// Only the spool's detach sequence may close the processor, after draining frames and commands
    /// and before releasing their observer stores.
    pub unsafe fn detach(&mut self) -> io::Result<()> {
        self.drain_writer()?;
        let command_error =
        // SAFETY: The session's spool owns this command drain and detachment has quieted callbacks
        // for the final drain.
        unsafe { self.flush_commands(true) }.err();
        let _details = replay_data::codec::error_details_scope();
        let _phase = collector_memory::terminal::enter(collector_memory::terminal::Phase::Teardown);
        collector_memory::terminal::attempted_hour(None);
        if collector_memory::terminal::failed() {
            for (_, campaign) in &mut self.campaigns {
                let _ = campaign.spool.finish_segment();
            }
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        let mut first_error = command_error;
        let summary_campaign = self
            .stats
            .campaign
            .as_deref()
            .or_else(|| self.campaigns.keys().next_back().map(String::as_str))
            .and_then(|id| <[u8; 36]>::try_from(id.as_bytes()).ok());
        for (id, campaign) in &mut self.campaigns {
            collector_memory::terminal::set_context(collector_memory::terminal::Context {
                campaign_id: id.as_bytes().try_into().ok(),
                branch: campaign.tracker.current_branch(),
                load_signal: None,
                failed_hour: None,
            });
            let unknown = if summary_campaign
                .as_ref()
                .is_some_and(|summary| summary.as_slice() == id.as_bytes())
            {
                self.unknown_pending
            } else {
                0
            };
            let detached = campaign.detach(unknown);
            let exhausted = collector_memory::terminal::failed()
                || detached
                    .as_ref()
                    .is_err_and(|error| error.kind() == io::ErrorKind::OutOfMemory);
            if !exhausted {
                campaign.columnar.finish();
            }
            match detached {
                Ok(()) if unknown != 0 => self.unknown_pending = 0,
                Ok(()) => {}
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        self.drain_writer()?;
        if let Some(kind) = self.writer_error.take() {
            first_error.get_or_insert_with(|| io::Error::from(kind));
        }
        if self.unknown_pending != 0 {
            first_error
                .get_or_insert_with(|| invalid("unattributed clock losses remain at detach"));
        }
        if let Some(error) = first_error {
            self.error(&error);
            Err(error)
        } else {
            Ok(())
        }
    }

    pub fn take_retired(&mut self) -> Vec<replay_frame::frame::Retired> {
        let mut retired = Vec::new();
        for (_, campaign) in &mut self.campaigns {
            if retired.is_empty() {
                retired = std::mem::take(&mut campaign.retired);
            } else if engine_allocation::reserve(&mut retired, campaign.retired.len()).is_ok() {
                retired.append(&mut campaign.retired);
            } else {
                campaign.retired.clear();
            }
        }
        retired
    }

    pub fn end_spool_frame(
        &mut self,
        frame: Option<crate::slow_hours::SpoolFrame>,
    ) -> io::Result<()> {
        let conversion = self.stats.conversion.take_latest();
        match frame {
            Some(mut frame) => {
                if frame.hour.is_some() {
                    frame.conversion = conversion;
                }
                self.stats.callback_tail.record_spool(frame)
            }
            None => Ok(()),
        }
    }

    /// # Safety
    /// Only the originating spool may consume this recovery state, as part of handing the
    /// publication outcome back to capture.
    pub unsafe fn take_retry_full(&mut self) -> bool {
        std::mem::take(&mut self.retry_full)
    }

    /// # Safety
    /// Only the originating spool may consume this recovery state, as part of handing the
    /// publication outcome back to capture.
    pub unsafe fn take_unpublished_families(&mut self) -> u32 {
        std::mem::take(&mut self.unpublished_families)
    }

    pub fn spool_directories(&self) -> io::Result<Vec<std::path::PathBuf>> {
        let _details = replay_data::codec::error_details_scope();
        let mut directories = engine_allocation::vec(self.campaigns.0.len())?;
        for campaign in self.campaigns.values() {
            directories.push(campaign.directory.clone());
        }
        Ok(directories)
    }



    pub fn status_fields(&self) -> io::Result<impl Serialize + '_> {
        let _details = replay_data::codec::error_details_scope();
        let _phase = collector_memory::terminal::enter(collector_memory::terminal::Phase::Status);
        collector_memory::terminal::attempted_hour(None);
        if collector_memory::terminal::failed() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        let stats = &self.stats;
        let callback = stats.callback.try_percentiles()?;
        let callback_work = stats.callback.status()?;
        let fields = status!({
            "campaign": &stats.campaign, "hours": stats.hours, "last_hour": stats.last_hour,
            "player": &stats.player,
            "total_ns": stats.total_ns, "p95_ns": callback.p95_ns,
            "callback_work": callback_work,
            "callback_tail": stats.callback_tail.status(),
            "hours_per_second": if stats.interval_qpc == 0 { 0.0 } else {
                stats.interval_hours as f64 * self.session.qpc_frequency as f64 / stats.interval_qpc as f64
            },
            "truncated_tables": stats.truncated_tables,
            "dropped_frames": stats.dropped_frames, "pool_bytes": stats.pool_bytes,
            "write_errors": stats.errors, "last_error": &stats.last_error,
            "build": collector_primitives::build_gate::status(),
            "spool_work": {
                "columnar": self.campaigns.values().filter_map(|campaign| campaign.columnar.status()).collect::<Vec<_>>(),
                "columnar_finished": crate::columnar::finished_status(),
            },
            "spool_conversion": stats.conversion.status(),
            "script_variables_conversion": stats.conversion.script_variables_status(),
        });
        #[cfg(feature = "conversion_check")]
        let fields = fields.join(status!({
            "conversion_check": collector_intel::intel::conversion_check::status(),
        }));
        Ok(fields)
    }
}

fn prepare_campaigns<'a>(
    ids: impl IntoIterator<Item = &'a [u8]>,
    mut open: impl FnMut(&str) -> io::Result<()>,
) -> io::Result<()> {
    let mut seen = Vec::new();
    for bytes in ids {
        let id = match campaign_name(bytes) {
            Ok(id) => id,
            Err(error) if error.kind() == io::ErrorKind::OutOfMemory => return Err(error),
            Err(_) => continue,
        };
        if !seen.iter().any(|previous: &String| previous == &id) {
            open(&id)?;
            engine_allocation::reserve(&mut seen, 1)?;
            seen.push(id);
        }
    }
    Ok(())
}

pub fn campaign_name(bytes: &[u8]) -> io::Result<String> {
    if !is_campaign_uuid(bytes) {
        return Err(invalid(
            "campaign id is not a UUID; refusing an unsafe output path",
        ));
    }
    engine_allocation::string(std::str::from_utf8(bytes).expect("validated UUID is ASCII"))
}

pub(crate) use collector_projection::table_conversion::{table, unavailable};

fn area_node(
    nodes: &engine_native::cprovince::controller_areas::Output,
    province: &engine_native::cprovince::Row,
) -> Option<replay_data::rows::ControllerAreaNode> {
    let node = nodes.nodes.get(province.area_node? as usize)?;
    Some(replay_data::rows::ControllerAreaNode {
        first_land: node.first_land,
        neighbours: nodes.neighbours(node).map(<[u32]>::to_vec),
    })
}

fn area_node_equal(
    nodes: &engine_native::cprovince::controller_areas::Output,
    province: &engine_native::cprovince::Row,
    previous: &ProvinceRow,
) -> bool {
    let current = province
        .area_node
        .and_then(|index| nodes.nodes.get(index as usize));
    match (&previous.area_node, current) {
        (replay_data::rows::Recorded::Value(None), None) => true,
        (replay_data::rows::Recorded::Value(Some(previous)), Some(node)) => {
            previous.first_land == node.first_land
                && previous.neighbours.as_deref() == nodes.neighbours(node)
        }
        _ => false,
    }
}

fn state_table(
    captured: &Captured,
    projection: Option<&mut collector_projection::projection::Projection<'_>>,
) -> replay_frame::frame::TableInput {
    let copied = captured
        .state_names
        .get(..captured.state_names_len)
        .filter(|_| captured.states_result.len() <= captured.states.len());
    let Some(names) = copied else {
        return unavailable("state name arena length invalid").into();
    };
    let text = |span: engine_native::cstate::NameSpan| {
        span.start
            .checked_add(span.len)
            .and_then(|end| names.get(span.start..end))
    };
    if captured.states[..captured.states_result.len()]
        .iter()
        .any(|row| {
            text(row.custom_name).is_none()
                || text(row.owner_name).is_none()
                || row
                    .marked_owners
                    .is_some_and(|span| text(span).is_none_or(|words| words.len() % 4 != 0))
        })
    {
        return unavailable("state name lies outside the captured byte arena").into();
    }
    scalar_table::<tables::States, _>(
        projection,
        captured.states_result,
        &captured.states,
        |state| u128::from(state.id),
        |state| StateRow {
            infrastructure: replay_data::rows::Recorded::Value(state.infrastructure.map(|value| {
                replay_data::rows::StateInfrastructure {
                    building_type: value.building_type,
                    level: value.level,
                    maximum: value.maximum,
                }
            })),
            id: state.id,
            owner: state.owner,
            controller: state.controller,
            movement_infrastructure: state.movement_infrastructure,
            continent: replay_data::rows::Recorded::Value(state.continent),
            manpower_available: state.manpower_available,
            manpower_locked: replay_data::rows::Recorded::Value(state.manpower_locked),
            population: replay_data::rows::Recorded::Value(state.population),
            best_vp_index: replay_data::rows::Recorded::Value(state.best_vp_index),
            single_controller: replay_data::rows::Recorded::Value(
                state.single_controller.map(u32::from),
            ),
            category: replay_data::rows::Recorded::Value(state.category),
            railway_infrastructure: replay_data::rows::Recorded::Value(
                captured.state_inputs.fraction(state.id),
            ),
            custom_name: engine_allocation::owned_vec(engine_allocation::copy_vec(
                text(state.custom_name).unwrap_or_default(),
            )),
            owner_name: engine_allocation::owned_vec(engine_allocation::copy_vec(
                text(state.owner_name).unwrap_or_default(),
            )),
            marked_owners: replay_data::rows::Recorded::Value(
                state.marked_owners.and_then(text).map(|words| {
                    engine_allocation::owned_vec(engine_allocation::collect_vec(
                        words
                            .chunks_exact(4)
                            .map(|word| u32::from_le_bytes(word.try_into().unwrap())),
                    ))
                }),
            ),
        },
    )
}

fn faction_table(captured: &Captured) -> TableView {
    if captured.faction_names_len > captured.faction_names.len()
        || captured.factions_result.len() > captured.factions.len()
        || captured.factions[..captured.factions_result.len()]
            .iter()
            .any(|row| {
                row.name_start
                    .checked_add(row.name_len)
                    .is_none_or(|end| end > captured.faction_names_len)
            })
    {
        return unavailable("faction name lies outside the captured byte arena");
    }
    table::<tables::Factions, _>(captured.factions_result, &captured.factions, |faction| {
        FactionRow {
            id: faction.id,
            name: engine_allocation::owned_vec(engine_allocation::copy_vec(
                &captured.faction_names[faction.name_start..faction.name_start + faction.name_len],
            )),
            template_token: faction.template_token,
            color_red: faction.color[0],
            color_green: faction.color[1],
            color_blue: faction.color[2],
            color_alpha: faction.color[3],
            color_overridden: faction.color_overridden,
        }
    })
}

fn mark_reads(source: &mut FrameInput, skipped: &[bool; TABLE_COUNT]) {
    for ((input, ns), &skipped) in source
        .tables
        .iter()
        .zip(&mut source.metrics.table_ns)
        .zip(skipped)
    {
        let read = !skipped
            && match input {
                TableInput::Sampled(
                    TableView::Unavailable { .. } | TableView::NotRecorded { .. },
                ) => *ns != 0,
                _ => true,
            };
        if !read {
            *ns = 0;
        } else if *ns == 0 {
            *ns = replay_frame::frame::READ_TIME_NOT_RECORDED;
        }
    }
}

fn decoded_with_costs_sampled(
    captured: &Captured,
    clock: Clock<&[u8]>,
    branch: BranchId,
    conversion: &mut SpoolConversion<'_, '_>,
    sample_tables: bool,
) -> (FrameInput, collector_capture::pack_conversion::HourCosts) {
    decoded_with_helper_steps(captured, clock, branch, conversion, &HELPER, sample_tables)
}

fn decoded_with_helper_steps(
    captured: &Captured,
    clock: Clock<&[u8]>,
    branch: BranchId,
    conversion: &mut SpoolConversion<'_, '_>,
    helper_steps: &Steps<impl PhaseObserver + Sync>,
    sample_tables: bool,
) -> (FrameInput, collector_capture::pack_conversion::HourCosts) {
    let mut costs = collector_capture::pack_conversion::HourCosts::EMPTY;
    costs.set_measure_tables(sample_tables);
    let metrics = Metrics {
        total_ns: captured.total_ns,
        table_ns: captured.table_ns,
        pool_bytes: captured.pool_bytes,
        dropped_frames: captured.dropped_frames,
    };
    let failure = captured
        .clock
        .is_none()
        .then_some("clock unreadable as its capture began");
    let span =
    // SAFETY: This worker records phases on the counters assigned to its spool role.
    unsafe { collector_workers::spool_phases::SPOOL
        .span(collector_workers::spool_phases::Phase::ConvertCore) };
    let mut rounded = [false; TABLE_COUNT];
    let tables = if let Some(reason) = failure {
        unavailable_tables(reason)
    } else {
        let mut tables = std::array::from_fn(|_| {
            TableInput::Sampled(TableView::Unavailable {
                reason: String::new(),
            })
        });
        match conversion.helper {
            None => {
                let started = std::time::Instant::now();
                let map = crate::map_spool::table_inputs(
                    &captured.map,
                    conversion.projection.as_deref_mut(),
                );
                let core = core_tables(captured, &clock, conversion.projection.as_deref_mut());
                for (destination, value) in tables.iter_mut().zip(core.into_iter().chain(map)) {
                    *destination = value;
                }
                tables[TableId::BorderConflicts.index()] = border_conflicts_table(captured).into();
                let _packs = span.switch(collector_workers::spool_phases::Phase::ConvertPacks);
                // SAFETY: The spool owns the frame and skips any packs on loan to its joined
                // helpers.
                unsafe {
                    captured.extended.insert_tables(
                        clock.hour,
                        &mut tables,
                        conversion,
                        false,
                        &mut costs,
                    )
                };
                costs.thread(started);
            }
            Some(split) => {
                convert_with_helper(
                    captured,
                    &clock,
                    conversion,
                    split,
                    &mut tables,
                    &mut rounded,
                    &mut costs,
                    (span, helper_steps),
                );
            }
        }
        tables[TableId::StateResistance.index()] = captured
            .state_inputs
            .occupation
            .input(conversion.projection.as_deref_mut());
        rounded[TableId::StateResistance.index()] = false;
        for (table, value) in collector_factions::faction_companions::TABLES
            .into_iter()
            .zip(captured.faction_companions.inputs())
        {
            tables[table.index()] = value;
            rounded[table.index()] = false;
        }
        for (table, value) in collector_factions::faction_goals::TABLES
            .into_iter()
            .zip(captured.faction_goals.inputs())
        {
            tables[table.index()] = value;
            rounded[table.index()] = false;
        }
        captured
            .map
            .naval
            .management
            .insert(collector_naval_management::forces::TABLES, &mut tables);
        for table in collector_naval_management::forces::TABLES {
            rounded[table.index()] = false;
        }
        for (index, slot) in tables.iter_mut().enumerate() {
            if matches!(
                slot,
                TableInput::Sampled(TableView::Unavailable { reason }) if reason.is_empty()
            ) {
                *slot = TableInput::Sampled(match retired_reason(TableId::ALL[index]) {
                    Some(retired) => unavailable(retired),
                    None => unavailable(NOT_ACQUIRED),
                });
                rounded[index] = true;
            }
        }
        tables
    };
    let mut input = FrameInput {
        branch,
        hour: clock.hour,
        tables,
        metrics,
    };
    for (index, table) in input.tables.iter_mut().enumerate() {
        if !rounded[index] {
            table.round_to_display();
        }
    }
    (input, costs)
}

fn core_tables(
    captured: &Captured,
    clock: &Clock<&[u8]>,
    mut projection: Option<&mut collector_projection::projection::Projection<'_>>,
) -> [TableInput; 10] {
    let counters = captured.counters;
    [
        table::<tables::Clock, _>(
            Outcome::Rows { len: 1 },
            std::slice::from_ref(clock),
            |clock| ClockRow {
                hour: clock.hour,
                play_time: clock.play_time,
                play_session_started_at: clock.play_session_started_at,
                seed: clock.seed,
                speed: clock.speed,
                debug_current_ref_id: counters.and_then(|c| c.debug_current_ref_id),
                unit: counters.and_then(|c| c.unit),
                order_index: counters.and_then(|c| c.order_index),
                front_index: counters.and_then(|c| c.front_index),
                theatre_index: counters.and_then(|c| c.theatre_index),
                theater_group_index: counters.and_then(|c| c.theater_group_index),
                military_deployment_line_index: counters
                    .and_then(|c| c.military_deployment_line_index),
                military_deployment_conveyor_index: counters
                    .and_then(|c| c.military_deployment_conveyor_index),
                equipment_variant_index: counters.and_then(|c| c.equipment_variant_index),
                country_leader_index: counters.and_then(|c| c.country_leader_index),
                navy_id: counters.and_then(|c| c.navy_id),
                land_combat_id: counters.and_then(|c| c.land_combat_id),
                multiplayer_random_count: counters.and_then(|c| c.multiplayer_random_count),
            },
        )
        .into(),
        table::<tables::Campaign, _>(
            Outcome::Rows { len: 1 },
            std::slice::from_ref(clock),
            |clock| CampaignRow {
                id: engine_allocation::owned_vec(engine_allocation::copy_vec(clock.campaign_id)),
                start: clock.start.into(),
            },
        )
        .into(),
        project_table::<tables::Countries, _>(
            projection.as_deref_mut(),
            captured.countries_result,
            &captured.countries,
            |country| u128::from(country.id),
            |country, previous| {
                country.id == previous.id
                    && country.canonical_slot == previous.canonical_slot
                    && country.tag.as_bytes() == previous.tag
                    && country.political_power_raw == previous.political_power_raw
                    && country.command_power_raw == previous.command_power_raw
                    && country.stability_raw == previous.stability_raw
                    && country.war_support_raw == previous.war_support_raw
                    && country.convoys_raw == previous.convoys_raw
                    && country.manpower_residual == previous.manpower_residual
                    && replay_data::rows::Recorded::Value(country.border_land_doctrine_level)
                        == previous.border_land_doctrine_level
                    && country.peace_conference_participant == previous.peace_conference_participant
            },
            |country| CountryRow {
                id: country.id,
                canonical_slot: country.canonical_slot,
                tag: engine_allocation::owned_vec(engine_allocation::copy_vec(
                    country.tag.as_bytes(),
                )),
                political_power_raw: country.political_power_raw,
                command_power_raw: country.command_power_raw,
                stability_raw: country.stability_raw,
                war_support_raw: country.war_support_raw,
                convoys_raw: country.convoys_raw,
                peace_conference_participant: country.peace_conference_participant,
                manpower_residual: country.manpower_residual,
                border_land_doctrine_level: replay_data::rows::Recorded::Value(
                    country.border_land_doctrine_level,
                ),
            },
        ),
        scalar_table::<tables::CountryLinks, _>(
            projection.as_deref_mut(),
            captured.links_result,
            &captured.links,
            |link| u128::from(link.id),
            |link| CountryLinkRow {
                id: link.id,
                canonical_slot: link.canonical_slot,
            },
        ),
        project_table::<tables::Provinces, _>(
            projection.as_deref_mut(),
            captured.provinces_result,
            &captured.provinces.rows,
            |province| u128::from(province.id),
            |province, previous| {
                province.id == previous.id
                    && province.state == previous.state
                    && province.owner == previous.owner
                    && province.controller == previous.controller
                    && province.victory_points == previous.victory_points
                    && province.fort_positive == previous.fort_positive
                    && province.move_gate == previous.move_gate
                    && province.port_sea == previous.port_sea
                    && replay_data::rows::Recorded::Value(province.fort_bunker)
                        == previous.fort_bunker
                    && previous.selected_areas
                        == replay_data::rows::Recorded::Value(replay_data::rows::Retired)
                    && previous.attack
                        == replay_data::rows::Recorded::Value(replay_data::rows::Witnessed(None))
                    && previous.controller_area
                        == replay_data::rows::Recorded::Value(province.controller_area)
                    && previous.owner_area
                        == replay_data::rows::Recorded::Value(province.owner_area)
                    && area_node_equal(&captured.provinces.area_nodes, province, previous)
            },
            |province| ProvinceRow {
                id: province.id,
                state: province.state,
                owner: province.owner,
                controller: province.controller,
                victory_points: province.victory_points,
                fort_positive: province.fort_positive,
                move_gate: province.move_gate,
                port_sea: province.port_sea,
                fort_bunker: replay_data::rows::Recorded::Value(province.fort_bunker),
                selected_areas: replay_data::rows::Recorded::Value(replay_data::rows::Retired),
                attack: replay_data::rows::Recorded::Value(replay_data::rows::Witnessed(None)),
                controller_area: replay_data::rows::Recorded::Value(province.controller_area),
                owner_area: replay_data::rows::Recorded::Value(province.owner_area),
                area_node: replay_data::rows::Recorded::Value(area_node(
                    &captured.provinces.area_nodes,
                    province,
                )),
            },
        ),
        state_table(captured, projection.as_deref_mut()),
        scalar_table::<tables::Divisions, _>(
            projection.as_deref_mut(),
            captured.divisions_result,
            &captured.divisions,
            |division| u128::from(division.id),
            |division| DivisionRow {
                id: division.id,
                roster_owner: division.roster_owner,
                logical_owner: division.logical_owner,
                expeditionary_owner: division.expeditionary_owner,
                province: division.province,
                template: division.template,
                hit_points: division.hit_points,
                organisation: division.organisation,
                orders_group: division.orders_group,
                reveal_skip: division.reveal_skip,
                theatre: replay_data::rows::Recorded::Value(division.theatre),
            },
        ),
        scalar_table::<tables::WarRelations, _>(
            projection.as_deref_mut(),
            captured.wars_result,
            &captured.wars,
            |war| (u128::from(war.first_country) << 32) | u128::from(war.second_country),
            |war| WarRelationRow {
                first_country: war.first_country,
                second_country: war.second_country,
                start_hour: war.start_hour,
                end_hour: war.end_hour,
                cancel: war.cancel,
                first_casualties: war.first_casualties,
                second_casualties: war.second_casualties,
                first_unknown_casualties: war.first_unknown_casualties,
                second_unknown_casualties: war.second_unknown_casualties,
                first_was_instigator: war.first_was_instigator,
            },
        ),
        faction_table(captured).into(),
        scalar_table::<tables::FactionMembers, _>(
            projection,
            captured.faction_members_result,
            &captured.faction_members,
            |member| u128::from(member.country),
            |member| FactionMemberRow {
                country: member.country,
                faction: member.faction,
                ordinal: member.ordinal,
            },
        ),
    ]
}

fn convert_with_helper(
    captured: &Captured,
    clock: &Clock<&[u8]>,
    conversion: &mut SpoolConversion<'_, '_>,
    split: HelperSplit<'_>,
    tables: &mut [TableInput; TABLE_COUNT],
    rounded: &mut [bool; TABLE_COUNT],
    costs: &mut collector_capture::pack_conversion::HourCosts,
    (span, helper_steps): (
        collector_workers::spool_phases::Span<'static>,
        &Steps<impl PhaseObserver + Sync>,
    ),
) {
    use collector_workers::spool_phases::Phase;
    struct Converted {
        map: Option<[TableInput; 10]>,
        packs: [Option<TableInput>; TABLE_COUNT],
        costs: collector_capture::pack_conversion::HourCosts,
    }
    fn take_in(
        converted: &std::sync::Mutex<Converted>,
        map: Option<[TableInput; 10]>,
        packs: &mut [Option<TableInput>; TABLE_COUNT],
        costs: Option<&collector_capture::pack_conversion::HourCosts>,
    ) {
        let mut converted = converted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if map.is_some() {
            converted.map = map;
        }
        for (destination, value) in converted.packs.iter_mut().zip(packs) {
            if let Some(value) = value.take() {
                *destination = Some(value);
            }
        }
        if let Some(costs) = costs {
            converted.costs.merge(costs);
        }
    }
    let projection = conversion
        .projection
        .as_ref()
        .map(|projection| **projection);
    let hour = clock.hour;
    let view =
    // SAFETY: The spool joins all converters before reusing the frame and gives each pack one
    // queue owner.
    unsafe { captured.extended.helper_view() };
    let map = &captured.map;
    let context = collector_memory::terminal::context();
    let SpoolConversion {
        variables_baseline,
        variables_scratch,
        characters,
        lexical,
        intel,
        projection: own_projection,
        helper: _,
    } = conversion;
    let lent = std::sync::Mutex::new(collector_capture::extended::LentCaches {
        characters: characters.take(),
        intel: intel.take(),
        variables_baseline: *variables_baseline,
        variables_scratch: Some(&mut **variables_scratch),
    });
    let mut spare_scratch = ScriptVariableComparison::default();
    let mut conversion = SpoolConversion {
        variables_baseline: Default::default(),
        variables_scratch: &mut spare_scratch,
        characters: None,
        lexical: lexical.as_deref_mut(),
        intel: None,
        projection: own_projection.as_deref_mut(),
        helper: None,
    };
    let converted = std::sync::Mutex::new(Converted {
        map: None,
        packs: [const { None }; TABLE_COUNT],
        costs: collector_capture::pack_conversion::HourCosts::EMPTY,
    });
    let queue = split.plan.queue();
    let measure_tables = costs.measure_tables();
    let helper = |index: usize| {
        let started = std::time::Instant::now();
        let _phase = collector_memory::terminal::enter(collector_memory::terminal::Phase::Spool);
        collector_memory::terminal::set_context(context);
        let mut projection = projection;
        let mut costs = collector_capture::pack_conversion::HourCosts::of(index + 1);
        costs.set_measure_tables(measure_tables);
        let mut packs = [const { None }; TABLE_COUNT];
        let span =
        // SAFETY: This worker records phases on the counters assigned to its spool role.
        unsafe { helper_steps.span(Phase::ConvertCore) };
        let mut map = (index == 0).then(|| crate::map_spool::table_inputs(map, projection.as_mut()));
        let span = span.switch(Phase::ConvertPacks);
        // SAFETY: This conversion belongs to the joined spool round and uses its shared queue.
        unsafe {
            view.convert_queued(
                &queue,
                hour,
                projection.as_mut(),
                &lent,
                &mut packs,
                &mut costs,
            )
        };
        if let Some(map) = map.as_mut() {
            for value in map.iter_mut() {
                value.round_to_display();
            }
        }
        for value in packs.iter_mut().flatten() {
            value.round_to_display();
        }
        costs.thread(started);
        span.finish();
        take_in(&converted, map, &mut packs, Some(&costs));
        collector_workers::private_heap::PRIVATE_HEAP.maybe_flush_thread_cache();
    };
    let own = || {
        let started = std::time::Instant::now();
        let conversion = &mut conversion;
        let core = core_tables(captured, clock, conversion.projection.as_deref_mut());
        for (destination, value) in tables.iter_mut().zip(core) {
            *destination = value;
        }
        tables[TableId::BorderConflicts.index()] = border_conflicts_table(captured).into();
        let span = span.switch(Phase::ConvertPacks);
        // SAFETY: The spool owns the frame and skips any packs on loan to its joined helpers.
        unsafe {
            captured
                .extended
                .insert_tables(clock.hour, tables, conversion, true, costs)
        };
        let mut packs = [const { None }; TABLE_COUNT];
        // SAFETY: This conversion belongs to the joined spool round and uses its shared queue.
        unsafe {
            view.convert_queued(
                &queue,
                hour,
                conversion.projection.as_deref_mut(),
                &lent,
                &mut packs,
                costs,
            )
        };
        for value in packs.iter_mut().flatten() {
            value.round_to_display();
        }
        costs.thread(started);
        take_in(&converted, None, &mut packs, None);
        span.switch(Phase::HelperWait)
    };
    // SAFETY: The caller's single spool round owns each selected helper until it joins.
    unsafe { split.helpers.join_some(split.plan.helpers(), &helper, own) }.finish();
    let Converted {
        map,
        packs,
        costs: helper_costs,
    } = converted
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(map) = map {
        let start = TableId::Players.index();
        for (offset, (destination, value)) in tables[start..].iter_mut().zip(map).enumerate() {
            *destination = value;
            rounded[start + offset] = true;
        }
    }
    for (index, (destination, value)) in tables.iter_mut().zip(packs).enumerate() {
        if let Some(value) = value {
            *destination = value;
            rounded[index] = true;
        }
    }
    costs.merge(&helper_costs);
    captured.extended.refuse_failed_ordinary(tables);
}

fn border_conflicts_outcome(provinces: Outcome, conflicts: Outcome) -> Outcome {
    match (provinces, conflicts) {
        (Outcome::Unavailable { reason }, _) | (_, Outcome::Unavailable { reason }) => {
            Outcome::Unavailable { reason }
        }
        (Outcome::Truncated { unread_rows, .. }, conflicts) => Outcome::Truncated {
            len: conflicts.len(),
            unread_rows: unread_rows.max(1).saturating_add(match conflicts {
                Outcome::Truncated { unread_rows, .. } => unread_rows,
                _ => 0,
            }),
        },
        (Outcome::Rows { .. }, conflicts) => conflicts,
    }
}

fn border_conflicts_table(captured: &Captured) -> TableView {
    let province = &captured.provinces;
    let outcome =
        border_conflicts_outcome(captured.provinces_result, province.conflict_walk.outcome);
    let Some(groups) = province.groups.get(..province.conflict_walk.groups_len) else {
        return unavailable("border conflict group arena length invalid");
    };
    let list = |r: &engine_native::cprovince::ConflictRow| {
        r.groups_start
            .checked_add(r.groups_len)
            .and_then(|end| groups.get(r.groups_start..end))
    };
    let rows = &province.conflicts[..outcome.len().min(province.conflicts.len())];
    if rows.iter().any(|r| list(r).is_none()) {
        return unavailable("border conflict groups outside captured arena");
    }
    table::<tables::BorderConflicts, _>(outcome, &province.conflicts, |r| BorderConflictRow {
        province: r.province,
        groups: engine_allocation::owned_vec(engine_allocation::copy_vec(list(r).unwrap())),
    })
}

const NOT_ACQUIRED: &str = "table was not acquired";

fn unavailable_tables(reason: &'static str) -> [TableInput; TABLE_COUNT] {
    std::array::from_fn(|index| {
        TableInput::Sampled(match retired_reason(TableId::ALL[index]) {
            Some(retired) => unavailable(retired),
            None => unavailable(reason),
        })
    })
}

fn retired_reason(table: TableId) -> Option<&'static str> {
    static REASONS: std::sync::OnceLock<[Option<String>; TABLE_COUNT]> = std::sync::OnceLock::new();
    REASONS.get_or_init(|| std::array::from_fn(|index| TableId::ALL[index].retired_refusal()))[table.index()]
    .as_deref()
}










