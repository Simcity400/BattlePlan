#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Drill {
    pub title: Option<String>,
    pub suffix: String,
    pub parent: Option<String>,
    pub path: Vec<String>,
}

pub const BACK_TO: &str = "Back To";
pub const PATH_STEP: &str = " \u{203a} ";

impl Drill {
    pub fn title(&self, frame: &str) -> String {
        format!("{}{}", self.title.as_deref().unwrap_or(frame), self.suffix)
    }

    pub fn back(&self, frame: &str) -> String {
        format!("{BACK_TO} {}", self.parent.as_deref().unwrap_or(frame))
    }

    pub fn path(&self, frame: &str) -> String {
        std::iter::once(frame).chain(self.path.iter().map(String::as_str)).collect::<Vec<_>>().join(PATH_STEP)
    }
}

pub const TOTAL: &str = "Total";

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

const SAID: &str = " \u{b7} ";
pub const COUNTRIES: (&str, &str) = ("Country", "Countries");
pub const ROWS: (&str, &str) = ("Row", "Rows");
const TOP: &str = "Top";
const LOWEST: &str = "Lowest";
const OF: &str = "Of";
const BY: &str = "By";
const CHOSEN: &str = "Chosen Countries";
pub const SHARE_OF: &str = "Share Of";
pub const IN_ALL: &str = "In All";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cut {
    Whole,
    Of,
    Top,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Count {
    pub rows: usize,
    pub top: Option<usize>,
    pub lowest: bool,
    pub nouns: (std::sync::Arc<str>, std::sync::Arc<str>),
    pub cut: Cut,
}

impl Count {
    pub fn new(rows: usize, top: Option<u32>, (one, many): (&str, &str), lowest: bool) -> Self {
        Self { rows, top: top.map(|t| t as usize).filter(|&t| t < rows), lowest, nouns: (one.into(), many.into()), cut: Cut::Whole }
    }

    fn words(&self) -> String {
        let lead = if self.lowest { LOWEST } else { TOP };
        match (self.top, self.cut) {
            (Some(top), Cut::Whole) => format!("{lead} {} {OF} {} {}", count_words(top), count_words(self.rows), self.nouns.1),
            (Some(top), Cut::Of) => format!("{lead} {} {OF} {}", count_words(top), count_words(self.rows)),
            (Some(top), Cut::Top) => format!("{lead} {}", count_words(top)),
            (None, _) => format!("{} {}", count_words(self.rows), crate::format::plural(self.rows, &*self.nouns.0, &*self.nouns.1)),
        }
    }

    pub fn folds(&self) -> Vec<Count> {
        match self.top {
            Some(_) => [Cut::Whole, Cut::Of, Cut::Top].map(|cut| Count { cut, ..self.clone() }).to_vec(),
            None => vec![self.clone()],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lead {
    Top(u32),
    Chosen,
}

impl Lead {
    fn words(self) -> String {
        match self {
            Lead::Top(n) => format!("{TOP} {n}"),
            Lead::Chosen => CHOSEN.to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Phrase {
    Words(std::sync::Arc<str>),
    Count(Count),
    Ranked { lead: Option<Lead>, by: Option<std::sync::Arc<str>> },
    ShareOf(std::sync::Arc<str>),
}

impl Phrase {
    pub fn said(words: impl Into<std::sync::Arc<str>>) -> Self {
        Phrase::Words(words.into())
    }

    pub fn ranked(lead: Option<Lead>, by: &str) -> Self {
        Phrase::Ranked { lead, by: Some(by.into()) }
    }

    pub fn words(&self) -> String {
        match self {
            Phrase::Words(words) => words.to_string(),
            Phrase::Count(count) => count.words(),
            Phrase::Ranked { lead: Some(lead), by: Some(by) } => format!("{} {BY} {by}", lead.words()),
            Phrase::Ranked { lead: Some(lead), by: None } => lead.words(),
            Phrase::Ranked { lead: None, by: Some(by) } => format!("{BY} {by}"),
            Phrase::Ranked { lead: None, by: None } => String::new(),
            Phrase::ShareOf(of) => format!("{SHARE_OF} {of}"),
        }
    }

    pub fn shown_top(&self, chosen: u32, shown: u32) -> Self {
        match self {
            Phrase::Ranked { lead: Some(Lead::Top(top)), by } if *top == chosen => Phrase::Ranked { lead: Some(Lead::Top(shown)), by: by.clone() },
            other => other.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PhraseTag {
    Words,
    Count,
    Ranked,
    ShareOf,
}

const PHRASES: &[PhraseTag] = &[PhraseTag::Words, PhraseTag::Count, PhraseTag::Ranked, PhraseTag::ShareOf];
const CUTS: &[Cut] = &[Cut::Whole, Cut::Of, Cut::Top];

fn tag_of<T: PartialEq>(all: &[T], v: &T) -> u8 {
    all.iter().position(|x| x == v).and_then(|i| u8::try_from(i).ok()).unwrap_or(u8::MAX)
}

fn tagged<T: Clone>(all: &[T], tag: u8) -> Result<T, crate::model::CodecError> {
    all.get(usize::from(tag)).cloned().ok_or(crate::model::CodecError::BadTag(tag))
}

impl crate::model::Codec for Phrase {
    fn encode(&self, w: &mut crate::model::Writer) {
        match self {
            Phrase::Words(words) => {
                w.u8(tag_of(PHRASES, &PhraseTag::Words));
                w.str(words);
            }
            Phrase::Count(count) => {
                w.u8(tag_of(PHRASES, &PhraseTag::Count));
                w.usize(count.rows);
                w.opt(&count.top, |w, top| w.usize(*top));
                w.bool(count.lowest);
                w.str(&count.nouns.0);
                w.str(&count.nouns.1);
                w.u8(tag_of(CUTS, &count.cut));
            }
            Phrase::Ranked { lead, by } => {
                w.u8(tag_of(PHRASES, &PhraseTag::Ranked));
                let top = |lead: &Lead| match lead {
                    Lead::Top(n) => Some(*n),
                    Lead::Chosen => None,
                };
                w.opt(lead, |w, lead| w.opt(&top(lead), |w, n| w.u64(u64::from(*n))));
                w.opt(by, |w, by| w.str(by));
            }
            Phrase::ShareOf(of) => {
                w.u8(tag_of(PHRASES, &PhraseTag::ShareOf));
                w.str(of);
            }
        }
    }

    fn decode(r: &mut crate::model::Reader<'_>) -> Result<Self, crate::model::CodecError> {
        use crate::model::{CodecError, Reader};
        Ok(match tagged(PHRASES, r.u8()?)? {
            PhraseTag::Words => Phrase::Words(r.str()?),
            PhraseTag::Count => {
                let (rows, top, lowest, one, many) = (r.usize()?, r.opt(Reader::usize)?, r.bool()?, r.str()?, r.str()?);
                Phrase::Count(Count { rows, top, lowest, nouns: (one, many), cut: tagged(CUTS, r.u8()?)? })
            }
            PhraseTag::Ranked => {
                let lead = r.opt(|r| r.opt(|r| u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)))?.map(|top| top.map_or(Lead::Chosen, Lead::Top));
                Phrase::Ranked { lead, by: r.opt(Reader::str)? }
            }
            PhraseTag::ShareOf => Phrase::ShareOf(r.str()?),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Scope {
    pub phrases: Vec<Phrase>,
}

impl Scope {
    pub fn of(phrases: impl IntoIterator<Item = Phrase>) -> Self {
        Self { phrases: phrases.into_iter().collect() }
    }

    pub fn said(words: impl Into<std::sync::Arc<str>>) -> Self {
        Self::of([Phrase::said(words)])
    }

    pub fn text(&self) -> String {
        said(&self.phrases)
    }
}

pub fn said(phrases: &[Phrase]) -> String {
    phrases.iter().map(Phrase::words).filter(|words| !words.is_empty()).collect::<Vec<_>>().join(SAID)
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Foot {
    pub scope: Option<Scope>,
    pub total: Option<Total>,
    pub all: Option<usize>,
    pub share: Option<String>,
}

fn names(own: &Phrase, piece: &str) -> bool {
    match own {
        Phrase::Ranked { lead: Some(_), by: Some(by) } => **by == *piece,
        Phrase::ShareOf(of) => **of == *piece,
        _ => false,
    }
}

pub fn counted_scope(scope: Option<&Scope>, counted: Option<&Scope>) -> Option<Scope> {
    match (scope, counted) {
        (scope, None) => scope.cloned(),
        (None, Some(counted)) => Some(counted.clone()),
        (Some(scope), Some(counted)) => {
            let mut phrases = scope.phrases.clone();
            for piece in &counted.phrases {
                let words = piece.words();
                if !scope.phrases.iter().any(|own| own.words() == words || names(own, &words)) {
                    phrases.push(piece.clone());
                }
            }
            Some(Scope { phrases })
        }
    }
}

impl Foot {
    pub fn total(total: Option<Total>) -> Self {
        Self { total, ..Self::default() }
    }

    pub fn scoped(words: impl Into<std::sync::Arc<str>>) -> Self {
        Self { scope: Some(Scope::said(words)), ..Self::default() }
    }

    pub fn with_scope(self, scope: Option<Scope>) -> Self {
        Self { scope, ..self }
    }

    pub fn with_total(self, total: Option<Total>) -> Self {
        Self { total, ..self }
    }

    pub fn rows(&self) -> usize {
        usize::from(self.scope.is_some() || self.total.as_ref().is_some_and(Total::shown))
    }
}

pub fn count_words(n: usize) -> String {
    let whole = crate::Fixed::integer(i128::try_from(n).unwrap_or(i128::MAX));
    crate::format::format_shown(whole, &crate::Format::Integer).unwrap_or_else(|_| n.to_string())
}

impl Total {
    pub fn shown(&self) -> bool {
        self.value.measured().is_some()
    }

    pub fn of_all(&self, all: Option<usize>) -> Total {
        let Some(all) = all else { return self.clone() };
        let tail = format!("{IN_ALL} {}", count_words(all));
        let unit = self.unit.as_deref().map_or(tail.clone(), |unit| format!("{unit} {tail}"));
        Total { unit: Some(std::sync::Arc::from(unit)), ..self.clone() }
    }

    pub fn printed(&self) -> String {
        self.words(false).into_iter().map(|(t, _)| t).collect::<Vec<_>>().join(" ")
    }

    pub fn said(&self) -> String {
        self.worded(false, true).into_iter().map(|(t, _)| t).collect::<Vec<_>>().join(" ")
    }

    pub fn words(&self, compact: bool) -> Vec<(String, bool)> {
        self.figure_words(compact)
    }

    pub fn figure_words(&self, compact: bool) -> Vec<(String, bool)> {
        self.worded(compact, false)
    }

    fn worded(&self, compact: bool, spoken: bool) -> Vec<(String, bool)> {
        let mut out = vec![(TOTAL.to_owned(), false)];
        match &self.out {
            None => {
                if !self.figure(&self.value, compact, spoken, &mut out) {
                    return out;
                }
            }
            Some(sent) => {
                out.push((IN.to_owned(), false));
                self.figure(&self.value, compact, spoken, &mut out);
                out.push(("\u{b7}".to_owned(), false));
                out.push((OUT.to_owned(), false));
                self.figure(sent, compact, spoken, &mut out);
            }
        }
        out.extend(self.unit.as_deref().map(|u| (u.to_owned(), false)));
        out
    }

    fn figure(&self, v: &crate::Value, compact: bool, spoken: bool, out: &mut Vec<(String, bool)>) -> bool {
        if v.measured().is_none() {
            return false;
        }
        let format = if self.out.is_some() { crate::fact::to_magnitude(v, &self.format) } else { self.format.clone() };
        let full = crate::fact::printed(v, &format);
        if spoken {
            out.push((full.spoken, true));
            return true;
        }
        let at_least = matches!(v, crate::Value::Partial { bound: crate::Bound::AtLeast, .. });
        let drawn = match v.measured().and_then(|f| crate::format::format_compact(f, &format).ok()) {
            Some(c) if compact && c.compacted && !full.look.is_missing() => if at_least { format!("{}{}", c.text, crate::format::AT_LEAST) } else { c.text },
            _ => full.drawn,
        };
        out.push((drawn, true));
        true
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
    pub pinned: bool,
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
            TimeMark::Dot => TimeMark::LiveClock,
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
    pub short: Option<String>,
    pub icon: Option<Art>,
    pub icon_ink: Option<scene_marks::Color>,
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
    fn a_foot_total_says_total_with_its_figure_and_unit_and_nothing_about_what_is_missing() {
        let total = Total { value: crate::Value::known(crate::Fixed::integer(1_941_537)), format: crate::Format::Integer, unit: Some("IC".into()), out: None };
        let said = |compact| total.words(compact).into_iter().map(|(text, _)| text).collect::<Vec<_>>();
        assert_eq!(said(false), ["Total", "1,941,537", "IC"]);
        assert_eq!(said(true), ["Total", "1.94M", "IC"], "a narrow foot shortens the figure and keeps the word Total");
        let bounded = Total { value: crate::Value::partial(crate::Fixed::integer(1_200), crate::Reason::new("Bombing in hours the recording missed is not counted").unwrap(), crate::Bound::AtLeast), format: crate::Format::Integer, unit: Some("Building Levels".into()), out: None };
        let said = |compact| bounded.words(compact).into_iter().map(|(text, _)| text).collect::<Vec<_>>();
        assert_eq!(said(false), ["Total", "1,200+", "Building Levels"], "a lower bound is the figure and a plus, with no words about the part");
        assert_eq!(said(true), ["Total", "1.2K+", "Building Levels"]);
        assert_eq!(bounded.printed(), "Total 1,200+ Building Levels");
        assert_eq!(bounded.said(), "Total 1,200 or more Building Levels", "a reader hears the bound in words, never the plus");
        let part = Total { value: crate::Value::partial(crate::Fixed::integer(4), crate::Reason::new("Two days unread").unwrap(), crate::Bound::Partial), ..bounded.clone() };
        assert_eq!(part.said(), "Total 4 Building Levels");
        let none = Total { value: crate::Value::NotRecorded(crate::Reason::new("Not read").unwrap()), ..bounded };
        assert!(!none.shown(), "a total with no figure is left out of the foot");
    }

    #[test]
    fn a_scope_the_frame_dropped_is_said_once_after_the_foots_own() {
        use super::{Lead, Phrase, Scope, counted_scope};
        let pinned = Scope::said("Pinned 1 Jan 1941");
        assert_eq!(counted_scope(None, None), None);
        assert_eq!(counted_scope(None, Some(&pinned)), Some(pinned.clone()), "a foot with no scope of its own says it alone");
        let scope = Scope::said("Top 10");
        assert_eq!(counted_scope(Some(&scope), None), Some(scope.clone()));
        let combined = |scope: Phrase, extra: &[&str]| counted_scope(Some(&Scope::of([scope])), Some(&Scope::of(extra.iter().map(|&words| Phrase::said(words))))).unwrap().text();
        assert_eq!(combined(Phrase::ranked(Some(Lead::Top(10)), "Losses"), &["Losses"]), "Top 10 By Losses");
        assert_eq!(combined(Phrase::ShareOf("Aircraft".into()), &["Aircraft", "Pinned 1 Jan 1941"]), "Share Of Aircraft \u{b7} Pinned 1 Jan 1941");
        assert_eq!(combined(Phrase::ranked(Some(Lead::Top(10)), "Combat Losses"), &["Losses"]), "Top 10 By Combat Losses \u{b7} Losses");
    }
}
