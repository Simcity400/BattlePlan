fn group_marker_title(lead: &str, count: usize) -> String {
    if count <= 1 {
        lead.to_owned()
    } else {
        format!("{lead} (+{})", count - 1)
    }
}

pub const POWER_SPEND_MARKERS: &str = "Power spend markers: each payment is in the recorded log PowerSpendPayments, which no dataset reads as occurrences; politics.power-spending holds totals since the stretch began";

pub fn bop_range_side(min_raw: i64, max_raw: i64) -> i8 {
    if max_raw <= 0 {
        -1
    } else if min_raw >= 0 {
        1
    } else {
        0
    }
}

pub fn bop_interior_thresholds(ranges: &[(i64, i64)], min_raw: i64, max_raw: i64) -> Vec<i64> {
    let mut out: Vec<i64> = Vec::new();
    for &(a, b) in ranges {
        for v in [a, b] {
            if v > min_raw && v < max_raw {
                out.push(v);
            }
        }
    }
    if min_raw < 0 && max_raw > 0 {
        out.push(0);
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn format_fixed_trimmed(raw: i64, decimals: u8) -> String {
    let negative = raw < 0;
    let abs = raw.unsigned_abs();
    let scale = 10u64.pow(u32::from(decimals));
    let (whole, frac) = (abs / scale, abs % scale);
    let prefix = if negative { "\u{2212}" } else { "" };
    if decimals == 0 || frac == 0 {
        return format!("{prefix}{whole}");
    }
    let width = usize::from(decimals);
    let digits = format!("{frac:0width$}");
    format!("{prefix}{whole}.{}", digits.trim_end_matches('0'))
}

fn format_threat_delta(raw_fixed5: i64) -> String {
    let sign = if raw_fixed5 > 0 { "+" } else { "" };
    format!("{sign}{}%", format_fixed_trimmed(raw_fixed5, 5))
}

pub fn format_threat_group(lead_reason: &str, lead_delta: Option<i64>, count: usize) -> (String, Option<String>) {
    let amount = lead_delta.map_or_else(|| "\u{2014}".to_owned(), format_threat_delta);
    let title = group_marker_title(&format!("{lead_reason} ({amount})"), count);
    let detail = (count > 1).then(|| format!("{count} threat events at this hour."));
    (title, detail)
}

#[cfg(test)]
mod tests {
    use super::{bop_interior_thresholds, bop_range_side, format_threat_delta, format_threat_group, group_marker_title};

    #[test]
    fn bop_range_sides_and_thresholds_and_threat_deltas() {
        assert_eq!(bop_range_side(-100_000, -30_000), -1);
        assert_eq!(bop_range_side(-30_000, 30_000), 0);
        assert_eq!(bop_range_side(30_000, 100_000), 1);
        assert_eq!(bop_interior_thresholds(&[(-100_000, -30_000), (-30_000, 30_000), (30_000, 100_000)], -100_000, 100_000), vec![-30_000, 0, 30_000]);
        assert_eq!(group_marker_title("Border clash", 3), "Border clash (+2)");
        assert_eq!(format_threat_delta(250_000), "+2.5%");
        assert_eq!(format_threat_delta(-100_000), "\u{2212}1%");
        assert_eq!(format_threat_group("Border clash", Some(250_000), 1), ("Border clash (+2.5%)".to_owned(), None));
        assert_eq!(format_threat_group("Border clash", None, 1), ("Border clash (\u{2014})".to_owned(), None));
        assert_eq!(format_threat_group("Border clash", None, 3), ("Border clash (\u{2014}) (+2)".to_owned(), Some("3 threat events at this hour.".to_owned())));
    }
}
