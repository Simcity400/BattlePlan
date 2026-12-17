use super::*;
use engine_native_parts::cequipment_type as eq;
use crate::raid_database as db;

fn pointer(m: &impl Memory, at: usize, offset: usize) -> Result<usize, &'static str> {
    Ok(field::<u64>(m, at, offset)? as usize)
}
fn map(
    m: &impl Memory,
    base: usize,
    at: usize,
    kind: u32,
    sink: &mut Sink<'_>,
) -> Result<(), &'static str> {
    let sink = std::cell::RefCell::new(sink);
    let mut previous = 0;
    db::equipment_map(
        m,
        at,
        "raid tooltip operand unreadable",
        |count| {
            sink.borrow_mut().push(
                kind,
                0,
                i64::try_from(count).map_err(|_| "raid equipment order count overflow")?,
            )
        },
        |node| {
            let equipment = pointer(m, node, db::NODE_EQUIPMENT)?;
            if equipment <= previous {
                return Err("raid equipment pointer order invalid");
            }
            context::authenticate(m, base, equipment, eq::VTABLE_RVA)?;
            let token = field::<u32>(m, equipment, eq::TOKEN)?;
            if token == 0 {
                return Err("raid equipment order token null");
            }
            previous = equipment;
            sink.borrow_mut().push(kind, token, 0)
        },
    )
}
fn subunits(m: &impl Memory, base: usize, sink: &mut Sink<'_>) -> Result<(), &'static str> {
    use engine_native_parts::csub_unit_definition as subunit;
    let array = subunit::Database::read(m, base)?.vector();
    sink.raid = 0;
    sink.ordinal = 0;
    for index in 0..array.count {
        let p = pointer(
            m,
            array.element(index, 8).ok_or("subunit index overflow")?,
            0,
        )?;
        context::authenticate(
            m,
            base,
            p,
            if index == 0 {
                subunit::NULL_VTABLE_RVA
            } else {
                subunit::VTABLE_RVA
            },
        )?;
        let token = if index == 0 {
            0
        } else {
            field(m, p, subunit::TOKEN)?
        };
        sink.push(
            SUBUNIT_ACTIVE,
            token,
            i64::from(field::<u8>(m, p, subunit::IS_REAL)?),
        )?;
    }
    Ok(())
}

pub(super) fn capture(
    m: &impl Memory,
    base: usize,
    sink: &mut Sink<'_>,
) -> Result<(), &'static str> {
    subunits(m, base, sink)?;
    let db = engine_sites::at(base, db::SINGLETON_RVA).ok_or("raid database withheld")?;
    let db = pointer(m, db, 0)?;
    let types = Array::read(m, db + db::DEFINITIONS, 8).ok_or("raid definitions header invalid")?;
    for i in 0..types.count {
        let p = pointer(
            m,
            types
                .element(i, 8)
                .ok_or("raid definition index overflow")?,
            0,
        )?;
        context::authenticate(m, base, p, db::TYPE_VTABLE_RVA)?;
        let token = field::<u32>(m, p, db::TYPE_TOKEN)?;
        if token == 0 {
            return Err("raid definition has null type token");
        }
        sink.raid = definition_key(token);
        sink.ordinal = 0;
        map(m, base, p + db::ESSENTIAL_EQUIPMENT, ESSENTIAL_ORDER, sink)?;
        map(
            m,
            base,
            p + db::ADDITIONAL_EQUIPMENT,
            ADDITIONAL_ORDER,
            sink,
        )?;
    }
    Ok(())
}
