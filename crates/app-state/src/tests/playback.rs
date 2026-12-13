use playback_clock::Extent;

use crate::check::Explore;
use crate::machine::{Ignored, Machine, Outcome};
use crate::playback::{Playback, PlaybackEvent, Speed, Step, DWELL_SECONDS, OUTSIDE_BRANCH};

const EXTENT: Extent = Extent { first: 100, last: 160 };

fn opened() -> Playback {
    let mut playback = Playback::default();
    assert!(playback.step(PlaybackEvent::Open { branch: 7, extent: EXTENT, at: 120 }).applied());
    playback
}

#[test]
fn playback_keeps_its_sample_inside_the_branch_and_never_sticks() {
    Explore::<Playback> {
        seed: 0x91a7_bac0,
        cases: 512,
        start: Playback::default,
        decode: |_, choice, pick| {
            let hour = 90 + (pick % 80) as i32;
            match choice % 15 {
                0 => PlaybackEvent::Open { branch: u64::from(pick % 3), extent: EXTENT, at: hour },
                1 => PlaybackEvent::Close,
                2 => PlaybackEvent::Play,
                3 => PlaybackEvent::Pause,
                4 => PlaybackEvent::Toggle,
                5 => PlaybackEvent::Seek(hour),
                6 => PlaybackEvent::Step([Step::HourBack, Step::HourOn, Step::DayBack, Step::DayOn][pick as usize % 4]),
                7 => PlaybackEvent::Speed(Speed::at(pick as usize % 8).unwrap()),
                8 => PlaybackEvent::ScrubBegin(f64::from(hour) + 0.5),
                9 => PlaybackEvent::ScrubMove(f64::from(pick % 200) * 0.5),
                10 => PlaybackEvent::ScrubEnd,
                13 => PlaybackEvent::Follow { branch: u64::from(pick % 3), extent: EXTENT },
                14 => PlaybackEvent::Extend { branch: u64::from(pick % 3), extent: EXTENT },
                _ => PlaybackEvent::Tick([0.016, 0.1, 0.05, -1.0, f64::NAN, 2.0][pick as usize % 6]),
            }
        },
        users: |_| vec![PlaybackEvent::ScrubEnd, PlaybackEvent::Pause],
        holds: |playback| {
            if let Some(sample) = playback.sample() {
                assert!(EXTENT.holds(sample.position), "{playback:?}");
                assert!(!sample.playing || sample.position < f64::from(EXTENT.last), "{playback:?}");
                assert!(!(sample.playing && matches!(playback, Playback::Scrubbing { .. })), "{playback:?}");
            }
        },
    }
    .run();
}

#[test]
fn f5_a_seek_outside_the_branch_is_refused_and_leaves_the_picture_playing() {
    let mut playback = opened();
    playback.step(PlaybackEvent::Play);
    let before = playback.sample();
    assert_eq!(playback.step(PlaybackEvent::Seek(EXTENT.last + 1)), Outcome::refuse(OUTSIDE_BRANCH));
    assert_eq!(playback.step(PlaybackEvent::Seek(EXTENT.first - 500)), Outcome::refuse(OUTSIDE_BRANCH));
    assert_eq!(playback.sample(), before, "the map keeps the picture it had; nothing is replaced by an error");
    assert_eq!(playback.kind(), "playing");
    assert!(playback.step(PlaybackEvent::Seek(EXTENT.last)).applied());
    assert_eq!(playback.sample().map(|s| (s.hour(), s.playing)), Some((EXTENT.last, false)));
}

#[test]
fn a_scrub_commits_after_its_dwell_counted_from_ticks_and_on_release() {
    let mut playback = opened();
    let generation = |p: &Playback| p.sample().unwrap().generation;
    let start = generation(&playback);
    playback.step(PlaybackEvent::Play);
    playback.step(PlaybackEvent::ScrubBegin(130.0));
    playback.step(PlaybackEvent::ScrubMove(141.75));
    assert_eq!(playback.sample().map(|s| (s.position, s.playing, s.generation)), Some((141.75, false, start)));
    playback.step(PlaybackEvent::Tick(DWELL_SECONDS * 0.6));
    playback.step(PlaybackEvent::ScrubMove(142.5));
    playback.step(PlaybackEvent::Tick(DWELL_SECONDS * 0.6));
    assert_eq!(generation(&playback), start, "a moving scrub never seeks");
    playback.step(PlaybackEvent::Tick(DWELL_SECONDS * 0.6));
    assert_eq!(generation(&playback), start + 1, "holding still for the dwell seeks once");
    assert_eq!(playback.step(PlaybackEvent::Tick(1.0)), Outcome::Ignored(Ignored::Unchanged));
    playback.step(PlaybackEvent::ScrubMove(500.0));
    assert_eq!(playback.sample().unwrap().position, f64::from(EXTENT.last), "a drag past the bar holds the bar's end");
    playback.step(PlaybackEvent::ScrubEnd);
    assert_eq!(playback.sample().map(|s| (s.position, s.playing)), Some((f64::from(EXTENT.last), false)));
}

