use std::collections::BTreeSet;

use crate::check::Explore;
use crate::machine::{Ignored, Machine, Outcome};
use crate::notice::{About, Dismissal, Notice, NoticeEvent, Notices};

fn about(pick: u32) -> About {
    let name = ["settings", "playback", "export", "bake"][pick as usize % 4].to_owned();
    match pick / 4 % 4 {
        0 => About::Document(name),
        1 => About::Refusal(name),
        2 => About::NotBuilt(name),
        _ => About::Fact(name),
    }
}

fn dismissal(pick: u32) -> Dismissal {
    [Dismissal::ByUser, Dismissal::BySender, Dismissal::ByUserOrNext][pick as usize / 16 % 3]
}

#[test]
fn notices_keep_one_per_subject_are_dismissed_only_as_they_say_and_never_stick() {
    Explore::<Notices> {
        seed: 0x7071_ce00,
        cases: 512,
        start: Notices::default,
        decode: |_, choice, pick| match choice % 5 {
            0 => NoticeEvent::Dismiss(about(pick)),
            1 => NoticeEvent::Post { about: about(pick), text: format!("text {}", pick % 2), dismissal: dismissal(pick) },
            2 => NoticeEvent::End(about(pick)),
            3 => NoticeEvent::Raise(Notice { about: about(pick), text: format!("text {}", pick % 2), dismissal: dismissal(pick) }),
            _ => NoticeEvent::Applied(["settings", "playback", "export", "bake"][pick as usize % 4].to_owned()),
        },
        users: |notices| notices.shown().iter().map(|notice| NoticeEvent::Dismiss(notice.about.clone())).collect(),
        holds: |notices| {
            assert_eq!(notices.kind() == "clear", notices.shown().is_empty());
            let subjects: BTreeSet<_> = notices.shown().iter().map(|notice| &notice.about).collect();
            assert_eq!(subjects.len(), notices.shown().len(), "two notices about one thing: {notices:?}");
        },
    }
    .run();
}

#[test]
fn a_newer_notice_replaces_an_older_one_about_the_same_thing_and_a_senders_fact_is_ended_only_by_its_sender() {
    let mut notices = Notices::default();
    let bake = About::Fact("bake".into());
    let post = |text: &str| NoticeEvent::Post { about: bake.clone(), text: text.into(), dismissal: Dismissal::BySender };
    notices.step(post("Preparing the widgets: 10%"));
    notices.step(NoticeEvent::Post { about: About::NotBuilt("export".into()), text: "Video export isn’t built yet.".into(), dismissal: Dismissal::ByUser });
    notices.step(post("Preparing the widgets: 40%"));
    let shown: Vec<_> = notices.shown().iter().map(|notice| notice.text.as_str()).collect();
    assert_eq!(shown, ["Video export isn’t built yet.", "Preparing the widgets: 40%"], "the newer fact replaced the older one and moved to the end");
    assert_eq!(notices.step(post("Preparing the widgets: 40%")), Outcome::Ignored(Ignored::Unchanged));
    assert_eq!(notices.step(NoticeEvent::Dismiss(bake.clone())), Outcome::Ignored(Ignored::NotNow), "the user cannot dismiss a fact its sender keeps");
    assert_eq!(notices.step(NoticeEvent::Post { about: About::Refusal("playback".into()), text: "x".into(), dismissal: Dismissal::ByUser }), Outcome::Ignored(Ignored::NotNow), "only the app raises refusals and start-up notices");
    assert!(notices.step(NoticeEvent::End(bake)).applied());
    assert!(notices.step(NoticeEvent::Dismiss(About::NotBuilt("export".into()))).applied());
    assert_eq!(notices.kind(), "clear");
}
