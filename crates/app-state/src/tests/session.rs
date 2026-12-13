use std::path::PathBuf;

use playback_clock::Extent;

use crate::check::{token, Explore};
use crate::machine::{Ignored, Machine, Outcome};
use crate::session::{Branch, Evidence, Join, JoinChoice, Joins, Campaign, CampaignEffect, CampaignEvent, CampaignNotes, Campaigns, NoteEdit, Recording, RecordingId, Role, Slot, NO_HOURS, STILL_OPENING};

fn path(n: u32) -> PathBuf {
    PathBuf::from(format!("campaign-{}.battleplan", n % 3))
}

pub fn recording(at: &PathBuf, branches: u32) -> Recording {
    Recording {
        id: RecordingId(format!("id-{}", at.display())),
        origin: format!("capture-{}", at.display()).into_boxed_str(),
        revision: format!("revision-{}", at.display()),
        path: at.clone(),
        name: format!("Campaign {}", at.display()),
        branches: (0..u64::from(branches))
            .map(|id| Branch {
                id,
                player_slot: None,
                extent: Extent { first: id as i32 * 100, last: id as i32 * 100 + 50 },
                gaps: Vec::new(),
                fork: None,
                main: id + 1 == u64::from(branches),
                joins: vec![Join {
                    segment: format!("s{id}"),
                    at: id as i32 * 100 + 20,
                    evidence: Evidence::Unconfirmed,
                    parent: "p0".into(),
                    choices: vec![JoinChoice { segment: "p0".into(), extent: Extent { first: 0, last: 19 } }, JoinChoice { segment: "p1".into(), extent: Extent { first: 0, last: 10 } }],
                }],
            })
            .collect(),
        notices: Vec::new(),
        map_levels: Default::default(),
    }
}

fn opened(slot: &mut Slot, at: &PathBuf) {
    let Campaign::Opening { token, .. } = slot.state().clone() else { panic!("not opening") };
    assert!(slot.step(CampaignEvent::Opened { token, recording: recording(at, 2) }).applied());
}

#[test]
fn a_campaign_slot_keeps_its_invariants_and_never_sticks() {
    Explore::<Slot> {
        seed: 0x5e55_1011,
        cases: 4096,
        start: Slot::default,
        decode: |slot, choice, pick| {
            let opening = match slot.state() {
                Campaign::Opening { path, .. } => path.clone(),
                _ => path(pick),
            };
            match choice % 14 {
                13 => {
                    let (from_revision, rec) = match slot.state() {
                        Campaign::Open { recording, .. } => {
                            let mut next = recording.clone();
                            next.revision = format!("{}-refreshed-{}", recording.revision, pick % 3);
                            let from = if pick % 4 != 0 { recording.revision.clone() } else { "another revision".into() };
                            (from, next)
                        }
                        _ => ("another revision".into(), recording(&opening, pick % 3)),
                    };
                    CampaignEvent::AnalyticsUpdated { from_revision, recording: rec }
                }
                12 => CampaignEvent::Superseded {
                    revision: match slot.state() {
                        Campaign::Open { recording, .. } if pick % 4 != 0 => recording.revision.clone(),
                        _ => "another revision".into(),
                    },
                    hour: [None, Some(20), Some(500)][pick as usize / 4 % 3],
                },
                10 => CampaignEvent::Repointed {
                    token: token(&slot.awaiting(), pick),
                    to: match slot.state() {
                        Campaign::Open { moving: Some(moving), .. } => moving.to[pick as usize % moving.to.len()].clone(),
                        _ => path(pick),
                    },
                },
                11 => CampaignEvent::NotRepointed { token: token(&slot.awaiting(), pick), why: "The file there is another revision.".into() },
                8 => CampaignEvent::ChooseJoin { segment: format!("s{}", pick % 3), parent: [None, Some("p1".to_owned()), Some("p9".to_owned())][pick as usize / 3 % 3].clone() },
                9 => CampaignEvent::Rejoin(if pick % 2 == 0 { Joins::new() } else { Joins::from([("s1".to_owned(), "p1".to_owned())]) }),
                0 => CampaignEvent::Open(path(pick)),
                1 => CampaignEvent::Retry,
                2 => CampaignEvent::Close,
                3 => CampaignEvent::ChooseBranch(u64::from(pick % 4)),
                4 => CampaignEvent::Moved((0..pick % 3).map(|at| path(pick / 7 + at)).collect()),
                5 | 6 => CampaignEvent::Opened { token: token(&slot.awaiting(), pick), recording: recording(&opening, pick % 3) },
                _ => CampaignEvent::NotOpened { token: token(&slot.awaiting(), pick), why: "The file is not a recording.".into(), gone: false },
            }
        },
        users: |_| vec![CampaignEvent::Close, CampaignEvent::Retry, CampaignEvent::Open(path(0))],
        holds: |slot| {
            if let Campaign::Open { recording, branch, .. } = slot.state() {
                assert!(recording.branch(*branch).is_some(), "an open campaign shows a branch it holds");
            }
            assert_eq!(slot.awaiting().is_empty(), !matches!(slot.state(), Campaign::Opening { .. } | Campaign::Open { moving: Some(_), .. } | Campaign::Open { following: Some(_), .. }));
            if let Campaign::Open { moving: Some(_), following: Some(_), .. } = slot.state() {
                panic!("a slot never checks a move and follows a rewrite at once: {slot:?}");
            }
            if let Some(path) = slot.path() {
                assert_eq!(slot.holds(path), !matches!(slot.state(), Campaign::Open { lost: true, .. }), "a slot whose file holds another revision no longer claims its path");
            }
        },
    }
    .run();
}

