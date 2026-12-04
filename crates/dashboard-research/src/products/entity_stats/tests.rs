use super::*;
use dashboard_base::{
    products::at_hour::entry,
    test_fixtures::{CAMPAIGN, records, source},
};
use replay::campaign::Replay;
use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;

fn recording() -> Source {
    let frames = (20..=30).map(|hour| source(1, hour, None)).collect();
    let replay = Replay::from_records(recorder_derive::writers(), CAMPAIGN.into(), &[records(1, frames)]).unwrap().into_timelines(&Default::default()).unwrap();
    Source::from_replay(dashboard_base::SourceKey { source_id: "entity-stats".into(), revision: "1".into() }, "synthetic.battleplan".into(), Arc::new(replay), &AtomicBool::new(false)).unwrap()
}

#[test]
fn stats_without_the_recorded_content_are_withheld_by_name() {
    let source = Arc::new(recording());
    let load = LoadContext { content: None };
    let request = json!({ "branchId": "1", "kind": "equipment", "token": "infantry_equipment_1" });
    let mut at = request.clone();
    at["hour"] = 25.into();
    let text = (entry::<EntityStatsAt>().load)(&source, "lease", at, &load, &AtomicBool::new(false)).unwrap();
    let reply: Value = serde_json::from_str::<Value>(&text).unwrap()["data"].take();
    assert_eq!(reply["stats"], json!([]));
    assert_eq!(reply["kind"], "equipment");
    assert!(reply["unavailable"].as_str().unwrap().contains("recorded content"), "{reply}");
    let panel = (crate::registrations::ENTITY_STATS_ENTITYSTATSAT.panel.unwrap().open)(&source, &load, &request).unwrap();
    let reader = panel.exact().unwrap();
    for step in dashboard_base::test_fixtures::played(source.replay_ref(), reader, 20, 30) {
        assert_eq!(step.value.as_ref().as_ref().unwrap(), &reply);
        if step.hour > 20 { assert_eq!(step.product_calls, 0); }
    }
    assert_eq!((reader.advance)(24, true, &false.into(), None).value.as_ref().as_ref().unwrap(), &reply);
}

#[test]
fn a_request_without_a_token_is_refused() {
    let params = EntityStatsParams { branch_id: "1".into(), kind: EntityKind::Tactic, token: String::new() };
    assert_eq!(EntityStatsAt::validate(&params), Err("Entity stats need a content token"));
    assert!(EntityStatsAt::tables(&params).is_empty(), "a stats sheet is recorded content alone, so playback never reads or recomputes it");
}
