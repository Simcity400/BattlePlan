
use crate::directed_war_derive::ReceiverWars;
use replay_data::{
    rows::DirectedWarContext, rows::DirectedWars, rows::ReservedReverseVisibilityInputs,
    rows::tables,
};
use replay_frame::frame::DecodedFrame;
use std::collections::HashMap;
use std::sync::OnceLock;

type Fact<T> = Result<T, String>;

#[derive(Default)]
struct DerivedIndex {
    slots: HashMap<u32, Fact<ReceiverWars>>,
}

pub struct OwnerLookup<'a> {
    frame: &'a DecodedFrame,
    links: OnceLock<Fact<(HashMap<u32, Result<u32, &'static str>>, bool)>>,
    countries: OnceLock<Fact<HashMap<u32, Result<i32, &'static str>>>>,
    packets: OnceLock<Option<HashMap<u32, usize>>>,
    derived: OnceLock<Fact<DerivedIndex>>,
}

impl<'a> OwnerLookup<'a> {
    pub fn new(frame: &'a DecodedFrame) -> Self {
        Self {
            frame,
            links: OnceLock::new(),
            countries: OnceLock::new(),
            packets: OnceLock::new(),
            derived: OnceLock::new(),
        }
    }

    fn links_index(&self) -> Result<&(HashMap<u32, Result<u32, &'static str>>, bool), String> {
        match self.links.get_or_init(|| {
            let rows = self
                .frame
                .complete::<tables::CountryLinks>()
                .map_err(|e| e.to_string())?;
            let ascending = rows.windows(2).all(|pair| pair[0].id < pair[1].id);
            let mut map: HashMap<u32, Result<u32, &'static str>> =
                HashMap::with_capacity(rows.len());
            for row in rows {
                map.entry(row.id)
                    .and_modify(|entry| *entry = Err("directed-war raw country link duplicated"))
                    .or_insert(Ok(row.canonical_slot));
            }
            Ok((map, ascending))
        }) {
            Ok(index) => Ok(index),
            Err(reason) => Err(reason.clone()),
        }
    }

    fn canonical(&self, raw: u32) -> Fact<u32> {
        if raw == 0 {
            return Ok(0);
        }
        let (map, _) = self.links_index()?;
        match map.get(&raw) {
            Some(Ok(slot)) => Ok(*slot),
            Some(Err(reason)) => Err((*reason).into()),
            None => Err("directed-war raw country link missing".into()),
        }
    }

