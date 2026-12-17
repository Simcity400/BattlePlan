use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DoctrineFolder {
    pub folder: Vec<u8>,
    pub grand_doctrine: Option<Vec<u8>>,
    pub tracks: Vec<DoctrineTrack>,
    pub completed_subdoctrines: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctrineTrack {
    pub sub_doctrine: Option<Vec<u8>>,
    pub rewards: i32,
    pub mastery: Decimal,
    pub mastery_bank: Decimal,
    pub daily_mastery: Decimal,
    pub leaders_daily_mastery: Vec<DoctrineLeaderMastery>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctrineLeaderMastery {
    pub leader: (u32, u32),
    pub mastery: Decimal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctrineCostReduction {
    pub uses: i32,
    pub name: Vec<u8>,
    pub cost_factor: Decimal,
    pub folder: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DoctrineTrackFilter {
    pub track: Option<Vec<u8>>,
    pub folder: Option<Vec<u8>>,
    pub grand_doctrine: Option<Vec<u8>>,
    pub sub_doctrine: Option<Vec<u8>>,
    pub track_index: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctrineMasteryGrant {
    pub name: Option<Vec<u8>>,
    pub relevant_tracks: DoctrineTrackFilter,
    pub daily_mastery: Decimal,
    pub bonus: Decimal,
    pub days: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctrineEquipmentBonus {
    pub id: Vec<u8>,
    pub index: i32,
    pub equipment_bonus: i32,
}

fn entries<T>(
    fields: &[Item],
    key: &[u8],
    mut parse: impl FnMut(&[Item]) -> io::Result<T>,
) -> io::Result<Vec<T>> {
    optional_block(fields, key)?
        .unwrap_or_default()
        .iter()
        .map(|entry| {
            if entry.key.is_some() {
                return Err(invalid(format!(
                    "{} entry must be anonymous",
                    String::from_utf8_lossy(key)
                )));
            }
            parse(block(&entry.value)?)
        })
        .collect()
}

fn emitted_bytes(fields: &[Item], key: &[u8]) -> io::Result<Vec<u8>> {
    bytes(fields, key)?
        .ok_or_else(|| invalid(format!("missing doctrine {}", String::from_utf8_lossy(key))))
}

fn required_integer<T: std::str::FromStr>(fields: &[Item], key: &[u8]) -> io::Result<T> {
    integer(&required_bytes(fields, key)?)
}

fn required_decimal(fields: &[Item], key: &[u8]) -> io::Result<Decimal> {
    decimal(fields, key)?
        .ok_or_else(|| invalid(format!("missing doctrine {}", String::from_utf8_lossy(key))))
}

pub(super) fn folders(fields: &[Item]) -> io::Result<Vec<DoctrineFolder>> {
    entries(fields, b"folder", |fields| {
        Ok(DoctrineFolder {
            folder: emitted_bytes(fields, b"folder")?,
            grand_doctrine: bytes(fields, b"grand_doctrine")?,
            tracks: entries(fields, b"tracks", |fields| {
                Ok(DoctrineTrack {
                    sub_doctrine: bytes(fields, b"sub_doctrine")?,
                    rewards: required_integer(fields, b"rewards")?,
                    mastery: required_decimal(fields, b"mastery")?,
                    mastery_bank: required_decimal(fields, b"mastery_bank")?,
                    daily_mastery: required_decimal(fields, b"daily_mastery")?,
                    leaders_daily_mastery: entries(fields, b"leaders_daily_mastery", |fields| {
                        let reference = block(
                            field(fields, b"leader")?
                                .ok_or_else(|| invalid("missing doctrine leader"))?,
                        )?;
                        Ok(DoctrineLeaderMastery {
                            leader: (
                                required_integer(reference, b"id")?,
                                required_integer(reference, b"type")?,
                            ),
                            mastery: required_decimal(fields, b"mastery")?,
                        })
                    })?,
                })
            })?,
            completed_subdoctrines: optional_block(fields, b"completed_subdoctrines")?
                .unwrap_or_default()
                .iter()
                .map(|entry| {
                    if entry.key.is_some() {
                        return Err(invalid("completed subdoctrine must be an unkeyed token"));
                    }
                    Ok(scalar(&entry.value)?.to_vec())
                })
                .collect::<io::Result<_>>()?,
        })
    })
}

pub(super) fn cost_reductions(fields: &[Item]) -> io::Result<Vec<Option<DoctrineCostReduction>>> {
    entries(fields, b"cost_reduction", |fields| {
        if fields.is_empty() {
            return Ok(None);
        }
        Ok(Some(DoctrineCostReduction {
            uses: required_integer(fields, b"uses")?,
            name: emitted_bytes(fields, b"name")?,
            cost_factor: required_decimal(fields, b"cost_factor")?,
            folder: emitted_bytes(fields, b"folder")?,
        }))
    })
}

pub(super) fn mastery_grants(fields: &[Item]) -> io::Result<Vec<Option<DoctrineMasteryGrant>>> {
    entries(fields, b"daily_mastery", |fields| {
        if fields.is_empty() {
            return Ok(None);
        }
        let filter = optional_block(fields, b"relevant_tracks")?
            .ok_or_else(|| invalid("missing doctrine relevant_tracks"))?;
        Ok(Some(DoctrineMasteryGrant {
            name: bytes(fields, b"name")?,
            relevant_tracks: DoctrineTrackFilter {
                track: bytes(filter, b"track")?,
                folder: bytes(filter, b"folder")?,
                grand_doctrine: bytes(filter, b"grand_doctrine")?,
                sub_doctrine: bytes(filter, b"sub_doctrine")?,
                track_index: field(filter, b"track_index")?
                    .map(|value| integer(scalar(value)?))
                    .transpose()?,
            },
            daily_mastery: required_decimal(fields, b"daily_mastery")?,
            bonus: required_decimal(fields, b"bonus")?,
            days: required_integer(fields, b"days")?,
        }))
    })
}

pub(super) fn equipment_bonuses(fields: &[Item]) -> io::Result<Vec<DoctrineEquipmentBonus>> {
    entries(fields, b"equipment_bonus", |fields| {
        Ok(DoctrineEquipmentBonus {
            id: required_bytes(fields, b"id")?,
            index: required_integer(fields, b"index")?,
            equipment_bonus: required_integer(fields, b"equipment_bonus")?,
        })
    })
}
