mod transport;

use super::{
    ARMY_GROUP_CHILDREN, ArmyOrderRow, Game, ORDER, Recorded::Value, Result, Rva, Snapshot, Status,
    TableId, TableRows, corder_instance as order, group,
};
use crate::native::game::{Block, CURRENT_GAME, equipment::entries};
use engine_land_inputs::{cfront, cfront_section as section};
use engine_native::{cgame_state, creference_registry, cunit};
use engine_native_memory::cpdx_array::Array;
use engine_native_parts::ccontroller_area;
use replay_data::rows::{
    ArmyOrderPlanRow, FrontRow, OrderChildFront, OrderChildFrontInputs, OrderExecutionInputs,
    OrdersGroupPlanRow, ParadropPreparationInputs,
};
use std::collections::{BTreeSet, HashMap, HashSet};

const INVALID_REFERENCE: Rva = Rva(0x454c704);
const FRONT: Rva = Rva(0x448c6d0);
const SECTION: Rva = Rva(0x448c738);
const CHILD: Rva = Rva(0x4480110);
const CONVOY_SUBSCRIBER: Rva = Rva(0x4429020);
const CHILDREN: usize = 0x380;
const CHILD_STRIDE: usize = 0x48;
const PROVINCE_AREA: usize = 0xf0;
pub(in crate::native::game::land) type Transport =
    HashMap<u64, replay_data::rows::DivisionOrderTransportInputs>;

pub(super) fn publish(
    game: &Game,
    snapshot: &mut Snapshot,
    status: &Status,
    roots: &[group::Root],
    visits: &[order::Visit],
    orders: Result<&[ArmyOrderRow]>,
) -> Transport {
    let census = orders.and_then(|rows| Census::read(game, status, roots, visits, rows));
    let census = census.as_ref().map_err(|&reason| reason);
    snapshot.record(TableId::OrdersGroupPlans, census.and_then(Census::groups));
    snapshot.record(
        TableId::InvasionPreparations,
        census.and_then(Census::invasions),
    );
    let mut transport = Transport::new();
    let plans = census.and_then(|census| census.plans(&mut transport));
    if plans.is_err() {
        transport.clear();
    }
    let fronts = plans
        .as_deref()
        .map_err(|&reason| reason)
        .and_then(|rows| census?.fronts(rows));
    snapshot.record(
        TableId::ArmyOrderPlans,
        plans.map(TableRows::ArmyOrderPlans),
    );
    snapshot.record(TableId::Fronts, fronts.map(TableRows::Fronts));
    transport
}

struct Census<'a> {
    game: &'a Game,
    status: &'a Status,
    state: usize,
    roots: &'a [group::Root],
    visits: &'a [order::Visit],
    orders: &'a [ArmyOrderRow],
    groups: HashMap<usize, u64>,
    provinces: Array,
    invalid: u64,
}

impl<'a> Census<'a> {
    fn read(
        game: &'a Game,
        status: &'a Status,
        roots: &'a [group::Root],
        visits: &'a [order::Visit],
        orders: &'a [ArmyOrderRow],
    ) -> Result<Self> {
        let groups: HashMap<_, _> = roots
            .iter()
            .map(|root| (root.pointer, root.handle))
            .collect();
        if groups.len() != roots.len()
            || visits.iter().filter(|visit| visit.pointer != 0).count() != orders.len()
        {
            return Err("native army plan census mismatch");
        }
        let state = game.pointer(game.site(CURRENT_GAME)?, 0)?;
        let provinces = game.array(state, cgame_state::PROVINCES, 8)?;
        let invalid = game.field(game.site(INVALID_REFERENCE)?, 0)?;
        Ok(Self {
            game,
            status,
            state,
            roots,
            visits,
            orders,
            groups,
            provinces,
            invalid,
        })
    }

    fn ids(&self, owner: usize, pointer: usize, offset: usize) -> Result<Vec<u32>> {
        self.game
            .pointers(pointer, offset)?
            .into_iter()
            .map(|pointer| order::census_instance(self.visits, pointer, owner))
            .collect()
    }

    fn groups(&self) -> Result<TableRows> {
        let mut groups = Vec::with_capacity(self.roots.len());
        for (owner, root) in self.roots.iter().enumerate() {
            if self.game.orders_group(root.pointer)? != root.handle {
                return Err("native army group changed during plan capture");
            }
            let colour = Block::<16>(self.game.field(root.pointer, group::COLOUR)?);
            groups.push(OrdersGroupPlanRow {
                group: root.handle,
                red: colour.field(0)?,
                green: colour.field(4)?,
                blue: colour.field(8)?,
                alpha: colour.field(12)?,
                primary_orders: self.ids(owner, root.pointer, group::PRIMARY_ORDER_DATA)?,
                fallback_orders: self.ids(owner, root.pointer, group::SECONDARY_ORDER_DATA)?,
                name: self.game.text(root.pointer + group::NAME)?,
            });
        }
        groups.sort_unstable_by_key(|row| row.group);
        Ok(TableRows::OrdersGroupPlans(groups))
    }

