use content_reader_save::{SaveDocument, script_events as saved};
use recorder_oracle_support::{
    report::Report,
    support::{country_context, country_items, eq, invalid},
};
use replay_data::event_feed_rows::DelayedEvent;
use replay_data::event_feed_rows::EventFeedCountry;
use replay_data::event_feed_rows::EventFeedScope;
use replay_data::event_feed_rows::ScriptEventState;
use replay_data::rows::CountryRow;
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, io};

pub(super) fn text(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len())]
}
fn name(identity: &replay_data::event_feed_rows::state::ScriptIdentity) -> Vec<u8> {
    if identity.token.is_empty() {
        identity.native_event.id.to_string().into_bytes()
    } else {
        text(&identity.token).to_vec()
    }
}
fn country(reference: u32, links: &BTreeMap<u32, &CountryRow>) -> io::Result<Option<Vec<u8>>> {
    if reference as i32 <= 0 {
        return Ok(None);
    }
    links
        .get(&reference)
        .map(|row| Some(row.tag.clone()))
        .ok_or_else(|| {
            invalid(format!(
                "event scope country {reference} has no recorded link"
            ))
        })
}
fn known(keys: &[Vec<u8>], subject: &str) -> io::Result<()> {
    if keys.is_empty() {
        Ok(())
    } else {
        Err(invalid(format!(
            "{subject} has unrecorded saved fields: {keys:?}"
        )))
    }
}

fn scopes(
    actual: &[EventFeedScope],
    expected: Option<&saved::ScopeGraph>,
    links: &BTreeMap<u32, &CountryRow>,
    subject: &str,
    report: &mut Report,
) -> io::Result<()> {
    let expected = expected.ok_or_else(|| invalid(format!("{subject} saved scope absent")))?;
    if actual.is_empty() || expected.nodes.is_empty() {
        return Err(invalid(format!("{subject} scope graph empty")));
    }
    let mut pending = vec![(0_usize, 0_usize)];
    while let Some((a, b)) = pending.pop() {
        let a_node = actual
            .get(a)
            .ok_or_else(|| invalid("event scope binding outside recorded graph"))?;
        let b_node = expected
            .nodes
            .get(b)
            .ok_or_else(|| invalid("event scope binding outside saved graph"))?;
        let label = format!("{subject}.scope[{b}]");
        known(&b_node.extra_keys, &label)?;
        eq(
            report,
            &format!("{label}.country"),
            country(a_node.country, links)?,
            b_node.country.clone(),
        );
        eq(
            report,
            &format!("{label}.state"),
            (a_node.state != 0).then_some(a_node.state),
            b_node.state,
        );
        eq(
            report,
            &format!("{label}.random"),
            Some([a_node.random[1], a_node.random[0]]),
            b_node.random,
        );
        for (n, reference) in a_node.references.iter().copied().enumerate() {
            eq(
                report,
                &format!(
                    "{label}.{}",
                    String::from_utf8_lossy(saved::REFERENCE_KEYS[n])
                ),
                (reference != 0).then_some(reference),
                b_node.references[n],
            );
        }
        eq(
            report,
            &format!("{label}.strategic_region"),
            a_node.strategic_region.map(|id| id as i32),
            b_node.strategic_region,
        );
        for (n, child) in a_node.bindings.iter().copied().enumerate() {
            let name = ["root", "from", "prev"][n];
            let emitted = child as usize != a;
            eq(
                report,
                &format!("{label}.{name}.present"),
                emitted,
                b_node.bindings[n].is_some(),
            );
            if emitted && let Some(saved_child) = b_node.bindings[n] {
                pending.push((child as usize, saved_child));
            }
        }
        if a_node.bindings[1] as usize == a && a_node.target_storage_unrecorded {
            return Err(invalid(format!(
                "{label}.saved_event_target storage is unrecorded"
            )));
        }
        eq(
            report,
            &format!("{label}.saved_event_target.count"),
            0,
            b_node.saved_targets.len(),
        );
    }
    Ok(())
}

pub(super) type Owner<'a> = (&'a [u8], Option<EventFeedCountry>);

fn domain(
    report: &mut Report,
    group: &str,
    compare: impl FnOnce(&mut Report) -> io::Result<()>,
) {
    if let Err(error) = compare(report) {
        report.incomplete(group, error.to_string());
    }
}

pub(super) fn uncertified(
    report: &mut Report,
    group: &str,
    owners: usize,
    refused: BTreeMap<String, Vec<String>>,
) {
    for (reason, tags) in refused {
        report.incomplete(
            group,
            format!(
                "{} of {owners} owners: {reason}: {}",
                tags.len(),
                tags.join(", ")
            ),
        );
    }
}

pub fn compare(
    frame: &DecodedFrame,
    document: &SaveDocument,
    state: &ScriptEventState,
    windows: &super::windows::Witness,
    report: &mut Report,
) -> io::Result<()> {
    let saved = saved::parse(document.items(), &country_items(document, frame)?)?;
    let player = document
        .items()
        .iter()
        .find(|item| item.key.as_deref() == Some(&b"player"[..]))
        .and_then(|item| item.value.scalar());
    match saved.pending.as_ref() {
        Ok(Some(pending)) => super::windows::compare(windows, pending, player, report),
        Ok(None) => report.incomplete("EventFeedHistory window decisions", "pending_events block absent"),
        Err(reason) => report.incomplete("EventFeedHistory window decisions", format!("saved pending_events unreadable: {reason}")),
    }
    let context = country_context(frame)?;
    let identities = frame
        .complete::<tables::CountryExperienceGains>()?
        .iter()
        .map(|row| (row.country, row.instance))
        .collect::<BTreeMap<_, _>>();
    let owners = context
        .by_tag
        .iter()
        .map(|(tag, row)| {
            let owner = identities.get(&row.id).map(|&instance| EventFeedCountry {
                reference: row.id,
                id: row.id,
                instance,
            });
            (*tag, owner)
        })
        .collect::<Vec<Owner<'_>>>();
    compare_retained(&saved, &owners, &context.links, state, report);
    super::decisions::compare(frame, document, &owners, &context.links, state, report)
}