    fn countries_index(&self) -> Result<&HashMap<u32, Result<i32, &'static str>>, String> {
        match self.countries.get_or_init(|| {
            let rows = self
                .frame
                .complete::<tables::Countries>()
                .map_err(|e| e.to_string())?;
            let mut map: HashMap<u32, Result<i32, &'static str>> =
                HashMap::with_capacity(rows.len());
            for row in rows {
                map.entry(row.canonical_slot)
                    .and_modify(|entry| {
                        *entry = Err("directed-war receiver Countries row duplicated")
                    })
                    .or_insert(Ok(row.id as i32));
            }
            Ok(map)
        }) {
            Ok(index) => Ok(index),
            Err(reason) => Err(reason.clone()),
        }
    }

    fn recorded_packet(&self, actual_raw_id: i32) -> Option<&'a DirectedWars> {
        let map = self.packets.get_or_init(|| {
            let rows = self.frame.complete::<tables::CountryCounterInputs>().ok()?;
            let mut map = HashMap::with_capacity(rows.len());
            for (idx, row) in rows.iter().enumerate() {
                if let Ok(Some(_)) =
                    row.directed_wars.require("CountryCounterInputs.directed_wars")
                {
                    map.entry(row.country).or_insert(idx);
                }
            }
            Some(map)
        });
        let &idx = map.as_ref()?.get(&(actual_raw_id as u32))?;
        self.frame
            .complete::<tables::CountryCounterInputs>()
            .ok()?
            .get(idx)?
            .directed_wars
            .require("CountryCounterInputs.directed_wars")
            .ok()?
            .as_ref()
    }

    fn derived_wars(&self, receiver_slot: u32) -> Fact<ReceiverWars> {
        if receiver_slot == 0 {
            return Err("derived direct wars need a positive receiver".into());
        }
        let index = match self.derived.get_or_init(|| {
            let wars = self
                .frame
                .complete::<tables::WarRelations>()
                .map_err(|error| error.to_string())?;
            let (link_map, ascending) = self.links_index()?;
            if !*ascending {
                return Err("CountryLinks rows are not in ascending raw-id order".into());
            }
            let slot_of = |raw: u32| link_map.get(&raw).and_then(|r| r.ok());
            let mut per_slot: HashMap<u32, Result<Vec<u32>, String>> = HashMap::new();
            for row in wars {
                let s1 = slot_of(row.first_country);
                let s2 = slot_of(row.second_country);
                if let Some(a) = s1 {
                    let entry = per_slot.entry(a).or_insert_with(|| Ok(Vec::new()));
                    if let Ok(targets) = entry {
                        match s2 {
                            None => {
                                *entry = Err(format!(
                                    "WarRelations names country {}, which CountryLinks lacks",
                                    row.second_country
                                ));
                            }
                            Some(b) if b == a => {
                                *entry = Err(format!(
                                    "WarRelations joins country slot {a} to itself"
                                ));
                            }
                            Some(0) => {
                                *entry = Err(format!(
                                    "WarRelations links country {} to the reserved slot",
                                    row.second_country
                                ));
                            }
                            Some(b) => targets.push(b),
                        }
                    }
                }
                if let Some(b) = s2
                    && s1 != Some(b)
                {
                    let entry = per_slot.entry(b).or_insert_with(|| Ok(Vec::new()));
                    if let Ok(targets) = entry {
                        match s1 {
                            None => {
                                *entry = Err(format!(
                                    "WarRelations names country {}, which CountryLinks lacks",
                                    row.first_country
                                ));
                            }
                            Some(0) => {
                                *entry = Err(format!(
                                    "WarRelations links country {} to the reserved slot",
                                    row.first_country
                                ));
                            }
                            Some(a) => targets.push(a),
                        }
                    }
                }
            }
            let mut slots = HashMap::with_capacity(per_slot.len());
            for (slot, res) in per_slot {
                let built = res.map(|mut targets| {
                    targets.sort_unstable();
                    targets.dedup();
                    ReceiverWars::from_sorted_targets(slot, targets)
                });
                slots.insert(slot, built);
            }
            Ok(DerivedIndex { slots })
        }) {
            Ok(index) => index,
            Err(reason) => return Err(reason.clone()),
        };
        match index.slots.get(&receiver_slot) {
            Some(res) => res.clone(),
            None => Ok(ReceiverWars::from_sorted_targets(receiver_slot, Vec::new())),
        }
    }

    pub fn owner<'r>(&'r self, receiver_raw: u32) -> Fact<Owner<'r>> {
        let canonical_slot = self.canonical(receiver_raw)?;
        let actual_raw_id = if canonical_slot == 0 {
            0
        } else {
            let map = self.countries_index()?;
            match map.get(&canonical_slot) {
                Some(Ok(id)) => *id,
                Some(Err(reason)) => return Err((*reason).into()),
                None => return Err("directed-war receiver Countries row missing".into()),
            }
        };
        Ok(Owner {
            frame: self.frame,
            lookup: Some(self),
            actual_raw_id,
            canonical_slot,
            context: OnceLock::new(),
        })
    }
}