    fn order(&self, visit: &order::Visit) -> Result<(&group::Root, &ArmyOrderRow)> {
        let root = self
            .roots
            .get(visit.owner)
            .ok_or("native plan owner outside census")?;
        let key = (root.handle, visit.instance());
        let index = self
            .orders
            .binary_search_by_key(&key, |row| (row.owner_group, row.instance))
            .map_err(|_| "native army order missing from census")?;
        Ok((root, &self.orders[index]))
    }

    fn plans(&self, transport: &mut Transport) -> Result<Vec<ArmyOrderPlanRow>> {
        let mut plans = Vec::with_capacity(self.orders.len());
        for visit in self.visits.iter().filter(|visit| visit.pointer != 0) {
            let (root, row) = self.order(visit)?;
            plans.push(self.plan(root, visit, row, transport)?);
        }
        plans.sort_unstable_by_key(|row| (row.owner_group, row.instance));
        Ok(plans)
    }

    fn plan(
        &self,
        root: &group::Root,
        visit: &order::Visit,
        row: &ArmyOrderRow,
        transport: &mut Transport,
    ) -> Result<ArmyOrderPlanRow> {
        let game = self.game;
        let pointer = visit.pointer;
        let body = Block::<CHILDREN>::read(game, pointer)?;
        if body.pointer(0)? != game.site(ORDER)?
            || body.pointer(order::OWNER)? != root.pointer
            || body.field::<u32>(order::ID)? != row.instance
            || body.field::<i32>(order::TYPE)? != row.order_type
        {
            return Err("native army order changed during plan capture");
        }
        let route = body.field::<u8>(order::CONDITION_CACHE)?;
        let naval = row.order_type == order::TYPE_INVASION;
        let paradrop = row.order_type == order::TYPE_PARADROP
            && route != 0
            && (row.paradrop_target as i32) > 0;
        let assigned_divisions = game
            .pointers(pointer, order::ASSIGNED_MEMBER_DATA)?
            .into_iter()
            .map(|member| {
                let unit = member
                    .checked_sub(cunit::SCHEDULED_MEMBER)
                    .ok_or("invalid native assigned unit")?;
                let (handle, class) = game.unit(unit)?;
                if class != 0 {
                    return Err("native order assigned to non-division");
                }
                if naval || paradrop {
                    let entry = transport.entry(handle).or_default();
                    self.transport(unit, pointer, row, entry);
                }
                Ok(handle)
            })
            .collect::<Result<Vec<_>>>()?;
        let mut names = [const { Vec::new() }; 6];
        if matches!(
            row.order_type,
            order::TYPE_MOVE | order::TYPE_INVASION | order::TYPE_PARADROP
        ) {
            for (name, offset) in names.iter_mut().zip(order::NAME_STRINGS) {
                *name = body.text(game, pointer, offset)?;
            }
        }
        let [
            name_prefix,
            name,
            name_first,
            name_second,
            name_unique,
            name_postfix,
        ] = names;
        let front = body.field(order::FRONT_BINDING)?;
        let child_fronts = if front != self.invalid && !row.path.is_empty() {
            self.children(root, row, pointer).ok()
        } else {
            None
        };
        let invasion_transports = if row.order_type == order::TYPE_INVASION
            && body.pointer(8)? == game.site(CONVOY_SUBSCRIBER)?
        {
            Some(body.field(0x10)?)
        } else {
            None
        };
        let execution = if matches!(row.order_type, order::TYPE_INVASION | order::TYPE_PARADROP) {
            let paradrop = if row.order_type == order::TYPE_PARADROP && route != 0 {
                Some(ParadropPreparationInputs {
                    progress: body.field(order::ACCUMULATED_PREPARATION)?,
                    terms: self.preparation(root, row).ok(),
                })
            } else {
                None
            };
            Some(OrderExecutionInputs {
                route_is_ok: Some(route),
                paradrop,
            })
        } else {
            None
        };
        Ok(ArmyOrderPlanRow {
            owner_group: root.handle,
            instance: row.instance,
            front,
            front_valid: u8::from(front != self.invalid),
            section: body.field(order::FRONT_SECTION)?,
            segment_start: body.field(order::SEGMENT_START)?,
            segment_end: body.field(order::SEGMENT_END)?,
            blitz: body.field(order::MOVE_SPECIAL)?,
            withdraw: body.field(order::WITHDRAW)?,
            fallback: body.field(order::FALLBACK)?,
            virtual_order: body.field(order::VIRTUAL)?,
            has_child: body.field(order::HAS_CHILD)?,
            owner_override: game.orders_group(body.pointer(order::OWNER_OVERRIDE)?)?,
            assigned_divisions,
            predecessors: self.ids(visit.owner, pointer, order::PREDECESSOR_DATA)?,
            successors: self.ids(visit.owner, pointer, order::SUCCESSOR_DATA)?,
            name_prefix,
            name,
            name_first,
            name_second,
            name_unique,
            name_postfix,
            child_fronts: Value(child_fronts),
            invasion_transports: Value(invasion_transports),
            execution: Value(execution),
        })
    }

