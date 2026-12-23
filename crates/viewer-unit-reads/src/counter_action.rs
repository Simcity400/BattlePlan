
use viewer_foundation::unit_rules::idle;
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    io,
};

use replay_data::{
    rows::DivisionMovementRow, rows::NavalCombatTransferRow, rows::NavalTransferUnitRow,
    rows::StrategicAction, rows::StrategicActionFailure, rows::tables,
};
use replay_frame::frame::DecodedFrame;

use replay_derive::directed_wars::Owner;
use viewer_foundation::tables::rows;

pub type Action = Result<u8, &'static str>;

pub(crate) const CURRENT_RAIL_MODIFIERS: &str = "current strategic-redeployment modifier operands";
const STRATEGIC_NOT_RECORDED: &str = "DivisionMovement.strategic_action not recorded";
pub const STRATEGIC_LAYOUT: &str = "division strategic action fixed layout";

pub fn action_code(
    movement: &DivisionMovementRow,
    any_attacking: Option<bool>,
    destination_enemy: Result<bool, &'static str>,
    transfer_in_combat: Option<bool>,
) -> Action {
    if (movement.path_total as i32) <= 0 {
        return if idle(movement.path_total, movement.combat_count) {
            Ok(1)
        } else {
            any_attacking
                .map(|attacking| if attacking { 5 } else { 2 })
                .ok_or("division combat-reference attacker countries")
        };
    }
    if movement.target != 0 {
        return Ok(3);
    }
    if movement.retreat != 0 {
        return Ok(10);
    }
    if movement.strategic_redeployment != 0 {
        return match *movement
            .strategic_action
            .require("DivisionMovement.strategic_action")
            .map_err(|_| STRATEGIC_NOT_RECORDED)?
        {
            StrategicAction::Available(inputs) => Ok(if inputs.blocked() { 11 } else { 6 }),
            StrategicAction::Withheld(reason) => Err(reason.reason()),
            StrategicAction::Unreached => Err(CURRENT_RAIL_MODIFIERS),
        };
    }
    if movement.naval_transfer != 0
        && transfer_in_combat.ok_or("naval-transfer combat membership")?
    {
        return Ok(9);
    }
    route_tail(
        destination_enemy,
        movement.naval_transfer != 0,
        movement.combat_count,
    )
}

pub(crate) fn route_tail(enemy: Result<bool, &'static str>, transfer: bool, combats: u32) -> Action {
    Ok(match (enemy?, transfer) {
        (true, true) => 8,
        (true, false) => 5,
        (false, true) => 7,
        (false, false) if (combats as i32) > 0 => 2,
        (false, false) => 4,
    })
}

pub struct DestinationHostility<'a> {
    frame: &'a DecodedFrame,
    controllers: BTreeMap<u32, u32>,
    links: &'a BTreeMap<u32, u32>,
    owners: RefCell<BTreeMap<u32, Result<Owner<'a>, String>>>,
}

impl<'a> DestinationHostility<'a> {
    pub fn read(frame: &'a DecodedFrame, links: &'a BTreeMap<u32, u32>) -> io::Result<Self> {
        Ok(Self {
            frame,
            controllers: rows::<tables::Provinces>(frame)?
                .rows()
                .iter()
                .map(|row| (row.id, row.controller))
                .collect(),
            links,
            owners: RefCell::default(),
        })
    }

    pub fn destination_enemy(
        &self,
        path: &[u32],
        total: u32,
        owner: Option<u32>,
    ) -> Result<bool, &'static str> {
        destination_enemy_by(
            path,
            total,
            owner,
            |province| self.controllers.get(&province).copied(),
            |controller, owner| {
                let mut owners = self.owners.borrow_mut();
                let receiver = owners
                    .entry(controller)
                    .or_insert_with(|| Owner::new(self.frame, controller));
                receiver
                    .as_ref()
                    .map_err(|_| "action destination directed-war receiver unavailable")?
                    .at_war(owner)
                    .map_err(|_| "action destination directed-war operands unavailable")
            },
        )
    }
}

