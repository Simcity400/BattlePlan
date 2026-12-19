use super::{Block, Game, Result, Rva, Snapshot, TableId, TableRows, cadence, status};
use crate::native::game::land::{DIVISION_TEMPLATE, MANPOWER, NAME_MEMBER};
use engine_deployment::{
    cmilitary_deployment as deployment, cmilitary_deployment_conveyor as conveyor,
    cmilitary_deployment_line as line, manpower_value_entry,
};
use engine_native::{
    allocation_equipment_row, cequipment_variant::pool, cname_group_member as member,
    creferenced_division_template as template,
};
use engine_native_parts::carmy_manpower_values;
use replay_data::rows::{
    DeploymentConveyorRow, DeploymentEquipmentRow, DeploymentLineRow, DeploymentManpowerRow,
};

const CONVEYOR: Rva = Rva(0x43b11a8);
const DEPLOYMENT_LINE: Rva = Rva(0x43b1140);
const DEPLOYMENT: Rva = Rva(0x43b1088);
const PERSISTENT_DEPLOYMENT: Rva = Rva(0x43b10e0);
const CONVEYORS: usize = 0x68;
const TEMPLATE: usize = 0x18;
const NAME: usize = 0x20;
const AMOUNT: usize = 0x40;
const LOCATION: usize = 0x44;
const PRIORITY: usize = 0x48;
const LINES: usize = 0x70;
const ROLE_TOKEN: usize = 0x88;
const CLOSED: usize = 0x8c;
const EXILE_COUNTRY: usize = 0x90;
const LINE_NAME: usize = 0x18;
const LINE_AMOUNT: usize = 0x20;
const LINE_DEPLOYMENT: usize = 0x28;
const LINE_PARENT: usize = 0x30;

#[derive(Default)]
struct Deployments {
    conveyors: Vec<DeploymentConveyorRow>,
    lines: Vec<DeploymentLineRow>,
    manpower: Vec<DeploymentManpowerRow>,
    equipment: Vec<DeploymentEquipmentRow>,
}

impl Game {
    pub(super) fn deployments(
        &self,
        sources: &[(u32, usize)],
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        let rows = if cadence::should_walk(TableId::DeploymentConveyors, hour, full) {
            self.deployment_rows(sources)
        } else {
            Err(cadence::SKIPPED_REASON)
        };
        snapshot.group(
            [
                TableId::DeploymentConveyors,
                TableId::DeploymentLines,
                TableId::DeploymentManpower,
                TableId::DeploymentEquipment,
            ],
            rows,
        );
    }

    fn deployment_rows(&self, sources: &[(u32, usize)]) -> Result<[TableRows; 4]> {
        let mut rows = Deployments::default();
        for &(country, production) in sources {
            let manager = self.deployment_manager(self.pointer(production, status::COUNTRY)?)?;
            for (ordinal, pointer) in self.pointers(manager, CONVEYORS)?.into_iter().enumerate() {
                let handle = self.reference(pointer, CONVEYOR, conveyor::REFERENCE_TYPE)?;
                let body = Block::<{ EXILE_COUNTRY + 4 }>::read(self, pointer)?;
                let template = self.reference(
                    body.pointer(TEMPLATE)?,
                    DIVISION_TEMPLATE,
                    template::REFERENCE_TYPE,
                )?;
                if template == 0 {
                    return Err("native deployment conveyor missing division template");
                }
                let exile = body.field::<u32>(EXILE_COUNTRY)?;
                let conveyor = DeploymentConveyorRow {
                    handle,
                    country,
                    ordinal: ordinal as u32,
                    template,
                    amount: body.field(AMOUNT)?,
                    location: body.field(LOCATION)?,
                    priority: body.field(PRIORITY)?,
                    role_token: body.field(ROLE_TOKEN)?,
                    closed: body.field(CLOSED)?,
                    name: body.text(self, pointer, NAME)?,
                    exile_country: (exile != 0).then_some(exile),
                };
                for (ordinal, child) in self.pointers(pointer, LINES)?.into_iter().enumerate() {
                    rows.line(self, &conveyor, pointer, ordinal as u32, child)?;
                }
                rows.conveyors.push(conveyor);
            }
        }
        rows.conveyors.sort_unstable_by_key(|row| row.handle);
        rows.lines.sort_unstable_by_key(|row| row.handle);
        rows.manpower
            .sort_unstable_by_key(|row| (row.line, row.side, row.ordinal));
        rows.equipment
            .sort_unstable_by_key(|row| (row.line, row.ordinal));
        Ok([
            TableRows::DeploymentConveyors(rows.conveyors),
            TableRows::DeploymentLines(rows.lines),
            TableRows::DeploymentManpower(rows.manpower),
            TableRows::DeploymentEquipment(rows.equipment),
        ])
    }
}

