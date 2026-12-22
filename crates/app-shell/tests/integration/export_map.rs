use std::path::PathBuf;
use crate::common;

use std::sync::Arc;

use app_shell::map::{Folders, Host, MapView, NO_MAP_OPEN};
use app_state::map::{Camera, Kept, Showing};
use app_state::session::RecordingId;
use replay::campaign::recorded::{Recorded, Threads};
use video_plan::readiness::{Failed, Missing, Readiness};
use video_plan::frame_plan::{
    Absence, EffectiveTimeMode, HourWindow, MotionIntent, ParticipantAbsence, ParticipantSample, ParticipantState, PlacementKey, PlannedFrame, PlannedParticipant, TrackId, ViewWindowPolicy, VirtualTime,
};
use video_export::schedule::{FrameKind, ScheduledFrame};
use video_export::{FrameKey, FrameKeyKind, Work};
use viewer::embed::{self, Area, Shot, View};

const MAP: PlacementKey = PlacementKey(1);
const POLLS: u32 = 40;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn participant(recorded: &Recorded, branch: u64, hour: i32, next: Option<i32>, fraction: f64) -> PlannedParticipant {
    let line = recorded.reader().line(branch, &recording::Choices::default()).unwrap();
    let sample = ParticipantSample {
        sample: playback_clock::Sample { branch: line.id.0, position: f64::from(hour) + fraction, playing: true, hours_per_second: 1.0, generation: 1 },
        source_hour: hour,
        requested_fraction: fraction,
        requested_fraction_bits: fraction.to_bits(),
        pose_fraction: fraction,
        window: HourWindow { first: hour, last: hour },
        next_pose_hour: next,
        generation: 1,
        stretch_index: Some(0),
        motion: MotionIntent { playing: true, reset_continuity: true, hours_per_second: 1.0, reduced_motion: false },
        crossed_gap: None,
    };
    PlannedParticipant { placement: MAP, track: TrackId(1), revision: recorded.reader().revision(), line: line.id, policy: ViewWindowPolicy::Moment, effective_mode: EffectiveTimeMode::Follow, state: ParticipantState::Ready(sample) }
}

fn frame(index: u64, hour: i32, fraction: f64, participants: Vec<PlannedParticipant>) -> PlannedFrame {
    PlannedFrame {
        key: FrameKey::new(Work { job: 9, generation: 1 }, index, FrameKeyKind::Recorded, Some(hour), fraction),
        scheduled: ScheduledFrame { frame_index: index, kind: FrameKind::Recorded { hour, fraction, reset_continuity: index == 0, cut_banner: None }, presentation_time: index as f64 / 30.0, audio_frames: 0 },
        virtual_time: VirtualTime { elapsed_seconds: index as f64 / 30.0, dt_seconds: 1.0 / 30.0 },
        is_still: false,
        audio_active: false,
        participants,
    }
}

fn view() -> View {
    View { area: Area { x: 0, y: 0, width: 320, height: 200 }, pixels_per_point: 1.0, focused: false, sample: None, scrubbing: false, apart: true, reveal: 0.0, corner: 0.0, text: 1.0 }
}

