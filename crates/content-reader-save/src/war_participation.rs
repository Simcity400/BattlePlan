
use super::{Decimal, Item, block, field, integer, invalid, required_bytes, scalar};
use std::io;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ledger {
    pub first: Vec<u8>,
    pub second: Vec<u8>,
    pub equipment_damage: i64,
    pub province_capture: i64,
    pub air_damage: i64,
    pub strategic_bombing: i64,
    pub sunk_ships: i64,
    pub sunk_convoys: i64,
    pub casualties: i64,
    pub lend_lease_sent: i64,
    pub lend_lease_received: i64,
    pub captured_provinces: Vec<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryHistory {
    pub owner: Vec<u8>,
    pub target: Vec<u8>,
    pub industry_sent: i64,
    pub fuel_sent: i64,
    pub industry_received: i64,
    pub fuel_received: i64,
}
pub(crate) fn parse_delivery_history(
    owner: &[u8],
    target: &[u8],
    items: &[Item],
) -> io::Result<DeliveryHistory> {
    let fixed =
        |key: &[u8]| -> io::Result<i64> { Ok(Decimal::parse(&required_bytes(items, key)?)?.raw) };
    Ok(DeliveryHistory {
        owner: owner.to_vec(),
        target: target.to_vec(),
        industry_sent: fixed(b"ic_given")?,
        fuel_sent: fixed(b"fuel_given")?,
        industry_received: fixed(b"ic_received")?,
        fuel_received: fixed(b"fuel_received")?,
    })
}

pub fn parse(items: &[Item]) -> io::Result<Ledger> {
    let fixed =
        |key: &[u8]| -> io::Result<i64> { Ok(Decimal::parse(&required_bytes(items, key)?)?.raw) };
    let captured_provinces = match field(items, b"captured_provinces")? {
        None => Vec::new(),
        Some(value) => {
            let entries = block(value)?;
            if entries.is_empty() {
                return Err(invalid(
                    "war participation emits captured provinces only for a nonempty set",
                ));
            }
            let mut captured = Vec::new();
            for entry in entries {
                if entry.key.is_some() {
                    return Err(invalid("war captured-province set has a keyed entry"));
                }
                let province = integer::<i32>(scalar(&entry.value)?)?;
                if captured
                    .last()
                    .is_some_and(|&previous| previous >= province)
                {
                    return Err(invalid(
                        "war captured-province set is not in signed key order",
                    ));
                }
                captured.push(province);
            }
            captured
        }
    };
    Ok(Ledger {
        first: required_bytes(items, b"first")?,
        second: required_bytes(items, b"second")?,
        equipment_damage: fixed(b"equipment_damage")?,
        province_capture: fixed(b"province_capture")?,
        air_damage: fixed(b"air_damage_str")?,
        strategic_bombing: fixed(b"strategic_air")?,
        sunk_ships: fixed(b"sunk_ship")?,
        sunk_convoys: fixed(b"convoy_attack")?,
        casualties: fixed(b"casualties")?,
        lend_lease_sent: fixed(b"lend_lease_sent")?,
        lend_lease_received: fixed(b"lend_lease_received")?,
        captured_provinces,
    })
}
