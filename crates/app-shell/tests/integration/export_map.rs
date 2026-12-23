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

#[test]
fn a_map_film_made_twice_is_the_same_file_while_it_zooms_through_the_height_where_names_fade() {
    let session = common::map::Session::new("map-film-twice");
    let recording = session.folder.join("map.battleplan");
    let shaders = [NAMES_IN_THE_COLOUR_OF_THEIR_FADE.shader(), common::map::THE_SCENE_AS_IT_IS.shader()];
    let files = [
        ("common/defines/zz_names.lua", "NDefines.NGraphics.DRAW_COUNTRY_NAMES_CUTOFF = 150\n"),
        ("gfx/FX/mapname.shader", shaders[0].as_str()),
        ("gfx/FX/restorescene.shader", shaders[1].as_str()),
    ];
    let game = common::map::world_with(&recording, &common::map::Variant { files: &files, ..Default::default() });
    session.open(&game, &recording);
    session.loaded(0, &[]);
    let film = |name: &str| {
        let out = session.folder.join(name);
        let (recording, out_text) = (recording.to_str().unwrap(), out.to_str().unwrap());
        let made = session.ok(&[
            "export", recording, "--target", "map", "--from", "0", "--to", "4", "--speed", "1", "--fps", "15", "--size", "640x360",
            "--framing", "0:32,32,60", "--framing", "1:32,32,300", "--date-stamp", "off", "--out", out_text, "--session", "map-film-twice",
        ]);
        assert!(made["frames"].as_u64().is_some_and(|frames| frames > 15), "{made}");
        std::fs::read(out).unwrap()
    };
    let (first, second) = (film("first.webp"), film("second.webp"));
    let yellow = |frame: webp_animation::Frame| frame.data().chunks_exact(4).map(|pixel| pixel[0].min(pixel[1]).saturating_sub(pixel[2])).max().unwrap_or(0);
    let names: Vec<u8> = webp_animation::Decoder::new(&first).unwrap().into_iter().map(yellow).collect();
    assert!(names[0] < 30 && names.iter().any(|name| (60..150).contains(name)) && names.iter().any(|name| *name > 180), "the film shows names that fade in, or this test does not see them: {names:?}");
    assert!(first == second, "the same clip gave {} and {} bytes: something in it still follows the computer's clock", first.len(), second.len());
}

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

const TOWN_FILES: [(&str, &str); 5] = [
    ("history/states/1-zz_state.txt", "state = {\n\tid = 1\n\tname = \"STATE_1\"\n\tprovinces = { 1 2 }\n\thistory = { owner = ZZA }\n}\n"),
    ("map/buildings.txt", "1;zz_town;12.0;13.0;12.0;0.0;0\n1;zz_town;12.0;13.0;44.0;0.0;0\n"),
    ("gfx/entities/zz_town.gfx", "objectTypes = {\n\tpdxmesh = {\n\t\tname = \"zz_town_mesh\"\n\t\tfile = \"gfx/models/zz_town.mesh\"\n\t\tscale = 1.0\n\t}\n}\n"),
    ("gfx/entities/zz_town.asset", "entity = {\n\tname = \"building_zz_town\"\n\tpdxmesh = \"zz_town_mesh\"\n\tscale = 1.0\n}\n"),
    ("common/defines/zz_town.lua", "NDefines.NGraphics.MAP_BUILDINGS_SHRINK_DISTANCE = 150\n"),
];
const TOWN_MODEL: &str = "gfx/models/zz_town.mesh";
const TOWNS_IN_MAGENTA: common::map::Drawn<'static> = common::map::Drawn {
    constants: "ConstantBuffer( 0, 0 )\n{\n\tfloat4x4 ZZ_ViewProjection;\n};\n\nConstantBuffer( 1, 32 )\n{\n\tfloat4x4 ZZ_World;\n};\n\n",
    inputs: "\tfloat3 vPosition : POSITION;\n",
    position: "mul( ZZ_ViewProjection, mul( ZZ_World, float4( v.vPosition, 1.0f ) ) )",
    samplers: "",
    colour: "float4( 1.0f, 0.0f, 1.0f, 1.0f )",
    techniques: &["PdxMeshStandard", "PdxMeshStandardShadow", "PdxMeshColor", "PdxMeshColorShadow"],
};

