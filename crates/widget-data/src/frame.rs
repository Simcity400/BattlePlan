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
const TOTAL_NOT_RECORDED: &str = "Not Recorded";
pub const PART_NOT_RECORDED: &str = crate::missing::PART_NOT_RECORDED;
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
    NotRecorded,
    PartNotRecorded,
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
            Phrase::NotRecorded => NOT_RECORDED_KEY.to_owned(),
            Phrase::PartNotRecorded => PART_NOT_RECORDED.to_owned(),
        }
    }

    pub fn is_key(&self) -> bool {
        matches!(self, Phrase::NotRecorded | Phrase::PartNotRecorded)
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
    NotRecorded,
    PartNotRecorded,
}

const PHRASES: &[PhraseTag] = &[PhraseTag::Words, PhraseTag::Count, PhraseTag::Ranked, PhraseTag::ShareOf, PhraseTag::NotRecorded, PhraseTag::PartNotRecorded];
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
            Phrase::NotRecorded => w.u8(tag_of(PHRASES, &PhraseTag::NotRecorded)),
            Phrase::PartNotRecorded => w.u8(tag_of(PHRASES, &PhraseTag::PartNotRecorded)),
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
            PhraseTag::NotRecorded => Phrase::NotRecorded,
            PhraseTag::PartNotRecorded => Phrase::PartNotRecorded,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Scope {
    pub phrases: Vec<Phrase>,
    pub note: Option<String>,
}

impl Scope {
    pub fn of(phrases: impl IntoIterator<Item = Phrase>) -> Self {
        Self { phrases: phrases.into_iter().collect(), note: None }
    }

    pub fn said(words: impl Into<std::sync::Arc<str>>) -> Self {
        Self::of([Phrase::said(words)])
    }

    pub fn noted(self, note: Option<String>) -> Self {
        Self { note, ..self }
    }

    pub fn text(&self) -> String {
        said(&self.phrases)
    }

    pub fn keyed(&self) -> Keyed {
        keyed(&self.phrases)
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

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Keyed {
    pub own: String,
    pub dash: bool,
    pub part: bool,
}

pub fn keyed(phrases: &[Phrase]) -> Keyed {
    let own: Vec<Phrase> = phrases.iter().filter(|p| !p.is_key()).cloned().collect();
    Keyed { own: said(&own), dash: phrases.contains(&Phrase::NotRecorded), part: phrases.contains(&Phrase::PartNotRecorded) }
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
            let note = match (&scope.note, &counted.note) {
                (Some(own), Some(said)) => Some(format!("{own}\n{said}")),
                (own, said) => own.clone().or_else(|| said.clone()),
            };
            Some(Scope { phrases, note })
        }
    }
}

pub fn said_scope(scope: Option<&Scope>, dash: Option<&str>, part: Option<&str>, total: Option<&Total>) -> Option<Scope> {
    let part = part.filter(|_| total.is_none_or(|t| t.lower().is_none()));
    let keys: Vec<(Phrase, &str)> = dash.map(|why| (Phrase::NotRecorded, why)).into_iter().chain(part.map(|why| (Phrase::PartNotRecorded, why))).collect();
    if keys.is_empty() {
        return scope.cloned();
    }
    let phrases = scope.map(|s| s.phrases.clone()).unwrap_or_default().into_iter().chain(keys.iter().map(|(key, _)| key.clone())).collect();
    let mut lines: Vec<&str> = scope.and_then(|s| s.note.as_deref()).map(|own| own.lines().collect()).unwrap_or_default();
    for line in keys.iter().flat_map(|(_, why)| why.lines()) {
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    Some(Scope { phrases, note: Some(lines.join("\n")) })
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
        usize::from(self.scope.is_some() || self.total.is_some() || self.part.is_some() || self.dash.is_some())
    }
}

pub fn count_words(n: usize) -> String {
    let whole = crate::Fixed::integer(i128::try_from(n).unwrap_or(i128::MAX));
    crate::format::format_shown(whole, &crate::Format::Integer).unwrap_or_else(|_| n.to_string())
}

impl Total {
    pub fn of_all(&self, all: Option<usize>) -> Total {
        let Some(all) = all else { return self.clone() };
        let tail = format!("{IN_ALL} {}", count_words(all));
        let unit = self.unit.as_deref().map_or(tail.clone(), |unit| format!("{unit} {tail}"));
        Total { unit: Some(std::sync::Arc::from(unit)), ..self.clone() }
    }

    pub fn said(&self) -> String {
        let figure = self.words(false).into_iter().map(|(t, _)| t).collect::<Vec<_>>().join(" ");
        if self.lower().is_some() { format!("{figure} \u{b7} {PART_NOT_RECORDED}") } else { figure }
    }

    pub fn words(&self, compact: bool) -> Vec<(String, bool)> {
        self.figure_words(compact)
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
    /// The ink a glyph icon is drawn in when the user chose one; the frame's own icon ink otherwise.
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
        assert_eq!(said(false), ["Total", "\u{2265} 0", "Building Levels"], "a lower bound keeps its exact figure, and its cue beside it says that part was not recorded without words");
        assert_eq!(said(true), ["Total", "\u{2265} 0", "Building Levels"], "a narrow foot keeps the bound and its cue");
        assert_eq!(bounded.said(), "Total \u{2265} 0 Building Levels \u{b7} Part Not Recorded");
    }