#[test]
fn switching_recordings_while_one_opens_drops_the_first_reply() {
    let mut slot = Slot::default();
    let first = slot.step(CampaignEvent::Open(path(0))).effects();
    let [CampaignEffect::Open { token: old, .. }] = first[..] else { panic!("{first:?}") };
    slot.step(CampaignEvent::Open(path(1)));
    let late = slot.step(CampaignEvent::Opened { token: old, recording: recording(&path(0), 1) });
    assert_eq!(late, Outcome::Ignored(Ignored::Stale));
    assert!(matches!(slot.state(), Campaign::Opening { path: p, .. } if *p == path(1)));
}

#[test]
fn a_recording_without_hours_fails_by_name_and_opens_on_the_default_branch_otherwise() {
    let mut slot = Slot::default();
    slot.step(CampaignEvent::Open(path(0)));
    let Campaign::Opening { token, .. } = slot.state().clone() else { panic!() };
    slot.step(CampaignEvent::Opened { token, recording: recording(&path(0), 0) });
    assert!(matches!(slot.state(), Campaign::Failed { why, .. } if why == NO_HOURS));
    slot.step(CampaignEvent::Retry);
    opened(&mut slot, &path(0));
    assert!(matches!(slot.state(), Campaign::Open { branch: 1, .. }));
}

#[test]
fn the_default_branch_is_the_main_history_and_else_the_lowest_id_never_the_latest_or_the_longest() {
    let at = path(0);
    let mut held = recording(&at, 3);
    let spans = [(0, 40, false), (10, 900, false), (500, 950, false)];
    for (branch, (first, last, main)) in held.branches.iter_mut().zip(spans) {
        (branch.extent, branch.main) = (Extent { first, last }, main);
    }
    held.branches.reverse();
    assert_eq!(crate::session::default_branch(&held.branches).map(|branch| branch.id), Some(0), "without a main history the lowest id wins, wherever it is listed");
    held.branches[0].main = true;
    let main = held.branches[0].id;
    assert_eq!(main, 2);
    let mut slot = Slot::default();
    slot.step(CampaignEvent::Open(at));
    let Campaign::Opening { token, .. } = slot.state().clone() else { panic!() };
    slot.step(CampaignEvent::Opened { token, recording: held });
    assert!(matches!(slot.state(), Campaign::Open { branch, .. } if *branch == main), "{:?}", slot.state());
}