fn compare_retained(
    saved: &saved::Pack,
    owners: &[Owner<'_>],
    links: &BTreeMap<u32, &CountryRow>,
    state: &ScriptEventState,
    report: &mut Report,
) {
    domain(report, "EventFeedHistory pending_events", |report| {
        let saved_pending = saved
            .pending
            .as_ref()
            .map_err(|reason| invalid(format!("saved pending_events unreadable: {reason}")))?;
        known(&saved.pending_extra, "pending_events")?;
        let pending = state.pending().map_err(invalid)?;
        let saved_pending = saved_pending
            .as_ref()
            .ok_or_else(|| invalid("pending_events block absent"))?;
        eq(
            report,
            "pending_events.count",
            pending.len(),
            saved_pending.len(),
        );
        for (n, (actual, expected)) in pending.iter().zip(saved_pending).enumerate() {
            let label = format!("pending_events[{n}]");
            known(&expected.extra_keys, &label)?;
            eq(
                report,
                &format!("{label}.id"),
                Some(name(&actual.definition)),
                expected.identity.clone(),
            );
            eq(
                report,
                &format!("{label}.pending_id"),
                Some(actual.instance),
                expected.instance,
            );
            eq(
                report,
                &format!("{label}.timeout"),
                Some(actual.due_hour),
                expected.due.map(|date| date.engine_hour()).transpose()?,
            );
            scopes(&actual.scopes, expected.scope.as_ref(), links, &label, report)?;
        }
        report.limitation("pending event originators and occurrence history are not serialized; retained scope operands and membership are compared", "pending_events.originator");
        Ok(())
    });
    domain(report, "EventFeedHistory fired_event_names", |report| {
        let saved_fired = saved
            .fired
            .as_ref()
            .map_err(|reason| invalid(format!("saved fired_event_names unreadable: {reason}")))?;
        known(&saved.fired_extra, "fired_event_names")?;
        let mut fired = state
            .fired()
            .map_err(invalid)?
            .iter()
            .map(name)
            .collect::<Vec<_>>();
        let mut saved_fired = saved_fired
            .clone()
            .ok_or_else(|| invalid("fired_event_names block absent"))?;
        fired.sort();
        saved_fired.sort();
        eq(report, "fired_event_names.members", fired, saved_fired);
        Ok(())
    });
    eq(
        report,
        "delayed_events.country_count",
        owners.len(),
        saved.delayed.len(),
    );
    let group = "EventFeedHistory delayed_events";
    let mut refused = BTreeMap::<String, Vec<String>>::new();
    for &(tag, owner) in owners {
        let name = String::from_utf8_lossy(tag).into_owned();
        let actual = match owner
            .ok_or("owner instance witness absent")
            .and_then(|owner| state.delayed(owner))
        {
            Ok(actual) => actual,
            Err(reason) => {
                refused.entry(reason.to_owned()).or_default().push(name);
                continue;
            }
        };
        if let Err(error) = compare_delayed(
            actual,
            saved
                .delayed
                .get(tag)
                .map(|rows| rows.as_deref().map_err(String::as_str)),
            &name,
            links,
            report,
        ) {
            report.incomplete(group, format!("{name}: {error}"));
        }
    }
    uncertified(report, group, owners.len(), refused);
}

fn compare_delayed(
    actual: &[DelayedEvent],
    expected: Option<Result<&[saved::Delayed], &str>>,
    tag: &str,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let expected = expected
        .ok_or_else(|| invalid("delayed-event saved country absent"))?
        .map_err(|reason| invalid(format!("saved delayed_event unreadable: {reason}")))?;
    let label = format!("{tag}.delayed_event");
    eq(
        report,
        &format!("{label}.count"),
        actual.len(),
        expected.len(),
    );
    for (n, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        let label = format!("{label}[{n}]");
        known(&expected.extra_keys, &label)?;
        let definition = if actual.definition.token.is_empty() {
            let id = actual.definition.native_event;
            saved::Definition::Reference((u64::from(id.id) << 32) | u64::from(id.kind))
        } else {
            saved::Definition::Name(text(&actual.definition.token).to_vec())
        };
        eq(
            report,
            &format!("{label}.event"),
            Some(definition),
            expected.definition.clone(),
        );
        eq(
            report,
            &format!("{label}.duration"),
            (
                Some((actual.remaining % 720) % 24),
                Some((actual.remaining % 720) / 24),
                Some(actual.remaining / 720),
            ),
            (expected.hours, expected.days, expected.months),
        );
        eq(
            report,
            &format!("{label}.originator"),
            country(actual.originator.reference, links)?,
            expected.originator.clone(),
        );
        scopes(&actual.scopes, expected.scope.as_ref(), links, &label, report)?;
    }
    Ok(())
}
