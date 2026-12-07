use dataset::State;
use game_model::doctrines::{DoctrineStepDetail, DoctrineTrackDetail, cumulative_thresholds, evaluate_steps, parse_doctrine_subject, remaining_for_next, track_ceiling};
use game_model::research::TextState;
use widget_core::model::{Cell, RowKey, Table};
use widget_core::{TextValue, Value};

use crate::doctrine::{
    COL_ART, COL_BANK, COL_DAILY, COL_EFFECTIVE_DAILY, COL_FOLDER_ID, COL_FOLDER_NAME, COL_GRAND_NAME, COL_MASTERY, COL_MAX, COL_REWARD_COUNT, COL_REWARD_ORDINAL, COL_SUB_NAME,
    COL_TRACK_NAME, COL_UNLOCKED, DOCTRINE,
};

pub const DETAIL: &str = "research:doctrine";

pub const NOT_A_TRACK: &str = "That row names no doctrine track";
pub const TRACK_ABSENT: &str = "The doctrine track is not recorded at this hour";
pub const NO_SUBDOCTRINE: &str = "No subdoctrine is chosen on this track";
pub const STEPS_ABSENT: &str = "The mastery steps are not recorded";

pub fn instance() -> dataset::Instance {
    DOCTRINE.instance(DOCTRINE.defaults())
}

fn column(table: &Table, key: &str) -> Result<usize, String> {
    table.column(key).ok_or_else(|| format!("{} holds no column {key}", DOCTRINE.name))
}

fn text_state(cell: &Cell) -> Option<TextState> {
    match cell.text()? {
        TextValue::Known(text) => Some(TextState::Known(text.as_str().to_owned())),
        TextValue::Partial { text, reason, .. } => Some(TextState::Partial { text: text.as_str().to_owned(), reason: reason.as_str().to_owned() }),
        TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Pending(why) => Some(TextState::NotRecorded(why.as_str().to_owned())),
    }
}

fn named(cell: &Cell) -> TextState {
    text_state(cell).unwrap_or_else(|| TextState::NotRecorded(String::new()))
}

fn why(value: &Value) -> String {
    value.reason().map_or_else(String::new, |why| why.as_str().to_owned())
}

fn fixed5(cell: &Cell) -> Result<i64, String> {
    let value = cell.value().ok_or_else(String::new)?;
    let fixed = value.measured().ok_or_else(|| why(value))?;
    let scaled = match fixed.scale() {
        5 => fixed.units(),
        scale if scale < 5 => fixed.units().checked_mul(10_i128.pow(u32::from(5 - scale))).ok_or_else(|| why(value))?,
        scale => fixed.units() / 10_i128.pow(u32::from(scale - 5)),
    };
    i64::try_from(scaled).map_err(|_| why(value))
}

fn whole(cell: &Cell) -> Result<i64, String> {
    let value = cell.value().ok_or_else(String::new)?;
    value.measured().and_then(|fixed| i64::try_from(fixed.trunc()).ok()).ok_or_else(|| why(value))
}

