use replay_data::rows::{
    CombatEngagementRefreshRow, CountryLinkRow, CountryRow, FactionMemberRow, LandCombatRow, LandCombatSideRow, LocalPlayerRow, NavalCombatDetailsRow, NavalCombatRow, NavalCombatShipRow, PlayerRow, TableId, TableRows,
    TaskForceRow,
};
use replay_data::{BranchId, Hour};
use replay_frame::frame::{DecodedFrame, TableView};

pub const BRANCH: BranchId = 3;
pub const PLAYER: u32 = 3;
pub const OBSERVED: u32 = 5;

pub struct Step {
    pub hour: Hour,
    pub frame: Option<DecodedFrame>,
    pub load: bool,
    pub restart: bool,
}

fn empty(hour: Hour) -> DecodedFrame {
    DecodedFrame {
        branch: BRANCH,
        hour,
        tables: std::array::from_fn(|_| TableView::Unavailable { reason: "not captured".into() }.into()),
        metrics: Default::default(),
    }
}

fn set(frame: &mut DecodedFrame, rows: TableRows) {
    let table = rows.table();
    frame.tables[table.index()] = TableView::Complete(rows).into();
}

fn refresh(kind: u8, target: u64, side: u8, viewer: u32) -> CombatEngagementRefreshRow {
    CombatEngagementRefreshRow { kind, target, side, viewer, triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED }
}

pub fn frame(hour: Hour) -> DecodedFrame {
    let mut frame = empty(hour);
    let countries = 6_u32;
    set(&mut frame, TableRows::Countries((1..=countries).map(|slot| CountryRow { id: slot, canonical_slot: slot, tag: format!("C{slot}").into_bytes(), ..Default::default() }).collect()));
    if hour != 32 {
        set(&mut frame, TableRows::CountryLinks((1..=countries).map(|slot| CountryLinkRow { id: slot, canonical_slot: slot }).collect()));
    }
    let player = if (18..24).contains(&hour) { OBSERVED } else { PLAYER };
    set(&mut frame, TableRows::Players(vec![PlayerRow { id: 0, country: player, ..Default::default() }]));
    set(&mut frame, TableRows::LocalPlayer(vec![LocalPlayerRow { country: player, observer_country: 0 }]));
    set(&mut frame, TableRows::FactionMembers(vec![
        FactionMemberRow { country: 3, faction: 1, ordinal: 0 },
        FactionMemberRow { country: 4, faction: 1, ordinal: 1 },
    ]));
    for table in [TableId::HumanControllers, TableId::WarRelations, TableId::Subjects, TableId::NavalCombatParticipants] {
        set(&mut frame, TableRows::empty(table));
    }
    let mut refreshes = Vec::new();
    let mut land = Vec::new();
    let mut sides = Vec::new();
    if hour <= 12 {
        land.push(LandCombatRow { id: 100, attackers: vec![200], defenders: vec![201], attacker_classes: vec![0], ..Default::default() });
        sides.push(LandCombatSideRow { combat: 100, attacker_primary: vec![2], defender_primary: vec![3], ..Default::default() });
    }
    if hour >= 5 {
        let defender = if hour >= 15 { 4 } else { 5 };
        land.push(LandCombatRow { id: 101, attackers: vec![210], defenders: vec![211 + u64::from(hour >= 15)], attacker_classes: vec![0], ..Default::default() });
        sides.push(LandCombatSideRow { combat: 101, indicator: u8::from(hour >= 20), attacker_primary: vec![1], defender_primary: vec![defender], ..Default::default() });
        if hour == 15 {
            refreshes.push(refresh(CombatEngagementRefreshRow::LAND_SIDE, 101, 1, PLAYER));
        }
    }
    set(&mut frame, TableRows::LandCombats(land));
    set(&mut frame, TableRows::LandCombatSides(sides));
    let mut naval = Vec::new();
    let mut details = Vec::new();
    let mut forces = Vec::new();
    let mut ships = Vec::new();
    if (3..=29).contains(&hour) {
        naval.push(NavalCombatRow { id: 7, ..Default::default() });
        let mut row = NavalCombatDetailsRow { combat: 7, ..Default::default() };
        let owners = [if hour >= 9 { 6 } else { 3 }, 6];
        for (side, owner) in owners.into_iter().enumerate() {
            let unit = 300 + side as u64 + if side == 0 && hour >= 9 { 10 } else { 0 };
            row.sides[side].units = vec![unit];
            row.sides[side].summary.countries = vec![owner];
            row.sides[side].engaged = u8::from(owner == PLAYER);
            forces.push(TaskForceRow { id: unit, logical_owner: owner, roster_owner: owner, ..Default::default() });
        }
        details.push(row);
        ships.push(NavalCombatShipRow { combat: 7, side: 0, live_convoy: u8::from(hour >= 11), ..Default::default() });
        if hour == 9 {
            refreshes.push(refresh(CombatEngagementRefreshRow::NAVAL_SIDE, 7, 0, PLAYER));
        }
    }
    forces.sort_by_key(|force| force.id);
    set(&mut frame, TableRows::NavalCombats(naval));
    set(&mut frame, TableRows::NavalCombatDetails(details));
    set(&mut frame, TableRows::TaskForces(forces));
    set(&mut frame, TableRows::NavalCombatShips(ships));
    if hour != 27 {
        set(&mut frame, TableRows::CombatEngagementRefreshes(refreshes));
    }
    frame
}

pub fn runs(steps: &[Step]) -> Vec<Vec<usize>> {
    let mut runs: Vec<Vec<usize>> = Vec::new();
    for (at, step) in steps.iter().enumerate() {
        let continues = at > 0 && !step.restart && steps[at - 1].hour + 1 == step.hour;
        match runs.last_mut() {
            Some(run) if continues => run.push(at),
            _ => runs.push(vec![at]),
        }
    }
    runs
}

pub fn campaign() -> Vec<Step> {
    let mut steps = Vec::new();
    for hour in 0..=40 {
        if (25..=26).contains(&hour) {
            continue;
        }
        let frame = (hour != 34).then(|| frame(hour));
        steps.push(Step { hour, frame, load: hour == 0, restart: hour == 36 });
    }
    steps
}
