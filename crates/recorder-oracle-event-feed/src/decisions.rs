use content_reader_save::{SaveDocument, governance as saved};
use super::script_events::{Owner, uncertified};
use recorder_oracle_support::{
    report::Report,
    support::{country_items, eq, invalid},
};
use replay_data::event_feed_rows::ScriptEventState;
use replay_data::event_feed_rows::decisions::CONTAINERS;
use replay_data::event_feed_rows::decisions::DecisionState;
use replay_data::event_feed_rows::decisions::IGNORED;
use replay_data::rows::CountryRow;
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, io};
fn compare_owner(
    actual: &DecisionState,
    expected: Option<&saved::Decisions>,
    tag: &[u8],
    mut target_country: impl FnMut(u32) -> io::Result<Vec<u8>>,
    report: &mut Report,
) -> io::Result<()> {
    let label = format!(
        "{}.event_feed_decision_status",
        String::from_utf8_lossy(tag)
    );
    eq(
        report,
        &format!("{label}.decisions_taken"),
        actual
            .members(0)
            .map_err(invalid)?
            .iter()
            .map(|row| super::script_events::text(&row.token).to_vec())
            .collect::<Vec<_>>(),
        expected
            .map(|value| value.taken.clone())
            .unwrap_or_default(),
    );
    for container in 1..CONTAINERS as u8 {
        let rows = actual.members(container).map_err(invalid)?;
        let saved = expected
            .map(|value| value.containers[container as usize - 1].as_slice())
            .unwrap_or_default();
        eq(
            report,
            &format!("{label}.{container}.count"),
            rows.len(),
            saved.len(),
        );
        for (ordinal, (row, saved)) in rows.iter().zip(saved).enumerate() {
            let label = format!("{label}.{container}.{ordinal}");
            eq(
                report,
                &format!("{label}.token"),
                super::script_events::text(&row.token),
                saved.token.as_slice(),
            );
            eq(report, &format!("{label}.days"), row.days, saved.days);
            if let Some(lifecycle) = saved.lifecycle {
                eq(
                    report,
                    &format!("{label}.lifecycle"),
                    row.lifecycle,
                    lifecycle,
                );
            }
            if let Some(target) = &saved.target {
                let native = if row.country_target.unwrap_or(0) as i32 > 0 {
                    saved::Target::Country(target_country(row.country_target.unwrap())?)
                } else {
                    saved::Target::Numeric(row.numeric_target.unwrap_or(0) as u32)
                };
                eq(report, &format!("{label}.target"), &native, target);
                eq(
                    report,
                    &format!("{label}.ignore"),
                    row.flags & IGNORED != 0,
                    saved
                        .ignore
                        .ok_or_else(|| invalid("saved targeted ignore absent"))?,
                );
            }
        }
    }
    eq(
        report,
        &format!("{label}.random_items"),
        actual
            .random_counts
            .iter()
            .map(|row| {
                (
                    super::script_events::text(&row.token).to_vec(),
                    row.count,
                    row.target,
                )
            })
            .collect::<Vec<_>>(),
        expected
            .map(|value| {
                value
                    .random_items
                    .iter()
                    .map(|row| (row.token.clone(), row.count, row.target))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
    );
    report.compared("EventFeedHistory decision registry", 1);
    Ok(())
}
pub(super) fn compare(
    frame: &DecodedFrame,
    document: &SaveDocument,
    owners: &[Owner<'_>],
    links: &BTreeMap<u32, &CountryRow>,
    state: &ScriptEventState,
    report: &mut Report,
) -> io::Result<()> {
    let countries = country_items(document, frame)?;
    let saved = countries
        .into_iter()
        .map(|item| {
            let tag = item
                .key
                .as_deref()
                .ok_or_else(|| invalid("decision country lacks tag"))?;
            let status = item
                .value
                .items()
                .ok_or_else(|| invalid("decision country body absent"))
                .and_then(|body| {
                    body.iter()
                        .find(|item| item.keyword_is("decision_status"))
                        .map(|item| {
                            item.value
                                .items()
                                .ok_or_else(|| invalid("decision status body absent"))
                                .and_then(saved::parse_decisions)
                        })
                        .transpose()
                });
            Ok((tag, status))
        })
        .collect::<io::Result<BTreeMap<_, _>>>()?;
    compare_owners(
        owners,
        &saved,
        state,
        |reference| {
            links
                .get(&reference)
                .map(|country| country.tag.clone())
                .ok_or_else(|| invalid("decision target country link absent"))
        },
        report,
    );
    Ok(())
}

pub(super) fn compare_owners(
    owners: &[Owner<'_>],
    saved: &BTreeMap<&[u8], io::Result<Option<saved::Decisions>>>,
    state: &ScriptEventState,
    mut target_country: impl FnMut(u32) -> io::Result<Vec<u8>>,
    report: &mut Report,
) {
    let group = "EventFeedHistory decisions";
    let mut refused = BTreeMap::<String, Vec<String>>::new();
    for &(tag, owner) in owners {
        let name = String::from_utf8_lossy(tag).into_owned();
        let actual = match owner
            .ok_or("owner instance witness absent")
            .and_then(|owner| state.decisions(owner))
        {
            Ok(actual) => actual,
            Err(reason) => {
                refused.entry(reason.to_owned()).or_default().push(name);
                continue;
            }
        };
        let compared = saved
            .get(tag)
            .ok_or_else(|| invalid("saved decision owner absent"))
            .and_then(|expected| {
                let expected = expected.as_ref().map_err(|error| {
                    invalid(format!("saved decision_status unreadable: {error}"))
                })?;
                compare_owner(
                    actual,
                    expected.as_ref(),
                    tag,
                    &mut target_country,
                    report,
                )
            });
        if let Err(error) = compared {
            report.incomplete(group, format!("{name}: {error}"));
        }
    }
    uncertified(report, group, owners.len(), refused);
}
