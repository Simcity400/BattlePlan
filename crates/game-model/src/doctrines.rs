use crate::research::{TextState, format_fixed5};

pub const MASTERY_SCORE_MISSING: &str = "Recorded mastery score is absent, so step status cannot be determined.";
pub const UNLOCKED_COUNT_MISSING: &str = "Recorded unlocked step count is absent, so step status cannot be determined.";
pub const UNLOCKED_COUNT_NEGATIVE: &str = "Recorded unlocked step count is negative, so step status cannot be determined.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepStatus {
    Unlocked,
    Next,
    Locked,
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvaluatedStep {
    pub index: usize,
    pub delta_fixed5: Result<i64, String>,
    pub cumulative_fixed5: Result<i64, String>,
    pub status: StepStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctrineStepDetail {
    pub ordinal: u32,
    pub token: String,
    pub name: TextState,
    pub delta_fixed5: Result<i64, String>,
    pub cumulative_fixed5: Result<i64, String>,
    pub status: StepStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctrineTrackDetail {
    pub holder_tag: String,
    pub holder_slot: u32,
    pub folder_ordinal: u32,
    pub track_ordinal: u32,
    pub as_of_hour: i32,
    pub folder_id: Option<String>,
    pub folder_name: TextState,
    pub grand_name: Option<TextState>,
    pub track_name: TextState,
    pub sub_token: Option<String>,
    pub sub_name: Option<TextState>,
    pub art_handle: Option<String>,
    pub mastery_fixed5: Result<i64, String>,
    pub bank_fixed5: Result<i64, String>,
    pub daily_fixed5: Result<i64, String>,
    pub effective_daily_fixed5: Result<i64, String>,
    pub unlocked_count: Result<i32, String>,
    pub ceiling_fixed5: Result<Option<i64>, String>,
    pub remaining_for_next_fixed5: Result<Option<i64>, String>,
    pub steps: Result<Vec<DoctrineStepDetail>, String>,
}

pub fn cumulative_thresholds(steps: &[Result<i64, String>]) -> Result<Vec<i64>, String> {
    let mut sum = 0_i64;
    let mut out = Vec::with_capacity(steps.len());
    for step in steps {
        let delta = match step {
            Ok(value) => *value,
            Err(why) => return Err(why.clone()),
        };
        if delta < 0 {
            return Err("Doctrine reward mastery threshold is negative".to_owned());
        }
        sum = sum.checked_add(delta).ok_or_else(|| "Doctrine reward mastery thresholds overflowed i64".to_owned())?;
        out.push(sum);
    }
    Ok(out)
}

pub fn track_ceiling(cumulative: &[i64]) -> Option<i64> {
    cumulative.last().copied().filter(|&last| last > 0)
}

pub fn evaluate_steps(
    mastery_fixed5: Option<i64>,
    unlocked_count: Option<i32>,
    deltas: &[Result<i64, String>],
) -> Vec<EvaluatedStep> {
    let status_error = if mastery_fixed5.is_none() {
        Some(MASTERY_SCORE_MISSING.to_owned())
    } else {
        match unlocked_count {
            None => Some(UNLOCKED_COUNT_MISSING.to_owned()),
            Some(n) if n < 0 => Some(UNLOCKED_COUNT_NEGATIVE.to_owned()),
            Some(_) => None,
        }
    };
    let unlocked = unlocked_count.and_then(|n| usize::try_from(n).ok());
    let mut running: Result<i64, String> = Ok(0);
    let mut out = Vec::with_capacity(deltas.len());
    for (index, delta) in deltas.iter().enumerate() {
        let cumulative_fixed5 = match (&running, delta) {
            (Ok(sum), Ok(d)) if *d < 0 => {
                let err = "Doctrine reward mastery threshold is negative".to_owned();
                running = Err(err.clone());
                Err(err)
            }
            (Ok(sum), Ok(d)) => match sum.checked_add(*d) {
                Some(next) => {
                    running = Ok(next);
                    Ok(next)
                }
                None => {
                    let err = "Doctrine reward mastery thresholds overflowed i64".to_owned();
                    running = Err(err.clone());
                    Err(err)
                }
            },
            (Ok(_), Err(why)) => {
                running = Err(why.clone());
                Err(why.clone())
            }
            (Err(why), _) => Err(why.clone()),
        };
        let status = match (&status_error, unlocked) {
            (Some(why), _) => StepStatus::Unknown(why.clone()),
            (None, Some(u)) if index < u => StepStatus::Unlocked,
            (None, Some(u)) if index == u => StepStatus::Next,
            (None, Some(_)) => StepStatus::Locked,
            (None, None) => StepStatus::Unknown(UNLOCKED_COUNT_MISSING.to_owned()),
        };
        out.push(EvaluatedStep { index, delta_fixed5: delta.clone(), cumulative_fixed5, status });
    }
    out
}

pub fn remaining_for_next(mastery_fixed5: Option<i64>, steps: &[EvaluatedStep]) -> Result<Option<i64>, String> {
    let Some(mastery) = mastery_fixed5 else {
        return Err(MASTERY_SCORE_MISSING.to_owned());
    };
    if let Some(StepStatus::Unknown(why)) = steps.first().map(|s| &s.status) {
        return Err(why.clone());
    }
    let Some(next) = steps.iter().find(|s| s.status == StepStatus::Next) else {
        return Ok(None);
    };
    let needed = next.cumulative_fixed5.as_ref().map_err(Clone::clone)?;
    Ok(Some((*needed - mastery).max(0)))
}

pub fn parse_doctrine_subject(subject: &str) -> Option<(&str, u32, u32, u32)> {
    let (holder, rest) = subject.split_once("/f/")?;
    let (tag, holder_slot) = holder.rsplit_once('#')?;
    if tag.is_empty() {
        return None;
    }
    let (folder_part, track_part) = rest.split_once("/t/")?;
    Some((tag, holder_slot.parse().ok()?, folder_part.parse().ok()?, track_part.parse().ok()?))
}

pub fn format_mastery_fixed5(raw: i64) -> String {
    format_fixed5(raw, 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cumulative_thresholds_accumulate_deltas_and_reject_errors_or_negatives() {
        let steps = vec![Ok(10_000_000), Ok(15_000_000), Ok(25_000_000)];
        let cum = cumulative_thresholds(&steps).unwrap();
        assert_eq!(cum, vec![10_000_000, 25_000_000, 50_000_000]);
        assert_eq!(track_ceiling(&cum), Some(50_000_000));
        assert_eq!(track_ceiling(&[]), None);
        assert_eq!(track_ceiling(&[0]), None);

        let with_err = vec![Ok(10_000_000), Err("default mastery missing".to_owned())];
        assert!(cumulative_thresholds(&with_err).unwrap_err().contains("default mastery missing"));

        let negative = vec![Ok(-1)];
        assert!(cumulative_thresholds(&negative).unwrap_err().contains("negative"));
    }

    #[test]
    fn evaluate_steps_marks_unlocked_next_locked_and_withholds_status_when_score_is_unknown() {
        let deltas = vec![Ok(10_000_000), Ok(15_000_000), Ok(25_000_000)];
        let steps = evaluate_steps(Some(18_000_000), Some(1), &deltas);
        assert_eq!(steps[0].status, StepStatus::Unlocked);
        assert_eq!(steps[1].status, StepStatus::Next);
        assert_eq!(steps[2].status, StepStatus::Locked);
        assert_eq!(steps[1].cumulative_fixed5, Ok(25_000_000));
        assert_eq!(remaining_for_next(Some(18_000_000), &steps), Ok(Some(7_000_000)));

        let all_done = evaluate_steps(Some(50_000_000), Some(3), &deltas);
        assert!(all_done.iter().all(|s| s.status == StepStatus::Unlocked));
        assert_eq!(remaining_for_next(Some(50_000_000), &all_done), Ok(None));

        let missing_score = evaluate_steps(None, Some(1), &deltas);
        assert!(missing_score.iter().all(|s| matches!(s.status, StepStatus::Unknown(ref r) if r == MASTERY_SCORE_MISSING)));
        assert_eq!(remaining_for_next(None, &missing_score), Err(MASTERY_SCORE_MISSING.to_owned()));

        let partial_deltas = vec![Ok(10_000_000), Err("DEFAULT_REWARD_MASTERY absent".to_owned()), Ok(20_000_000)];
        let partial = evaluate_steps(Some(12_000_000), Some(1), &partial_deltas);
        assert_eq!(partial[0].cumulative_fixed5, Ok(10_000_000));
        assert!(partial[1].cumulative_fixed5.as_ref().unwrap_err().contains("DEFAULT_REWARD_MASTERY"));
        assert!(partial[2].cumulative_fixed5.as_ref().unwrap_err().contains("DEFAULT_REWARD_MASTERY"));
        assert!(remaining_for_next(Some(12_000_000), &partial).unwrap_err().contains("DEFAULT_REWARD_MASTERY"));
    }

    #[test]
    fn doctrine_subject_and_mastery_format_round_trip() {
        assert_eq!(parse_doctrine_subject("KQA#0/f/1/t/2"), Some(("KQA", 0, 1, 2)));
        assert_eq!(parse_doctrine_subject("KQA#0/f/1"), None);
        assert_eq!(format_mastery_fixed5(10_000_000), "100");
        assert_eq!(format_mastery_fixed5(12_550_000), "125.5");
    }
}
