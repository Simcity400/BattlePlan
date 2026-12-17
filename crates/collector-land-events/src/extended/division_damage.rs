use engine_allocation as allocation;
use engine_land_inputs::land_edges as edges;
use replay_data::rows::LandDivisionDamageRow;
use std::collections::HashMap;

pub(crate) const HIT_UNREADABLE: &str = "a division damage hit could not be read";
pub(crate) const EXIT_UNREADABLE: &str = "a division's combat exit could not be read, so its damage could not be closed";
const FRAMING: &str = "division damage record framing invalid";
pub(crate) const EDGE_OUTSIDE: &str = "a land combat edge lies outside the drained hours, so the hour's division damage is withheld";
const OVERFLOW: &str = "division damage total overflow";
const ATTACKERS: &str = "a division was damaged by more attackers than a row id can number";
const ALLOCATION: &str = "collector allocation failed";

#[derive(Clone, Copy)]
struct Open {
    combat: u64,
    attacker: u64,
    army: u64,
    strength: i64,
}

pub(crate) struct Fold {
    open: Option<HashMap<u64, Vec<Open>>>,
}

impl Fold {
    pub(crate) const fn new() -> Self {
        Self { open: None }
    }

    pub(crate) fn clear(&mut self) {
        self.open = None;
    }

    pub(crate) fn apply(
        &mut self,
        words: &[u64],
        first: u64,
        hours: (i32, i32),
        out: &mut Vec<LandDivisionDamageRow>,
    ) -> Result<(), &'static str> {
        out.clear();
        let result = self.fold(words, first, hours, out);
        if result.is_err() {
            self.clear();
            out.clear();
        }
        result
    }

    fn fold(
        &mut self,
        words: &[u64],
        first: u64,
        (from_hour, to_hour): (i32, i32),
        out: &mut Vec<LandDivisionDamageRow>,
    ) -> Result<(), &'static str> {
        let open = self.open.get_or_insert_with(HashMap::new);
        let mut at = 0;
        while at < words.len() {
            let size = usize::try_from(words[at]).map_err(|_| FRAMING)?;
            let end = at
                .checked_add(size)
                .filter(|&end| size >= 2 && end <= words.len())
                .ok_or(FRAMING)?;
            let record = &words[at + 1..end];
            if matches!(record[0], edges::OPENED | edges::EXITED) {
                let hour = edges::unpack(*record.get(2).ok_or(FRAMING)?).unwrap_or(to_hour);
                if hour < from_hour || hour > to_hour {
                    return Err(EDGE_OUTSIDE);
                }
            }
            match record[0] {
                edges::HIT => {
                    let hit = edges::Hit::decode(record).ok_or(FRAMING)?;
                    if hit.withheld != 0 {
                        return Err(HIT_UNREADABLE);
                    }
                    allocation::reserve_map(open, 1).map_err(|_| ALLOCATION)?;
                    let held = open.entry(hit.target).or_default();
                    match held
                        .iter_mut()
                        .find(|open| open.combat == hit.combat && open.attacker == hit.attacker && open.army == hit.army)
                    {
                        Some(open) => open.strength = open.strength.checked_add(hit.strength).ok_or(OVERFLOW)?,
                        None => {
                            allocation::reserve_push_batch(held, 1).map_err(|_| ALLOCATION)?;
                            held.push(Open { combat: hit.combat, attacker: hit.attacker, army: hit.army, strength: hit.strength });
                        }
                    }
                }
                edges::EXITED => {
                    let &[_, _, hour, withheld, _, division, ..] = record else {
                        return Err(FRAMING);
                    };
                    if withheld as u8 & edges::DIVISION_UNREADABLE != 0 {
                        return Err(EXIT_UNREADABLE);
                    }
                    if let Some(held) = open.remove(&division) {
                        let hour = edges::unpack(hour).unwrap_or(to_hour);
                        let id = first.wrapping_add(at as u64) << 16;
                        allocation::reserve_push_batch(out, held.len()).map_err(|_| ALLOCATION)?;
                        for (ordinal, open) in held.into_iter().enumerate() {
                            let ordinal = u16::try_from(ordinal).map_err(|_| ATTACKERS)?;
                            out.push(LandDivisionDamageRow {
                                id: id | u64::from(ordinal),
                                hour,
                                combat: open.combat,
                                target: division,
                                attacker: open.attacker,
                                army: (open.army != 0).then_some(open.army),
                                strength_raw: open.strength,
                            });
                        }
                    }
                }
                1 | 7 => {
                    let division = record.get(if record[0] == 1 { 1 } else { 2 }).ok_or(FRAMING)?;
                    open.remove(division);
                }
                _ => {}
            }
            at = end;
        }
        Ok(())
    }
}