impl Deployments {
    fn line(
        &mut self,
        game: &Game,
        conveyor: &DeploymentConveyorRow,
        parent: usize,
        ordinal: u32,
        pointer: usize,
    ) -> Result<()> {
        let handle = game.reference(pointer, DEPLOYMENT_LINE, line::REFERENCE_TYPE)?;
        if game.pointer(pointer, LINE_PARENT)? != parent {
            return Err("native deployment conveyor backlink mismatch");
        }
        let name = game.pointer(pointer, LINE_NAME)?;
        game.check(name, NAME_MEMBER, "native deployment name type mismatch")?;
        let deployment = game.pointer(pointer, LINE_DEPLOYMENT)?;
        let body = Block::<{ deployment::HALTING_REASON_PRESENT + 1 }>::read(game, deployment)?;
        if body.pointer(0)? != game.site(DEPLOYMENT)?
            || body.pointer(deployment::SECONDARY_VTABLE)? != game.site(PERSISTENT_DEPLOYMENT)?
            || body.pointer(deployment::OWNING_LINE)? != pointer
        {
            return Err("native military deployment type or line mismatch");
        }
        let pool = deployment + deployment::EQUIPMENT_POOL;
        game.inventory(pool, |ordinal, variant_handle, amount_raw| {
            self.equipment.push(DeploymentEquipmentRow {
                line: handle,
                ordinal,
                variant_handle,
                amount_raw,
            });
        })?;
        let allocations = game.array(pool, pool::ALLOCATIONS, allocation_equipment_row::STRIDE)?;
        self.lines.push(DeploymentLineRow {
            handle,
            conveyor: conveyor.handle,
            country: conveyor.country,
            ordinal,
            name_order: game.field(name, member::ORDER)?,
            amount: game.field(pointer, LINE_AMOUNT)?,
            training_raw: body.field(deployment::TRAINING)?,
            max_training_raw: body.field(deployment::MAX_TRAINING)?,
            max_manpower: body.field(deployment::MAX_MANPOWER)?,
            allow_zero_entries: body.field(deployment::EQUIPMENT_POOL + pool::ALLOW_ZERO)?,
            equipment_allocations: allocations
                .count
                .try_into()
                .map_err(|_| "native deployment allocation count overflow")?,
            distributable_priority: body.field(deployment::DISTRIBUTABLE_PRIORITY)?,
            halting_reason_present: body.field(deployment::HALTING_REASON_PRESENT)?,
            halting_reason: body.field(deployment::HALTING_REASON)?,
            custom_name: game.text(name + member::OVERRIDE_NAME)?,
            custom_flag_a: game.field(name, member::FLAG_A)?,
            custom_flag_b: game.field(name, member::FLAG_B)?,
        });
        for (side, offset) in [
            (deployment::SIDE_HAVE, deployment::MANPOWER_HAVE),
            (deployment::SIDE_NEED, deployment::MANPOWER_NEED),
        ] {
            if body.pointer(offset)? != game.site(MANPOWER)? {
                return Err("native deployment manpower type mismatch");
            }
            let array = game.array(
                deployment + offset,
                carmy_manpower_values::DATA,
                manpower_value_entry::STRIDE,
            )?;
            manpower_value_entry::visit_array(
                game,
                array,
                array.count as usize,
                |ordinal, source_country, amount| {
                    self.manpower.push(DeploymentManpowerRow {
                        line: handle,
                        side,
                        ordinal,
                        source_country,
                        amount,
                    });
                    Ok(())
                },
            )?;
        }
        Ok(())
    }
}