fn flat_roof(side: f32) -> Vec<u8> {
    fn property(out: &mut Vec<u8>, name: &str, kind: u8, values: &[[u8; 4]]) {
        out.extend([b'!', name.len() as u8]);
        out.extend(name.as_bytes());
        out.push(kind);
        out.extend((values.len() as u32).to_le_bytes());
        out.extend(values.as_flattened());
    }
    fn text(out: &mut Vec<u8>, name: &str, value: &str) {
        property(out, name, b's', &[]);
        let at = out.len() - 4;
        out[at] = 1;
        out.extend((value.len() as u32 + 1).to_le_bytes());
        out.extend(value.as_bytes());
        out.push(0);
    }
    fn node(out: &mut Vec<u8>, depth: usize, name: &str) {
        out.extend(std::iter::repeat_n(b'[', depth));
        out.extend(name.as_bytes());
        out.push(0);
    }
    let floats = |values: &[f32]| values.iter().map(|value| value.to_le_bytes()).collect::<Vec<_>>();
    let mut out = b"@@b@".to_vec();
    node(&mut out, 1, "object");
    node(&mut out, 2, "roof");
    node(&mut out, 3, "mesh");
    property(&mut out, "p", b'f', &floats(&[-side, 1.0, -side, side, 1.0, -side, side, 1.0, side, -side, 1.0, side]));
    property(&mut out, "n", b'f', &floats(&[0.0, 1.0, 0.0].repeat(4)));
    property(&mut out, "ta", b'f', &floats(&[1.0, 0.0, 0.0, 1.0].repeat(4)));
    property(&mut out, "u0", b'f', &floats(&[0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0]));
    property(&mut out, "tri", b'i', &[0, 1, 2, 0, 2, 3, 0, 2, 1, 0, 3, 2].map(i32::to_le_bytes));
    node(&mut out, 4, "aabb");
    property(&mut out, "min", b'f', &floats(&[-side, 0.0, -side]));
    property(&mut out, "max", b'f', &floats(&[side, 1.0, side]));
    node(&mut out, 4, "material");
    text(&mut out, "shader", "PdxMeshStandard");
    for texture in ["diff", "n", "spec"] {
        text(&mut out, texture, "railroad.dds");
    }
    out
}

const INTERFACE_OFF_THE_SCREEN: common::map::Drawn<'static> = common::map::Drawn {
    constants: "",
    inputs: "\tfloat3 vPosition : POSITION;\n",
    position: "float4( 2.0f + v.vPosition.x * 0.0f, 2.0f, 0.0f, 1.0f )",
    samplers: "",
    colour: "float4( 0.0f, 0.0f, 0.0f, 0.0f )",
    techniques: &["mapname", "Up", "Down", "Over", "Disable", "Text", "zz_arrow_text"],
};

struct Town {
    building: String,
    shaders: [String; 3],
    roof: Vec<u8>,
}

impl Town {
    fn new() -> Self {
        Self::of("", &TOWNS_IN_MAGENTA)
    }

    fn there_at_once_with_a_shader_that_takes_long_to_build() -> Self {
        let terms: String = (1..=150).map(|term| format!(" + sin( v.vPosition.x * {term}.0f )")).collect();
        Self::of("\t\tdisable_grow_animation = yes\n", &common::map::Drawn { colour: &format!("float4( 1.0f, 0.0f * ( 1.0f{terms} ), 1.0f, 1.0f )"), ..TOWNS_IN_MAGENTA })
    }

    fn of(more: &str, drawn: &common::map::Drawn<'_>) -> Self {
        let building = format!("buildings = {{\n\tzz_town = {{\n\t\tbase_cost = 1\n\t\tshow_on_map = 1\n\t\tshow_on_map_meshes = 1\n{more}\t}}\n}}\n");
        Self { building, shaders: [drawn.shader(), common::map::THE_SCENE_AS_IT_IS.shader(), INTERFACE_OFF_THE_SCREEN.shader()], roof: flat_roof(6.0) }
    }

