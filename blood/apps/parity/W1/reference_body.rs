use crate::p::{Draws, p};
use crate::value::{said, unheld};
use std::fmt::Write as _;
use std::sync::Arc;
use widget_data::body::*;
use widget_data::missing::{self, Missing};

fn maybe(d: &mut Draws) -> Option<String> {
    d.maybe(|d| said(d))
}
fn span(d: &mut Draws) -> Option<Span> {
    d.maybe(|d| {
        let first = d.hour();
        Span { first, last: d.hour() }
    })
}
fn lacking(d: &mut Draws) -> Missing {
    let words = said(d);
    if d.one_in(2) { Missing::part(words) } else { Missing::whole(words) }
}
fn cause(d: &mut Draws) -> Cause {
    match d.below(7) {
        0 => Cause::CaptureMode { mode: maybe(d) },
        1 => Cause::OlderFormat,
        2 => Cause::FormatChanged,
        3 => {
            let mod_name = said(d);
            Cause::Mod { mod_name, what: said(d) }
        }
        4 => Cause::Dlc { dlc_name: said(d) },
        5 => Cause::GameBuild { version: said(d) },
        _ => Cause::Damage,
    }
}
fn failure(d: &mut Draws) -> Failure {
    let reason = if d.one_in(3) { Some("Couldn’t load this widget.".to_owned()) } else { maybe(d) };
    Failure { reason, detail: said(d) }
}
fn refusal(d: &mut Draws) -> Refusal {
    let subject = maybe(d);
    let cause = d.maybe(cause);
    let reason = lacking(d);
    Refusal { subject, cause, reason, detail: said(d) }
}
fn empty(d: &mut Draws) -> EmptyReason {
    match d.below(3) {
        0 => EmptyReason::Unbound { message: said(d) },
        1 => EmptyReason::Nothing { message: maybe(d) },
        _ => EmptyReason::NoMembers([NoMembers::Ever, NoMembers::Hour, NoMembers::Date, NoMembers::Yet, NoMembers::Span][d.below(5) as usize]),
    }
}
pub fn pick(d: &mut Draws) -> Pick {
    let option = said(d);
    let label = said(d);
    match d.below(3) {
        0 => Pick::new(&option, &said(d), &label),
        1 => Pick::toggle(&option, d.one_in(2), &label),
        _ => Pick::every(&option, &label),
    }
}
fn retry(d: &mut Draws) -> Retry {
    [Retry::Render, Retry::Gate, Retry::Stream, Retry::Local][d.below(4) as usize]
}
pub fn action(d: &mut Draws) -> Action {
    match d.below(8) {
        0 => Action::ChangeTime,
        1 => Action::Details { technical: said(d) },
        2 => Action::Retry(retry(d)),
        3 => Action::ChooseCountry,
        4 => Action::ChooseCountries,
        5 => Action::Choose("Choose Row"),
        6 => Action::Pick(pick(d)),
        _ => Action::Back(said(d).into()),
    }
}
fn ask(d: &mut Draws) -> Ask {
    let title = maybe(d).map(Arc::from);
    let control = d.maybe(action);
    Ask { title, control, rows: Arc::from([]) }
}
fn blocked(d: &mut Draws) -> Blocked {
    match d.below(5) {
        0 => Blocked::NotRecorded(lacking(d)),
        1 => Blocked::Choose(ask(d)),
        2 => Blocked::Gone(ask(d)),
        3 => Blocked::NoMatch(ask(d)),
        _ => Blocked::NotHere(ask(d)),
    }
}
pub fn a_subject(d: &mut Draws) -> Subject {
    let subject = said(d);
    let things = said(d);
    let loading_label = maybe(d);
    Subject { subject, things, loading_label, pinned: d.one_in(2) }
}
pub fn any(d: &mut Draws) -> Body {
    match d.below(18) {
        0 => Body::Loading { label: LoadingLabel::Loading, label_shown: d.one_in(2) },
        1 => Body::Loading { label: LoadingLabel::Reading, label_shown: d.one_in(2) },
        2 => Body::Waiting,
        3 => Body::OutsideRecording { covers: span(d) },
        4 => {
            let reason = d.maybe(lacking);
            Body::NotRecorded { reason, span: span(d) }
        }
        5 => Body::NotApplicable { reason: said(d) },
        6 => Body::Unavailable { message: said(d) },
        7 => Body::NotOverTime { detail: said(d) },
        8 => Body::NotShown { detail: said(d) },
        9 => Body::NotUpToDate { reason: said(d) },
        10 => {
            let progress = maybe(d);
            let reason = said(d);
            Body::UpdatingAnalytics { progress, reason, quiet: d.one_in(2) }
        }
        11 => Body::Refused { refusal: refusal(d) },
        12 => {
            let failure = failure(d);
            Body::Failed { failure, retry: retry(d) }
        }
        13 => Body::Empty { reason: empty(d) },
        14 => Body::Choose { choice: Choice::Country { prompt: maybe(d) } },
        15 | 16 => blocked(d).body(),
        _ => if d.one_in(2) { Body::Picture } else { Body::Held { since: 4 } },
    }
}
fn facts(d: &mut Draws) -> BodyFacts {
    let fault = if d.one_in(12) { Some(failure(d)) } else { None };
    let gate = match d.below(12) {
        0 => Gate::Unbound { message: said(d) },
        1 => Gate::Loading,
        2 => Gate::Choose { prompt: maybe(d) },
        3 => Gate::Absent { reason: maybe(d) },
        4 => Gate::Failed { failure: failure(d) },
        _ => Gate::Open,
    };
    let coverage = match d.below(6) {
        0 => {
            let reason = d.maybe(lacking);
            Coverage::Gap { reason, span: span(d) }
        }
        1 => Coverage::Outside { covers: span(d) },
        _ => Coverage::Inside,
    };
    let reply = match d.below(8) {
        0 => Reply::Reading,
        1 => Reply::Queued,
        2 => Reply::Ready,
        3 => Reply::Empty { reason: empty(d) },
        4 => {
            let reason = d.maybe(lacking);
            Reply::NotRecorded { reason, span: span(d) }
        }
        5 => Reply::NotApplicable { reason: said(d) },
        6 => Reply::Refused { refusal: refusal(d) },
        _ => {
            let failure = failure(d);
            Reply::Failed { failure, origin: if d.one_in(2) { Origin::Stream } else { Origin::Local } }
        }
    };
    let previous = match d.below(3) {
        0 => Previous::None,
        1 => Previous::Live { hour: d.hour() },
        _ => Previous::Stale { hour: d.hour() },
    };
    BodyFacts { fault, gate, coverage, reply, previous, wait: Wait::after(d.below(3000)) }
}
fn acts(x: &[Action]) -> String {
    x.iter()
        .map(|a| {
            let more = match a {
                Action::Details { technical } => technical.clone(),
                Action::Retry(retry) => format!("{}", *retry as u8),
                Action::Pick(pick) => format!(
                    "{} {}",
                    pick.option,
                    match &pick.set {
                        Set::Choice(c) => format!("={c}"),
                        Set::Toggle(on) => p(on),
                        Set::Every => "*".to_owned(),
                    }
                ),
                _ => String::new(),
            };
            format!("<{} {more} {}>", a.label(), a.primary())
        })
        .collect()
}
fn state(out: &mut String, body: &Body, subject: &Subject) {
    let held = Arc::new(unheld::Unheld::default());
    let _entered = held.enter();
    let text = body.text(subject);
    writeln!(out, "body {} {} {} {}", body.kind().name(), body.shows_picture(), p(&body.reason().map(str::to_owned)), body.retry().map_or(9, |x| x as u8)).unwrap();
    writeln!(out, "words {} {} {} {} {}", p(&text.title), p(&text.detail), acts(&text.actions), text.alert, p(&text.announcement())).unwrap();
    writeln!(out, "unheld {}", unheld(&held)).unwrap();
}
pub fn body(d: &mut Draws, out: &mut String) {
    for _ in 0..12000 {
        let about = said(d);
        let things = ["army groups", "sources of the war", "", "the divisions", "élan and élan"][d.below(5) as usize].to_owned();
        let loading_label = maybe(d);
        let subject = Subject { subject: about, things, loading_label, pinned: d.one_in(2) };
        let facts = facts(d);
        state(out, &decide(facts), &subject);
        let held = blocked(d);
        writeln!(out, "blocked {held}").unwrap();
        state(out, &held.body(), &subject);
        let other = match d.below(8) {
            0 => Body::Unavailable { message: said(d) },
            1 => Body::NotOverTime { detail: said(d) },
            2 => Body::NotShown { detail: said(d) },
            3 => Body::NotUpToDate { reason: said(d) },
            4 | 5 => {
                let progress = maybe(d);
                let reason = said(d);
                Body::UpdatingAnalytics { progress, reason, quiet: d.one_in(2) }
            }
            6 => Body::Choose { choice: Choice::Row { prompt: maybe(d), action: "Choose Row" } },
            _ => Body::Waiting,
        };
        state(out, &other, &subject);
        let (a, b) = (said(d), said(d));
        writeln!(out, "pair {} {} {}", missing::slashed(&a, &b), missing::made_before(&a), missing::BUSY).unwrap();
    }
    for kind in BodyKind::ALL {
        writeln!(out, "kind {}", kind.name()).unwrap();
    }
}
