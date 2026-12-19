use super::super::{DATE, read_blocks};
use super::{
    Block, Country, Diplomacy, FIRST_COUNTRY, FixedToken, Game, PacketHour, RELATION_STATUS,
    Recorded, Result, Rva, SECOND_COUNTRY, STATUS_OWNER, SliceReadRow, Snapshot, TableId,
    TableRows, WAR, canonical_slot, crelation, diplomacy, status,
};
use engine_native_memory::cpdx_array::Array;
use engine_native_parts::autonomy_state_definition;
use rayon::prelude::*;
use replay_data::rows::{
    RelationLinkRow, RelationOpinionRow, RelationTupleRow, SubjectRow, TransportSubjectAccess,
    WarLendLeaseHistoryRow, ZeroSubjectInputs,
};
use std::collections::{HashMap, HashSet};

const AUTONOMY_STATE: Rva = Rva(0x436e5f0);
pub(in crate::native::game) const SUBJECT: Rva = Rva(0x4374d88);
const AUTONOMY: usize = 0x50;
const AUTONOMY_RATIO: usize = 0x58;
const ATTACHE: usize = 0x200;
const INDUSTRY_SENT: usize = 0x230;
const FUEL_SENT: usize = 0x238;
const INDUSTRY_RECEIVED: usize = 0x240;
const FUEL_RECEIVED: usize = 0x248;
pub(in crate::native::game) const STATUS_SUBJECT: usize = 0x278;
pub(in crate::native::game) const MILITARY_ACCESS: usize = 0x290;
const DOCKING_RIGHTS: usize = 0x2a0;
const AIR_BASE_ACCESS: usize = 0x2b0;
const OPINION: usize = 0x2f0;
type Status = Block<{ OPINION + 4 }>;

fn relation_type(kind: FixedToken) -> Result<Rva> {
    use FixedToken::*;
    Ok(match kind {
        NavalBlockadeRelation => Rva(0x4496758),
        AirBaseAccessRelation => Rva(0x4496330),
        OfferAirBaseAccessRelation => Rva(0x4496400),
        GuaranteeRelation => Rva(0x4374a48),
        MilitaryAccessRelation => Rva(0x4374638),
        ImproveRelationsRelation => Rva(0x43747d8),
        NonAggressionPactRelation => Rva(0x4374b18),
        OfferMilitaryAccessRelation => Rva(0x4374708),
        SubjectRelation => SUBJECT,
        BoostPartyPopularityRelation => Rva(0x4374978),
        LendLeaseRelation => Rva(0x4374be8),
        EmbargoRelation => Rva(0x4374ee8),
        EquipmentPurchaseRelation => Rva(0x43a7cf0),
        MarketAccessRightsRelation => Rva(0x43a7dd8),
        WarRelation => WAR,
        AttacheRelation => Rva(0x43748a8),
        DockingRightsRelation => Rva(0x4496588),
        OfferDockingRightsRelation => Rva(0x4496658),
        LicenceProductionAccessRelation => Rva(0x4374568),
        _ => return Err("unclassified native diplomatic relation"),
    })
}

#[derive(Default)]
struct Rows {
    opinions: Vec<RelationOpinionRow>,
    lists: Vec<Serialized>,
    histories: Vec<WarLendLeaseHistoryRow>,
}

struct Serialized {
    owner: Country,
    target: u32,
    header: [u8; 16],
}

impl Rows {
    fn append(&mut self, other: Self) {
        self.opinions.extend(other.opinions);
        self.lists.extend(other.lists);
        self.histories.extend(other.histories);
    }

    fn history(&mut self, country: u32, target: u32, body: &Status) -> Result<()> {
        let row = WarLendLeaseHistoryRow {
            country,
            target,
            industry_sent: body.field(INDUSTRY_SENT)?,
            fuel_sent: body.field(FUEL_SENT)?,
            industry_received: body.field(INDUSTRY_RECEIVED)?,
            fuel_received: body.field(FUEL_RECEIVED)?,
        };
        if row.industry_sent != 0
            || row.fuel_sent != 0
            || row.industry_received != 0
            || row.fuel_received != 0
        {
            self.histories.push(row);
        }
        Ok(())
    }
}