#[test]
fn steps_move_by_an_hour_or_a_day_pause_and_stop_at_the_branch_ends() {
    let mut playback = opened();
    let hour = |p: &Playback| p.sample().unwrap().hour();
    playback.step(PlaybackEvent::Play);
    playback.step(PlaybackEvent::Tick(0.5));
    playback.step(PlaybackEvent::Step(Step::HourOn));
    assert_eq!((hour(&playback), playback.kind()), (121, "paused"));
    playback.step(PlaybackEvent::Step(Step::DayBack));
    assert_eq!(hour(&playback), EXTENT.first);
    playback.step(PlaybackEvent::Step(Step::DayOn));
    playback.step(PlaybackEvent::Step(Step::DayOn));
    playback.step(PlaybackEvent::Step(Step::DayOn));
    assert_eq!(hour(&playback), EXTENT.last);
    assert_eq!(playback.step(PlaybackEvent::Play), Outcome::Ignored(Ignored::NotNow), "the end of the branch does not play");
}

#[test]
fn the_speed_list_is_the_products_and_survives_closing() {
    let labels: Vec<_> = Speed::all().map(Speed::label).collect();
    assert_eq!(labels, ["0.25 h/s", "1 h/s", "4 h/s", "1 day/s", "60 h/s", "1 week/s", "30 days/s", "60 days/s"]);
    let mut playback = opened();
    playback.step(PlaybackEvent::Speed(Speed::at(7).unwrap()));
    playback.step(PlaybackEvent::Close);
    assert_eq!((playback.kind(), playback.speed()), ("closed", Speed::at(7).unwrap()));
    playback.step(PlaybackEvent::Open { branch: 1, extent: EXTENT, at: 100 });
    assert_eq!(playback.sample().unwrap().hours_per_second, 1440.0);
}

#[test]
fn a_custom_speed_is_kept_across_seek_step_scrub_and_reopen() {
    for refused in [0.2, 1441.0, 0.0, -3.0, f64::NAN, f64::INFINITY] {
        assert!(Speed::custom(refused).is_err(), "{refused} h/s is outside the speeds that play");
    }
    let custom = Speed::custom(2.5).unwrap();
    assert!(!custom.is_preset() && Speed::custom(24.0).unwrap().is_preset(), "a typed preset value is that preset");
    assert_eq!(custom.label(), "2.5 h/s");
    assert_eq!(Speed::custom(7.0 / 3.0).unwrap().label(), "2.33 h/s", "the label rounds to two places as the old app's did");
    let mut playback = opened();
    assert!(playback.step(PlaybackEvent::Speed(custom)).applied());
    playback.step(PlaybackEvent::Play);
    playback.step(PlaybackEvent::Tick(2.0));
    assert_eq!(playback.sample().unwrap().position, 125.0, "two seconds at 2.5 h/s move five hours");
    for event in [
        PlaybackEvent::Seek(140),
        PlaybackEvent::Step(Step::DayBack),
        PlaybackEvent::ScrubBegin(130.0),
        PlaybackEvent::ScrubMove(150.0),
        PlaybackEvent::ScrubEnd,
        PlaybackEvent::Close,
        PlaybackEvent::Open { branch: 2, extent: EXTENT, at: 110 },
    ] {
        playback.step(event);
        assert_eq!(playback.speed(), custom, "after {event:?} the custom speed is still chosen");
    }
    assert_eq!(playback.sample().unwrap().hours_per_second, 2.5);
    let json = serde_json::to_string(&PlaybackEvent::Speed(custom)).unwrap();
    assert_eq!(serde_json::from_str::<PlaybackEvent>(&json).unwrap(), PlaybackEvent::Speed(custom), "a custom speed reads back from a script: {json}");
    assert_eq!(serde_json::to_string(&PlaybackEvent::Speed(Speed::at(3).unwrap())).unwrap(), r#"{"Speed":3}"#, "a preset is still written as its place in the list");
    assert!(serde_json::from_str::<PlaybackEvent>(r#"{"Speed":{"hours_per_second":2000.0}}"#).is_err(), "a custom speed outside the range is refused when read");
}