enum Context<'a> {
    Positive(DirectedWarContext<'a>),
    Derived(ReceiverWars),
    ActualZero(&'a ReservedReverseVisibilityInputs),
}

impl Context<'_> {
    fn pointer_active(&self, target_slot: u32) -> Fact<bool> {
        match self {
            Self::Positive(context) => context.pointer_active(target_slot),
            Self::Derived(wars) => Ok(wars.pointer_active(target_slot)),
            Self::ActualZero(packet) => {
                let cell=packet.cells.get(target_slot as usize).and_then(Option::as_ref)
                    .ok_or("ReservedCountryNaming.reverse_visibility cell capture refused or outside observed matrix")?;
                match cell
                    .war
                    .ok_or("ReservedCountryNaming.reverse_visibility war capture refused")?
                {
                    [0, 0] => Ok(false),
                    [1, retired] => Ok(retired == 0),
                    _ => {
                        Err("ReservedCountryNaming.reverse_visibility war presence invalid".into())
                    }
                }
            }
        }
    }
}

pub struct Owner<'a> {
    frame: &'a DecodedFrame,
    lookup: Option<&'a OwnerLookup<'a>>,
    actual_raw_id: i32,
    canonical_slot: u32,
    context: OnceLock<Fact<Context<'a>>>,
}

fn canonical(frame: &DecodedFrame, raw: u32) -> Fact<u32> {
    if raw == 0 {
        return Ok(0);
    }
    let mut rows = frame
        .complete::<tables::CountryLinks>()
        .map_err(|e| e.to_string())?
        .iter()
        .filter(|row| row.id == raw);
    let row = rows.next().ok_or("directed-war raw country link missing")?;
    if rows.next().is_some() {
        return Err("directed-war raw country link duplicated".into());
    }
    Ok(row.canonical_slot)
}

impl<'a> Owner<'a> {
    pub fn new(frame: &'a DecodedFrame, receiver_raw: u32) -> Fact<Self> {
        let canonical_slot = canonical(frame, receiver_raw)?;
        let actual_raw_id = if canonical_slot == 0 {
            0
        } else {
            let mut rows = frame
                .complete::<tables::Countries>()
                .map_err(|e| e.to_string())?
                .iter()
                .filter(|row| row.canonical_slot == canonical_slot);
            let row = rows
                .next()
                .ok_or("directed-war receiver Countries row missing")?;
            if rows.next().is_some() {
                return Err("directed-war receiver Countries row duplicated".into());
            }
            row.id as i32
        };
        Ok(Self {
            frame,
            lookup: None,
            actual_raw_id,
            canonical_slot,
            context: OnceLock::new(),
        })
    }