pub fn destination_enemy_by(
    path: &[u32],
    total: u32,
    owner: Option<u32>,
    controller_of: impl Fn(u32) -> Option<u32>,
    at_war: impl FnOnce(u32, u32) -> Result<bool, &'static str>,
) -> Result<bool, &'static str> {
    if (total as i32) <= 0 {
        return Ok(false);
    }
    if path.len() != total as usize {
        return Err("last ordinary-route province hostility");
    }
    let last = *path
        .last()
        .ok_or("last ordinary-route province hostility")?;
    if (last as i32) <= 0 {
        return Ok(false);
    }
    let controller = controller_of(last).ok_or("last ordinary-route province controller")?;
    if (controller as i32) <= 0 {
        return Ok(false);
    }
    let owner = owner.ok_or("action logical owner")?;
    if controller == owner {
        return Ok(false);
    }
    at_war(controller, owner)
}

struct TransferCombatUnits {
    units: BTreeSet<u64>,
    complete: bool,
}

impl TransferCombatUnits {
    fn from_rows(
        combats: &[NavalCombatTransferRow],
        transfers: &[NavalTransferUnitRow],
        complete: bool,
    ) -> Self {
        let named: BTreeSet<u64> = combats
            .iter()
            .flat_map(|combat| combat.transfers.iter().copied())
            .filter(|&transfer| transfer != 0)
            .collect();
        Self {
            units: transfers
                .iter()
                .filter(|transfer| named.contains(&transfer.transfer))
                .flat_map(|transfer| transfer.units.iter().copied())
                .collect(),
            complete,
        }
    }

    fn read(frame: &DecodedFrame) -> io::Result<Self> {
        let combats = rows::<tables::NavalCombatTransfers>(frame)?;
        let transfers = rows::<tables::NavalTransferUnits>(frame)?;
        Ok(Self::from_rows(
            combats.rows(),
            transfers.rows(),
            combats.is_complete() && transfers.is_complete(),
        ))
    }

    fn get(&self, division: u64) -> Option<bool> {
        transfer_membership(self.units.contains(&division), self.complete)
    }
}

pub fn transfer_membership(named: bool, complete: bool) -> Option<bool> {
    if named { Some(true) } else { complete.then_some(false) }
}

#[derive(Clone, Default)]
pub struct Actions {
    by_division: BTreeMap<u64, Action>,
    movement_complete: bool,
}

impl Actions {
    pub fn read(
        frame: &DecodedFrame,
        hostility: &DestinationHostility<'_>,
        ours: Option<u32>,
    ) -> io::Result<Self> {
        let movements = rows::<tables::DivisionMovement>(frame)?;
        let divisions = rows::<tables::Divisions>(frame)?;
        let owners: BTreeMap<u64, u32> = divisions
            .rows()
            .iter()
            .map(|division| (division.id, division.logical_owner))
            .collect();
        let own: BTreeSet<u64> = divisions
            .rows()
            .iter()
            .filter(|division| {
                ours.is_none_or(|ours| hostility.links.get(&division.roster_owner) == Some(&ours))
            })
            .map(|division| division.id)
            .collect();
        let transfers = TransferCombatUnits::read(frame)?;
        let standing = standing_attacks(
            frame,
            movements.rows(),
            &owners,
            hostility.links,
            ours.map(|_| &own),
        )?;
        let strategic_layout = replay_derive::fixed_layout::validate_recording(
            frame,
            replay_derive::fixed_layout::STRATEGIC_ACTION,
        );
        let by_division = movements
            .rows()
            .iter()
            .filter(|movement| ours.is_none() || own.contains(&movement.division))
            .map(|movement| {
                (
                    movement.division,
                    division_action(
                        movement,
                        standing.get(&movement.division).copied().flatten(),
                        transfers.get(movement.division),
                        || {
                            hostility.destination_enemy(
                                &movement.path,
                                movement.path_total,
                                owners.get(&movement.division).copied(),
                            )
                        },
                        strategic_layout.is_ok(),
                    ),
                )
            })
            .collect();
        Ok(Self {
            by_division,
            movement_complete: movements.is_complete(),
        })
    }