#[test]
fn a_moved_recording_is_repointed_only_to_a_checked_candidate_and_a_lost_one_stops_holding_its_path() {
    let mut slot = Slot::default();
    slot.step(CampaignEvent::Open(path(0)));
    opened(&mut slot, &path(0));
    let moved = slot.step(CampaignEvent::Moved(vec![path(0), path(1)])).effects();
    let [CampaignEffect::Check { token, .. }] = moved[..] else { panic!("{moved:?}") };
    assert_eq!(slot.path(), Some(&path(0)), "the slot keeps its file while the candidates are checked");
    assert_eq!(slot.step(CampaignEvent::Repointed { token, to: PathBuf::from("elsewhere.battleplan") }), Outcome::Ignored(Ignored::Stale), "only a checked candidate is followed");
    let repointed = slot.step(CampaignEvent::Repointed { token, to: path(1) }).effects();
    assert!(matches!(&repointed[..], [CampaignEffect::Repoint { path: p, .. }] if *p == path(1)));
    assert_eq!(slot.path(), Some(&path(1)));
    let [CampaignEffect::Check { token, .. }] = slot.step(CampaignEvent::Moved(vec![path(1), path(2)])).effects()[..] else { panic!() };
    assert_eq!(slot.step(CampaignEvent::Repointed { token, to: path(1) }), Outcome::none(), "its own file still holds its revision");
    let [CampaignEffect::Check { token, .. }] = slot.step(CampaignEvent::Moved(vec![path(1), path(2)])).effects()[..] else { panic!() };
    assert!(slot.step(CampaignEvent::NotRepointed { token, why: "another revision".into() }).applied());
    assert_eq!((slot.path(), slot.kind()), (Some(&path(1)), "open"), "the reader keeps what it read");
    assert!(!slot.holds(&path(1)), "but the file at its path is another recording now");
    let reopened = slot.step(CampaignEvent::Rejoin(Joins::from([("s1".to_owned(), "p1".to_owned())]))).effects();
    assert!(matches!(&reopened[..], [CampaignEffect::Release { .. }, CampaignEffect::Open { revision: Some(revision), .. }] if revision == "revision-campaign-0.battleplan"), "a reopen names the revision it must find: {reopened:?}");
}


#[test]
fn loading_shows_the_first_campaign_reuses_free_slots_and_refuses_an_unready_assignment() {
    let mut campaigns = Campaigns::default();
    let (first, _) = campaigns.load(path(0));
    let (second, _) = campaigns.load(path(1));
    assert_eq!((first, second, campaigns.shown_role()), (Role(0), Role(1), Some(Role(0))));
    assert_eq!(campaigns.assignable(second).unwrap_err().0, STILL_OPENING);
    assert_eq!(campaigns.load(path(1)).0, second);
    assert_eq!(campaigns.shown_role(), Some(second));
    campaigns.step(second, CampaignEvent::Close);
    assert_eq!(campaigns.shown_role(), Some(first));
    let (again, _) = campaigns.load(path(2));
    assert_eq!(again, Role(1));
    let Some(Campaign::Opening { token, .. }) = campaigns.slot(again).map(|slot| slot.state().clone()) else { panic!() };
    assert_eq!(campaigns.step(again, CampaignEvent::Opened { token: crate::Token::raw(1), recording: recording(&path(2), 1) }), Outcome::Ignored(Ignored::Stale));
    assert!(campaigns.step(again, CampaignEvent::Opened { token, recording: recording(&path(2), 1) }).applied());
    assert!(campaigns.assignable(again).is_ok());
}

#[test]
fn campaign_notes_keep_names_flags_and_faction_styles_and_forget_empty_entries() {
    let id = RecordingId("a".into());
    let notes = CampaignNotes::default().edited(NoteEdit::Rename(id.clone(), "  Iron Road ".into()));
    let recording = Recording { id: id.clone(), ..recording(&path(0), 1) };
    assert_eq!(notes.name(&recording), "Iron Road");
    let notes = notes.edited(NoteEdit::Flag(id.clone(), Some("GER".into())));
    let notes = notes.edited(NoteEdit::Rename(id.clone(), " ".into())).edited(NoteEdit::Flag(id, None));
    assert_eq!(notes, CampaignNotes::default());
    assert_eq!(notes.name(&recording), recording.name);
    let id = recording.id;
    let edited = notes.edited(NoteEdit::CountryColour(id.clone(), "ZZZ#2".into(), Some([30, 90, 160])));
    assert_eq!(edited.country_colours(&id).unwrap()["ZZZ#2"], [30, 90, 160]);
    assert_eq!(edited.country_colours(&RecordingId("other mod".into())), None);
    super::document::unknown_version_is_refused_by_name(edited.clone());
    assert_eq!(edited.edited(NoteEdit::CountryColour(id, "ZZZ#2".into(), None)), notes);
}

