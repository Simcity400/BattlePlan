use widget_core::model::{Paint, Valid};
use widget_core::value::{Bound, Reason};
use scene_marks::Color;
use widget_core::{Art, Fixed, Format, NumberFormat, Value};
use widget_time_chart::{Role, TimeChartBuilder, TimeChartModel, Who};

use crate::family_page::{GAP, JAN_1936, NAMES, TAGS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chart {
    Lines,
    Stacked,
    Share,
    Gaps,
    Labels,
    Zoom,
    Campaign,
    Parts,
    Split,
}

pub const CHARTS: [Chart; 9] = [Chart::Lines, Chart::Stacked, Chart::Share, Chart::Gaps, Chart::Labels, Chart::Zoom, Chart::Campaign, Chart::Parts, Chart::Split];

pub const CAMPAIGN_END: i32 = JAN_1936 + 24 * 365 * 6;

const MAP_COLOURS: [u32; 8] = [0x5a6ea0, 0xa83c3c, 0x4f8c50, 0x96783c, 0x785a96, 0x469696, 0xb48c64, 0x6e6e6e];
const PARTS: [(&str, f64); 3] = [("Military", 30.0), ("Naval", 8.0), ("Civilian", 40.0)];

const BRANCHES: [&str; 4] = ["Infantry", "Armour", "Air", "Navy"];
const BLOCS: [&str; 3] = ["Axis", "Allies", "Comintern"];

fn wave(e: usize, hour: i32, base: f64, wobble: f64) -> i64 {
    let h = f64::from(hour - JAN_1936);
    let s = e as f64 * 1.37;
    let w = 1.0 + wobble * (h * (0.0009 + 0.0003 * (s % 1.0)) + s).sin() + 0.08 * (h * 0.0061 + s * 2.1).sin();
    (base * (1.0 + 0.35 * (s % 1.3)) * w * (1.0 + h / 30_000.0)).round() as i64
}

fn known(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

fn reason(r: &str) -> Reason {
    Reason::new(r).expect("reason")
}

fn country(e: usize) -> Who {
    Who::named(NAMES[e], Paint::Series((e % 20) as u8)).art(Art::new(format!("flag:{e}"), TAGS[e]))
}

impl Chart {
    pub fn title(self) -> (&'static str, &'static str) {
        match self {
            Chart::Lines => ("Factories", "Draw-in, followed country"),
            Chart::Stacked => ("Army by branch", "Stacked, last 365 days"),
            Chart::Share => ("World industry", "Share, last 180 days"),
            Chart::Gaps => ("Manpower", "Gap, partial readings, events"),
            Chart::Labels => ("Divisions", "End labels, last 21 days"),
            Chart::Zoom => ("Political power", "Zoomed window"),
            Chart::Campaign => ("Factories", "Whole campaign"),
            Chart::Parts => ("Factories", "Hover with parts"),
            Chart::Split => ("Factories", "Split by type"),
        }
    }

    pub fn countries(self) -> bool {
        matches!(self, Chart::Campaign | Chart::Parts | Chart::Split)
    }

    fn part(e: usize, k: usize, hour: i32) -> i64 {
        wave(e * 3 + k, hour, PARTS[k].1 / (1.0 + e as f64 * 0.35), 0.3).max(0)
    }

    fn countries_chart(self, hour: i32) -> Valid<TimeChartModel> {
        let mut b = TimeChartBuilder::lines(JAN_1936, hour, "Available", Format::Integer);
        b.step().unit("Factories").split(self == Chart::Split);
        for e in 0..self.lines() {
            let who = Who::named(NAMES[e], Paint::Recorded(Color::hex(MAP_COLOURS[e]))).art(Art::new(format!("flag:{e}"), TAGS[e]));
            let hours = || (JAN_1936..=hour).step_by(24);
            b.line(TAGS[e], who).readings(hours().map(|h| (h, known((0..PARTS.len()).map(|k| Self::part(e, k, h)).sum()))));
            if self == Chart::Campaign {
                continue;
            }
            for (k, (name, _)) in PARTS.iter().enumerate() {
                b.line(&format!("{}~part{k}", TAGS[e]), Who::named(name, Paint::Series(k as u8)).role(Role::Part)).readings(hours().map(|h| (h, known(Self::part(e, k, h)))));
            }
        }
        b.build().expect("scripted chart builds")
    }

    fn every(self) -> i32 {
        match self {
            Chart::Gaps | Chart::Labels => 6,
            _ => 24,
        }
    }

    pub fn lines(self) -> usize {
        match self {
            Chart::Lines => 8,
            Chart::Stacked => BRANCHES.len(),
            Chart::Share => BLOCS.len(),
            Chart::Gaps => 4,
            Chart::Labels => 12,
            Chart::Zoom => 3,
            Chart::Campaign => 8,
            Chart::Parts => 6,
            Chart::Split => 4,
        }
    }

    fn key(self, e: usize) -> String {
        match self {
            Chart::Stacked => BRANCHES[e].to_lowercase(),
            Chart::Share => BLOCS[e].to_lowercase(),
            _ => TAGS[e].to_owned(),
        }
    }

    fn value(self, e: usize, hour: i32) -> Option<Value> {
        if (hour - JAN_1936) % self.every() != 0 {
            return None;
        }
        Some(match self {
            Chart::Lines => known(wave(e, hour, 60.0, 0.25)),
            Chart::Stacked => known(wave(e + 3, hour, 40.0, 0.3)),
            Chart::Share => known(wave(e + 6, hour, 100.0, 0.4)),
            Chart::Gaps => {
                let v = wave(e, hour, 900.0, 0.3);
                if e == 1 && (1400..1700).contains(&(hour - JAN_1936)) {
                    Value::partial(Fixed::integer(i128::from(v)), reason("2 states unread"), Bound::AtLeast)
                } else {
                    known(v)
                }
            }
            Chart::Labels => known(40 + 2 * e as i64 + wave(e, hour, 4.0, 0.6)),
            Chart::Zoom => known(wave(e + 2, hour, 120.0, 0.5) - 100),
            Chart::Campaign | Chart::Parts | Chart::Split => known((0..PARTS.len()).map(|k| Self::part(e, k, hour)).sum()),
        })
    }

    pub fn build(self, hour: i32) -> Valid<TimeChartModel> {
        if self.countries() {
            return self.countries_chart(hour);
        }
        let (title, _) = self.title();
        let mut b = match self {
            Chart::Stacked => TimeChartBuilder::stacked(JAN_1936, hour, title, Format::Integer),
            Chart::Share => TimeChartBuilder::share(JAN_1936, hour, title, Format::Integer),
            Chart::Zoom => TimeChartBuilder::lines(JAN_1936, hour, title, Format::Number(NumberFormat::new(0).signed())),
            _ => TimeChartBuilder::lines(JAN_1936, hour, title, Format::Integer),
        };
        match self {
            Chart::Lines => {
                b.follow(TAGS[0]).area();
            }
            Chart::Stacked => {
                b.trailing_days(365);
            }
            Chart::Share => {
                b.trailing_days(180).end_labels(true);
            }
            Chart::Labels => {
                b.trailing_days(21);
            }
            Chart::Gaps => {
                b.trailing_days(120).step();
            }
            Chart::Zoom | Chart::Campaign | Chart::Parts | Chart::Split => {}
        }
        let gap = self == Chart::Gaps && hour >= GAP.0;
        if gap {
            b.gap(GAP.0, (hour > GAP.1).then_some(GAP.1), widget_time_chart::Darkness::Gap, "The game was not running");
        }
        for e in 0..self.lines() {
            let who = match self {
                Chart::Stacked => Who::named(BRANCHES[e], Paint::Series((e * 2) as u8)),
                Chart::Share => Who::named(BLOCS[e], Paint::Series([5, 0, 2][e])),
                _ => country(e),
            };
            let mut line = b.line(&self.key(e), who);
            let mut h = JAN_1936;
            while h <= hour {
                let inside = gap && h >= GAP.0 && h <= GAP.1;
                if !inside && let Some(v) = self.value(e, h) {
                    line = line.reading(h, v);
                }
                if gap && h == GAP.1 + 1 && self.value(e, h).is_none() {
                    line = line.reading(h, known(wave(e, h, 900.0, 0.3)));
                }
                h += 1;
            }
        }
        if self == Chart::Gaps {
            let mut at = JAN_1936 + 500;
            let mut n = 0;
            while at <= hour {
                b.marker(&format!("event:{n}"), at, if n % 2 == 0 { "War declared" } else { "Peace signed" }).detail("Between Arvenia and Belmar").art(Art::new(format!("flag:{}", n % 4), TAGS[n % 4]));
                at += 611;
                n += 1;
            }
        }
        b.build().expect("scripted chart builds")
    }

    pub fn step(self, model: &Valid<TimeChartModel>, to: i32) -> Valid<TimeChartModel> {
        if self.countries() {
            return self.build(to);
        }
        let mut next = model.clone();
        let from = model.hour();
        let mut st = model.step(to).expect("forward step");
        for h in from + 1..=to {
            if self == Chart::Gaps && h == GAP.0 {
                st.gap_begins(h, widget_time_chart::Darkness::Gap, "The game was not running");
            }
            if self == Chart::Gaps && h == GAP.1 + 1 {
                st.gap_ends(GAP.1);
            }
            let inside = self == Chart::Gaps && h >= GAP.0 && h <= GAP.1;
            for e in 0..self.lines() {
                let resume = self == Chart::Gaps && h == GAP.1 + 1;
                let v = if inside { None } else if resume { Some(known(wave(e, h, 900.0, 0.3))) } else { self.value(e, h) };
                if let Some(v) = v {
                    st.reading_at(&self.key(e), h, &v);
                }
            }
            if self == Chart::Gaps && (h - JAN_1936 - 500) >= 0 && (h - JAN_1936 - 500) % 611 == 0 {
                let n = ((h - JAN_1936 - 500) / 611) as usize;
                st.marker_with(&format!("event:{n}"), h, if n % 2 == 0 { "War declared" } else { "Peace signed" }, Some("Between Arvenia and Belmar"), Some(Art::new(format!("flag:{}", n % 4), TAGS[n % 4])));
            }
        }
        next.apply(&st.finish().expect("scripted step")).expect("scripted step applies");
        next
    }
}

pub struct Feed {
    pub chart: Chart,
    model: Option<Valid<TimeChartModel>>,
}

impl Feed {
    pub fn new(chart: Chart) -> Self {
        Feed { chart, model: None }
    }

    pub fn at(&mut self, hour: i32) -> &Valid<TimeChartModel> {
        let stale = self.model.as_ref().is_none_or(|m| m.hour() > hour);
        if stale {
            self.model = Some(self.chart.build(hour));
        } else if let Some(m) = &self.model
            && m.hour() < hour
        {
            self.model = Some(self.chart.step(m, hour));
        }
        self.model.as_ref().expect("model present")
    }
}