    fn children(
        &self,
        root: &group::Root,
        row: &ArmyOrderRow,
        pointer: usize,
    ) -> Result<OrderChildFrontInputs> {
        let game = self.game;
        let id = row.path[0];
        let province = game.pointer(
            self.provinces
                .element(id, 8)
                .ok_or("native child front province missing")?,
            0,
        )?;
        if game.province_id(province, self.provinces)? != id {
            return Err("native child front province mismatch");
        }
        let area = game.pointer(province, PROVINCE_AREA)?;
        game.check(
            area,
            super::CONTROLLER_AREA,
            "native child front area type mismatch",
        )?;
        let mut inputs = OrderChildFrontInputs {
            area_province_count: game.field(area, ccontroller_area::PROVINCE_COUNT)?,
            ..Default::default()
        };
        if inputs.area_province_count <= 2 {
            return Ok(inputs);
        }
        let array = game.array(pointer, CHILDREN, CHILD_STRIDE)?;
        inputs.count = Some(array.count);
        if array.count == 0 {
            inputs.sections = Some(Vec::new());
        } else if row.order_type == order::TYPE_LINE
            && game.field::<u8>(root.pointer, group::IS_ARMY_GROUP)? != 0
        {
            let count = game.array(root.pointer, ARMY_GROUP_CHILDREN, 8)?.count;
            inputs.group_child_count = Some(count as i32);
            if count > 0 {
                let mut sections = Vec::new();
                for i in 0..array.count.min(count) {
                    let child = array
                        .element(i, CHILD_STRIDE)
                        .ok_or("native child front missing")?;
                    game.check(child, CHILD, "native child front type mismatch")?;
                    let group = self
                        .groups
                        .get(&game.pointer(child, 8)?)
                        .ok_or("native child front group missing")?;
                    sections.push(OrderChildFront {
                        group: *group,
                        segment_start: game.field(child, 0x20)?,
                        segment_end: game.field(child, 0x24)?,
                    });
                }
                inputs.sections = Some(sections);
            }
        }
        Ok(inputs)
    }

    fn fronts(&self, plans: &[ArmyOrderPlanRow]) -> Result<Vec<FrontRow>> {
        let game = self.game;
        let handles: BTreeSet<_> = plans
            .iter()
            .filter(|plan| plan.front_valid != 0)
            .map(|plan| plan.front)
            .collect();
        let mut rows = Vec::with_capacity(handles.len());
        for front in handles {
            if front as u32 != cfront::REFERENCE_TYPE {
                return Err("native front reference type mismatch");
            }
            let Some(pointer) = creference_registry::resolve_linux(game, &game.image, front)?
            else {
                continue;
            };
            if game.reference(pointer, FRONT, cfront::REFERENCE_TYPE)? != front {
                return Err("native front registry mismatch");
            }
            let mut row = FrontRow {
                front,
                ..Default::default()
            };
            let mut seen = HashSet::new();
            for section in game.pointers(pointer, cfront::SECTIONS)? {
                game.check(section, SECTION, "native front section type mismatch")?;
                let id = game.field(section, section::ID)?;
                if game.pointer(section, section::FRONT)? != pointer || !seen.insert(id) {
                    return Err("native front section identity mismatch");
                }
                row.section_ids.push(id);
                let pairs = game.array(section, section::PAIRS, 16)?;
                let provinces = entries::<16, _>(game, pairs, |pair| {
                    Ok([
                        game.province_id(pair.pointer(0)?, self.provinces)?,
                        game.province_id(pair.pointer(8)?, self.provinces)?,
                    ])
                })?;
                row.province_pairs.extend(provinces.into_iter().flatten());
                row.section_ends.push(
                    u32::try_from(row.province_pairs.len())
                        .map_err(|_| "native front section too large")?,
                );
            }
            rows.push(row);
        }
        Ok(rows)
    }
}
