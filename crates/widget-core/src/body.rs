use std::fmt;

use crate::date::{format_date_time, format_hour_span};

pub const WAITING_BADGE_DELAY_MS: u64 = 400;
pub const LOADING_LABEL_DELAY_MS: u64 = 2000;

pub const OUTSIDE_MESSAGE: &str = "This time is outside the recording.";
pub const UNRECORDED_MESSAGE: &str = "Not recorded at this time.";
pub const NOTHING_SHOWN: &str = "Nothing to show at this date.";
pub const NOTHING_RANKED: &str = "No country is above zero at this date.";
pub const ABSENT_MESSAGE: &str = "This country does not exist at this date.";
pub const UNKNOWN_REASON_FALLBACK: &str =
    "BattlePlan couldn’t tell why. Details has the technical reason.";
pub const DETAILS_HAS_REASON: &str = "Details has the technical reason.";
pub const PARTIAL_PERIOD: &str = "Some hours in this period weren’t recorded.";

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
    pub reason: String,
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
            NoMembers::Ever => "This group has no members in this campaign.",
            NoMembers::Hour => "This group has no members at this moment.",
            NoMembers::Date => "This group has no members at this date.",
            NoMembers::Yet => "This group has no members yet.",
            NoMembers::Span => "This group has no members during this time.",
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
        partial: bool,
    },
    NoMembers(NoMembers),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Choice {
    Country { prompt: Option<String> },
    Holder { tag: String },
    Row { prompt: String, action: &'static str },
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
        reason: Option<String>,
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
        retry: Retry,
    },
    Empty {
        reason: EmptyReason,
    },
    Choose {
        choice: Choice,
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
    Holders { tag: String },
    Absent { reason: Option<String> },
    Failed { failure: Failure },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Coverage {
    Inside,
    Gap {
        reason: Option<String>,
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
        reason: Option<String>,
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
        Gate::Holders { tag } => {
            return Body::Choose {
                choice: Choice::Holder { tag },
            };
        }
        Gate::Absent { reason } => {
            return Body::NotApplicable {
                reason: reason.unwrap_or_else(|| ABSENT_MESSAGE.to_owned()),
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
    Holders => "holders",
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
    Refused => "refused",
    FailedRetry => "failed-retry",
    Empty => "empty",
    Choose => "choose",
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
            Body::Refused { .. } => BodyKind::Refused,
            Body::Failed { .. } => BodyKind::FailedRetry,
            Body::Empty { .. } => BodyKind::Empty,
            Body::Choose { .. } => BodyKind::Choose,
            Body::Picture => BodyKind::Picture,
            Body::Held { .. } => BodyKind::Held,
        }
    }

    pub fn shows_picture(&self) -> bool {
        matches!(self, Body::Picture | Body::Waiting | Body::Held { .. })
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
                GateKind::Holders => Gate::Holders {
                    tag: "tag".to_owned(),
                },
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
                        partial: false,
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
                        reason: "refused".to_owned(),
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
                Gate::Holders { .. } => GateKind::Holders,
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
    ChooseHolder,
    Choose(&'static str),
}

impl Action {
    pub fn label(&self) -> &'static str {
        match self {
            Action::ChangeTime => "Change time",
            Action::Details { .. } => "Details",
            Action::Retry(_) => "Retry",
            Action::ChooseCountry => "Choose country",
            Action::ChooseCountries => "Choose countries",
            Action::ChooseHolder => "Choose country",
            Action::Choose(label) => label,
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
    pub actions: Vec<Action>,
    pub alert: bool,
}

impl StateText {
    pub fn announcement(&self) -> Option<String> {
        if self.alert {
            return None;
        }
        let title = self.title.as_deref()?;
        Some(match &self.detail {
            Some(detail) => format!("{title} {detail}"),
            None => title.to_owned(),
        })
    }
}

pub fn capitalise_subject(text: &str) -> String {
    let preserved = ["eAPM", "PP", "IC", "VP", "AI", "DLC"].iter().any(|lead| {
        text.strip_prefix(lead)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
    });
    let mut chars = text.chars();
    match chars.next() {
        Some(first) if !preserved => first.to_uppercase().chain(chars).collect(),
        _ => text.to_owned(),
    }
}

pub fn cause_sentence(cause: &Cause, subject: Option<&str>) -> String {
    let what = subject
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("this data");
    match cause {
        Cause::CaptureMode { mode } => match mode.as_deref() {
            Some(mode) if mode != "map" => {
                format!(
                    "This is a {mode} recording, which holds the campaign map and battle windows only."
                )
            }
            _ => "This is a Map recording, which holds the campaign map and battle windows only."
                .to_owned(),
        },
        Cause::OlderFormat => format!("This recording was made before BattlePlan recorded {what}."),
        Cause::FormatChanged => {
            format!(
                "BattlePlan changed how it records {what} after this recording was made, so it isn’t shown."
            )
        }
        Cause::Mod { mod_name, what } => {
            format!("{mod_name} changes {what} in a way BattlePlan can’t read yet.")
        }
        Cause::Dlc { dlc_name } => {
            format!("This campaign was played without {dlc_name}, which {what} needs.")
        }
        Cause::GameBuild { version } => {
            let mut chars = what.chars();
            let capital: String = match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            };
            format!(
                "{capital} couldn’t be checked against game version {version}, so it was withheld."
            )
        }
        Cause::Damage => format!("Part of this recording is damaged, so {what} is withheld."),
    }
}

fn not_recorded_text(reason: &Option<String>, span: &Option<Span>, subject: &Subject) -> StateText {
    let technical = reason.as_deref().map(str::trim).filter(|r| !r.is_empty());
    let detail = match (span, technical) {
        (Some(span), _) => Some(format!("From {}.", format_hour_span(span.first, span.last))),
        (None, Some(_)) => Some(DETAILS_HAS_REASON.to_owned()),
        (None, None) => None,
    };
    let mut actions = Vec::new();
    if subject.pinned {
        actions.push(Action::ChangeTime);
    }
    if let Some(technical) = technical {
        actions.push(Action::Details {
            technical: technical.to_owned(),
        });
    }
    StateText {
        title: Some(UNRECORDED_MESSAGE.to_owned()),
        detail,
        actions,
        alert: false,
    }
}

fn refused_text(refusal: &Refusal, subject: &Subject) -> StateText {
    let own = refusal
        .subject
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let shown = own.unwrap_or(&subject.subject);
    let title = match (own, &refusal.cause) {
        (Some(own), None) => format!("{} can’t be shown.", capitalise_subject(own)),
        _ if !shown.is_empty() => format!("{} isn’t in this recording.", capitalise_subject(shown)),
        _ => "Not in this recording.".to_owned(),
    };
    let detail = match (&refusal.cause, own) {
        (Some(cause), _) => cause_sentence(cause, Some(shown)),
        (None, Some(_)) if !refusal.reason.trim().is_empty() => refusal.reason.clone(),
        _ => UNKNOWN_REASON_FALLBACK.to_owned(),
    };
    let actions = (!refusal.detail.is_empty())
        .then(|| Action::Details {
            technical: refusal.detail.clone(),
        })
        .into_iter()
        .collect();
    StateText {
        title: Some(title),
        detail: Some(detail),
        actions,
        alert: false,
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
    let detail = match failure.reason.as_deref() {
        Some(reason) if reason != title => Some(reason.to_owned()),
        _ => technical.map(|_| UNKNOWN_REASON_FALLBACK.to_owned()),
    };
    let mut actions = vec![Action::Retry(retry)];
    if let Some(technical) = technical {
        actions.push(Action::Details {
            technical: technical.to_owned(),
        });
    }
    StateText {
        title: Some(title),
        detail,
        actions,
        alert: true,
    }
}

impl Body {
    pub fn text(&self, subject: &Subject) -> StateText {
        match self {
            Body::Loading { label, label_shown } => StateText {
                title: label_shown.then(|| match label {
                    LoadingLabel::Loading => subject
                        .loading_label
                        .clone()
                        .unwrap_or_else(|| format!("Loading {}…", subject.subject)),
                    LoadingLabel::Reading => format!("Reading {}…", subject.subject),
                }),
                ..StateText::default()
            },
            Body::Waiting | Body::Picture | Body::Held { .. } => StateText::default(),
            Body::OutsideRecording { covers } => StateText {
                title: Some(OUTSIDE_MESSAGE.to_owned()),
                detail: covers.map(|span| {
                    format!(
                        "The recording covers {} to {}.",
                        format_date_time(span.first),
                        format_date_time(span.last)
                    )
                }),
                actions: if subject.pinned {
                    vec![Action::ChangeTime]
                } else {
                    Vec::new()
                },
                alert: false,
            },
            Body::NotRecorded { reason, span } => not_recorded_text(reason, span, subject),
            Body::NotApplicable { reason } => StateText {
                title: Some(reason.clone()),
                ..StateText::default()
            },
            Body::Refused { refusal } => refused_text(refusal, subject),
            Body::Failed { failure, retry } => failed_text(failure, *retry, subject),
            Body::Empty { reason } => match reason {
                EmptyReason::Unbound { message } => StateText {
                    title: Some(message.clone()),
                    ..StateText::default()
                },
                EmptyReason::Nothing { message, partial } => StateText {
                    title: Some(
                        message
                            .clone()
                            .unwrap_or_else(|| format!("No {} yet.", subject.things)),
                    ),
                    detail: partial.then(|| PARTIAL_PERIOD.to_owned()),
                    ..StateText::default()
                },
                EmptyReason::NoMembers(scope) => StateText {
                    title: Some(scope.message().to_owned()),
                    actions: vec![Action::ChooseCountries],
                    ..StateText::default()
                },
            },
            Body::Choose { choice } => match choice {
                Choice::Country { prompt } => StateText {
                    title: Some(prompt.clone().unwrap_or_else(|| {
                        format!("Choose a country to see its {}.", subject.subject)
                    })),
                    actions: vec![Action::ChooseCountry],
                    ..StateText::default()
                },
                Choice::Holder { tag } => StateText {
                    title: Some(format!(
                        "{tag} named more than one country in this campaign. Which one?"
                    )),
                    actions: vec![Action::ChooseHolder],
                    ..StateText::default()
                },
                Choice::Row { prompt, action } => StateText {
                    title: Some(prompt.clone()),
                    actions: vec![Action::Choose(action)],
                    ..StateText::default()
                },
            },
        }
    }
}

#[cfg(test)]
mod tests;