    pub fn get(&self, division: u64) -> Action {
        self.by_division
            .get(&division)
            .copied()
            .unwrap_or(Err(if self.movement_complete {
                "DivisionMovement division"
            } else {
                "DivisionMovement"
            }))
    }
}

pub fn division_action(
    movement: &DivisionMovementRow,
    standing: Option<bool>,
    transfer: Option<bool>,
    destination_enemy: impl FnOnce() -> Result<bool, &'static str>,
    strategic_layout: bool,
) -> Action {
    let needs_enemy = (movement.path_total as i32) > 0
        && movement.target == 0
        && movement.retreat == 0
        && movement.strategic_redeployment == 0
        && (movement.naval_transfer == 0 || transfer == Some(false));
    admit_strategic_layout(
        action_code(
            movement,
            standing,
            if needs_enemy {
                destination_enemy()
            } else {
                Err("last ordinary-route province hostility")
            },
            transfer,
        ),
        strategic_layout,
    )
}

fn recorded_standing(
    frame: &DecodedFrame,
    packet: &replay_data::rows::UnitCombatReferences,
    owner: u32,
    links: &BTreeMap<u32, u32>,
) -> Option<bool> {
    recorded_standing_by(packet, owner, links, |kind, combat| match kind {
        0 | 1 => {
            let sides = rows::<tables::LandCombatSides>(frame).ok()?;
            let side = sides.rows().iter().find(|side| side.combat == combat)?;
            Some(side.attacker_primary.clone())
        }
        _ => {
            let naval = rows::<tables::NavalCombatDetails>(frame).ok()?;
            let row = naval.rows().iter().find(|row| row.combat == combat)?;
            Some(row.sides[0].summary.countries.clone())
        }
    })
}

pub fn recorded_standing_by(
    packet: &replay_data::rows::UnitCombatReferences,
    owner: u32,
    links: &BTreeMap<u32, u32>,
    countries: impl Fn(u8, u64) -> Option<Vec<u32>>,
) -> Option<bool> {
    for reference in &packet.entries {
        if !matches!(reference.kind, 0..=2) {
            return None;
        }
        let countries = countries(reference.kind, reference.combat)?;
        for country in countries {
            if country == owner {
                return Some(true);
            }
            if country != 0 && owner != 0 && links.get(&country)? == links.get(&owner)? {
                return Some(true);
            }
        }
    }
    Some(false)
}

pub fn membership_standing(
    owner: u32,
    references: &BTreeSet<u64>,
    sides: impl Fn(u64) -> Option<Vec<u32>>,
    links: &BTreeMap<u32, u32>,
    combats_complete: bool,
    combat_count: u32,
) -> Option<bool> {
    let mut unknown = false;
    for &reference in references {
        let Some(countries) = sides(reference) else {
            unknown = true;
            continue;
        };
        for country in countries {
            if country == owner {
                return Some(true);
            }
            if country != 0 && owner != 0 {
                match (links.get(&country), links.get(&owner)) {
                    (Some(country), Some(owner)) if country == owner => {
                        return Some(true);
                    }
                    (Some(_), Some(_)) => {}
                    _ => unknown = true,
                }
            }
        }
    }
    (!unknown && combats_complete && references.len() == combat_count as usize).then_some(false)
}

