mod counters;
mod plans;

use super::{Game, Recorded, Result, Rva, Snapshot, TableId, TableRows, ctheatre, status::Status};
use engine_native::{
    corder_instance, corders_group as group, corders_group_member as member, cunit_leader,
};
use engine_native_memory::walk::Outcome;
use engine_native_parts::ctheater_group;
use replay_data::rows::{
    ArmyGroupMemberRow, ArmyOrderRow, LandTheatreGroupRow, LandTheatreMemberRow,
    OrdersGroupMemberRow, OrdersGroupRow,
};

const GROUP: Rva = Rva(0x4484268);
const ARMY_GROUP: Rva = Rva(0x4484330);
const THEATRE_GROUP: Rva = Rva(0x448bb60);
pub(super) const ARMY_LEADER: Rva = Rva(0x43eb9a8);
pub(super) const ORDER: Rva = Rva(0x4480020);
const ARMY_GROUP_CHILDREN: usize = 0x228;
const CONTROLLER_AREA: Rva = Rva(0x4424690);

#[derive(Default)]
pub(super) struct Orders {
    pub(super) volunteer_theatres: Vec<(u64, usize)>,
    roots: Vec<group::Root>,
    groups: Vec<OrdersGroupRow>,
    members: Vec<OrdersGroupMemberRow>,
    children: Vec<ArmyGroupMemberRow>,
    theatre_groups: Vec<LandTheatreGroupRow>,
    theatre_members: Vec<LandTheatreMemberRow>,
}

impl Game {
    pub(in crate::native::game) fn orders_group(&self, pointer: usize) -> Result<u64> {
        if pointer == 0 {
            return Ok(0);
        }
        let class = match self.field::<u8>(pointer, group::IS_ARMY_GROUP)? {
            0 => GROUP,
            1 => ARMY_GROUP,
            _ => return Err("native orders group subtype invalid"),
        };
        self.reference(pointer, class, group::REFERENCE_TYPE)
    }

    fn member_unit(&self, group: usize, member: usize) -> Result<u64> {
        if member == 0 {
            return Ok(0);
        }
        let unit = member
            .checked_sub(member::HOST_OFFSET)
            .ok_or("native unit member address invalid")?;
        let (handle, class) = self.unit(unit)?;
        if class != 0 || self.pointer(member, member::GROUP)? != group {
            return Err("native unit orders group backlink mismatch");
        }
        Ok(handle)
    }

    fn army_orders(
        &self,
        roots: &[group::Root],
        visits: &mut Vec<corder_instance::Visit>,
    ) -> Result<Vec<ArmyOrderRow>> {
        let mut rows = Vec::new();
        let mut geometry = Vec::new();
        let walk = corder_instance::walk_native_orders(
            self,
            self.site(ORDER)?,
            roots,
            &mut rows,
            &mut geometry,
            visits,
        );
        let count = match walk.outcome {
            Outcome::Rows { len } => len,
            Outcome::Unavailable { reason } => return Err(reason),
            Outcome::Truncated { .. } => return Err("native army orders truncated"),
        };
        Ok(rows[..count]
            .iter()
            .map(|row| ArmyOrderRow {
                owner_group: row.owner_group,
                instance: row.instance,
                country: row.country,
                order_type: row.order_type,
                active: row.active,
                paradrop_target: row.paradrop_target,
                path: geometry[row.path_start..row.path_start + row.path_len].to_vec(),
                target_states: geometry[row.target_start..row.target_start + row.target_len]
                    .to_vec(),
            })
            .collect())
    }
}

