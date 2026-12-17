
use replay_data::{
    naval_trees, naval_trees::Owner, naval_trees::SideSource, naval_trees::Trees,
    rows::NavalModifierTreeSampleRow, rows::tables,
};
use replay_frame::frame::DecodedFrame;

const LISTED: usize = 40;

#[derive(Default)]
pub(super) struct Checker {
    hours: u64,
    unsampled: std::collections::BTreeMap<String, u64>,
    incomplete: u64,
    samples: u64,
    equal: u64,
    identity_mismatches: u64,
    tree_mismatches: u64,
    unjoined: u64,
    listed: Vec<String>,
}

impl Checker {
    pub(super) fn observe(&mut self, frame: &DecodedFrame) {
        self.hours += 1;
        let samples = match frame.complete::<tables::NavalModifierTreeSamples>() {
            Ok(samples) => samples,
            Err(error) => {
                *self.unsampled.entry(error.to_string()).or_default() += 1;
                self.incomplete += 1;
                return;
            }
        };
        if samples.is_empty() {
            *self
                .unsampled
                .entry("no diagnostic samples recorded".into())
                .or_default() += 1;
            return;
        }
        let (Ok(rows), Ok(details), Ok(ships)) = (
            frame.complete::<tables::NavalModifierTrees>(),
            frame.complete::<tables::NavalCombatDetails>(),
            frame.complete::<tables::NavalCombatShips>(),
        ) else {
            self.incomplete += 1;
            return;
        };
        let Some(trees) = Trees::new(rows) else {
            self.incomplete += 1;
            return;
        };
        for sample in samples {
            self.samples += 1;
            let joined = join(sample, details, ships);
            let Some(owner) = joined else {
                self.unjoined += 1;
                self.list(frame.hour, sample, "playback cannot find the occurrence");
                continue;
            };
            if (owner.kind as u8, owner.owner, owner.sub) != (sample.kind, sample.owner, sample.sub)
            {
                self.identity_mismatches += 1;
                self.list(
                    frame.hour,
                    sample,
                    &format!("playback joins {owner:?}, the capture filed the source elsewhere"),
                );
                continue;
            }
            let recorded = trees
                .row(owner)
                .map(|row| row.trees.as_slice())
                .unwrap_or_default();
            if recorded == sample.trees.as_slice() {
                self.equal += 1;
            } else {
                self.tree_mismatches += 1;
                self.list(
                    frame.hour,
                    sample,
                    &format!(
                        "recorded trees for keys {:?} differ from the fresh read for keys {:?}",
                        recorded.iter().map(|tree| tree.key).collect::<Vec<_>>(),
                        sample.trees.iter().map(|tree| tree.key).collect::<Vec<_>>()
                    ),
                );
            }
        }
    }

    fn list(&mut self, hour: i32, sample: &NavalModifierTreeSampleRow, what: &str) {
        if self.listed.len() < LISTED {
            self.listed.push(format!(
                "hour {hour}, combat {:#x} side {} slot {} source {} (scope {}): {what}",
                sample.combat, sample.side, sample.battle_slot, sample.ordinal, sample.scope
            ));
        }
    }

    pub(super) fn failures(&self) -> [u64; 2] {
        [
            self.identity_mismatches + self.tree_mismatches,
            self.incomplete + self.unjoined,
        ]
    }

    pub(super) fn print(&self) {
        println!(
            "NavalModifierTrees oracle: {} hours, {} samples, {} equal, {} identity mismatches, {} tree mismatches, {} unjoined, {} hours with incomplete tables",
            self.hours,
            self.samples,
            self.equal,
            self.identity_mismatches,
            self.tree_mismatches,
            self.unjoined,
            self.incomplete
        );
        for (reason, hours) in &self.unsampled {
            println!("  hours without samples ({reason}): {hours}");
        }
        for line in &self.listed {
            println!("  mismatch: {line}");
        }
    }
}

fn join(
    sample: &NavalModifierTreeSampleRow,
    details: &[replay_data::rows::NavalCombatDetailsRow],
    ships: &[replay_data::rows::NavalCombatShipRow],
) -> Option<Owner> {
    let side = usize::from(sample.side);
    if sample.battle_slot == u32::MAX {
        let detail = details
            .iter()
            .find(|detail| detail.combat == sample.combat)?;
        let source = SideSource::from_ordinal(sample.ordinal)?;
        return naval_trees::side_source(
            detail.combat,
            detail.sides.get(side)?,
            detail.sides.get(1 - side.min(1))?,
            source,
        );
    }
    let ship = ships.iter().find(|ship| {
        ship.combat == sample.combat
            && usize::from(ship.side) == side
            && ship.battle_slot == sample.battle_slot
    })?;
    let source = ship
        .weapon_context
        .sources
        .get(usize::from(sample.ordinal))?;
    naval_trees::ship_source(ship.ship, &ship.weapon_context, source)
}
