#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Drill {
    pub title: Option<String>,
    pub suffix: String,
    pub parent: Option<String>,
    pub path: Vec<String>,
}

pub const BACK_TO: &str = "Back To";

impl Drill {
    pub fn title(&self, frame: &str) -> String {
        format!("{}{}", self.title.as_deref().unwrap_or(frame), self.suffix)
    }

    pub fn back(&self, frame: &str) -> String {
        format!("{BACK_TO} {}", self.parent.as_deref().unwrap_or(frame))
    }

    pub fn path(&self, frame: &str) -> String {
        std::iter::once(frame).chain(self.path.iter().map(String::as_str)).collect::<Vec<_>>().join(" \u{203a} ")
    }
}

pub const TOTAL: &str = "Total";
const TOTAL_NOT_RECORDED: &str = "Not Recorded";
pub const PART_NOT_RECORDED: &str = "Part Not Recorded";
pub const NOT_RECORDED_KEY: &str = "\u{2014} Not Recorded";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Total {
    pub value: crate::Value,
    pub format: crate::Format,
    pub unit: Option<std::sync::Arc<str>>,
    pub out: Option<crate::Value>,
}

pub const IN: &str = "In";
pub const OUT: &str = "Out";

impl crate::model::Codec for Total {
    fn encode(&self, w: &mut crate::model::Writer) {
        self.value.encode(w);
        self.format.encode(w);
        w.opt(&self.unit, |w, u| w.str(u));
        w.opt(&self.out, |w, v| v.encode(w));
    }

    fn decode(r: &mut crate::model::Reader<'_>) -> Result<Self, crate::model::CodecError> {
        Ok(Total { value: crate::Value::decode(r)?, format: crate::Format::decode(r)?, unit: r.opt(crate::model::Reader::str)?, out: r.opt(crate::Value::decode)? })
    }
}

fn lower_of(v: &crate::Value) -> Option<&str> {
    match v {
        crate::Value::Partial { reason, .. } => Some(reason.as_str()),
        _ => None,
    }
}

fn reason_of(v: &crate::Value) -> Option<&str> {
    match v {
        crate::Value::Partial { reason, .. } | crate::Value::NotRecorded(reason) | crate::Value::NotApplicable(reason) | crate::Value::Pending(reason) => Some(reason.as_str()),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Scope {
    pub text: String,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Foot {
    pub scope: Option<Scope>,
    pub total: Option<Total>,
    pub share: Option<String>,
    pub part: Option<std::sync::Arc<str>>,
    pub dash: Option<std::sync::Arc<str>>,
}

pub fn part_not_recorded<'a>(shown: impl IntoIterator<Item = &'a crate::Value>) -> Option<std::sync::Arc<str>> {
    part_reasons(shown.into_iter().filter_map(|value| match value {
        crate::Value::Partial { reason, .. } => Some(reason),
        _ => None,
    }))
}

pub fn part_reasons<'a>(met: impl IntoIterator<Item = &'a crate::Reason>) -> Option<std::sync::Arc<str>> {
    let mut reasons: Vec<&crate::Reason> = Vec::new();
    for reason in met {
        if !reasons.contains(&reason) {
            reasons.push(reason);
        }
    }
    (!reasons.is_empty()).then(|| reasons.iter().map(|r| r.as_str()).collect::<Vec<_>>().join("\n").into())
}

pub fn not_recorded<'a>(shown: impl IntoIterator<Item = &'a crate::Value>) -> Option<std::sync::Arc<str>> {
    let mut reasons: Vec<&crate::Reason> = Vec::new();
    for value in shown {
        if let crate::Value::NotRecorded(reason) = value
            && !reasons.contains(&reason)
        {
            reasons.push(reason);
        }
    }
    (!reasons.is_empty()).then(|| reasons.iter().map(|r| r.as_str()).collect::<Vec<_>>().join("\n").into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keyed<'a> {
    pub own: &'a str,
    pub dash: bool,
    pub part: bool,
}

pub fn keyed(text: &str) -> Keyed<'_> {
    fn strip<'t>(text: &'t str, key: &str) -> Option<&'t str> {
        if text == key { Some("") } else { text.strip_suffix(key).and_then(|t| t.strip_suffix(" \u{b7} ")) }
    }
    let (own, part) = strip(text, PART_NOT_RECORDED).map_or((text, false), |own| (own, true));
    let (own, dash) = strip(own, NOT_RECORDED_KEY).map_or((own, false), |own| (own, true));
    Keyed { own, dash, part }
}

