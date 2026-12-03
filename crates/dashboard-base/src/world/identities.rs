use std::sync::atomic::AtomicBool;

use crate::Source;
use crate::products::LoadContext;
use dataset::Identities;

pub fn identities(source: &Source, load: &LoadContext, branch: u64) -> Identities {
    match source.in_scope(|| crate::world::styles::recorded(source, branch, load, &AtomicBool::new(false))) {
        Ok(built) => recording_identities::identities(&built),
        Err(error) => Identities::unavailable(format!("Country identities are not known: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use widget_core::TextValue;

    use crate::test_fixtures::{IDENTITY_HOURS, IDENTITY_TAGS, bakeable_identities_recording};

    #[test]
    fn a_recording_written_in_both_formats_gives_every_country_the_same_identity_at_every_hour_of_every_run() {
        let root = std::env::temp_dir().join(format!("bp-identities-both-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (old, new) = (root.join("old.battleplan"), root.join("new.battleplan"));
        bakeable_identities_recording(&old, b"campaign-identities", false);
        bakeable_identities_recording(&new, b"campaign-identities", true);
        let key = crate::SourceKey { source_id: "identities".into(), revision: old.display().to_string() };
        let source = Arc::new(crate::Source::open_choosing(key, old.clone(), &Default::default(), &AtomicBool::new(false)).unwrap());
        let load = crate::opened::recorded(&root.join("content"));
        let mut branches: Vec<u64> = source.metadata().unwrap().branches.iter().map(|branch| branch.id.parse().unwrap()).collect();
        branches.sort_unstable();
        let recorded = replay::campaign::recorded::Recorded::open_path(&new).unwrap();
        let reader = recorded.reader();
        let withheld = recording_facts::unverified(&recorded.identity, recorded.sessions.iter().map(|session| &session.identity));
        let mut lines: Vec<u64> = reader.branches().branches.iter().map(|branch| branch.id).collect();
        lines.sort_unstable();
        assert_eq!(lines.len(), 2, "the campaign holds a run and a reload");
        assert_eq!(branches.len(), lines.len(), "both formats hold the same branches");
        let (mut compared, mut scripted, mut changed) = (0, 0, std::collections::BTreeSet::new());
        for (&branch, &tip) in branches.iter().zip(&lines) {
            let today = super::identities(&source, &load, branch);
            let mut joined = recording::Choices::default();
            if let [parent, child] = &reader.branches().runs[..] {
                joined.parents.insert(child.id, Some(recording::Candidate { run: parent.id, hour: child.first, evidence: recording::Evidence::Chosen }));
            }
            let line = reader.line(tip, &joined).unwrap();
            let old: Vec<(u32, i32, i32)> = crate::queries::query(&source, branch).unwrap().timeline.stretches.iter().map(|stretch| (stretch.run, stretch.first, stretch.last)).collect();
            assert_eq!(line.stretches.iter().map(|stretch| (stretch.run.0, stretch.first, stretch.last)).collect::<Vec<_>>(), old, "both formats read the same history for branch {branch}");
            let facts = recording_identities::on_reader(reader, &line, Some(&recorded.identity), withheld.as_deref());
            assert!(!facts.identities.made(), "opening builds no identity until one is asked");
            for tag in IDENTITY_TAGS {
                let mut before = None;
                for hour in 0..IDENTITY_HOURS {
                    let (was, now) = (today.at(tag, hour), facts.identities.at(tag, hour));
                    if before.as_ref().is_some_and(|before| *before != was) {
                        changed.insert(tag);
                    }
                    before = Some(was.clone());
                    compared += 1;
                    if tag == "ZZE" && hour >= 10 {
                        scripted += 1;
                        assert!(matches!(&was.name, TextValue::Known(text) if text.as_str().ends_with(" Eland")), "today evaluates the scripted name at {hour}: {:?}", was.name);
                        assert!(matches!(&now.name, TextValue::NotRecorded(reason) if reason.as_str().contains("ZZE") && reason.as_str().contains(recording_identities::NO_SCRIPTED_NAMES)), "a scripted name is refused by name at {hour}: {:?}", now.name);
                        assert_eq!((&now.paint, &now.art), (&was.paint, &was.art), "{tag} at {hour}: the colour and flag do not depend on the name");
                        continue;
                    }
                    assert_eq!(now, was, "branch {branch}, {tag} at hour {hour}");
                }
            }
            assert!(facts.identities.made());
            let mut slots: std::collections::BTreeMap<&str, std::collections::BTreeSet<u32>> = Default::default();
            let mut tags: std::collections::BTreeMap<u32, std::collections::BTreeSet<&str>> = Default::default();
            for tenure in facts.tenures.list() {
                slots.entry(&tenure.tag).or_default().insert(tenure.slot);
                tags.entry(tenure.slot).or_default().insert(&tenure.tag);
            }
            assert!(slots.values().any(|held| held.len() > 1) && tags.values().any(|held| held.len() > 1), "branch {branch} holds a tag that changes slot and a slot two tags held: {slots:?}");
        }
        let shown = |hour: i32, tag: &str| super::identities(&source, &load, branches[0]).at(tag, hour).name;
        assert!(matches!(shown(45, "ZZB"), TextValue::Known(text) if text.as_str() == "Rexmark"), "the renamed country is named by its cosmetic tag");
        assert!(matches!(shown(30, "ZZA"), TextValue::Known(text) if text.as_str() == "Calm Zedland"), "the ideology names the moved country");
        assert!(matches!(shown(60, "ZZD"), TextValue::Known(text) if text.as_str() == "Dorland"), "the released country is named");
        assert!(["ZZA", "ZZB", "ZZC", "ZZD", "ZZE"].iter().all(|tag| changed.contains(tag)), "every country's identity changes in the campaign: {changed:?}");
        assert!(scripted > 0);
        eprintln!("compared {compared} (country, hour) pairs, {scripted} of them scripted names");
        drop(source);
        let _ = std::fs::remove_dir_all(&root);
    }
}