    fn files(&self) -> Vec<(&str, &str)> {
        let [town, scene, interface] = &self.shaders;
        let own = [("common/buildings/zz_town.txt", self.building.as_str()), ("gfx/FX/pdxmesh.shader", town.as_str()), ("gfx/FX/restorescene.shader", scene.as_str())];
        let interface = ["gfx/FX/mapname.shader", "gfx/FX/buttonstate.shader", "gfx/FX/text.shader", "gfx/FX/zz_arrow_text.shader"].map(|path| (path, interface.as_str()));
        [&TOWN_FILES[..], &own, &interface].concat()
    }

    fn shows(pixel: &[u8]) -> bool {
        pixel[0] > 180 && pixel[1] < 80 && pixel[2] > 180
    }

    fn pixels(rgba: &[u8]) -> usize {
        rgba.chunks_exact(4).filter(|pixel| Self::shows(pixel)).count()
    }

    fn width(path: &std::path::Path) -> usize {
        let shot = app_capture::Shot::read_png(path).unwrap();
        let widest = |row: &[u8]| row.chunks_exact(4).fold((0, 0), |(widest, run), pixel| if Self::shows(pixel) { (widest.max(run + 1), run + 1) } else { (widest, 0) }).0;
        shot.rgba.chunks_exact(shot.width as usize * 4).map(widest).max().unwrap_or(0)
    }

    fn pictured(path: &std::path::Path) -> usize {
        Self::pixels(&app_capture::Shot::read_png(path).unwrap().rgba)
    }
}

struct Filmed {
    session: common::map::Session,
    recording: PathBuf,
    profile: PathBuf,
    _game: synthetic_game::Built,
}

impl Filmed {
    fn new(name: &'static str, town: &Town) -> Self {
        let session = common::map::Session::new(name);
        let recording = session.folder.join("map.battleplan");
        let game = common::map::world_with(&recording, &common::map::Variant { files: &town.files(), models: &[(TOWN_MODEL, &town.roof)], town: Some("zz_town"), ..Default::default() });
        let profile = session.profile(&game);
        Self { session, recording, profile, _game: game }
    }

    fn made(&self, command: &str, name: &str, of: &[&str]) -> PathBuf {
        let out = self.session.folder.join(name);
        let view = ["--size", "320x180", "--data", self.profile.to_str().unwrap(), "--out", out.to_str().unwrap()];
        self.session.ok(&[&[command, self.recording.to_str().unwrap(), "--target", "map"][..], of, &view[..]].concat());
        out
    }

    fn film(&self, name: &str, to: &str, camera: &[&str]) -> Vec<(i32, usize)> {
        let film = self.made("export", name, &[&["--from", "0", "--to", to, "--speed", "1", "--fps", "10", "--date-stamp", "off"][..], camera].concat());
        webp_animation::Decoder::new(&std::fs::read(film).unwrap()).unwrap().into_iter().map(|frame| (frame.timestamp(), Town::pixels(frame.data()))).collect()
    }

    fn at(film: &[(i32, usize)], ms: i32) -> usize {
        match film {
            [(_, only)] => *only,
            _ => film.iter().find(|(end, _)| *end > ms).expect("a frame is on screen at every moment").1,
        }
    }
}

#[test]
fn a_town_whose_shader_is_still_being_built_is_waited_for_in_a_single_picture_and_in_a_films_first_frame() {
    let filmed = Filmed::new("map-slow-town", &Town::there_at_once_with_a_shader_that_takes_long_to_build());
    let still = Town::pictured(&filmed.made("render", "town.png", &["--hour", "0", "--camera", "32,32,120"]));
    let film = filmed.film("town.webp", "1", &["--camera", "32,32,120"]);
    let there = Filmed::at(&film, 900);
    let told = format!("a single picture shows {still} pixels of the town; the film's pictures, each with its end in milliseconds: {film:?}");
    assert!(there > 1_000, "the film shows the town and its copy at the map's edge: {told}");
    assert!(film.iter().all(|(_, pixels)| pixels * 10 >= there * 9), "the town does not grow, so every picture of the film shows it whole, from the first to the last: {told}");
    assert!(still * 10 >= there * 9, "a single picture shows the town: {told}");
}