impl Game {
    pub(super) fn subject_inputs(
        &self,
        pointer: usize,
        target: u32,
        links: &[u32],
    ) -> Result<ZeroSubjectInputs> {
        if pointer == 0 {
            return Ok(ZeroSubjectInputs::default());
        }
        let kind = self.field(pointer, crelation::TYPE_ID)?;
        let parties = if kind == engine_sites::proven(FixedToken::SubjectRelation)? {
            self.check(pointer, SUBJECT, "native access subject type mismatch")?;
            let first = self.field::<u32>(pointer, FIRST_COUNTRY)?;
            let matches = first == target
                || (first != 0
                    && target != 0
                    && canonical_slot(links, first)? == canonical_slot(links, target)?);
            let second = if matches {
                None
            } else {
                Some(self.field(pointer, SECOND_COUNTRY)?)
            };
            Some([Some(first), second])
        } else {
            None
        };
        Ok(ZeroSubjectInputs {
            relation_type: Some(kind),
            parties,
        })
    }
}

impl Diplomacy<'_> {
    pub(super) fn relations(&self, hour: i32, snapshot: &mut Snapshot) {
        let mut subjects = HashMap::new();
        match self.relation_links(&mut subjects) {
            Ok(links) => {
                snapshot.tables.push(links);
                snapshot.record(TableId::Subjects, self.subjects(subjects));
            }
            Err(reason) => {
                snapshot.unavailable.extend([
                    (TableId::RelationLinks, reason),
                    (TableId::Subjects, reason),
                ]);
            }
        }
        let result = self
            .countries
            .par_iter()
            .map(|&(country, diplomacy)| self.relation_matrix(country, diplomacy))
            .try_reduce(Rows::default, |mut rows, part| {
                rows.append(part);
                Ok(rows)
            });
        let mut rows = match result {
            Ok(rows) => rows,
            Err(reason) => {
                snapshot.unavailable.extend([
                    (TableId::RelationOpinions, reason),
                    (TableId::RelationTuples, reason),
                    (TableId::WarLendLeaseHistories, reason),
                ]);
                return;
            }
        };
        rows.opinions
            .sort_unstable_by_key(|row| (row.owner_country, row.target_country));
        rows.histories
            .sort_unstable_by_key(|row| (row.country, row.target));
        snapshot
            .tables
            .push(TableRows::WarLendLeaseHistories(rows.histories));
        for (table, result) in [
            (
                TableId::RelationOpinions,
                Ok(TableRows::RelationOpinions(rows.opinions)),
            ),
            (TableId::RelationTuples, self.relation_tuples(rows.lists)),
        ] {
            if result.is_ok() {
                snapshot
                    .reads
                    .extend(self.countries.iter().map(|(country, _)| SliceReadRow {
                        table: table.index() as u32,
                        owner: country.id,
                        sample_hour: hour,
                    }));
            }
            snapshot.record(table, result);
        }
    }

    fn relation_matrix(&self, owner: Country, diplomacy: usize) -> Result<Rows> {
        let game = self.game;
        let matrix = game.slots(diplomacy, diplomacy::RELATIONS)?;
        let mut rows = Rows::default();
        let expected = game.site(RELATION_STATUS)?;
        read_blocks(game.pid, &matrix, |index, _, body: Status| {
            let target = body.field::<u32>(status::TARGET_COUNTRY)?;
            if body.pointer(0)? != expected || body.pointer(STATUS_OWNER)? != diplomacy {
                return Err("native relation status or owner mismatch");
            }
            if index == 0 {
                rows.history(owner.id, target, &body)?;
                return Ok(());
            }
            if self.slot(target)? != index as u32 {
                return Err("native relation target differs from matrix slot");
            }
            rows.history(owner.id, target, &body)?;
            let opinion = body.field(OPINION)?;
            if opinion != 0 {
                rows.opinions.push(RelationOpinionRow {
                    owner_country: owner.id,
                    target_country: target,
                    opinion,
                });
            }
            if body.field::<u32>(status::SERIALIZABLE_RELATION_COUNT)? != 0 {
                rows.lists.push(Serialized {
                    owner,
                    target,
                    header: body.field(status::SERIALIZABLE_RELATIONS)?,
                });
            }
            Ok(())
        })?;
        Ok(rows)
    }

    fn relation_links(&self, subjects: &mut HashMap<usize, Vec<u32>>) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(owner, diplomacy) in self.countries {
            rows.push(RelationLinkRow {
                country: owner.id,
                target_index: owner.canonical_slot,
                links: 0,
                transport_subject: Recorded::Value(Some(TransportSubjectAccess {
                    sample_hour: PacketHour::Host,
                    complete_owner: true,
                    target_raw: None,
                    subject: None,
                })),
            });
            for other in self.link_targets(owner, diplomacy, subjects)? {
                let pair = self.pair(diplomacy, other)?;
                let body = Status::read(self.game, pair)?;
                rows.push(self.relation_link(
                    owner,
                    other,
                    body.field(status::TARGET_COUNTRY)?,
                    &body,
                )?);
            }
        }
        rows.sort_unstable_by_key(|row| (row.country, row.target_index));
        Ok(TableRows::RelationLinks(rows))
    }

    fn link_targets(
        &self,
        owner: Country,
        diplomacy: usize,
        subjects: &mut HashMap<usize, Vec<u32>>,
    ) -> Result<HashSet<u32>> {
        let mut targets = HashSet::new();
        for pointer in self.game.pointers(diplomacy, diplomacy::OWNED_RELATIONS)? {
            let object = Block::<{ SECOND_COUNTRY + 4 }>::read(self.game, pointer)?;
            let token = FixedToken::row(object.field(crelation::TYPE_ID)?);
            if token == Some(FixedToken::SubjectRelation) {
                subjects
                    .entry(pointer)
                    .or_default()
                    .push(owner.canonical_slot);
            }
            if !matches!(
                token,
                Some(
                    FixedToken::SubjectRelation
                        | FixedToken::AttacheRelation
                        | FixedToken::MilitaryAccessRelation
                        | FixedToken::OfferMilitaryAccessRelation
                        | FixedToken::AirBaseAccessRelation
                        | FixedToken::OfferAirBaseAccessRelation
                        | FixedToken::DockingRightsRelation
                        | FixedToken::OfferDockingRightsRelation
                )
            ) {
                continue;
            }
            let first = object.field::<u32>(FIRST_COUNTRY)?;
            let second = object.field::<u32>(SECOND_COUNTRY)?;
            if first == 0 || second == 0 {
                continue;
            }
            let first = self.slot(first)?;
            let second = self.slot(second)?;
            let target = if first == owner.canonical_slot {
                second
            } else if second == owner.canonical_slot {
                first
            } else {
                return Err("native diplomatic access does not include owner");
            };
            if target != owner.canonical_slot {
                targets.insert(target);
            }
        }
        Ok(targets)
    }

    fn relation_link(
        &self,
        owner: Country,
        target_index: u32,
        raw: u32,
        status: &Status,
    ) -> Result<RelationLinkRow> {
        let mut links = 0;
        for (offset, flag) in [
            (ATTACHE, RelationLinkRow::ATTACHE),
            (AIR_BASE_ACCESS, RelationLinkRow::AIR_BASE_ACCESS),
            (MILITARY_ACCESS, RelationLinkRow::MILITARY_ACCESS),
            (DOCKING_RIGHTS, RelationLinkRow::DOCKING_RIGHTS),
        ] {
            if status.pointer(offset)? != 0 {
                links |= flag;
            }
        }
        let subject =
            self.game
                .subject_inputs(status.pointer(STATUS_SUBJECT)?, raw, &self.links)?;
        Ok(RelationLinkRow {
            country: owner.id,
            target_index,
            links,
            transport_subject: Recorded::Value(Some(TransportSubjectAccess {
                sample_hour: PacketHour::Host,
                complete_owner: false,
                target_raw: Some(raw),
                subject: Some(subject),
            })),
        })
    }

    fn relation_tuples(&self, lists: Vec<Serialized>) -> Result<TableRows> {
        let mut rows = Vec::new();
        for list in lists {
            let array = Array::from_header(list.header, 8)
                .ok_or("invalid native serializable relation list")?;
            for (ordinal, object) in self.game.read_slots(array)?.into_iter().enumerate() {
                if let Some(row) = self.relation_tuple(list.owner, list.target, ordinal, object)? {
                    rows.push(row);
                }
            }
        }
        rows.sort_unstable_by_key(|row| {
            (
                row.owner_country,
                row.target_country,
                row.type_id,
                row.ordinal,
            )
        });
        Ok(TableRows::RelationTuples(rows))
    }

    fn relation_tuple(
        &self,
        owner: Country,
        target: u32,
        ordinal: usize,
        pointer: usize,
    ) -> Result<Option<RelationTupleRow>> {
        let game = self.game;
        let header = Block::<{ crelation::RETIRED + 1 }>::read(game, pointer)?;
        let type_id = header.field(crelation::TYPE_ID)?;
        let token = FixedToken::row(type_id).ok_or("unknown native diplomatic relation")?;
        if engine_sites::proven(token)? != type_id
            || header.pointer(0)? != game.site(relation_type(token)?)?
        {
            return Err("native relation type mismatch");
        }
        if matches!(token, FixedToken::WarRelation | FixedToken::SubjectRelation) {
            return Ok(None);
        }
        let first_country = header.field(FIRST_COUNTRY)?;
        let second_country = header.field(SECOND_COUNTRY)?;
        self.slot(second_country)?;
        if self.slot(first_country)? != owner.canonical_slot {
            return Err("native diplomatic relation endpoints mismatch");
        }
        if header.pointer(crelation::START_DATE)? != game.site(DATE)?
            || header.pointer(crelation::END_HOUR - 8)? != game.site(DATE)?
        {
            return Err("native diplomatic relation date mismatch");
        }
        let start_hour = header.field(crelation::START_HOUR)?;
        let end_hour = header.field(crelation::END_HOUR)?;
        let cancel = header.field(crelation::CANCEL)?;
        Ok(Some(RelationTupleRow {
            owner_country: owner.id,
            target_country: target,
            type_id,
            ordinal: ordinal
                .try_into()
                .map_err(|_| "native relation ordinal exceeds recording format")?,
            first_country,
            second_country,
            start_hour,
            end_hour,
            cancel,
            retired: header.field(crelation::RETIRED)?,
        }))
    }

    fn subjects(&self, owned: HashMap<usize, Vec<u32>>) -> Result<TableRows> {
        let game = self.game;
        let mut rows = Vec::new();
        for (pointer, owners) in owned {
            let header = Block::<{ AUTONOMY_RATIO + 8 }>::read(game, pointer)?;
            if header.pointer(0)? != game.site(SUBJECT)?
                || header.field::<u32>(crelation::TYPE_ID)?
                    != engine_sites::proven(FixedToken::SubjectRelation)?
            {
                return Err("native subject relation type mismatch");
            }
            let overlord = header.field(FIRST_COUNTRY)?;
            let subject = header.field(SECOND_COUNTRY)?;
            let (first, first_root) = self.country(overlord)?;
            let (second, second_root) = self.country(subject)?;
            let first_pair = self.pair(first_root, second.canonical_slot)?;
            let second_pair = self.pair(second_root, first.canonical_slot)?;
            let installed = [
                game.pointer(first_pair, STATUS_SUBJECT)? == pointer,
                game.pointer(second_pair, STATUS_SUBJECT)? == pointer,
            ];
            if header.0[crelation::RETIRED] != 0 && installed == [false, false] {
                continue;
            }
            if first.canonical_slot == second.canonical_slot
                || installed != [true, true]
                || owners.len() != 2
                || !owners.contains(&first.canonical_slot)
                || !owners.contains(&second.canonical_slot)
            {
                return Err("native subject relation disagrees with owners");
            }
            self.check_occurrences(first_pair, pointer, true)?;
            self.check_occurrences(second_pair, pointer, false)?;
            let state = header.pointer(AUTONOMY)?;
            game.check(
                state,
                AUTONOMY_STATE,
                "native subject autonomy state type mismatch",
            )?;
            rows.push(SubjectRow {
                overlord,
                subject,
                start_hour: header.field(crelation::START_HOUR)?,
                end_hour: header.field(crelation::END_HOUR)?,
                cancel: header.field(crelation::CANCEL)?,
                autonomy_ratio: header.field(AUTONOMY_RATIO)?,
                state: game.text(state + autonomy_state_definition::NAME)?,
            });
        }
        rows.sort_unstable_by_key(|row| (row.overlord, row.subject));
        Ok(TableRows::Subjects(rows))
    }
}
