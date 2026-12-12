pub const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
pub const MIN_SPAN: f64 = 12.0;

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { yoe + era * 400 + 1 } else { yoe + era * 400 }, m, d)
}

fn epoch() -> i64 {
    days_from_civil(1936, 1, 1)
}

pub fn hour_of(y: i64, month0: i64, d: i64, h: i64) -> f64 {
    let (y, m) = (y + month0.div_euclid(12), month0.rem_euclid(12) + 1);
    ((days_from_civil(y, m, d) - epoch()) * 24 + h) as f64
}

#[derive(Clone, Copy, Debug)]
pub struct Date {
    pub year: i64,
    pub month0: usize,
    pub day: i64,
    pub hour: i64,
}

pub fn date_at(hour: f64) -> Date {
    let h = hour.floor() as i64;
    let (y, m, d) = civil_from_days(epoch() + h.div_euclid(24));
    Date { year: y, month0: (m - 1) as usize, day: d, hour: h.rem_euclid(24) }
}

pub fn total() -> f64 {
    hour_of(1988, 0, 1, 0)
}

pub fn start() -> f64 {
    hour_of(1941, 2, 14, 6)
}

pub fn gap() -> [f64; 2] {
    [hour_of(1939, 4, 1, 0), hour_of(1939, 6, 1, 0)]
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unit {
    Year,
    Month,
    Hour,
}

#[derive(Clone, Copy, Debug)]
pub struct Level {
    pub unit: Unit,
    pub n: i64,
    pub approx: f64,
}

pub const LEVELS: [Level; 9] = [
    Level { unit: Unit::Year, n: 10, approx: 87660.0 },
    Level { unit: Unit::Year, n: 5, approx: 43830.0 },
    Level { unit: Unit::Year, n: 1, approx: 8766.0 },
    Level { unit: Unit::Month, n: 3, approx: 2191.0 },
    Level { unit: Unit::Month, n: 1, approx: 730.0 },
    Level { unit: Unit::Hour, n: 168, approx: 168.0 },
    Level { unit: Unit::Hour, n: 24, approx: 24.0 },
    Level { unit: Unit::Hour, n: 6, approx: 6.0 },
    Level { unit: Unit::Hour, n: 1, approx: 1.0 },
];

pub const PARENT: [i32; 9] = [-1, 0, 0, 2, 2, 4, 4, 6, 6];

pub fn boundaries(level: Level, from: f64, to: f64) -> Vec<f64> {
    let (from, to) = (from.max(0.0), to.min(total()));
    let mut out = Vec::new();
    if level.unit == Unit::Hour {
        let n = level.n as f64;
        let mut h = (from / n).ceil() * n;
        while h <= to {
            out.push(h);
            h += n;
        }
        return out;
    }
    let d = date_at(from);
    let (mut y, mut m) = (d.year, d.month0 as i64);
    if level.unit == Unit::Year {
        y = y.div_euclid(level.n) * level.n;
        m = 0;
    } else {
        m = m.div_euclid(level.n) * level.n;
    }
    loop {
        let h = hour_of(y, m, 1, 0);
        if h > to {
            break;
        }
        if h >= from {
            out.push(h);
        }
        if level.unit == Unit::Year {
            y += level.n;
        } else {
            m += level.n;
            y += m.div_euclid(12);
            m = m.rem_euclid(12);
        }
    }
    out
}

pub fn label_of(level: Level, h: f64) -> String {
    let d = date_at(h);
    match level.unit {
        Unit::Year => d.year.to_string(),
        Unit::Month => MONTHS[d.month0].to_owned(),
        Unit::Hour if level.n >= 24 => d.day.to_string(),
        Unit::Hour => format!("{:02}:00", d.hour),
    }
}

pub fn major_of(level: Level, h: f64) -> String {
    let d = date_at(h);
    match level.unit {
        Unit::Year | Unit::Month => d.year.to_string(),
        Unit::Hour if level.n >= 24 => format!("{} {}", MONTHS[d.month0], d.year),
        Unit::Hour => format!("{} {} {}", d.day, MONTHS[d.month0], d.year),
    }
}

pub fn span_label(s: f64) -> String {
    if s >= 8766.0 * 1.5 {
        format!("{} yr", (s / 8766.0).round())
    } else if s >= 730.0 * 1.5 {
        format!("{} mo", (s / 730.0).round())
    } else if s >= 168.0 * 1.5 {
        format!("{} wk", (s / 168.0).round())
    } else if s >= 48.0 {
        format!("{} d", (s / 24.0).round())
    } else {
        format!("{} h", s.round())
    }
}

pub fn zoom_position(span: f64) -> f64 {
    (1.0 - (span / MIN_SPAN).ln() / (total() / MIN_SPAN).ln()).clamp(0.0, 1.0)
}

#[derive(Clone, Copy, Debug)]
pub struct View {
    pub from: f64,
    pub to: f64,
    pub playhead: f64,
}

impl View {
    pub fn whole() -> View {
        View { from: 0.0, to: total(), playhead: start() }
    }

    pub fn span(&self) -> f64 {
        self.to - self.from
    }

    pub fn zoomed(span: f64, playhead: f64) -> View {
        let span = span.clamp(MIN_SPAN, total());
        let from = (playhead - span * 0.35).clamp(0.0, total() - span);
        View { from, to: from + span, playhead }
    }
}

