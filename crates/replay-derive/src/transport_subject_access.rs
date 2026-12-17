use crate::rows::{RelationLinkRow, TransportSubjectAccess, ZeroSubjectInputs};
type Fact<T> = Result<T, String>;

pub fn current(
    rows: &[RelationLinkRow],
    owner_raw: u32,
    owner_slot: u32,
    target_slot: u32,
    hour: i32,
) -> Fact<Option<&TransportSubjectAccess>> {
    let row = |slot| -> Fact<Option<&RelationLinkRow>> {
        let mut found = rows
            .iter()
            .filter(|row| row.country == owner_raw && row.target_index == slot);
        let value = found.next();
        if found.next().is_some() {
            return Err("transport subject status key duplicated".into());
        }
        Ok(value)
    };
    let certificate = row(owner_slot)?
        .ok_or("transport subject owner coverage not recorded")?
        .transport_subject
        .require("RelationLinks.transport_subject")?
        .as_ref()
        .ok_or("transport subject owner coverage refused")?;
    if !certificate.sample_hour.fresh_at(hour) {
        return Err("transport subject owner coverage stale".into());
    }
    if !certificate.complete_owner
        || certificate.target_raw.is_some()
        || certificate.subject.is_some()
    {
        return Err("transport subject owner coverage malformed".into());
    }
    let Some(row) = row(target_slot)? else {
        return Ok(None);
    };
    let packet = row
        .transport_subject
        .require("RelationLinks.transport_subject")?
        .as_ref()
        .ok_or("transport subject status capture refused")?;
    if !packet.sample_hour.fresh_at(hour) {
        return Err("transport subject status stale".into());
    }
    if packet.complete_owner {
        return Err("transport subject reached owner certificate as a status".into());
    }
    Ok(Some(packet))
}

pub fn matches(
    subject: &ZeroSubjectInputs,
    target: Fact<u32>,
    mut canonical: impl FnMut(u32) -> Fact<u32>,
) -> Fact<bool> {
    let parties = match (subject.relation_type, subject.parties) {
        (None, None) => return Ok(false),
        (Some(kind), parties) => match (kind == engine_executable::fixed_tokens::FixedToken::SubjectRelation.id(), parties) {
            (false, None) => return Ok(false),
            (true, Some(parties)) => parties,
            _ => return Err("transport subject native branches malformed".into()),
        },
        _ => return Err("transport subject native branches malformed".into()),
    };
    let mut equal = |party: Option<u32>| -> Fact<bool> {
        let party = party.ok_or("transport subject endpoint refused or unreached")?;
        let target = target.clone()?;
        Ok(party == target
            || (party != 0 && target != 0 && canonical(party)? == canonical(target)?))
    };
    let first = equal(parties[0]);
    if first == Ok(true) {
        return Ok(true);
    }
    let second = equal(parties[1]);
    if second == Ok(true) {
        return Ok(true);
    }
    first?;
    second
}