#[test]
fn a_town_stands_full_size_in_a_single_picture_in_a_films_first_frame_and_after_zooming_in() {
    let filmed = Filmed::new("map-town", &Town::new());
    let at = Filmed::at;
    let still = Town::pictured(&filmed.made("render", "town.png", &["--hour", "0", "--camera", "32,32,120"]));
    let (stands, comes_near) = (filmed.film("stands.webp", "4", &["--camera", "32,32,120"]), filmed.film("near.webp", "4", &["--framing", "0:32,32,300", "--framing", "1:32,32,120"]));
    let (before_the_battle, during_it) = (at(&stands, 900), at(&stands, 2_500));
    let told = format!("a single picture shows {still} pixels of the town; each picture's end in milliseconds and its pixels, standing near: {stands:?}; coming near: {comes_near:?}");
    assert!(before_the_battle > 100 && during_it > 100, "the town is in the film before the battle of hour 1 and during it: {told}");
    assert!(at(&stands, 0) * 10 >= before_the_battle * 9, "a film starts with the town as it stands, not with bare ground it grows out of: {told}");
    assert!(still * 10 >= before_the_battle * 9, "a single picture shows the town full size: {told}");
    assert!(at(&comes_near, 0) == 0, "the town is not shown from far: {told}");
    assert!(at(&comes_near, 2_500) * 10 >= during_it * 9, "the camera is near enough after 0.7 seconds and the town grows for one, so it stands full size at 2.5: {told}");
}

#[test]
fn the_export_preview_zooms_with_the_crop_once_its_map_is_open() {
    use app_state::export::{Crop, ExportConfig, Output};
    use serde_json::json;

    let town = Town::new();
    let (files, models) = (town.files(), [(TOWN_MODEL, town.roof.as_slice())]);
    let variant = common::map::Variant { files: &files, models: &models, town: Some("zz_town"), ..Default::default() };
    let whole = ExportConfig { output: Output::Picture, at: 0.0, width: 640, height: 360, date_stamp: false, crop: Crop::FULL, ..ExportConfig::new(playback_clock::Extent { first: 0, last: common::map::HOURS - 1 }) };
    let near = ExportConfig { crop: Crop { x: 0.15, y: 0.15, width: 0.7, height: 0.7 }, ..whole };
    let run = crate::map_sweep::Scripted::run_with("preview-crop", &variant, |folder| {
        let export = |event: serde_json::Value| json!({ "app": { "Export": event } });
        let frames = || json!({ "frames": { "count": 10, "dt": 0.1 } });
        let pictured = |name: &str| vec![frames(), json!("settle"), frames(), json!("settle"), json!({ "shot": folder.join(name).to_string_lossy() })];
        let open = vec![
            json!("settle"),
            json!({ "measure": { "name": "map" } }),
            json!({ "app": { "Go": "Map" } }),
            json!({ "until-pictured": { "name": "map", "seconds": 60.0 } }),
            json!({ "app": { "ExportOf": "Map" } }),
            export(json!({ "Edit": whole })),
            export(json!({ "Refix": { "x": 12.0, "z": 28.0, "height": 120.0 } })),
        ];
        [open, pictured("whole.png"), vec![export(json!({ "Edit": near }))], pictured("near.png")].concat()
    });
    let [whole, near] = ["whole.png", "near.png"].map(|name| Town::width(&run.folder.join(name)));
    assert!(whole > 10, "the preview shows the town, {whole} pixels wide\n{}", run.told());
    assert!(near * 3 > whole * 4, "seven tenths of the picture show the town about half as wide again: {whole} pixels wide before, {near} after\n{}", run.told());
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