impl Orders {
    pub(super) fn theatre(&mut self, game: &Game, theatre: usize, id: u64) -> Result<()> {
        for (ordinal, pointer) in game
            .pointers(theatre, ctheatre::THEATER_GROUP_DATA)?
            .into_iter()
            .enumerate()
        {
            let group_id =
                game.reference(pointer, THEATRE_GROUP, ctheater_group::REFERENCE_TYPE)?;
            if game.pointer(pointer, ctheater_group::THEATRE)? != theatre {
                return Err("native theatre group backlink mismatch");
            }
            self.theatre_groups.push(LandTheatreGroupRow {
                id: group_id,
                theatre: id,
                ordinal: ordinal as u32,
                priority: game.field(pointer, ctheater_group::PRIORITY)?,
                name: game.text(pointer + ctheater_group::NAME)?,
            });
            for (index, child) in game
                .pointers(pointer, ctheater_group::ORDERS_GROUP_DATA)?
                .into_iter()
                .enumerate()
            {
                if game.pointer(child, group::THEATER_GROUP)? != pointer
                    || game.pointer(child, group::THEATRE)? != theatre
                {
                    return Err("native theatre group member backlink mismatch");
                }
                self.theatre_members.push(LandTheatreMemberRow {
                    orders_group: game.orders_group(child)?,
                    theater_group: group_id,
                    ordinal: index as u32,
                });
            }
        }
        for (offset, army) in [
            (ctheatre::ORDERS_GROUP_DATA, false),
            (ctheatre::ARMY_GROUP_DATA, true),
        ] {
            for (ordinal, pointer) in game.pointers(theatre, offset)?.into_iter().enumerate() {
                let handle = game.orders_group(pointer)?;
                let country = game.field(pointer, group::COUNTRY)?;
                let is_army_group = game.field::<u8>(pointer, group::IS_ARMY_GROUP)?;
                if is_army_group != u8::from(army)
                    || game.pointer(pointer, group::THEATRE)? != theatre
                {
                    return Err("native army group differs from theatre roster");
                }
                self.roots.push(group::Root {
                    pointer,
                    handle,
                    country,
                });
                self.groups.push(OrdersGroupRow {
                    handle,
                    country,
                    is_army_group,
                    motorization_level: game.field(pointer, group::MOTORIZATION_LEVEL)?,
                    theatre: id,
                    theatre_ordinal: Some(ordinal as u32),
                    theater_group: game.reference(
                        game.pointer(pointer, group::THEATER_GROUP)?,
                        THEATRE_GROUP,
                        ctheater_group::REFERENCE_TYPE,
                    )?,
                    parent: game.reference(
                        game.pointer(pointer, group::PARENT)?,
                        ARMY_GROUP,
                        group::REFERENCE_TYPE,
                    )?,
                    leader: game.reference(
                        game.pointer(pointer, group::LEADER)?,
                        ARMY_LEADER,
                        cunit_leader::REFERENCE_TYPE,
                    )?,
                    hq_provider: game
                        .member_unit(pointer, game.pointer(pointer, group::HQ_PROVIDER)?)?,
                    name: Recorded::Value(Some(game.text(pointer + group::NAME)?)),
                });
                for (index, member) in game
                    .pointers(pointer, group::MEMBER_DATA)?
                    .into_iter()
                    .enumerate()
                {
                    self.members.push(OrdersGroupMemberRow {
                        group: handle,
                        ordinal: index as u32,
                        unit: game.member_unit(pointer, member)?,
                    });
                }
                if army {
                    for (index, child) in game
                        .pointers(pointer, ARMY_GROUP_CHILDREN)?
                        .into_iter()
                        .enumerate()
                    {
                        if game.pointer(child, group::PARENT)? != pointer {
                            return Err("native army group child backlink mismatch");
                        }
                        self.children.push(ArmyGroupMemberRow {
                            group: handle,
                            ordinal: index as u32,
                            child: game.orders_group(child)?,
                        });
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn publish(
        mut self,
        game: &Game,
        snapshot: &mut Snapshot,
        status: &Status,
    ) -> plans::Transport {
        self.groups.sort_unstable_by_key(|row| row.handle);
        self.members
            .sort_unstable_by_key(|row| (row.group, row.ordinal));
        self.children
            .sort_unstable_by_key(|row| (row.group, row.ordinal));
        self.theatre_groups.sort_unstable_by_key(|row| row.id);
        self.theatre_members
            .sort_unstable_by_key(|row| (row.theater_group, row.orders_group));
        let mut visits = Vec::new();
        snapshot.record(
            TableId::TheatreAreas,
            counters::theatre_areas(game, &self.volunteer_theatres),
        );
        snapshot.record(
            TableId::OrdersGroupCounterInputs,
            counters::groups(game, &self.roots),
        );
        game.leader_portraits(&self.roots, snapshot);
        let orders = game.army_orders(&self.roots, &mut visits);
        let transport = plans::publish(
            game,
            snapshot,
            status,
            &self.roots,
            &visits,
            orders.as_deref().map_err(|&reason| reason),
        );
        snapshot.record(TableId::ArmyOrders, orders.map(TableRows::ArmyOrders));
        snapshot.tables.extend([
            TableRows::OrdersGroups(self.groups),
            TableRows::OrdersGroupMembers(self.members),
            TableRows::ArmyGroupMembers(self.children),
            TableRows::LandTheatreGroups(self.theatre_groups),
            TableRows::LandTheatreMembers(self.theatre_members),
        ]);
        transport
    }
}
