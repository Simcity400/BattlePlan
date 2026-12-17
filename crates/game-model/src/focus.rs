pub const FIXED: i64 = 100_000;
pub const NO_GAIN: &str = "Daily progress was not recorded";
pub const NO_DURATION: &str = "The focus's duration was not recorded";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgressFigures {
    pub elapsed_days: Option<u32>,
    pub permyriad: Option<u32>,
    pub days_left: Option<u32>,
    pub missing: Option<&'static str>,
}

pub fn duration_days(cost: f64, point_days: f64) -> Option<f64> {
    if !cost.is_finite() || cost <= 0.0 || !point_days.is_finite() || point_days <= 0.0 {
        return None;
    }
    let days = cost * point_days;
    (days.is_finite() && days > 0.0).then_some(days)
}

pub fn duration_fixed5(cost: f64, point_days: f64) -> Option<i64> {
    let days = duration_days(cost, point_days)?;
    let scaled = (days * FIXED as f64).round();
    if !scaled.is_finite() || scaled <= 0.0 || scaled > i64::MAX as f64 {
        return None;
    }
    let raw = scaled as i64;
    (raw > 0).then_some(raw)
}

pub fn progress_figures_fixed5(progress: Option<(i64, Option<i64>)>, total_fixed5: Option<i64>, paused: bool) -> ProgressFigures {
    let Some((raw, gain)) = progress else {
        return ProgressFigures { elapsed_days: None, permyriad: None, days_left: None, missing: Some(NO_GAIN) };
    };
    let Some(total) = total_fixed5.filter(|&days| days > 0) else {
        return ProgressFigures { elapsed_days: None, permyriad: None, days_left: None, missing: Some(NO_DURATION) };
    };
    let done = raw.clamp(0, total);
    let remaining = total - done;
    let permyriad = u32::try_from(i128::from(done) * 10_000 / i128::from(total)).unwrap_or(10_000);
    let elapsed = u32::try_from(done / FIXED).unwrap_or(0);
    match gain {
        _ if paused => ProgressFigures { elapsed_days: Some(elapsed), permyriad: Some(permyriad), days_left: None, missing: None },
        Some(gain) if gain > 0 => {
            let left = u32::try_from((i128::from(remaining) + i128::from(gain) - 1) / i128::from(gain)).unwrap_or(u32::MAX);
            ProgressFigures { elapsed_days: Some(elapsed), permyriad: Some(permyriad), days_left: Some(left), missing: None }
        }
        _ => ProgressFigures { elapsed_days: Some(elapsed), permyriad: Some(permyriad), days_left: None, missing: Some(NO_GAIN) },
    }
}

pub fn progress_figures(progress: Option<(i64, Option<i64>)>, total_days: Option<f64>, paused: bool) -> ProgressFigures {
    let total_fixed5 = total_days.and_then(|days| {
        if !days.is_finite() || days <= 0.0 {
            return None;
        }
        let scaled = (days * FIXED as f64).round();
        (scaled.is_finite() && scaled > 0.0 && scaled <= i64::MAX as f64).then_some(scaled as i64)
    });
    progress_figures_fixed5(progress, total_fixed5, paused)
}

pub fn current_day(elapsed_days: u32, total_fixed5: i64) -> u32 {
    let ceil_total = if total_fixed5 <= 0 {
        1
    } else {
        u32::try_from((i128::from(total_fixed5) + i128::from(FIXED) - 1) / i128::from(FIXED)).unwrap_or(u32::MAX).max(1)
    };
    elapsed_days.saturating_add(1).min(ceil_total)
}

pub fn format_days_fixed5(total_fixed5: i64) -> String {
    let hundredths = (i128::from(total_fixed5.max(0)) * 100 + i128::from(FIXED) / 2) / i128::from(FIXED);
    let whole = hundredths / 100;
    let frac = (hundredths % 100) as u32;
    if frac == 0 {
        whole.to_string()
    } else if frac.is_multiple_of(10) {
        format!("{whole}.{}", frac / 10)
    } else {
        format!("{whole}.{frac:02}")
    }
}
