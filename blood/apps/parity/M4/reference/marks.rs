use crate::{Out, maybe};
use engagement_fold::{fold::Recording, form::AtHour};
use replay::campaign::recorded::{Recorded, Which};
use replay_data::rows::TableId;
use std::{io, path::Path};
use viewer_engagements::engagement_history::{CombatFlags, History, LAND_ICON, NAVAL_ICON, kept_frames};
use viewer_foundation::{
    country_index::CountryIndex,
    perspective::Country,
    visibility::Relations,
};

const STEPS: i32 = 8;

pub fn told(out: &mut Out, recording: &str, hours: &[(u32, i32)]) -> io::Result<()> {
    let recorded = Recorded::open_as(Path::new(recording), Which::Newest)?;
    for &(run, asked) in hours {
        let span = *recorded.index.iter().find(|span| span.run.0 == run && span.first_hour <= asked && asked <= span.last_hour).unwrap();
        let mut fold = Recording::new(asked % 2 == 0);
        for hour in asked..asked + STEPS {
            if hour > span.last_hour {
                break;
            }
            let frame = recorded.frame(&span, hour, TABLES)?;
            fold.hour(hour, Some(&frame), hour == asked && asked % 3 == 0, false);
            let index = CountryIndex::read(&frame)?;
            let slots: Vec<u32> = index.tags().keys().copied().collect();
            let recorded_slot = viewer_foundation::allegiance::perspective(&frame, index.links())?;
            for (round, country) in [Country::Recorded, Country::Slot { slot: slots[hour.unsigned_abs() as usize / 5 % slots.len()], tag: String::new() }].into_iter().enumerate() {
                let Some((ours, _)) = viewer_foundation::fold_tables::resolve(recorded_slot, index.tags(), &country) else { continue };
                let relations = Relations::read(&frame, index.links());
                let relations = relations.as_ref().map_err(|reason| *reason);
                let history = History::recorded();
                history.show_recorded(frame.branch, frame.hour, Some(&AtHour::of(&fold)));
                for (way, history) in [("alone", None), ("followed", Some(&history))] {
                    let flags = CombatFlags::read(&frame, ours, index.links(), relations, history)?;
                    let mut lines = vec![format!("{ours} {}", maybe(flags.land_provenance.limitation()))];
                    for (kind, held) in [(LAND_ICON, &flags.land), (NAVAL_ICON, &flags.naval)] {
                        let (icons, _) = kept_frames(&frame, kind, ours, held, history)?;
                        for (combat, engaged) in held {
                            lines.push(format!("{combat} {} {}", engaged.code(), maybe(icons.get(combat).map(|kept| kept.number()))));
                        }
                    }
                    out.lines(&format!("{run} {asked} marks {} {round} {way}", hour - asked), &lines);
                }
            }
        }
    }
    Ok(())
}

const TABLES: &[TableId] = &[
    TableId::CountryLinks, TableId::Countries, TableId::CountryAppearance, TableId::LocalPlayer, TableId::FactionMembers, TableId::WarRelations, TableId::Subjects, TableId::CountryCounterInputs, TableId::ReservedCountryNaming,
    TableId::LandCombats, TableId::LandCombatSides, TableId::NavalCombats, TableId::NavalCombatDetails, TableId::NavalCombatParticipants, TableId::NavalCombatShips, TableId::TaskForces, TableId::Players, TableId::HumanControllers,
    TableId::CombatEngagementRefreshes,
];
