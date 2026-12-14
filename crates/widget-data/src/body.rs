use std::fmt;
use std::sync::Arc;

use crate::date::{format_date_time, format_hour_span};
use crate::missing::{Missing, RECORDING_GAP};

pub const WAITING_BADGE_DELAY_MS: u64 = 400;
pub const LOADING_LABEL_DELAY_MS: u64 = 2000;

pub const OUTSIDE_MESSAGE: &str = "Outside Recording";
pub const NOTHING_SHOWN: &str = "No Data At This Date";
pub const HISTORY_NOT_RECORDED: &str = "History Not Recorded";
pub const STATE_NOT_RECORDED: &str = scene_marks::NOT_RECORDED;
pub const ANALYTICS_NOT_UP_TO_DATE: &str = "Analytics Not Up To Date";
pub const UPDATING_ANALYTICS: &str = "Updating Analytics";
pub const NO_GROUP_MEMBERS: &str = "No Group Members";
pub const NO_GROUP_MEMBERS_YET: &str = "No Group Members Yet";
pub const NOTHING_RANKED: &str = "No Country Above Zero";
pub const NOTHING_SEEN: &str = "Nothing Seen";
pub const ABSENT_WORDS: &str = "This country does not exist at this date";

pub fn nothing<'a, T: crate::value::Scalar + 'a>(own: &str, shown: impl IntoIterator<Item = &'a crate::Value<T>>) -> Empty {
    let open = shown.into_iter().find_map(|v| match v {
        crate::Value::Partial { reason, .. } => Some(reason),
        _ => None,
    });
    match open {
        Some(why) => Empty::because(NOTHING_SEEN, Why::phrase(why.as_str())),
        None => Empty::new(own),
    }
}

const STOP: &str = ".";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum End {
    #[default]
    Open,
    Stop,
    Dated,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Why {
    said: Arc<str>,
    end: End,
}

impl Why {
    pub fn phrase(words: impl Into<Arc<str>>) -> Why {
        Why { said: words.into(), end: End::Open }
    }

    pub fn sentence(words: &str) -> Why {
        Why { said: Arc::from(format!("{words}{STOP}")), end: End::Stop }
    }

    pub fn dated(words: impl Into<Arc<str>>) -> Why {
        Why { said: words.into(), end: End::Dated }
    }

    pub fn as_str(&self) -> &str {
        &self.said
    }

    pub fn end(&self) -> End {
        self.end
    }

    pub fn is(&self, words: &Arc<str>) -> bool {
        Arc::ptr_eq(&self.said, words)
    }

    fn words(&self) -> &str {
        match self.end {
            End::Stop => &self.said[..self.said.len() - STOP.len()],
            End::Open | End::Dated => &self.said,
        }
    }

    pub fn on(&self, day: &str) -> String {
        match self.end {
            End::Open | End::Stop => format!("{} \u{b7} {day}", self.words()),
            End::Dated => self.said.to_string(),
        }
    }

    pub fn encode(&self, w: &mut crate::model::Writer) {
        w.u8(match self.end {
            End::Open => 0,
            End::Stop => 1,
            End::Dated => 2,
        });
        w.str(self.words());
    }

    pub fn decode(r: &mut crate::model::Reader<'_>) -> Result<Why, crate::model::CodecError> {
        let end = r.u8()?;
        let words = r.str()?;
        match end {
            0 => Ok(Why::phrase(words)),
            1 => Ok(Why::sentence(&words)),
            2 => Ok(Why::dated(words)),
            tag => Err(crate::model::CodecError::BadTag(tag)),
        }
    }
}

impl std::ops::Deref for Why {
    type Target = str;

    fn deref(&self) -> &str {
        &self.said
    }
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.said)
    }
}

impl From<&str> for Why {
    fn from(words: &str) -> Why {
        Why::phrase(words)
    }
}

impl From<String> for Why {
    fn from(words: String) -> Why {
        Why::phrase(words)
    }
}

impl From<&String> for Why {
    fn from(words: &String) -> Why {
        Why::phrase(words.as_str())
    }
}

impl From<Arc<str>> for Why {
    fn from(words: Arc<str>) -> Why {
        Why::phrase(words)
    }
}

