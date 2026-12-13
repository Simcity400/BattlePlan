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
}
