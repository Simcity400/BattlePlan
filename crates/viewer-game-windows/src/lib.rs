use std::sync::Arc;

use facts::{Reading, Subject};
use viewer_window_host::*;

mod compose;
mod designer_menu;
mod designer_preview;
pub mod division_designer;
pub mod equipment_designer;
pub mod event_window;
pub mod facts;
pub mod industrial_organisation;
pub mod naval_battle;
pub mod refusal;

pub(crate) const NO_FRAMES: &str = "The game windows read only through the recording’s reader.";
pub(crate) const NO_EVENT: &str = "That row names no event the feed recorded.";
pub const NO_TEMPLATE: &str = "That row names no division template.";

pub fn open(subject: Subject<'_>, reading: &Reading<'_>) -> Result<(&'static dyn Window, Facts), GameWindowError> {
    match subject {
        Subject::Equipment => Ok((&equipment_designer::DESIGNER, designer_of_row(reading)?)),
        Subject::Organisation => Ok((&industrial_organisation::ORGANISATION, through_reader(reading)?)),
        Subject::Event => Ok((&event_window::EVENT, event_of_row(reading)?)),
        Subject::Division => Ok((&division_designer::DESIGNER, template_of_row(reading)?)),
        Subject::NavalBattle(shown) => Ok((&naval_battle::NAVAL_BATTLE, Facts::new(reading.asked.clone(), None, shown.clone(), Vec::new()))),
        Subject::Refused { title, why } => {
            let refusal = refusal::Refused { title: title.to_owned(), why: why.to_owned() };
            Ok((&refusal::REFUSAL, Facts::new(reading.asked.clone(), None, refusal, Vec::new())))
        }
    }
}

fn template_of_row(reading: &Reading<'_>) -> Result<Facts, GameWindowError> {
    let frames = reading.frames.ok_or_else(|| GameWindowError::refused(NO_FRAMES))?;
    let row = native_land::template_view::TemplateShown::of(&reading.asked.subject).ok_or_else(|| GameWindowError::refused(NO_TEMPLATE))?;
    let shown = division_designer::Shown { template: row.template, hour: row.hour, stats: row.stats };
    let definitions = division_designer::Defs(reading.definitions.cloned());
    Ok(Facts::new(reading.asked.clone(), None, division_designer::Read { frames: facts::Reads(Arc::clone(frames)), shown, definitions }, Vec::new()))
}

fn event_of_row(reading: &Reading<'_>) -> Result<Facts, GameWindowError> {
    let row = native_politics::feed_view::EventShown::of(&reading.asked.subject).ok_or_else(|| GameWindowError::refused(NO_EVENT))?;
    let shown = event_window::Shown {
        news: row.news,
        offered: row.offered,
        title: row.title,
        description: row.description,
        picture: row.picture,
        stand_in: dataset::art::EVENT_UNKNOWN.to_owned(),
        options: row.options,
        options_note: row.options_note,
        seen: row.seen,
    };
    Ok(Facts::new(reading.asked.clone(), None, shown, Vec::new()))
}

fn designer_of_row(reading: &Reading<'_>) -> Result<Facts, GameWindowError> {
    let frames = reading.frames.ok_or_else(|| GameWindowError::refused(NO_FRAMES))?;
    let read = facts::Defined { frames: facts::Reads(Arc::clone(frames)), definitions: division_designer::Defs(reading.definitions.cloned()) };
    Ok(Facts::new(reading.asked.clone(), None, read, Vec::new()))
}

fn through_reader(reading: &Reading<'_>) -> Result<Facts, GameWindowError> {
    let frames = reading.frames.ok_or_else(|| GameWindowError::refused(NO_FRAMES))?;
    Ok(Facts::new(reading.asked.clone(), None, facts::Reads(Arc::clone(frames)), Vec::new()))
}