pub fn counted_scope(scope: Option<&Scope>, counted: Option<&Scope>) -> Option<Scope> {
    match (scope, counted) {
        (scope, None) => scope.cloned(),
        (None, Some(counted)) => Some(counted.clone()),
        (Some(scope), Some(counted)) => {
            let mut text = scope.text.clone();
            for piece in counted.text.split(" \u{b7} ") {
                let named = scope.text.split(" \u{b7} ").any(|own| {
                    own == piece || own.strip_suffix(piece).is_some_and(|prefix| prefix.ends_with(" By ") || prefix == "Share Of ")
                });
                if !named {
                    text.push_str(" \u{b7} ");
                    text.push_str(piece);
                }
            }
            let note = match (&scope.note, &counted.note) {
                (Some(own), Some(said)) => Some(format!("{own}\n{said}")),
                (own, said) => own.clone().or_else(|| said.clone()),
            };
            Some(Scope { text, note })
        }
    }
}

pub fn said_scope(scope: Option<&Scope>, dash: Option<&str>, part: Option<&str>, total: Option<&Total>) -> Option<Scope> {
    let part = part.filter(|_| total.is_none_or(|t| t.lower().is_none()));
    let keys: Vec<(&str, &str)> = dash.map(|why| (NOT_RECORDED_KEY, why)).into_iter().chain(part.map(|why| (PART_NOT_RECORDED, why))).collect();
    if keys.is_empty() {
        return scope.cloned();
    }
    let text = scope.map(|s| s.text.as_str()).into_iter().chain(keys.iter().map(|(key, _)| *key)).collect::<Vec<_>>().join(" \u{b7} ");
    let mut lines: Vec<&str> = scope.and_then(|s| s.note.as_deref()).map(|own| own.lines().collect()).unwrap_or_default();
    for line in keys.iter().flat_map(|(_, why)| why.lines()) {
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    Some(Scope { text, note: Some(lines.join("\n")) })
}

impl Foot {
    pub fn total(total: Option<Total>) -> Self {
        Self { total, ..Self::default() }
    }

    pub fn scoped(text: impl Into<String>) -> Self {
        Self { scope: Some(Scope { text: text.into(), note: None }), ..Self::default() }
    }

    pub fn with_scope(self, scope: Option<Scope>) -> Self {
        Self { scope, ..self }
    }

    pub fn with_total(self, total: Option<Total>) -> Self {
        Self { total, ..self }
    }

    pub fn rows(&self) -> usize {
        usize::from(self.scope.is_some() || self.total.is_some() || self.part.is_some() || self.dash.is_some())
    }
}

pub fn count_words(n: usize) -> String {
    let whole = crate::Fixed::integer(i128::try_from(n).unwrap_or(i128::MAX));
    crate::format::format_shown(whole, &crate::Format::Integer).unwrap_or_else(|_| n.to_string())
}

impl Total {
    pub fn said(&self) -> String {
        self.words(false).into_iter().map(|(t, _)| t).collect::<Vec<_>>().join(" ")
    }

    pub fn words(&self, compact: bool) -> Vec<(String, bool)> {
        let mut out = self.figure_words(compact);
        if !compact && self.lower().is_some() {
            out.push(("\u{b7}".to_owned(), false));
            out.push((PART_NOT_RECORDED.to_owned(), false));
        }
        out
    }

    pub fn figure_words(&self, compact: bool) -> Vec<(String, bool)> {
        let mut out = vec![(TOTAL.to_owned(), false)];
        match &self.out {
            None => {
                if !self.figure(&self.value, compact, &mut out) {
                    return out;
                }
            }
            Some(sent) => {
                out.push((IN.to_owned(), false));
                self.figure(&self.value, compact, &mut out);
                out.push(("\u{b7}".to_owned(), false));
                out.push((OUT.to_owned(), false));
                self.figure(sent, compact, &mut out);
            }
        }
        out.extend(self.unit.as_deref().map(|u| (u.to_owned(), false)));
        out
    }

    fn figure(&self, v: &crate::Value, compact: bool, out: &mut Vec<(String, bool)>) -> bool {
        if v.measured().is_none() {
            out.push((TOTAL_NOT_RECORDED.to_owned(), false));
            return false;
        }
        let format = if self.out.is_some() { crate::fact::to_magnitude(v, &self.format) } else { self.format.clone() };
        let full = crate::fact::printed(v, &format);
        let drawn = match v.measured().and_then(|f| crate::format::format_compact(f, &format).ok()) {
            Some(c) if compact && c.compacted && !full.look.is_missing() => c.text,
            _ => full.drawn,
        };
        let at_least = matches!(v, crate::Value::Partial { bound: crate::Bound::AtLeast, .. });
        out.push((if at_least { format!("\u{2265} {drawn}") } else { drawn }, true));
        true
    }

    pub fn lower(&self) -> Option<&str> {
        lower_of(&self.value).or_else(|| self.out.as_ref().and_then(lower_of))
    }

    pub fn reason(&self) -> Option<&str> {
        reason_of(&self.value).or_else(|| self.out.as_ref().and_then(reason_of))
    }
}

use crate::art::Art;
use crate::date::{Chip, date_parts, format_chip, format_date_range, format_day, format_hour_of_day};
use crate::icons::Icon;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrameControl {
    Grip,
    Icon,
    Title,
    Measure,
    Country,
    ViewMenu,
    Time,
    Back,
    Menu,
    Expand,
    Crumb(u8),
    Total,
    Scope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Expand {
    Expand,
    Restore,
}

impl Expand {
    pub const fn label(self) -> &'static str {
        match self {
            Expand::Expand => EXPAND,
            Expand::Restore => RESTORE,
        }
    }

    pub const fn icon(self) -> Icon {
        match self {
            Expand::Expand => Icon::WidgetExpand,
            Expand::Restore => Icon::WidgetRestore,
        }
    }
}

pub const EXPAND: &str = "Expand";
pub const RESTORE: &str = "Restore";

#[derive(Clone, Debug, PartialEq)]
pub struct CountryChip {
    pub label: String,
    pub art: Option<Art>,
    pub count: Option<u32>,
    pub shown: Option<u32>,
}

impl CountryChip {
    pub fn drawing(&self, shown: u32) -> Self {
        Self { label: format!("Top {shown}"), shown: Some(shown), ..self.clone() }
    }

    pub fn spoken(&self) -> String {
        match (self.count, self.shown) {
            (Some(chosen), Some(shown)) => format!("{} \u{b7} {}", self.label, shown_more(chosen, shown)),
            _ => self.label.clone(),
        }
    }
}

pub fn shown_more(chosen: u32, shown: u32) -> String {
    if shown < chosen {
        return format!("Top {chosen} chosen, and {shown} fit at this size");
    }
    format!("Top {chosen} chosen, and {shown} are shown while there is room")
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewSwitch {
    pub label: String,
    pub choices: Vec<String>,
    pub ids: Vec<&'static str>,
    pub current: u16,
    pub icon: Icon,
}

impl ViewSwitch {
    pub fn drawing(&self, drawn: &ViewDrawn) -> Self {
        let current = self.ids.iter().position(|id| Some(*id) == drawn.view).and_then(|at| u16::try_from(at).ok()).unwrap_or(self.current);
        Self { current, ..self.clone() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewDrawn {
    pub view: Option<&'static str>,
    pub refused: Vec<(&'static str, &'static str)>,
    pub shown: Option<u32>,
}

impl ViewDrawn {
    pub fn refused(&self, view: &str) -> Option<&'static str> {
        self.refused.iter().find(|(id, _)| *id == view).map(|&(_, why)| why)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StaticTime {
    Live { playing: bool },
    Campaign,
    Pinned { hour: Option<i32> },
    Range { span: Option<(i32, i32)> },
    Held { hour: i32 },
    Reading { hour: i32, spinner: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimeChip {
    Live { playing: bool },
    Campaign,
    Pinned { hour: Option<i32> },
    Range { span: Option<(i32, i32)> },
    Held { hour: i32 },
    Reading { hour: i32, spinner: bool },
    Static(StaticTime),
}

pub const LIVE: &str = "Live";
pub const WHOLE_CAMPAIGN: &str = "Whole campaign";
pub const PINNED: &str = "Pinned";
pub const DATE_RANGE: &str = "Date range";
pub const HELD: &str = "Held";
pub const READING: &str = "Reading";

impl TimeChip {
    pub fn as_static(self) -> Self {
        match self {
            TimeChip::Live { playing } => TimeChip::Static(StaticTime::Live { playing }),
            TimeChip::Campaign => TimeChip::Static(StaticTime::Campaign),
            TimeChip::Pinned { hour } => TimeChip::Static(StaticTime::Pinned { hour }),
            TimeChip::Range { span } => TimeChip::Static(StaticTime::Range { span }),
            TimeChip::Held { hour } => TimeChip::Static(StaticTime::Held { hour }),
            TimeChip::Reading { hour, spinner } => TimeChip::Static(StaticTime::Reading { hour, spinner }),
            TimeChip::Static(inner) => TimeChip::Static(inner),
        }
    }

    pub fn is_static(self) -> bool {
        matches!(self, TimeChip::Static(_))
    }

    pub fn unwrapped(self) -> Self {
        match self {
            TimeChip::Static(StaticTime::Live { playing }) => TimeChip::Live { playing },
            TimeChip::Static(StaticTime::Campaign) => TimeChip::Campaign,
            TimeChip::Static(StaticTime::Pinned { hour }) => TimeChip::Pinned { hour },
            TimeChip::Static(StaticTime::Range { span }) => TimeChip::Range { span },
            TimeChip::Static(StaticTime::Held { hour }) => TimeChip::Held { hour },
            TimeChip::Static(StaticTime::Reading { hour, spinner }) => TimeChip::Reading { hour, spinner },
            other => other,
        }
    }

    pub fn label(&self) -> String {
        match self.unwrapped() {
            TimeChip::Live { .. } => LIVE.to_owned(),
            TimeChip::Campaign => WHOLE_CAMPAIGN.to_owned(),
            TimeChip::Pinned { hour: Some(h) } => format!("{PINNED} · {}", format_day(h)),
            TimeChip::Pinned { hour: None } => PINNED.to_owned(),
            TimeChip::Range { span: Some((a, b)) } => format_date_range(a, b),
            TimeChip::Range { span: None } => DATE_RANGE.to_owned(),
            TimeChip::Held { hour } => format_chip(Chip::Held, hour),
            TimeChip::Reading { hour, .. } => format_chip(Chip::Reading, hour),
            TimeChip::Static(_) => unreachable!(),
        }
    }

    pub fn short(&self) -> String {
        match self.unwrapped() {
            TimeChip::Live { .. } | TimeChip::Reading { spinner: true, .. } => String::new(),
            TimeChip::Reading { spinner: false, .. } => READING.to_owned(),
            TimeChip::Campaign => WHOLE_CAMPAIGN.to_owned(),
            TimeChip::Pinned { .. } => PINNED.to_owned(),
            TimeChip::Range { .. } => DATE_RANGE.to_owned(),
            TimeChip::Held { hour } => match (date_parts(hour), format_hour_of_day(hour)) {
                (Some(date), Some(time)) => format!("{HELD} {} {time}", date.day_month),
                _ => self.shortest(),
            },
            TimeChip::Static(_) => unreachable!(),
        }
    }

    pub fn shortest(&self) -> String {
        match self.unwrapped() {
            TimeChip::Held { hour } => format_hour_of_day(hour).map_or_else(|| HELD.to_owned(), |time| format!("{HELD} {time}")),
            other => other.short(),
        }
    }

    pub fn compact_label(&self) -> String {
        match self.unwrapped() {
            TimeChip::Live { .. } | TimeChip::Campaign | TimeChip::Pinned { .. } | TimeChip::Range { .. } | TimeChip::Reading { spinner: true, .. } => String::new(),
            TimeChip::Reading { spinner: false, .. } => READING.to_owned(),
            TimeChip::Held { .. } => self.short(),
            TimeChip::Static(_) => unreachable!(),
        }
    }

    pub fn shown_mark(&self, busy: bool) -> TimeMark {
        if busy { TimeMark::Spinner } else { self.mark() }
    }

    pub fn mark_in(&self, busy: bool, form: Form) -> TimeMark {
        match self.shown_mark(busy) {
            TimeMark::None if form == Form::Icon => TimeMark::Glyph(crate::icons::Icon::Clock),
            TimeMark::Dot if form != Form::Full => TimeMark::LiveClock,
            mark => mark,
        }
    }

    pub fn mark(&self) -> TimeMark {
        match self.unwrapped() {
            TimeChip::Live { .. } => TimeMark::Dot,
            TimeChip::Pinned { .. } => TimeMark::Glyph(crate::icons::Icon::Pin),
            TimeChip::Range { .. } => TimeMark::Glyph(crate::icons::Icon::Calendar),
            TimeChip::Campaign => TimeMark::Glyph(crate::icons::Icon::History),
            TimeChip::Held { .. } => TimeMark::Glyph(crate::icons::Icon::Clock),
            TimeChip::Reading { spinner: true, .. } => TimeMark::Spinner,
            TimeChip::Reading { spinner: false, .. } => TimeMark::None,
            TimeChip::Static(_) => unreachable!(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Full,
    Compact,
    Icon,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TimeMark {
    None,
    Dot,
    LiveClock,
    Glyph(crate::icons::Icon),
    Spinner,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct FrameContent {
    pub title: String,
    pub icon: Option<Art>,
    pub summary: Option<String>,
    pub country: Option<CountryChip>,
    pub views: Option<ViewSwitch>,
    pub time: Option<TimeChip>,
    pub editing: bool,
    pub measure: Option<String>,
    pub busy: bool,
    pub window: Option<String>,
    pub back: Option<Drill>,
    pub exported: Option<Exported>,
    pub expand: Option<Expand>,
    pub expand_key: Option<String>,
    pub expand_note: Option<String>,
    pub counted: Option<Scope>,
    pub campaign: Option<String>,
    pub pane: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Exported {
    pub title: bool,
    pub country: bool,
}

pub const FOOT_PATH: &str = "foot path";
pub const FOOT_TOTAL: &str = "foot total";

#[cfg(test)]
mod tests {
    use super::Total;

    #[test]
    fn a_foot_total_always_says_total_with_its_figure_and_unit() {
        let total = Total { value: crate::Value::known(crate::Fixed::integer(1_941_537)), format: crate::Format::Integer, unit: Some("IC".into()), out: None };
        let said = |compact| total.words(compact).into_iter().map(|(text, _)| text).collect::<Vec<_>>();
        assert_eq!(said(false), ["Total", "1,941,537", "IC"]);
        assert_eq!(said(true), ["Total", "1.94M", "IC"], "a narrow foot shortens the figure and keeps the word Total");
        let bounded = Total { value: crate::Value::partial(crate::Fixed::ZERO, crate::Reason::new("Bombing in hours the recording missed is not counted").unwrap(), crate::Bound::AtLeast), format: crate::Format::Integer, unit: Some("Building Levels".into()), out: None };
        let said = |compact| bounded.words(compact).into_iter().map(|(text, _)| text).collect::<Vec<_>>();
        assert_eq!(said(false), ["Total", "\u{2265} 0", "Building Levels", "\u{b7}", "Part Not Recorded"], "a lower bound keeps its exact figure and says beside it in plain words that part was not recorded");
        assert_eq!(said(true), ["Total", "\u{2265} 0", "Building Levels"], "a narrow foot keeps the bound and its marker, and the words stay in its spoken text");
        assert_eq!(bounded.said(), "Total \u{2265} 0 Building Levels \u{b7} Part Not Recorded");
    }

    #[test]
    fn a_foot_says_once_that_part_of_what_it_shows_was_not_recorded() {
        use super::{Scope, part_not_recorded, said_scope};
        let why = |text: &str| crate::Reason::new(text).unwrap();
        let gaps = "Bombing in hours the recording missed is not counted";
        let bound = crate::Value::partial(crate::Fixed::ZERO, why(gaps), crate::Bound::AtLeast);
        let part = crate::Value::partial(crate::Fixed::integer(4), why("Two days unread"), crate::Bound::Partial);
        let whole = [crate::Value::known(crate::Fixed::integer(3)), crate::Value::Zero, crate::Value::NotRecorded(why("Not read")), crate::Value::NotApplicable(why("No war"))];
        assert_eq!(part_not_recorded(&whole), None, "whole figures, zeros and readings that say their own state are no part");
        let note = part_not_recorded([&whole[0], &bound, &part, &bound]);
        assert_eq!(note.as_deref(), Some(format!("{gaps}\nTwo days unread").as_str()), "each reason once, in the order met");

        let scope = Scope { text: "Top 10 By Damage Inflicted".into(), note: None };
        let said = said_scope(Some(&scope), None, note.as_deref(), None).unwrap();
        assert_eq!(said.text, "Top 10 By Damage Inflicted \u{b7} Part Not Recorded", "said once, after the scope, in the Total's words");
        assert_eq!(said.note.as_deref(), note.as_deref(), "with the reason on the foot's note");
        assert_eq!(said_scope(None, None, Some(gaps), None), Some(Scope { text: "Part Not Recorded".into(), note: Some(gaps.into()) }), "a foot with nothing else to say still says it");
        assert_eq!(said_scope(Some(&scope), None, None, None), Some(scope.clone()), "and says nothing when every shown figure is whole");

        let total = |value| Total { value, format: crate::Format::Integer, unit: None, out: None };
        assert_eq!(said_scope(Some(&scope), None, Some(gaps), Some(&total(bound.clone()))), Some(scope.clone()), "a Total that already says it is not repeated");
        assert!(said_scope(Some(&scope), None, Some(gaps), Some(&total(crate::Value::known(crate::Fixed::integer(9))))).is_some_and(|s| s.text.ends_with("Part Not Recorded")), "a whole Total does not say it for the rows");

        let noted = Scope { text: "Since 1 Jan 1936".into(), note: Some(format!("Counted from the first save\n{gaps}")) };
        assert_eq!(said_scope(Some(&noted), None, Some(gaps), None).and_then(|s| s.note), noted.note, "a reason the scope's note already gives is not given twice");

        let unread = "This country is in no war at this hour";
        let dashes = super::not_recorded(&whole);
        assert_eq!(dashes.as_deref(), Some("Not read"), "a reading drawn as a dash is keyed, and only such a reading");
        assert_eq!(super::not_recorded([&whole[0], &bound, &whole[3]]), None, "a figure, a bound and a reading that does not apply draw no dash");
        let keyed = said_scope(Some(&scope), Some(unread), note.as_deref(), None).unwrap();
        assert_eq!(keyed.text, "Top 10 By Damage Inflicted \u{b7} \u{2014} Not Recorded \u{b7} Part Not Recorded", "a dash in the tile is keyed in its foot, beside the part key");
        assert_eq!(keyed.note.as_deref(), Some(format!("{unread}\n{gaps}\nTwo days unread").as_str()), "with every reason once on the foot's note");
        assert_eq!(said_scope(Some(&scope), Some(unread), Some(gaps), Some(&total(bound))).map(|s| s.text), Some("Top 10 By Damage Inflicted \u{b7} \u{2014} Not Recorded".to_owned()), "a bounded Total says the part, never the dash");
        assert_eq!(super::keyed(&keyed.text), super::Keyed { own: "Top 10 By Damage Inflicted", dash: true, part: true }, "a cut foot keeps its keys apart from its own words");
        assert_eq!(super::keyed(super::NOT_RECORDED_KEY), super::Keyed { own: "", dash: true, part: false });
    }

    #[test]
    fn where_counting_began_is_said_once_after_the_scope_with_its_note() {
        use super::{Scope, counted_scope};
        let counted = Scope { text: "Counted Since 14 Apr 1939".into(), note: Some("The recording began on 14 Apr 1939".into()) };
        assert_eq!(counted_scope(None, None), None);
        assert_eq!(counted_scope(None, Some(&counted)), Some(counted.clone()), "a foot with no scope of its own says it alone");
        let scope = Scope { text: "Top 10".into(), note: None };
        assert_eq!(counted_scope(Some(&scope), None), Some(scope.clone()), "nothing is added when counting began with the campaign");
        assert_eq!(counted_scope(Some(&scope), Some(&counted)), Some(Scope { text: "Top 10 \u{b7} Counted Since 14 Apr 1939".into(), note: counted.note.clone() }));
        let noted = Scope { text: "Top 10".into(), note: Some("Two days unread".into()) };
        assert_eq!(counted_scope(Some(&noted), Some(&counted)).and_then(|s| s.note).as_deref(), Some("Two days unread\nThe recording began on 14 Apr 1939"));
        let combined = |scope: &str, extra: &str| {
            let words = |text: &str| Scope { text: text.into(), note: None };
            counted_scope(Some(&words(scope)), Some(&words(extra))).unwrap().text
        };
        assert_eq!(combined("Top 10 By Losses", "Losses"), "Top 10 By Losses");
        assert_eq!(combined("Share Of Aircraft", "Aircraft \u{b7} Pinned 1 Jan 1941"), "Share Of Aircraft \u{b7} Pinned 1 Jan 1941");
        assert_eq!(combined("Top 10 By Combat Losses", "Losses"), "Top 10 By Combat Losses \u{b7} Losses");
    }
}