impl From<&Arc<str>> for Why {
    fn from(words: &Arc<str>) -> Why {
        Why::phrase(Arc::clone(words))
    }
}

impl From<&Why> for Why {
    fn from(why: &Why) -> Why {
        why.clone()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub first: i32,
    pub last: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Failure {
    pub reason: Option<String>,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Cause {
    CaptureMode { mode: Option<String> },
    OlderFormat,
    FormatChanged,
    Mod { mod_name: String, what: String },
    Dlc { dlc_name: String },
    GameBuild { version: String },
    Damage,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Refusal {
    pub subject: Option<String>,
    pub cause: Option<Cause>,
    pub reason: Missing,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Retry {
    Render,
    Gate,
    Stream,
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    Stream,
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoMembers {
    Ever,
    Hour,
    Date,
    Yet,
    Span,
}

impl NoMembers {
    pub fn message(self) -> &'static str {
        match self {
            NoMembers::Ever | NoMembers::Hour | NoMembers::Date | NoMembers::Span => NO_GROUP_MEMBERS,
            NoMembers::Yet => NO_GROUP_MEMBERS_YET,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum EmptyReason {
    Unbound {
        message: String,
    },
    Nothing {
        message: Option<String>,
        why: Option<Why>,
    },
    NoMembers(NoMembers),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Pick {
    pub option: Arc<str>,
    pub set: Set,
    pub label: Arc<str>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Set {
    Choice(Arc<str>),
    Toggle(bool),
    Every,
}

impl Pick {
    pub fn new(option: &str, choice: &str, label: &str) -> Pick {
        Pick { option: Arc::from(option), set: Set::Choice(Arc::from(choice)), label: Arc::from(label) }
    }

    pub fn toggle(option: &str, on: bool, label: &str) -> Pick {
        Pick { option: Arc::from(option), set: Set::Toggle(on), label: Arc::from(label) }
    }

    pub fn every(option: &str, label: &str) -> Pick {
        Pick { option: Arc::from(option), set: Set::Every, label: Arc::from(label) }
    }

    fn encode(&self, w: &mut crate::model::Writer) {
        w.str(&self.option);
        match &self.set {
            Set::Choice(choice) => {
                w.u8(0);
                w.str(choice);
            }
            Set::Toggle(on) => {
                w.u8(1);
                w.bool(*on);
            }
            Set::Every => w.u8(2),
        }
        w.str(&self.label);
    }

    fn decode(r: &mut crate::model::Reader<'_>) -> Result<Pick, crate::model::CodecError> {
        let option = r.str()?;
        let set = match r.u8()? {
            0 => Set::Choice(r.str()?),
            1 => Set::Toggle(r.bool()?),
            2 => Set::Every,
            tag => return Err(crate::model::CodecError::BadTag(tag)),
        };
        Ok(Pick { option, set, label: r.str()? })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Block {
    Choose,
    Gone,
    NoMatch,
    NotHere,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Ask {
    pub title: Option<Arc<str>>,
    pub why: Option<Why>,
    pub control: Option<Action>,
}

impl Ask {
    pub fn titled(title: &str) -> Ask {
        Ask { title: Some(Arc::from(title)), why: None, control: None }
    }

    pub fn control(control: Action) -> Ask {
        Ask { title: None, why: None, control: Some(control) }
    }

    pub fn because(self, why: impl Into<Why>) -> Ask {
        Ask { why: Some(why.into()), ..self }
    }

    pub fn offering(self, control: Action) -> Ask {
        Ask { control: Some(control), ..self }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Blocked {
    NotRecorded(Missing),
    Choose(Ask),
    Gone(Ask),
    NoMatch(Ask),
    NotHere(Ask),
}

impl Blocked {
    pub fn not_recorded(reason: impl Into<Missing>) -> Blocked {
        Blocked::NotRecorded(reason.into())
    }

    pub fn ask(&self) -> Option<(Block, &Ask)> {
        match self {
            Blocked::NotRecorded(_) => None,
            Blocked::Choose(ask) => Some((Block::Choose, ask)),
            Blocked::Gone(ask) => Some((Block::Gone, ask)),
            Blocked::NoMatch(ask) => Some((Block::NoMatch, ask)),
            Blocked::NotHere(ask) => Some((Block::NotHere, ask)),
        }
    }

    pub fn recorded_reason(&self) -> Option<&Missing> {
        match self {
            Blocked::NotRecorded(reason) => Some(reason),
            _ => None,
        }
    }

    pub fn body(self) -> Body {
        match self {
            Blocked::NotRecorded(reason) => Body::NotRecorded { reason: Some(reason), span: None },
            Blocked::Choose(ask) => Body::Blocked { block: Block::Choose, ask },
            Blocked::Gone(ask) => Body::Blocked { block: Block::Gone, ask },
            Blocked::NoMatch(ask) => Body::Blocked { block: Block::NoMatch, ask },
            Blocked::NotHere(ask) => Body::Blocked { block: Block::NotHere, ask },
        }
    }
}

impl fmt::Display for Blocked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.ask() {
            None => f.write_str(self.recorded_reason().map_or("", |reason| &**reason)),
            Some((_, ask)) => {
                let said: Vec<&str> = [ask.title.as_deref(), ask.why.as_deref(), ask.control.as_ref().map(Action::label)].into_iter().flatten().collect();
                f.write_str(&said.join(" · "))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Empty {
    pub label: Arc<str>,
    pub why: Option<Why>,
    pub pick: Option<Pick>,
}

impl Empty {
    pub fn new(label: &str) -> Empty {
        Empty { label: Arc::from(label), why: None, pick: None }
    }

    pub fn because(label: &str, why: impl Into<Why>) -> Empty {
        Empty { label: Arc::from(label), why: Some(why.into()), pick: None }
    }

    pub fn offering(self, pick: Option<Pick>) -> Empty {
        Empty { pick, ..self }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn why(&self) -> Option<&Why> {
        self.why.as_ref()
    }

    pub fn pick(&self) -> Option<&Pick> {
        self.pick.as_ref()
    }

    pub fn encode(&self, w: &mut crate::model::Writer) {
        w.str(&self.label);
        w.opt(&self.why, |w, why| why.encode(w));
        w.opt(&self.pick, |w, pick| pick.encode(w));
    }

    pub fn decode(r: &mut crate::model::Reader<'_>) -> Result<Empty, crate::model::CodecError> {
        Ok(Empty { label: r.str()?, why: r.opt(Why::decode)?, pick: r.opt(Pick::decode)? })
    }
}

impl From<&str> for Empty {
    fn from(label: &str) -> Empty {
        Empty::new(label)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Choice {
    Country { prompt: Option<String> },
    Row { prompt: Option<String>, action: &'static str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LoadingLabel {
    Loading,
    Reading,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Body {
    Loading {
        label: LoadingLabel,
        label_shown: bool,
    },
    Waiting,
    OutsideRecording {
        covers: Option<Span>,
    },
    NotRecorded {
        reason: Option<Missing>,
        span: Option<Span>,
    },
    NotApplicable {
        reason: String,
    },
    Unavailable {
        message: String,
    },
    NotOverTime {
        detail: String,
    },
    NotShown {
        detail: String,
    },
    NotUpToDate {
        reason: String,
    },
    UpdatingAnalytics {
        progress: Option<String>,
        reason: String,
        quiet: bool,
    },
    Refused {
        refusal: Refusal,
    },
    Failed {
        failure: Failure,
        retry: Retry,
    },
    Empty {
        reason: EmptyReason,
    },
    Choose {
        choice: Choice,
    },
    Blocked {
        block: Block,
        ask: Ask,
    },
    Picture,
    Held {
        since: i32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Gate {
    Open,
    Unbound { message: String },
    Loading,
    Choose { prompt: Option<String> },
    Absent { reason: Option<String> },
    Failed { failure: Failure },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Coverage {
    Inside,
    Gap {
        reason: Option<Missing>,
        span: Option<Span>,
    },
    Outside {
        covers: Option<Span>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Reply {
    Reading,
    Queued,
    Ready,
    Empty {
        reason: EmptyReason,
    },
    NotRecorded {
        reason: Option<Missing>,
        span: Option<Span>,
    },
    NotApplicable {
        reason: String,
    },
    Refused {
        refusal: Refusal,
    },
    Failed {
        failure: Failure,
        origin: Origin,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Previous {
    None,
    Live { hour: i32 },
    Stale { hour: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Wait {
    Brief,
    Noticed,
    Long,
}

impl Wait {
    pub fn after(elapsed_ms: u64) -> Wait {
        if elapsed_ms >= LOADING_LABEL_DELAY_MS {
            Wait::Long
        } else if elapsed_ms >= WAITING_BADGE_DELAY_MS {
            Wait::Noticed
        } else {
            Wait::Brief
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BodyFacts {
    pub fault: Option<Failure>,
    pub gate: Gate,
    pub coverage: Coverage,
    pub reply: Reply,
    pub previous: Previous,
    pub wait: Wait,
}

pub fn decide(facts: BodyFacts) -> Body {
    let BodyFacts {
        fault,
        gate,
        coverage,
        reply,
        previous,
        wait,
    } = facts;
    if let Some(failure) = fault {
        return Body::Failed {
            failure,
            retry: Retry::Render,
        };
    }
    if let Gate::Unbound { message } = gate {
        return Body::Empty {
            reason: EmptyReason::Unbound { message },
        };
    }
    if let Coverage::Outside { covers } = coverage {
        return Body::OutsideRecording { covers };
    }
    match gate {
        Gate::Open | Gate::Unbound { .. } => {}
        Gate::Loading => {
            return Body::Loading {
                label: LoadingLabel::Loading,
                label_shown: wait == Wait::Long,
            };
        }
        Gate::Choose { prompt } => {
            return Body::Choose {
                choice: Choice::Country { prompt },
            };
        }
        Gate::Absent { reason } => {
            return Body::NotApplicable {
                reason: reason.unwrap_or_else(|| Why::sentence(ABSENT_WORDS).to_string()),
            };
        }
        Gate::Failed { failure } => {
            return Body::Failed {
                failure,
                retry: Retry::Gate,
            };
        }
    }
    if let Coverage::Gap { reason, span } = coverage {
        return match previous {
            Previous::Live { hour } | Previous::Stale { hour } => Body::Held { since: hour },
            Previous::None => Body::NotRecorded { reason, span },
        };
    }
    match reply {
        Reply::Failed { failure, origin } => Body::Failed {
            failure,
            retry: match origin {
                Origin::Stream => Retry::Stream,
                Origin::Local => Retry::Local,
            },
        },
        Reply::Refused { refusal } => Body::Refused { refusal },
        Reply::NotRecorded { reason, span } => Body::NotRecorded { reason, span },
        Reply::NotApplicable { reason } => Body::NotApplicable { reason },
        Reply::Empty { reason } => Body::Empty { reason },
        Reply::Ready => Body::Picture,
        Reply::Reading => reading(previous, wait, LoadingLabel::Loading),
        Reply::Queued => reading(previous, wait, LoadingLabel::Reading),
    }
}

fn reading(previous: Previous, wait: Wait, label: LoadingLabel) -> Body {
    match previous {
        Previous::Stale { hour } => Body::Held { since: hour },
        Previous::Live { .. } if wait >= Wait::Noticed => Body::Waiting,
        Previous::Live { .. } => Body::Picture,
        Previous::None => Body::Loading {
            label,
            label_shown: wait == Wait::Long,
        },
    }
}

macro_rules! kinds {
    ($name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub fn name(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.name())
            }
        }
    };
}

kinds!(FaultKind { None => "none", Fault => "fault" });
kinds!(GateKind {
    Open => "open",
    Unbound => "unbound",
    Loading => "loading",
    Choose => "choose",
    Absent => "absent",
    Failed => "failed",
});
kinds!(CoverageKind { Inside => "inside", Gap => "gap", Outside => "outside" });
kinds!(ReplyKind {
    Reading => "reading",
    Queued => "queued",
    Ready => "ready",
    Empty => "empty",
    NotRecorded => "not-recorded",
    NotApplicable => "not-applicable",
    Refused => "refused",
    Failed => "failed",
});
kinds!(PreviousKind { None => "none", Live => "live", Stale => "stale" });
kinds!(WaitKind { Brief => "brief", Noticed => "noticed", Long => "long" });
kinds!(BodyKind {
    Loading => "loading",
    LoadingLabelled => "loading-labelled",
    Waiting => "waiting",
    OutsideRecording => "outside-recording",
    NotRecorded => "not-recorded",
    NotApplicable => "not-applicable",
    Unavailable => "unavailable",
    NotUpToDate => "not-up-to-date",
    UpdatingAnalytics => "updating-analytics",
    Refused => "refused",
    FailedRetry => "failed-retry",
    Empty => "empty",
    Choose => "choose",
    Gone => "gone",
    NoMatch => "no-match",
    NotHere => "not-here",
    Picture => "picture",
    Held => "held",
});

impl Body {
    pub fn kind(&self) -> BodyKind {
        match self {
            Body::Loading {
                label_shown: false, ..
            } => BodyKind::Loading,
            Body::Loading {
                label_shown: true, ..
            } => BodyKind::LoadingLabelled,
            Body::Waiting => BodyKind::Waiting,
            Body::OutsideRecording { .. } => BodyKind::OutsideRecording,
            Body::NotRecorded { .. } => BodyKind::NotRecorded,
            Body::NotApplicable { .. } => BodyKind::NotApplicable,
            Body::Unavailable { .. } | Body::NotOverTime { .. } | Body::NotShown { .. } => BodyKind::Unavailable,
            Body::NotUpToDate { .. } => BodyKind::NotUpToDate,
            Body::UpdatingAnalytics { .. } => BodyKind::UpdatingAnalytics,
            Body::Refused { .. } => BodyKind::Refused,
            Body::Failed { .. } => BodyKind::FailedRetry,
            Body::Empty { .. } => BodyKind::Empty,
            Body::Choose { .. } | Body::Blocked { block: Block::Choose, .. } => BodyKind::Choose,
            Body::Blocked { block: Block::Gone, .. } => BodyKind::Gone,
            Body::Blocked { block: Block::NoMatch, .. } => BodyKind::NoMatch,
            Body::Blocked { block: Block::NotHere, .. } => BodyKind::NotHere,
            Body::Picture => BodyKind::Picture,
            Body::Held { .. } => BodyKind::Held,
        }
    }

    pub fn shows_picture(&self) -> bool {
        matches!(self, Body::Picture | Body::Waiting | Body::Held { .. })
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            Body::NotApplicable { reason } | Body::NotUpToDate { reason } | Body::UpdatingAnalytics { reason, .. } => Some(reason),
            Body::Unavailable { message } => Some(message),
            Body::NotOverTime { detail } | Body::NotShown { detail } => Some(detail),
            Body::NotRecorded { reason, .. } => reason.as_deref(),
            Body::Blocked { ask, .. } => ask.why.as_deref(),
            _ => None,
        }
    }

    pub fn why(&self) -> Option<&Why> {
        match self {
            Body::Empty { reason: EmptyReason::Nothing { why, .. } } => why.as_ref(),
            Body::Blocked { ask, .. } => ask.why.as_ref(),
            Body::NotRecorded { reason, .. } => reason.as_ref().map(Missing::why),
            _ => None,
        }
    }

    pub fn retry(&self) -> Option<Retry> {
        match self {
            Body::Failed { retry, .. } => Some(*retry),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DecisionInput {
    pub fault: FaultKind,
    pub gate: GateKind,
    pub coverage: CoverageKind,
    pub reply: ReplyKind,
    pub previous: PreviousKind,
    pub wait: WaitKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DecisionRow {
    pub input: DecisionInput,
    pub body: BodyKind,
}

pub const PLACEHOLDER_HOUR: i32 = 0;

fn placeholder_failure() -> Failure {
    Failure {
        reason: None,
        detail: "failure".to_owned(),
    }
}

impl DecisionInput {
    pub fn facts(self) -> BodyFacts {
        BodyFacts {
            fault: match self.fault {
                FaultKind::None => None,
                FaultKind::Fault => Some(placeholder_failure()),
            },
            gate: match self.gate {
                GateKind::Open => Gate::Open,
                GateKind::Unbound => Gate::Unbound {
                    message: "unbound".to_owned(),
                },
                GateKind::Loading => Gate::Loading,
                GateKind::Choose => Gate::Choose { prompt: None },
                GateKind::Absent => Gate::Absent { reason: None },
                GateKind::Failed => Gate::Failed {
                    failure: placeholder_failure(),
                },
            },
            coverage: match self.coverage {
                CoverageKind::Inside => Coverage::Inside,
                CoverageKind::Gap => Coverage::Gap {
                    reason: None,
                    span: None,
                },
                CoverageKind::Outside => Coverage::Outside { covers: None },
            },
            reply: match self.reply {
                ReplyKind::Reading => Reply::Reading,
                ReplyKind::Queued => Reply::Queued,
                ReplyKind::Ready => Reply::Ready,
                ReplyKind::Empty => Reply::Empty {
                    reason: EmptyReason::Nothing {
                        message: None,
                        why: None,
                    },
                },
                ReplyKind::NotRecorded => Reply::NotRecorded {
                    reason: None,
                    span: None,
                },
                ReplyKind::NotApplicable => Reply::NotApplicable {
                    reason: "not applicable".to_owned(),
                },
                ReplyKind::Refused => Reply::Refused {
                    refusal: Refusal {
                        subject: None,
                        cause: None,
                        reason: "refused".into(),
                        detail: "refused".to_owned(),
                    },
                },
                ReplyKind::Failed => Reply::Failed {
                    failure: placeholder_failure(),
                    origin: Origin::Stream,
                },
            },
            previous: match self.previous {
                PreviousKind::None => Previous::None,
                PreviousKind::Live => Previous::Live {
                    hour: PLACEHOLDER_HOUR,
                },
                PreviousKind::Stale => Previous::Stale {
                    hour: PLACEHOLDER_HOUR,
                },
            },
            wait: match self.wait {
                WaitKind::Brief => Wait::Brief,
                WaitKind::Noticed => Wait::Noticed,
                WaitKind::Long => Wait::Long,
            },
        }
    }
}

impl BodyFacts {
    pub fn input(&self) -> DecisionInput {
        DecisionInput {
            fault: if self.fault.is_some() {
                FaultKind::Fault
            } else {
                FaultKind::None
            },
            gate: match self.gate {
                Gate::Open => GateKind::Open,
                Gate::Unbound { .. } => GateKind::Unbound,
                Gate::Loading => GateKind::Loading,
                Gate::Choose { .. } => GateKind::Choose,
                Gate::Absent { .. } => GateKind::Absent,
                Gate::Failed { .. } => GateKind::Failed,
            },
            coverage: match self.coverage {
                Coverage::Inside => CoverageKind::Inside,
                Coverage::Gap { .. } => CoverageKind::Gap,
                Coverage::Outside { .. } => CoverageKind::Outside,
            },
            reply: match self.reply {
                Reply::Reading => ReplyKind::Reading,
                Reply::Queued => ReplyKind::Queued,
                Reply::Ready => ReplyKind::Ready,
                Reply::Empty { .. } => ReplyKind::Empty,
                Reply::NotRecorded { .. } => ReplyKind::NotRecorded,
                Reply::NotApplicable { .. } => ReplyKind::NotApplicable,
                Reply::Refused { .. } => ReplyKind::Refused,
                Reply::Failed { .. } => ReplyKind::Failed,
            },
            previous: match self.previous {
                Previous::None => PreviousKind::None,
                Previous::Live { .. } => PreviousKind::Live,
                Previous::Stale { .. } => PreviousKind::Stale,
            },
            wait: match self.wait {
                Wait::Brief => WaitKind::Brief,
                Wait::Noticed => WaitKind::Noticed,
                Wait::Long => WaitKind::Long,
            },
        }
    }
}

pub fn decision_inputs() -> impl Iterator<Item = DecisionInput> {
    FaultKind::ALL.iter().flat_map(|&fault| {
        GateKind::ALL.iter().flat_map(move |&gate| {
            CoverageKind::ALL.iter().flat_map(move |&coverage| {
                ReplyKind::ALL.iter().flat_map(move |&reply| {
                    PreviousKind::ALL.iter().flat_map(move |&previous| {
                        WaitKind::ALL.iter().map(move |&wait| DecisionInput {
                            fault,
                            gate,
                            coverage,
                            reply,
                            previous,
                            wait,
                        })
                    })
                })
            })
        })
    })
}

pub fn decision_table() -> Vec<DecisionRow> {
    decision_inputs()
        .map(|input| DecisionRow {
            input,
            body: decide(input.facts()).kind(),
        })
        .collect()
}

pub fn decision_table_csv() -> String {
    let mut out = String::from("fault,gate,coverage,reply,previous,wait,body\n");
    for row in decision_table() {
        let DecisionInput {
            fault,
            gate,
            coverage,
            reply,
            previous,
            wait,
        } = row.input;
        out.push_str(&format!(
            "{fault},{gate},{coverage},{reply},{previous},{wait},{}\n",
            row.body
        ));
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Subject {
    pub subject: String,
    pub things: String,
    pub loading_label: Option<String>,
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    ChangeTime,
    Details { technical: String },
    Retry(Retry),
    ChooseCountry,
    ChooseCountries,
    Choose(&'static str),
    Pick(Pick),
    Back(Arc<str>),
}

impl Action {
    pub fn label(&self) -> &str {
        match self {
            Action::ChangeTime => "Change Time",
            Action::Details { .. } => "Details",
            Action::Retry(_) => "Retry",
            Action::ChooseCountry => "Choose Country",
            Action::ChooseCountries => "Choose Countries",
            Action::Choose(label) => label,
            Action::Pick(pick) => &pick.label,
            Action::Back(label) => label,
        }
    }

    pub fn primary(&self) -> bool {
        matches!(self, Action::Retry(_))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct StateText {
    pub title: Option<String>,
    pub detail: Option<String>,
    pub why: Option<String>,
    pub actions: Vec<Action>,
    pub alert: bool,
}

impl StateText {
    pub fn announcement(&self) -> Option<String> {
        if self.alert {
            return None;
        }
        let title = self.title.as_deref()?;
        Some([Some(title), self.detail.as_deref(), self.why.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" "))
    }
}


fn titled(subject: &str) -> String {
    const SMALL: [&str; 11] = ["a", "an", "and", "by", "for", "in", "of", "on", "or", "the", "to"];
    let named: Vec<String> = subject
        .split_whitespace()
        .enumerate()
        .map(|(at, word)| {
            let mut letters = word.chars();
            match letters.next() {
                Some(_) if at > 0 && SMALL.contains(&word) => word.to_owned(),
                Some(first) => first.to_uppercase().chain(letters).collect(),
                None => String::new(),
            }
        })
        .collect();
    named.join(" ")
}

fn time_actions(subject: &Subject) -> Vec<Action> {
    if subject.pinned { vec![Action::ChangeTime] } else { Vec::new() }
}

fn data_missing(subject: &Subject, missing: Option<&Missing>, cause: Option<&Cause>) -> StateText {
    let missing = missing.filter(|m| !m.trim().is_empty());
    if let Some(missing) = missing {
        crate::missing::met_as(&subject.subject, missing, cause, None);
    }
    StateText {
        title: Some(if missing.is_some_and(Missing::in_part) { crate::missing::PART_NOT_RECORDED } else { STATE_NOT_RECORDED }.to_owned()),
        why: missing.map(ToString::to_string),
        actions: time_actions(subject),
        ..StateText::default()
    }
}

fn not_recorded_text(reason: &Option<Missing>, span: &Option<Span>, subject: &Subject) -> StateText {
    match span {
        Some(span) => StateText {
            title: Some(format!("{RECORDING_GAP} \u{b7} {}", format_hour_span(span.first, span.last))),
            actions: time_actions(subject),
            ..StateText::default()
        },
        None => data_missing(subject, reason.as_ref(), None),
    }
}

fn failed_text(failure: &Failure, retry: Retry, subject: &Subject) -> StateText {
    let what = if retry == Retry::Render {
        "this widget"
    } else {
        subject.subject.as_str()
    };
    let title = if what.is_empty() {
        "Couldn’t load.".to_owned()
    } else {
        format!("Couldn’t load {what}.")
    };
    let technical = Some(failure.detail.as_str()).filter(|d| !d.is_empty());
    let detail = failure.reason.as_deref().filter(|reason| *reason != title).map(str::to_owned);
    let mut actions = vec![Action::Retry(retry)];
    if let Some(technical) = technical {
        actions.push(Action::Details {
            technical: technical.to_owned(),
        });
    }
    StateText {
        title: Some(title),
        detail,
        why: None,
        actions,
        alert: true,
    }
}

impl Body {
    pub fn text(&self, subject: &Subject) -> StateText {
        match self {
            Body::Loading { label_shown: true, .. } => StateText {
                title: subject.loading_label.clone(),
                ..StateText::default()
            },
            Body::Loading { .. } | Body::Waiting | Body::Picture | Body::Held { .. } => StateText::default(),
            Body::OutsideRecording { covers } => StateText {
                title: Some(OUTSIDE_MESSAGE.to_owned()),
                detail: covers.map(|span| format!("{} \u{2013} {}", format_date_time(span.first), format_date_time(span.last))),
                actions: time_actions(subject),
                ..StateText::default()
            },
            Body::NotRecorded { reason, span } => not_recorded_text(reason, span, subject),
            Body::NotApplicable { .. } => StateText {
                title: Some(NOTHING_SHOWN.to_owned()),
                ..StateText::default()
            },
            Body::Unavailable { message } => StateText {
                title: Some(message.clone()),
                ..StateText::default()
            },
            Body::NotOverTime { detail } => StateText {
                title: Some(HISTORY_NOT_RECORDED.to_owned()),
                actions: vec![Action::Details { technical: detail.clone() }],
                ..StateText::default()
            },
            Body::NotShown { detail } => StateText {
                title: Some(STATE_NOT_RECORDED.to_owned()),
                actions: vec![Action::Details { technical: detail.clone() }],
                ..StateText::default()
            },
            Body::NotUpToDate { reason } => StateText {
                title: Some(ANALYTICS_NOT_UP_TO_DATE.to_owned()),
                why: Some(reason.clone()),
                ..StateText::default()
            },
            Body::UpdatingAnalytics { quiet: true, .. } => StateText::default(),
            Body::UpdatingAnalytics { progress, reason, quiet: false } => StateText {
                title: Some(UPDATING_ANALYTICS.to_owned()),
                detail: progress.clone(),
                why: Some(reason.clone()),
                ..StateText::default()
            },
            Body::Refused { refusal } => data_missing(subject, Some(&refusal.reason), refusal.cause.as_ref()),
            Body::Failed { failure, retry } => failed_text(failure, *retry, subject),
            Body::Empty { reason } => match reason {
                EmptyReason::Unbound { message } => StateText {
                    title: Some(message.clone()),
                    ..StateText::default()
                },
                EmptyReason::Nothing { message, why } => StateText {
                    title: Some(
                        message
                            .clone()
                            .unwrap_or_else(|| format!("No {} Yet", titled(&subject.things))),
                    ),
                    why: why.as_ref().map(ToString::to_string),
                    ..StateText::default()
                },
                EmptyReason::NoMembers(scope) => StateText {
                    title: Some(scope.message().to_owned()),
                    actions: vec![Action::ChooseCountries],
                    ..StateText::default()
                },
            },
            Body::Choose { choice } => match choice {
                Choice::Country { .. } => StateText {
                    actions: vec![Action::ChooseCountry],
                    ..StateText::default()
                },
                Choice::Row { prompt, action } => StateText {
                    title: prompt.clone(),
                    actions: vec![Action::Choose(action)],
                    ..StateText::default()
                },
            },
            Body::Blocked { ask, .. } => StateText {
                title: ask.title.as_deref().map(str::to_owned),
                why: ask.why.as_deref().map(str::to_owned),
                actions: ask.control.clone().into_iter().collect(),
                ..StateText::default()
            },
        }
    }
}

#[cfg(test)]
mod tests;