    #[test]
    fn a_foot_says_once_that_part_of_what_it_shows_was_not_recorded() {
        use super::{Lead, Phrase, Scope, part_not_recorded, said_scope};
        let why = |text: &str| crate::Reason::new(text).unwrap();
        let gaps = "Bombing in hours the recording missed is not counted";
        let bound = crate::Value::partial(crate::Fixed::ZERO, why(gaps), crate::Bound::AtLeast);
        let part = crate::Value::partial(crate::Fixed::integer(4), why("Two days unread"), crate::Bound::Partial);
        let whole = [crate::Value::known(crate::Fixed::integer(3)), crate::Value::Zero, crate::Value::NotRecorded(why("Not read")), crate::Value::NotApplicable(why("No war"))];
        assert_eq!(part_not_recorded(&whole), None, "whole figures, zeros and readings that say their own state are no part");
        let note = part_not_recorded([&whole[0], &bound, &part, &bound]);
        assert_eq!(note.as_deref(), Some(format!("{gaps}\nTwo days unread").as_str()), "each reason once, in the order met");

        let scope = Scope::of([Phrase::ranked(Some(Lead::Top(10)), "Damage Inflicted")]);
        let said = said_scope(Some(&scope), None, note.as_deref(), None).unwrap();
        assert_eq!(said.text(), "Top 10 By Damage Inflicted \u{b7} Part Not Recorded", "said once, after the scope, in the Total's words");
        assert_eq!(said.note.as_deref(), note.as_deref(), "with the reason on the foot's note");
        assert_eq!(said_scope(None, None, Some(gaps), None), Some(Scope { phrases: vec![Phrase::PartNotRecorded], note: Some(gaps.into()) }), "a foot with nothing else to say still says it");
        assert_eq!(said_scope(Some(&scope), None, None, None), Some(scope.clone()), "and says nothing when every shown figure is whole");

        let total = |value| Total { value, format: crate::Format::Integer, unit: None, out: None };
        assert_eq!(said_scope(Some(&scope), None, Some(gaps), Some(&total(bound.clone()))), Some(scope.clone()), "a Total that already says it is not repeated");
        assert!(said_scope(Some(&scope), None, Some(gaps), Some(&total(crate::Value::known(crate::Fixed::integer(9))))).is_some_and(|s| s.phrases.last() == Some(&Phrase::PartNotRecorded)), "a whole Total does not say it for the rows");

        let noted = Scope::said("Since 1 Jan 1936").noted(Some(format!("Counted from the first save\n{gaps}")));
        assert_eq!(said_scope(Some(&noted), None, Some(gaps), None).and_then(|s| s.note), noted.note, "a reason the scope's note already gives is not given twice");

        let unread = "This country is in no war at this hour";
        let dashes = super::not_recorded(&whole);
        assert_eq!(dashes.as_deref(), Some("Not read"), "a reading drawn as a dash is keyed, and only such a reading");
        assert_eq!(super::not_recorded([&whole[0], &bound, &whole[3]]), None, "a figure, a bound and a reading that does not apply draw no dash");
        let keyed = said_scope(Some(&scope), Some(unread), note.as_deref(), None).unwrap();
        assert_eq!(keyed.text(), "Top 10 By Damage Inflicted \u{b7} \u{2014} Not Recorded \u{b7} Part Not Recorded", "a dash in the tile is keyed in its foot, beside the part key");
        assert_eq!(keyed.note.as_deref(), Some(format!("{unread}\n{gaps}\nTwo days unread").as_str()), "with every reason once on the foot's note");
        assert_eq!(said_scope(Some(&scope), Some(unread), Some(gaps), Some(&total(bound))).map(|s| s.text()), Some("Top 10 By Damage Inflicted \u{b7} \u{2014} Not Recorded".to_owned()), "a bounded Total says the part, never the dash");
        assert_eq!(keyed.keyed(), super::Keyed { own: "Top 10 By Damage Inflicted".into(), dash: true, part: true }, "a cut foot keeps its keys apart from its own words");
        assert_eq!(super::keyed(&[Phrase::NotRecorded]), super::Keyed { own: String::new(), dash: true, part: false });
    }

    #[test]
    fn where_counting_began_is_said_once_after_the_scope_with_its_note() {
        use super::{Lead, Phrase, Scope, counted_scope};
        let counted = Scope::said("Counted Since 14 Apr 1939").noted(Some("The recording began on 14 Apr 1939".into()));
        assert_eq!(counted_scope(None, None), None);
        assert_eq!(counted_scope(None, Some(&counted)), Some(counted.clone()), "a foot with no scope of its own says it alone");
        let scope = Scope::said("Top 10");
        assert_eq!(counted_scope(Some(&scope), None), Some(scope.clone()), "nothing is added when counting began with the campaign");
        assert_eq!(counted_scope(Some(&scope), Some(&counted)), Some(Scope { phrases: vec![Phrase::said("Top 10"), Phrase::said("Counted Since 14 Apr 1939")], note: counted.note.clone() }));
        let noted = Scope::said("Top 10").noted(Some("Two days unread".into()));
        assert_eq!(counted_scope(Some(&noted), Some(&counted)).and_then(|s| s.note).as_deref(), Some("Two days unread\nThe recording began on 14 Apr 1939"));
        let combined = |scope: Phrase, extra: &[&str]| counted_scope(Some(&Scope::of([scope])), Some(&Scope::of(extra.iter().map(|&words| Phrase::said(words))))).unwrap().text();
        assert_eq!(combined(Phrase::ranked(Some(Lead::Top(10)), "Losses"), &["Losses"]), "Top 10 By Losses");
        assert_eq!(combined(Phrase::ShareOf("Aircraft".into()), &["Aircraft", "Pinned 1 Jan 1941"]), "Share Of Aircraft \u{b7} Pinned 1 Jan 1941");
        assert_eq!(combined(Phrase::ranked(Some(Lead::Top(10)), "Combat Losses"), &["Losses"]), "Top 10 By Combat Losses \u{b7} Losses");
    }
}