#[test]
fn f10_opening_and_failing_are_one_state_so_a_spinner_and_an_error_never_show_together() {
    let mut slot = Slot::default();
    slot.step(CampaignEvent::Open(path(0)));
    let Campaign::Opening { token, .. } = slot.state().clone() else { panic!() };
    slot.step(CampaignEvent::NotOpened { token, why: "gone".into(), gone: true });
    assert!(matches!(slot.state(), Campaign::Failed { .. }) && slot.awaiting().is_empty());
    slot.step(CampaignEvent::Retry);
    assert!(matches!(slot.state(), Campaign::Opening { .. }), "retrying replaces the error; the old failure cannot linger beside the spinner");
    assert_eq!(slot.step(CampaignEvent::NotOpened { token, why: "late".into(), gone: false }), Outcome::Ignored(Ignored::Stale));
}

#[test]
fn colour_sets_and_shared_colours_are_kept_and_checked() {
    use crate::session::{ColourSet, Rgb, SetEntry, NAME_A_SET};
    let id = RecordingId("a".into());
    let set = ColourSet { id: "cold-war".into(), name: "Cold war".into(), entries: vec![SetEntry { faction: "allies".into(), colour: Rgb(0, 0, 200), name: None }] };
    let notes = CampaignNotes::default()
        .edited(NoteEdit::Shared("allies".into(), Some(Rgb(9, 9, 9))))
        .edited(NoteEdit::ColourSet(set.clone()));
    assert_eq!(notes.colour(&id, "allies"), Some(Rgb(9, 9, 9)), "a shared colour applies where the campaign sets none");
    let notes = notes.edited(NoteEdit::Faction(id.clone(), "allies".into(), crate::session::Faction { colour: Some(Rgb(1, 1, 1)), name: None }));
    assert_eq!(notes.colour(&id, "allies"), Some(Rgb(1, 1, 1)), "the campaign's own colour wins");
    let unnamed = notes.edited(NoteEdit::ColourSet(ColourSet { name: " ".into(), ..set }));
    assert_eq!(crate::document::Document::check(&unnamed), Err(crate::Refusal::new(NAME_A_SET)));
    let cleared = notes.edited(NoteEdit::DropColourSet("cold-war".into()));
    assert!(cleared.sets.is_empty());
    super::document::unknown_version_is_refused_by_name(notes);
}

#[test]
fn a_history_join_choice_reopens_the_recording_with_it_and_keeps_the_branch() {
    let mut slot = Slot::default();
    slot.step(CampaignEvent::Open(path(0)));
    opened(&mut slot, &path(0));
    slot.step(CampaignEvent::ChooseBranch(0));
    assert_eq!(slot.step(CampaignEvent::ChooseJoin { segment: "s0".into(), parent: Some("p9".into()) }), Outcome::refuse(crate::session::NO_JOIN));
    let effects = slot.step(CampaignEvent::ChooseJoin { segment: "s0".into(), parent: Some("p1".into()) }).effects();
    assert!(matches!(&effects[..], [CampaignEffect::Release { .. }, CampaignEffect::Open { joins, .. }] if joins.get("s0").map(String::as_str) == Some("p1")), "{effects:?}");
    opened(&mut slot, &path(0));
    assert!(matches!(slot.state(), Campaign::Open { branch: 0, joins, .. } if joins.len() == 1), "the reopened recording keeps the history the user was on");
    let back = slot.step(CampaignEvent::ChooseJoin { segment: "s0".into(), parent: None }).effects();
    assert!(matches!(&back[..], [_, CampaignEffect::Open { joins, .. }] if joins.is_empty()), "as the recording decides");
}