#[test]
fn a_map_export_accepts_no_frame_while_its_picture_is_outstanding_and_names_what_it_refuses() {
    app_shell::install();
    let folder = Folder(std::env::temp_dir().join(format!("bp-export-map-{}", std::process::id())));
    std::fs::create_dir_all(&folder.0).unwrap();
    let path = folder.0.join("campaign.battleplan");
    common::cached_fixture_recording(&path, dashboard_base::test_fixtures::CAMPAIGN, 48);
    let recorded = Arc::new(recorder_forms::recorded::open(&path, Threads::Global, &recorder_forms::recorded::OpenControl::default()).unwrap().recorded);
    let [branch] = recorded.reader().branches().branches.iter().map(|branch| branch.id).collect::<Vec<_>>()[..] else { panic!("the campaign is one history") };
    let ten = frame(0, 10, 0.0, vec![participant(&recorded, branch, 10, None, 0.0)]);

    let mut map = MapView::new(Arc::new(|_| {}));
    assert_eq!(map.export(view(), &ten, MAP), Readiness::Failed(vec![Failed { placement: Some(MAP), name: NO_MAP_OPEN.to_owned() }]), "no map, no frame");

    let instance = embed::instance();
    let gpu = app_shell::shell::Gpu::new(&instance, None, None).expect("offscreen graphics device");
    let on = Arc::new(embed::on_reader::OnReader::new(Arc::clone(&recorded), recording::Choices::default(), branch).unwrap());
    let showing = Showing { recording: RecordingId("campaign".to_owned()), path, branch, revision: "rev".to_owned(), joins: Default::default() };
    let token = app_state::machine::Mint::default().next();
    map.create((token, 1), (Camera::default(), &Kept::default()), &showing, Some((on, "rev".to_owned())), &gpu.map, gpu.format, (&Folders { game: None, user: None }, &Default::default(), Host::default())).unwrap();

    let half = frame(1, 10, 0.5, vec![participant(&recorded, branch, 10, Some(11), 0.5)]);
    let mut accepted = 0;
    let mut last = None;
    for _ in 0..POLLS {
        for asked in [&ten, &half] {
            let answer = map.export(view(), asked, MAP);
            accepted += u32::from(matches!(answer, Readiness::Ready(Shot::Picture(_))));
            assert!(matches!(answer, Readiness::Waiting(_) | Readiness::Failed(_)), "without the game's folders no picture is reached, and none is accepted: {answer:?}");
            last = Some(answer);
        }
    }
    assert_eq!(accepted, 0, "no frame is accepted while the map's picture is outstanding");
    if let Some(Readiness::Waiting(waits)) = &last {
        assert!(waits.iter().all(|wait| wait.placement == MAP), "every wait names the map: {waits:?}");
    }

    let gap = frame(2, 13, 0.0, vec![PlannedParticipant { state: ParticipantState::Absent(ParticipantAbsence { source_hour: 13, absence: Absence::Gap { first: 13, last: 13 } }), ..participant(&recorded, branch, 13, None, 0.0) }]);
    assert_eq!(map.export(view(), &gap, MAP), Readiness::Ready(Shot::Absent(Missing { placement: MAP, hour: 13, absence: Absence::Gap { first: 13, last: 13 } })), "a gap is a definite absence with its dates, and no map picture");
    let nothing = frame(3, 10, 0.0, Vec::new());
    assert_eq!(map.export(view(), &nothing, MAP), Readiness::Failed(vec![Failed { placement: None, name: embed::NO_MAP_IN_FRAME.to_owned() }]));
}

#[test]
fn a_map_film_made_twice_is_the_same_file_while_it_zooms_through_the_height_where_names_fade() {
    let session = common::map::Session::new("map-film-twice");
    let recording = session.folder.join("map.battleplan");
    let names_fade_at = [("common/defines/zz_names.lua", "NDefines.NGraphics.DRAW_COUNTRY_NAMES_CUTOFF = 150\n")];
    let game = common::map::world_with(&recording, &common::map::Variant { files: &names_fade_at, ..Default::default() });
    session.open(&game, &recording);
    session.loaded(0, &[]);
    let film = |name: &str| {
        let out = session.folder.join(name);
        let (recording, out_text) = (recording.to_str().unwrap(), out.to_str().unwrap());
        let made = session.ok(&[
            "export", recording, "--target", "map", "--from", "0", "--to", "3", "--speed", "2", "--fps", "15", "--size", "320x180",
            "--framing", "0:32,32,60", "--framing", "3:32,32,400", "--date-stamp", "off", "--out", out_text, "--session", "map-film-twice",
        ]);
        assert!(made["frames"].as_u64().is_some_and(|frames| frames > 15), "{made}");
        std::fs::read(out).unwrap()
    };
    let first = film("first.webp");
    let second = film("second.webp");
    assert!(first == second, "the same clip gave {} and {} bytes: something in it still follows the computer's clock", first.len(), second.len());
}

#[test]
fn a_film_with_a_scripted_camera_starts_at_its_first_framing_and_not_over_the_whole_map() {
    let session = common::map::Session::new("map-film");
    let recording = session.folder.join("map.battleplan");
    let game = common::map::world(&recording);
    let profile = session.profile(&game);
    let film = |name: &str, camera: [&str; 2]| {
        let out = session.folder.join(name);
        session.ok(&["export", recording.to_str().unwrap(), "--target", "map", "--from", "0", "--to", "1", "--fps", "10", "--speed", "1", camera[0], camera[1], "--size", "320x180", "--date-stamp", "off", "--data", profile.to_str().unwrap(), "--out", out.to_str().unwrap()]);
        std::fs::read(&out).unwrap()
    };
    let fixed = film("fixed.gif", ["--camera", "16,16,60"]);
    assert!(fixed != film("whole.gif", ["--camera", "32,32,120"]), "the camera decides what the film shows");
    assert!(fixed == film("scripted.gif", ["--framing", "0:16,16,60"]), "one framing is a camera that stands still, from the first frame on");
}
