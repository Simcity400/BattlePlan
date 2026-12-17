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