pub fn track_detail(doctrine: &State, subject: &str, hour: i32) -> Result<DoctrineTrackDetail, String> {
    if let Some(why) = &doctrine.missing {
        return Err(why.to_string());
    }
    let (holder_tag, holder_slot, folder_ordinal, track_ordinal) = parse_doctrine_subject(subject).ok_or(NOT_A_TRACK)?;
    let table = &doctrine.table;
    let at = table.position(&RowKey::from(subject)).ok_or(TRACK_ABSENT)?;
    let cells = table.rows()[at].cells.as_slice();
    let cell = |key: &str| column(table, key).map(|at| &cells[at]);
    let sub_name = text_state(cell(COL_SUB_NAME)?).ok_or(NO_SUBDOCTRINE)?;
    let unlocked_count = whole(cell(COL_UNLOCKED)?).and_then(|count| i32::try_from(count).map_err(|_| String::new()));
    let mastery_fixed5 = fixed5(cell(COL_MASTERY)?);
    let steps_known = whole(cell(COL_REWARD_COUNT)?).and_then(|count| fixed5(cell(COL_MAX)?).map(|_| count));
    let (steps, ceiling_fixed5, remaining_for_next_fixed5) = match steps_known {
        Err(why) => (Err(why.clone()), Err(why.clone()), Err(why)),
        Ok(count) => {
            let (ordinal_at, name_at, threshold_at) = (column(table, COL_REWARD_ORDINAL)?, column(table, COL_SUB_NAME)?, column(table, COL_MASTERY)?);
            let prefix = format!("{subject}/r/");
            let mut rewards: Vec<(u32, TextState, Result<i64, String>)> = table
                .rows()
                .iter()
                .filter(|row| row.key.as_str().starts_with(&prefix))
                .filter_map(|row| {
                    let ordinal = u32::try_from(whole(&row.cells[ordinal_at]).ok()?).ok()?;
                    Some((ordinal, named(&row.cells[name_at]), fixed5(&row.cells[threshold_at])))
                })
                .collect();
            rewards.sort_by_key(|(ordinal, ..)| *ordinal);
            if i64::try_from(rewards.len()).ok() != Some(count) {
                (Err(STEPS_ABSENT.to_owned()), Err(STEPS_ABSENT.to_owned()), Err(STEPS_ABSENT.to_owned()))
            } else {
                let mut before = Ok(0_i64);
                let deltas: Vec<Result<i64, String>> = rewards
                    .iter()
                    .map(|(_, _, cumulative)| {
                        let delta = match (&before, cumulative) {
                            (Ok(before), Ok(at)) => Ok(at - before),
                            (Err(why), _) | (_, Err(why)) => Err(why.clone()),
                        };
                        before = cumulative.clone();
                        delta
                    })
                    .collect();
                let evaluated = evaluate_steps(mastery_fixed5.as_ref().ok().copied(), unlocked_count.as_ref().ok().copied(), &deltas);
                let ceiling = cumulative_thresholds(&deltas).map(|cumulative| track_ceiling(&cumulative));
                let remaining = remaining_for_next(mastery_fixed5.as_ref().ok().copied(), &evaluated);
                let steps = rewards
                    .into_iter()
                    .zip(evaluated)
                    .map(|((ordinal, name, _), step)| DoctrineStepDetail { ordinal, token: String::new(), name, delta_fixed5: step.delta_fixed5, cumulative_fixed5: step.cumulative_fixed5, status: step.status })
                    .collect();
                (Ok(steps), ceiling, remaining)
            }
        }
    };
    Ok(DoctrineTrackDetail {
        holder_tag: holder_tag.to_owned(),
        holder_slot,
        folder_ordinal,
        track_ordinal,
        as_of_hour: hour,
        folder_id: cell(COL_FOLDER_ID)?.text().and_then(TextValue::text).map(|text| text.as_str().to_owned()),
        folder_name: named(cell(COL_FOLDER_NAME)?),
        grand_name: text_state(cell(COL_GRAND_NAME)?),
        track_name: named(cell(COL_TRACK_NAME)?),
        sub_token: None,
        sub_name: Some(sub_name),
        art_handle: match cell(COL_ART)? {
            Cell::Art(art) => Some(art.handle.to_string()),
            _ => None,
        },
        mastery_fixed5,
        bank_fixed5: fixed5(cell(COL_BANK)?),
        daily_fixed5: fixed5(cell(COL_DAILY)?),
        effective_daily_fixed5: fixed5(cell(COL_EFFECTIVE_DAILY)?),
        unlocked_count,
        ceiling_fixed5,
        remaining_for_next_fixed5,
        steps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctrine::DATASET;

    fn fixed_of(state: &State, key: &str, column: &str) -> Result<i64, String> {
        let at = state.table.position(&RowKey::from(key)).unwrap();
        fixed5(state.table.cell(at, state.table.column(column).unwrap()))
    }

    #[test]
    fn a_doctrine_track_reads_every_figure_and_step_from_the_doctrine_dataset_at_the_hour() {
        let campaign = crate::doctrine::tests::doctrine_campaign();
        let states = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&DATASET), &instance());
        let mut tracks = 0;
        for (hour, state) in &states {
            for row in state.table.rows() {
                let key = row.key.as_str();
                if parse_doctrine_subject(key).is_none() {
                    continue;
                }
                let Ok(detail) = track_detail(state, key, *hour) else { continue };
                tracks += 1;
                assert_eq!(detail.mastery_fixed5, fixed_of(state, key, COL_MASTERY), "{key} at {hour}: mastery is the dataset's");
                assert_eq!(detail.bank_fixed5, fixed_of(state, key, COL_BANK), "{key} at {hour}: banked is the dataset's");
                assert_eq!(detail.daily_fixed5, fixed_of(state, key, COL_DAILY));
                assert_eq!(detail.effective_daily_fixed5, fixed_of(state, key, COL_EFFECTIVE_DAILY));
                match (&detail.steps, &detail.ceiling_fixed5) {
                    (Ok(steps), Ok(ceiling)) => {
                        assert_eq!(ceiling.map(Ok), Some(fixed_of(state, key, COL_MAX)), "{key} at {hour}: the ceiling is the dataset's full track");
                        for step in steps {
                            assert_eq!(step.cumulative_fixed5, fixed_of(state, &format!("{key}/r/{}", step.ordinal), COL_MASTERY), "{key} step {}: the threshold is the reward row's", step.ordinal);
                        }
                    }
                    (Err(why), Err(_)) => assert!(matches!(fixed_of(state, key, COL_MAX), Err(_)) || why == STEPS_ABSENT, "{key} at {hour}: steps are refused only when the dataset does not hold them"),
                    other => panic!("{key} at {hour}: steps and ceiling disagree: {other:?}"),
                }
            }
        }
        assert!(tracks > 0, "the campaign holds chosen doctrine tracks");
        let (hour, state) = states.iter().next().unwrap();
        assert_eq!(track_detail(state, "nothing", *hour).unwrap_err(), NOT_A_TRACK);
        assert_eq!(track_detail(state, "ZZZ#99/f/0/t/0", *hour).unwrap_err(), TRACK_ABSENT);
    }
}
