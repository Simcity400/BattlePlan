use std::path::PathBuf;
use crate::common;
use crate::common::map::{Session, Variant};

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

const NAMES_IN_THE_COLOUR_OF_THEIR_FADE: common::map::Drawn<'static> = common::map::Drawn {
    constants: "ConstantBuffer( 0, 0 )\n{\n\tfloat4x4 ZZ_ViewProjection;\n};\n\nConstantBuffer( 1, 32 )\n{\n\tfloat4 ZZ_Alpha_Offset;\n};\n\n",
    inputs: "\tfloat3 vPosition : POSITION;\n\tfloat4 vColor : COLOR;\n",
    position: "mul( ZZ_ViewProjection, float4( v.vPosition + v.vColor.xyz * 0.0f, 1.0f ) )",
    samplers: "",
    colour: "float4( ZZ_Alpha_Offset.x, ZZ_Alpha_Offset.x, 0.0f, 1.0f )",
    techniques: &["mapname"],
};

fn undrawn_city_sprawl(name: &'static str, types: &str) -> Vec<String> {
    let session = Session::new(name);
    let recording = session.folder.join("map.battleplan");
    let cities = format!("types_source = \"{types}\"\n");
    let files = [("common/defines/zz_city_sprawl.lua", "NDefines.NGraphics.CITY_SPRAWL_SHRINK_DISTANCE = 100000\n"), ("map/cities.txt", cities.as_str())];
    let game = common::map::world_with(&recording, &Variant { files: &files, ..Variant::default() });
    session.start(&game);
    let picture = session.folder.join("map.png");
    let made = session.cli(&["render", recording.to_str().unwrap(), "--target", "map", "--hour", "0", "--camera", "16,16,30", "--size", "640x360", "--out", picture.to_str().unwrap(), "--session", name]);
    assert_eq!(made["ok"], true, "a picture is made with or without its city sprawl: {made:#}\nThe session's log ends:\n{}", session.log_tail());
    assert!(picture.is_file(), "the picture was written: {made:#}");
    made["warnings"].as_array().into_iter().flatten().filter_map(|warning| warning["message"].as_str()).filter(|message| message.starts_with("Map city sprawl not drawn")).map(str::to_owned).collect()
}

#[test]
fn a_picture_of_the_map_names_the_city_sprawl_it_could_not_read_and_says_nothing_when_it_could() {
    let unread = undrawn_city_sprawl("city-sprawl-unread", "map/default.map");
    assert!(matches!(&unread[..], [only] if only.contains("map/default.map")), "one warning names the file that is no bitmap: {unread:#?}");
    assert_eq!(undrawn_city_sprawl("city-sprawl-read", "map/trees.bmp"), [""; 0], "the same picture with a bitmap there has no such warning");
}

#[test]
fn a_film_with_a_scripted_camera_starts_at_its_first_framing_and_not_over_the_whole_map() {
    let session = common::map::Session::new("map-film");
    let recording = session.folder.join("map.battleplan");
    let game = common::map::world(&recording);
    let profile = session.profile(&game);
    let film = |name: &str, camera: &[&str]| {
        let out = session.folder.join(name);
        let film = ["export", recording.to_str().unwrap(), "--target", "map", "--from", "0", "--to", "1", "--fps", "10", "--speed", "1", "--size", "320x180", "--date-stamp", "off", "--data", profile.to_str().unwrap(), "--out", out.to_str().unwrap()];
        session.ok(&[&film[..], camera].concat());
        std::fs::read(&out).unwrap()
    };
    let fixed = film("fixed.gif", &["--camera", "16,16,60"]);
    assert!(fixed != film("whole.gif", &["--camera", "32,32,120"]), "the camera decides what the film shows");
    let scripted = film("scripted.gif", &["--framing", "0:16,16,60"]);
    assert!(fixed == scripted, "one framing is a camera that stands still, from the first frame on");
    assert!(scripted == film("scripted-crop.gif", &["--framing", "0:16,16,60", "--crop", "0.25,0.25,0.5,0.5"]), "a crop belongs to a fixed camera and does not move a scripted one in its first frame");
}

#[test]
fn a_film_that_zooms_out_shows_the_country_names_as_a_single_picture_from_there_does() {
    let session = common::map::Session::new("map-zoom");
    let recording = session.folder.join("map.battleplan");
    let shaders = [NAMES_IN_THE_COLOUR_OF_THEIR_FADE.shader(), common::map::THE_SCENE_AS_IT_IS.shader()];
    let files = [
        ("common/defines/zz_names.lua", "NDefines.NGraphics.DRAW_COUNTRY_NAMES_CUTOFF = 220\n"),
        ("gfx/FX/mapname.shader", shaders[0].as_str()),
        ("gfx/FX/restorescene.shader", shaders[1].as_str()),
    ];
    let game = common::map::world_with(&recording, &common::map::Variant { files: &files, ..Default::default() });
    let profile = session.profile(&game);
    let made = |command: &str, name: &str, of: &[&str]| {
        let out = session.folder.join(name);
        let common = [command, recording.to_str().unwrap(), "--target", "map", "--size", "640x360", "--data", profile.to_str().unwrap(), "--out", out.to_str().unwrap()];
        session.ok(&[&common[..], of].concat());
        out
    };
    let lettered = |rgba: &[u8]| rgba.chunks_exact(4).filter(|pixel| pixel[0].min(pixel[1]).saturating_sub(pixel[2]) > 30).count();
    let picture = |name: &str, camera: &str| lettered(&app_capture::Shot::read_png(&made("render", name, &["--hour", "2", "--camera", camera])).unwrap().rgba);

    let (low, far) = (picture("low.png", "32,32,180"), picture("far.png", "32,32,300"));
    let film = made("export", "out.webp", &["--from", "0", "--to", "4", "--speed", "1", "--fps", "15", "--date-stamp", "off", "--framing", "0:32,32,180", "--framing", "1:32,32,300"]);
    let film: Vec<usize> = webp_animation::Decoder::new(&std::fs::read(film).unwrap()).unwrap().into_iter().map(|frame| lettered(frame.data())).collect();
    assert!(low == 0 && far > 100, "a single picture shows the names from far only: {low} pixels from low, {far} from far");
    assert!(film[0] == 0 && film.iter().any(|frame| frame * 2 > far), "a film that zooms out shows the names once it is far enough: {film:?} pixels, {far} in a single picture");
}