    fn admit(&self) -> Fact<Context<'a>> {
        if self.canonical_slot == 0 {
            let rows = self
                .frame
                .complete::<tables::ReservedCountryNaming>()
                .map_err(|e| e.to_string())?;
            let [row] = rows else {
                return Err(
                    "directed-war actual-zero naming singleton missing or duplicated".into(),
                );
            };
            let packet = row
                .reverse_visibility
                .require("ReservedCountryNaming.reverse_visibility")?
                .as_ref()
                .ok_or("ReservedCountryNaming.reverse_visibility capture refused")?;
            if !packet.sample_hour.fresh_at(self.frame.hour) {
                return Err("ReservedCountryNaming.reverse_visibility sample hour mismatch".into());
            }
            if packet.cells.len() > 65_536 {
                return Err(
                    "ReservedCountryNaming.reverse_visibility matrix domain invalid".into(),
                );
            }
            return Ok(Context::ActualZero(packet));
        }
        match self.recorded_packet() {
            Some(packet) => packet
                .admit(self.frame.hour, self.actual_raw_id, self.canonical_slot)
                .map(Context::Positive),
            None => match self.lookup {
                Some(lookup) => lookup.derived_wars(self.canonical_slot).map(Context::Derived),
                None => ReceiverWars::read(self.frame, self.canonical_slot).map(Context::Derived),
            },
        }
    }

    fn recorded_packet(&self) -> Option<&'a DirectedWars> {
        if let Some(lookup) = self.lookup {
            return lookup.recorded_packet(self.actual_raw_id);
        }
        self.frame
            .complete::<tables::CountryCounterInputs>()
            .ok()?
            .iter()
            .find(|row| row.country == self.actual_raw_id as u32)?
            .directed_wars
            .require("CountryCounterInputs.directed_wars")
            .ok()?
            .as_ref()
    }

    fn canonical_of(&self, raw: u32) -> Fact<u32> {
        match self.lookup {
            Some(lookup) => lookup.canonical(raw),
            None => canonical(self.frame, raw),
        }
    }

    pub fn pointer_active(&self, target_raw: u32) -> Fact<bool> {
        self.pointer_active_slot(self.canonical_of(target_raw)?)
    }

    pub fn pointer_active_slot(&self, target_slot: u32) -> Fact<bool> {
        match self.context.get_or_init(|| self.admit()) {
            Ok(context) => context.pointer_active(target_slot),
            Err(reason) => Err(reason.clone()),
        }
    }

    pub fn same_country(&self, target_raw: u32) -> Fact<bool> {
        if target_raw as i32 == self.actual_raw_id {
            return Ok(true);
        }
        Ok(target_raw != 0
            && self.actual_raw_id != 0
            && self.canonical_of(target_raw)? == self.canonical_slot)
    }

    pub fn slot(&self) -> u32 {
        self.canonical_slot
    }

    pub fn at_war(&self, target_raw: u32) -> Fact<bool> {
        if self.same_country(target_raw)? {
            return Ok(false);
        }
        if self.actual_raw_id <= 0 {
            return Ok(false);
        }
        self.pointer_active(target_raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use replay_data::{rows::DirectedWars, rows::ReverseZeroVisibilityInputs, rows::WarCell};
    #[test]
    fn actual_zero_active_cell_survives_native_skipped_target_read() {
        let packet = ReservedReverseVisibilityInputs {
            sample_hour: replay_data::rows::PacketHour::Stamped(12),
            cells: vec![
                Some(ReverseZeroVisibilityInputs {
                    target: None,
                    war: Some([1, 0]),
                    ..Default::default()
                }),
                None,
                Some(ReverseZeroVisibilityInputs {
                    war: Some([0, 0]),
                    ..Default::default()
                }),
            ],
        };
        let context = Context::ActualZero(&packet);
        assert_eq!(context.pointer_active(0), Ok(true));
        assert!(context.pointer_active(1).is_err());
        assert_eq!(context.pointer_active(2), Ok(false));
        assert!(context.pointer_active(3).is_err());
    }
    #[test]
    fn direct_positive_alias_to_zero_remains_a_direct_cell() {
        let packet = DirectedWars {
            sample_hour: replay_data::rows::PacketHour::Stamped(12),
            receiver_raw_id: 99,
            receiver_slot: 1,
            matrix_count: 3,
            cells: vec![WarCell {
                target_slot: 0,
                active: true,
            }],
            ..Default::default()
        };
        let context = Context::Positive(packet.admit(12, 99, 1).unwrap());
        assert_eq!(context.pointer_active(0), Ok(true));
        assert!(context.pointer_active(2).is_err());
    }
    #[test]
    fn corrupt_actual_zero_presence_never_becomes_clear_war() {
        for war in [[0, 8], [2, 0]] {
            let packet = ReservedReverseVisibilityInputs {
                sample_hour: replay_data::rows::PacketHour::Stamped(12),
                cells: vec![Some(ReverseZeroVisibilityInputs {
                    war: Some(war),
                    ..Default::default()
                })],
            };
            assert!(Context::ActualZero(&packet).pointer_active(0).is_err());
        }
    }
}

#[cfg(test)]
mod owner_tests {
    use super::*;
    use replay_data::{
        rows::CountryCounterInputRow, rows::CountryLinkRow, rows::CountryRow, rows::DirectedWars,
        rows::Recorded, rows::ReservedCountryNamingRow, rows::ReverseZeroVisibilityInputs,
        rows::TableId, rows::TableRows, rows::WarCell, rows::WarRelationRow,
    };
    use replay_frame::{frame::Metrics, frame::TableView};

    fn frame(packet: Recorded<Option<DirectedWars>>) -> DecodedFrame {
        let mut frame = DecodedFrame {
            branch: 1,
            hour: 12,
            tables: std::array::from_fn(|_| {
                TableView::Unavailable {
                    reason: "undemanded fixture table".into(),
                }
                .into()
            }),
            metrics: Metrics::default(),
        };
        frame.tables[TableId::CountryLinks.index()] =
            TableView::Complete(TableRows::CountryLinks(vec![
                CountryLinkRow {
                    id: 7,
                    canonical_slot: 1,
                },
                CountryLinkRow {
                    id: 12,
                    canonical_slot: 0,
                },
                CountryLinkRow {
                    id: 20,
                    canonical_slot: 2,
                },
                CountryLinkRow {
                    id: 99,
                    canonical_slot: 1,
                },
            ]))
            .into();
        frame.tables[TableId::Countries.index()] = TableView::Complete(TableRows::Countries(vec![
            CountryRow {
                id: 20,
                canonical_slot: 2,
                ..Default::default()
            },
            CountryRow {
                id: 99,
                canonical_slot: 1,
                ..Default::default()
            },
        ]))
        .into();
        frame.tables[TableId::CountryCounterInputs.index()] =
            TableView::Complete(TableRows::CountryCounterInputs(vec![
                CountryCounterInputRow {
                    country: 99,
                    directed_wars: packet,
                    ..Default::default()
                },
            ]))
            .into();
        frame
    }

    fn packet(hour: i32, active: bool) -> DirectedWars {
        DirectedWars {
            sample_hour: replay_data::rows::PacketHour::Stamped(hour),
            receiver_raw_id: 99,
            receiver_slot: 1,
            matrix_count: 3,
            cells: vec![WarCell {
                target_slot: 2,
                active,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn owner_resolves_actual_raw_row_and_raw_self_gates_skip_admission() {
        let frame = frame(Recorded::Value(Some(packet(12, true))));
        let owner = Owner::new(&frame, 7).unwrap();
        assert_eq!(owner.actual_raw_id, 99);
        assert_eq!(owner.canonical_slot, 1);
        assert_eq!(owner.at_war(99), Ok(false));
        assert_eq!(owner.at_war(7), Ok(false));
        assert!(owner.context.get().is_none());
        assert_eq!(owner.at_war(20), Ok(true));
        assert!(matches!(
            owner.context.get(),
            Some(Ok(Context::Positive(_)))
        ));
    }

    #[test]
    fn owner_zero_alias_uses_existing_independent_war_and_skips_country_rows() {
        let mut frame = frame(Recorded::Value(None));
        frame.tables[TableId::Countries.index()] = TableView::Unavailable {
            reason: "zero must not demand positive Countries".into(),
        }
        .into();
        frame.tables[TableId::ReservedCountryNaming.index()] =
            TableView::Complete(TableRows::ReservedCountryNaming(vec![
                ReservedCountryNamingRow {
                    reverse_visibility: Recorded::Value(Some(ReservedReverseVisibilityInputs {
                        sample_hour: replay_data::rows::PacketHour::Stamped(12),
                        cells: vec![Some(ReverseZeroVisibilityInputs {
                            target: None,
                            war: Some([1, 0]),
                            ..Default::default()
                        })],
                    })),
                    ..Default::default()
                },
            ]))
            .into();
        let owner = Owner::new(&frame, 12).unwrap();
        assert_eq!(owner.actual_raw_id, 0);
        assert_eq!(owner.at_war(123_456), Ok(false));
        assert!(owner.context.get().is_none());
        assert_eq!(owner.pointer_active_slot(0), Ok(true));
        assert!(owner.pointer_active_slot(1).is_err());
    }

    #[test]
    fn owner_retains_first_stale_packet_failure_for_later_direct_queries() {
        let frame = frame(Recorded::Value(Some(packet(11, true))));
        let owner = Owner::new(&frame, 7).unwrap();
        let first = owner.pointer_active_slot(2).unwrap_err();
        let cached = match owner.context.get().unwrap() {
            Err(reason) => std::ptr::from_ref::<String>(reason),
            Ok(_) => panic!("stale packet unexpectedly admitted"),
        };
        assert_eq!(owner.pointer_active_slot(0), Err(first));
        let later = match owner.context.get().unwrap() {
            Err(reason) => std::ptr::from_ref::<String>(reason),
            Ok(_) => panic!("failed admission unexpectedly replaced"),
        };
        assert_eq!(cached, later);
    }

    fn with_wars(mut frame: DecodedFrame) -> DecodedFrame {
        frame.tables[TableId::WarRelations.index()] =
            TableView::Complete(TableRows::WarRelations(vec![WarRelationRow {
                first_country: 20,
                second_country: 7,
                ..Default::default()
            }]))
            .into();
        frame
    }

    #[test]
    fn owner_without_a_packet_derives_every_cell_from_war_relations() {
        for packet in [Recorded::Value(None), Recorded::NotRecorded] {
            let frame = with_wars(frame(packet));
            let owner = Owner::new(&frame, 99).unwrap();
            assert_eq!(owner.at_war(99), Ok(false));
            assert!(owner.context.get().is_none());
            assert_eq!(owner.at_war(20), Ok(true));
            assert!(matches!(owner.context.get(), Some(Ok(Context::Derived(_)))));
            assert_eq!(owner.pointer_active_slot(2), Ok(true));
            assert_eq!(owner.pointer_active_slot(1), Ok(false));
            assert_eq!(owner.pointer_active(12), Ok(false));
            let enemy = Owner::new(&frame, 20).unwrap();
            assert_eq!(enemy.pointer_active_slot(1), Ok(true));
            assert_eq!(enemy.at_war(7), Ok(true));
        }
    }

    #[test]
    fn owner_without_war_relations_keeps_its_cells_unknown() {
        for packet in [Recorded::NotRecorded, Recorded::Value(None)] {
            let frame = frame(packet);
            let owner = Owner::new(&frame, 7).unwrap();
            assert_eq!(owner.at_war(99), Ok(false));
            assert!(owner.context.get().is_none());
            assert!(owner.pointer_active_slot(2).is_err());
            assert!(matches!(owner.context.get(), Some(Err(_))));
        }
    }

    #[test]
    fn an_older_recordings_packet_keeps_answering_over_the_derivation() {
        let frame = with_wars(frame(Recorded::Value(Some(packet(12, false)))));
        let owner = Owner::new(&frame, 7).unwrap();
        assert_eq!(owner.pointer_active_slot(2), Ok(false));
        assert!(matches!(
            owner.context.get(),
            Some(Ok(Context::Positive(_)))
        ));
        assert!(owner.pointer_active_slot(0).is_err());
    }

    #[test]
    fn owner_rejects_packet_receiver_identity_mismatch() {
        for (receiver_raw_id, receiver_slot) in [(7, 1), (99, 2)] {
            let mut packet = packet(12, true);
            packet.receiver_raw_id = receiver_raw_id;
            packet.receiver_slot = receiver_slot;
            let frame = frame(Recorded::Value(Some(packet)));
            let owner = Owner::new(&frame, 7).unwrap();
            assert!(owner.pointer_active_slot(2).is_err());
        }
    }

    #[test]
    fn new_owner_after_backward_seek_does_not_reuse_other_frames_admission() {
        let current = frame(Recorded::Value(Some(packet(12, true))));
        let current_owner = Owner::new(&current, 7).unwrap();
        assert_eq!(current_owner.pointer_active_slot(2), Ok(true));
        let mut previous = frame(Recorded::Value(Some(packet(11, false))));
        previous.hour = 11;
        previous.branch = 2;
        let previous_owner = Owner::new(&previous, 7).unwrap();
        assert!(previous_owner.context.get().is_none());
        assert_eq!(previous_owner.pointer_active_slot(2), Ok(false));
        assert_eq!(current_owner.pointer_active_slot(2), Ok(true));
    }
}