fn standing_attacks(
    frame: &DecodedFrame,
    movements: &[DivisionMovementRow],
    owners: &BTreeMap<u64, u32>,
    links: &BTreeMap<u32, u32>,
    own: Option<&BTreeSet<u64>>,
) -> io::Result<BTreeMap<u64, Option<bool>>> {
    let mut result = BTreeMap::new();
    let wanted: BTreeSet<u64> = movements
        .iter()
        .filter(|movement| {
            own.is_none_or(|own| own.contains(&movement.division))
                && (movement.path_total as i32) <= 0
                && (movement.combat_count as i32) > 0
        })
        .filter_map(|movement| {
            use replay_data::rows::Recorded;
            let attack = match &movement.combat_references {
                Recorded::NotRecorded => return Some(movement.division),
                Recorded::Value(Some(packet))
                    if packet.valid_at(frame.hour, movement.combat_count) =>
                {
                    owners
                        .get(&movement.division)
                        .and_then(|&owner| recorded_standing(frame, packet, owner, links))
                }
                Recorded::Value(_) => None,
            };
            result.insert(movement.division, attack);
            None
        })
        .collect();
    if wanted.is_empty() {
        return Ok(result);
    }
    let combats = rows::<tables::LandCombats>(frame)?;
    let sides = rows::<tables::LandCombatSides>(frame)?;
    let sides: BTreeMap<_, _> = sides
        .rows()
        .iter()
        .map(|side| (side.combat, side.attacker_primary.as_slice()))
        .collect();
    let mut membership: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
    for combat in combats.rows() {
        for &division in combat.attackers.iter().chain(&combat.defenders) {
            if wanted.contains(&division) {
                membership.entry(division).or_default().insert(combat.id);
            }
        }
    }
    result.extend(
        movements
            .iter()
            .filter(|movement| wanted.contains(&movement.division))
            .map(|movement| {
                let result = (|| {
                    let owner = *owners.get(&movement.division)?;
                    let references = membership.get(&movement.division)?;
                    membership_standing(
                        owner,
                        references,
                        |combat| sides.get(&combat).map(|countries| countries.to_vec()),
                        links,
                        combats.is_complete(),
                        movement.combat_count,
                    )
                })();
                (movement.division, result)
            }),
    );
    Ok(result)
}

pub fn strategic_layout_of(
    whole: Result<(), String>,
    token: impl Fn(u32) -> Option<u32>,
    spells: impl Fn(u32, replay_derive::fixed_layout::Spelling<'_>) -> Option<bool>,
) -> bool {
    replay_derive::fixed_layout::validate_definitions(replay_derive::fixed_layout::STRATEGIC_ACTION, whole, token, spells).is_ok()
}

fn admit_strategic_layout(action: Action, admitted: bool) -> Action {
    if !admitted && matches!(action, Ok(6 | 11)) {
        Err(STRATEGIC_LAYOUT)
    } else {
        action
    }
}

fn strategic_unknown(reason: &str) -> bool {
    reason == STRATEGIC_NOT_RECORDED
        || reason == CURRENT_RAIL_MODIFIERS
        || reason == STRATEGIC_LAYOUT
        || [
            StrategicActionFailure::Owner,
            StrategicActionFailure::CountryModifier,
            StrategicActionFailure::CurrentState,
            StrategicActionFailure::StateModifier,
            StrategicActionFailure::Friendly,
            StrategicActionFailure::FriendlyStateModifier,
        ]
        .iter()
        .any(|failure| failure.reason() == reason)
}

pub fn aggregate_actions(
    representative: Action,
    members: impl IntoIterator<Item = (bool, Action)>,
) -> Action {
    let mut known = representative.ok();
    let mut unknown = representative.err();
    let mut rail_unknown = unknown.is_some_and(strategic_unknown);
    for (fully_visible, action) in members {
        if !fully_visible {
            continue;
        }
        match action {
            Ok(code) => match known {
                Some(previous) if previous != code => return Ok(0),
                _ => known = Some(code),
            },
            Err(reason) => {
                rail_unknown |= strategic_unknown(reason);
                unknown.get_or_insert(reason);
            }
        }
        if rail_unknown && known.is_some_and(|code| !matches!(code, 6 | 11)) {
            return Ok(0);
        }
    }
    unknown.map_or_else(|| Ok(known.unwrap_or(0)), Err)
}

pub fn action_frame(code: u8, own: bool) -> Option<u32> {
    (own && code != 1).then_some(u32::from(code))
}
