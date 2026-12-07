use std::path::PathBuf;

use playback_clock::Extent;

use crate::check::{token, Explore};
use crate::export::{Crop, Export, ExportConfig, ExportEffect, ExportEvent, Exporting, Fps, Output, Preview, Progress, Target, BAD_CROP, BUSY, UHD_LEFT_OUT};
use crate::layout::{PageId, PlacementId};
use crate::machine::{Ignored, Machine, Outcome};
use crate::session::RecordingId;

const EXTENT: Extent = Extent { first: 0, last: 500 };

fn configure(n: u32) -> ExportEvent {
    let target = if n / 2 % 2 == 0 { Target::Map } else { Target::Widget(PageId("overview".into()), PlacementId(3)) };
    ExportEvent::Configure { recording: RecordingId(format!("r{}", n % 2)), branch: 0, extent: EXTENT, target, framed: crate::export::Framed::default() }
}

#[test]
fn the_export_job_runs_one_job_ignores_old_replies_and_never_sticks() {
    Explore::<Export> {
        seed: 0xe4b0_2700,
        cases: 8192,
        start: Export::default,
        decode: |export, choice, pick| {
            let t = token(&export.awaiting(), pick);
            match choice % 19 {
                0 => configure(pick),
                1 => ExportEvent::Edit(ExportConfig { from: (pick % 3) as i32 * 200, width: [1920, 1921][pick as usize / 3 % 2], ..ExportConfig::new(EXTENT) }),
                2 if pick % 4 == 3 => ExportEvent::PreviewWhole,
                2 => ExportEvent::Preview,
                3 => ExportEvent::PreviewShown { token: t },
                4 => ExportEvent::PreviewFailed { token: t, why: "The map is not ready.".into() },
                5 | 6 => ExportEvent::Start,
                7 => ExportEvent::Progress { token: t, progress: Progress { frame: pick % 5, frames: 4, hour: 3, ..Progress::default() } },
                8 => ExportEvent::Finished { token: t, output: PathBuf::from("out.mp4"), warnings: Vec::new() },
                9 => ExportEvent::NotFinished { token: t, why: "The encoder stopped.".into(), partial: (pick % 2 == 0).then_some(40) },
                10 => ExportEvent::Cancel,
                11 => ExportEvent::Retry,
                12 if pick % 4 == 1 => ExportEvent::Hide,
                12 if pick % 4 == 2 => ExportEvent::Show,
                12 => ExportEvent::Dismiss,
                14 if pick % 4 == 3 => ExportEvent::Viewport([[0, 900], [1600, 900], [1280, 720]][pick as usize / 4 % 3]),
                14 => ExportEvent::Destination(PathBuf::from(["out", "out.mp4", "out.png"][pick as usize % 3])),
                15 => ExportEvent::Picked { token: t, path: [None, Some(PathBuf::from("picked")), Some(PathBuf::from("picked.mp4"))][pick as usize % 3].clone() },
                16 => ExportEvent::SavePartial,
                17 => ExportEvent::Reveal,
                18 => ExportEvent::Edit(ExportConfig { output: [Output::Video, Output::Picture][pick as usize % 2], ..ExportConfig::new(EXTENT) }),
                13 if pick % 4 == 1 => ExportEvent::Drilled((pick % 8 == 1).then(|| crate::export::Drill { path: vec!["r:land".into()], title: "Land Spending".into() })),
                13 if pick % 2 == 0 => ExportEvent::Moved { recording: RecordingId(format!("r{}", pick / 2 % 2)), branch: u64::from(pick / 4 % 2), extent: EXTENT, hour: (pick % 3) as i32 * 200 },
                _ => ExportEvent::Closed(RecordingId(format!("r{}", pick % 2))),
            }
        },
        users: |_| vec![ExportEvent::Cancel, ExportEvent::Dismiss],
        holds: |export| {
            if let Exporting::Configuring { job, .. } | Exporting::Running { job, .. } = export.state() {
                job.config.check(job.extent).unwrap();
            }
        },
    }
    .run();
}

#[test]
fn the_dialog_offers_24_30_60_and_120_frames_a_second_and_starts_at_60() {
    assert_eq!(Fps::ALL.map(Fps::per_second), [24, 30, 60, 120]);
    for fps in Fps::ALL {
        assert_eq!(Fps::of(fps.per_second()), Some(fps));
    }
    assert_eq!(Fps::of(25), None, "an unlisted rate is refused, never rounded to another");
    assert_eq!(ExportConfig::new(EXTENT).fps, Fps::Sixty);
}

#[test]
fn a_picture_is_first_set_to_the_playhead_and_a_video_to_the_whole_history() {
    let mut export = Export::default();
    let at_playhead = |hour| ExportEvent::Configure { recording: RecordingId("r0".into()), branch: 0, extent: EXTENT, target: Target::Map, framed: crate::export::Framed { hour, ..crate::export::Framed::default() } };
    export.step(at_playhead(320));
    let Exporting::Configuring { job, .. } = export.state() else { panic!() };
    assert_eq!((job.config.at, job.config.from, job.config.to), (320.0, EXTENT.first, EXTENT.last), "the picture shows the playhead's hour; the video runs the whole history");
    export.step(ExportEvent::Moved { recording: RecordingId("r0".into()), branch: 1, extent: EXTENT, hour: 140 });
    let Exporting::Configuring { job, .. } = export.state() else { panic!() };
    assert_eq!((job.config.at, job.framed.hour), (140.0, 140), "another branch takes the playhead's hour there");
}

#[test]
fn a_widget_export_keeps_the_drill_it_was_opened_with_and_another_target_takes_none() {
    let land = crate::export::Drill { path: vec!["r:land".into()], title: "Land Spending".into() };
    let mut export = Export::default();
    export.step(ExportEvent::Configure { recording: RecordingId("r0".into()), branch: 0, extent: EXTENT, target: Target::Widget(PageId("overview".into()), PlacementId(3)), framed: crate::export::Framed::default() });
    assert_eq!(export.step(ExportEvent::Drilled(Some(land.clone()))), Outcome::none());
    export.step(ExportEvent::Moved { recording: RecordingId("r0".into()), branch: 1, extent: EXTENT, hour: 40 });
    export.step(ExportEvent::Destination(PathBuf::from("land.mp4")));
    let [ExportEffect::Start { ref job, .. }] = export.step(ExportEvent::Start).effects()[..] else { panic!() };
    assert_eq!(job.framed.drill.as_ref(), Some(&land), "the drill rides with the job, across a branch change, into the export");
    let mut export = Export::default();
    export.step(configure(0));
    assert_eq!(export.step(ExportEvent::Drilled(Some(land))), Outcome::Ignored(Ignored::NotNow), "only a widget drills");
}

#[test]
fn a_picture_starts_at_its_own_hour_not_at_the_start_of_the_range() {
    let mut export = Export::default();
    export.step(configure(0));
    export.step(ExportEvent::Edit(ExportConfig { output: Output::Picture, at: 300.0, ..ExportConfig::new(EXTENT) }));
    export.step(ExportEvent::Destination(PathBuf::from("army.png")));
    export.step(ExportEvent::Start);
    assert!(matches!(export.state(), Exporting::Running { progress: Progress { hour: 300, .. }, .. }), "{:?}", export.state());
}

#[test]
fn a_closed_export_runs_behind_reopens_and_comes_back_when_it_fails() {
    let mut export = Export::default();
    export.step(configure(0));
    export.step(ExportEvent::Destination(PathBuf::from("army.mp4")));
    let [ExportEffect::Start { token, .. }] = export.step(ExportEvent::Start).effects()[..] else { panic!() };
    assert_eq!(export.step(ExportEvent::Hide), Outcome::none());
    assert!(export.behind() && export.running(), "closing the dialog keeps the export running");
    assert_eq!(export.step(configure(1)), Outcome::refuse(BUSY), "a running export behind the dialog still holds the exporter");
    export.step(ExportEvent::Progress { token, progress: Progress { frame: 3, frames: 9, hour: 40, ..Progress::default() } });
    assert!(matches!(export.state(), Exporting::Running { progress: Progress { frame: 3, .. }, .. }) && export.behind());
    assert_eq!(export.step(ExportEvent::Show), Outcome::none());
    assert!(!export.behind(), "the chip reopens the dialog");
    assert_eq!(export.step(ExportEvent::Show), Outcome::Ignored(Ignored::Unchanged));
    export.step(ExportEvent::Hide);
    export.step(ExportEvent::Finished { token, output: PathBuf::from("army.mp4"), warnings: Vec::new() });
    assert!(matches!(export.state(), Exporting::Done { .. }) && export.behind(), "a finished export stays behind for its toast");
    export.step(ExportEvent::Dismiss);
    assert!(matches!(export.state(), Exporting::Idle) && !export.behind());

    export.step(configure(0));
    assert!(!export.behind());
    export.step(ExportEvent::Destination(PathBuf::from("army.mp4")));
    let [ExportEffect::Start { token, .. }] = export.step(ExportEvent::Start).effects()[..] else { panic!() };
    export.step(ExportEvent::Hide);
    export.step(ExportEvent::NotFinished { token, why: "The encoder stopped.".into(), partial: None });
    assert!(matches!(export.state(), Exporting::Failed { .. }) && !export.behind(), "a failed export brings its dialog back with the reason");
    assert_eq!(export.step(ExportEvent::Hide), Outcome::Ignored(Ignored::NotNow), "only a running export can go behind");
}

#[test]
fn a_reply_for_an_older_job_is_ignored_and_a_second_job_waits_for_the_first() {
    let mut export = Export::default();
    export.step(configure(0));
    export.step(ExportEvent::Destination(PathBuf::from("first.mp4")));
    let [ExportEffect::Start { token: first, .. }] = export.step(ExportEvent::Start).effects()[..] else { panic!() };
    assert_eq!(export.step(configure(1)), Outcome::refuse(BUSY));
    export.step(ExportEvent::Cancel);
    let [ExportEffect::Start { token: second, .. }] = export.step(ExportEvent::Retry).effects()[..] else { panic!() };
    let late = ExportEvent::Finished { token: first, output: PathBuf::from("old.mp4"), warnings: Vec::new() };
    assert_eq!(export.step(late), Outcome::Ignored(Ignored::Stale));
    export.step(ExportEvent::Progress { token: second, progress: Progress { frame: 2, frames: 9, hour: 40, ..Progress::default() } });
    assert!(matches!(export.state(), Exporting::Running { progress: Progress { frame: 2, .. }, .. }));
    export.step(ExportEvent::Finished { token: second, output: PathBuf::from("new.mp4"), warnings: Vec::new() });
    assert!(matches!(export.state(), Exporting::Done { output, .. } if output.as_path() == std::path::Path::new("new.mp4")));
}

#[test]
fn an_edit_makes_the_preview_stale_except_a_crop_over_the_whole_frame_and_an_invalid_one_is_refused() {
    let mut export = Export::default();
    export.step(configure(0));
    let [ExportEffect::RenderPreview { token, .. }] = export.step(ExportEvent::Preview).effects()[..] else { panic!() };
    export.step(ExportEvent::PreviewShown { token });
    let odd = ExportConfig { width: 1279, ..ExportConfig::new(EXTENT) };
    assert_eq!(export.step(ExportEvent::Edit(odd)), Outcome::refuse("Width and height must be even numbers of pixels."));
    let outside = ExportConfig { crop: Crop { x: 0.75, y: 0.0, width: 0.5, height: 0.5 }, ..ExportConfig::new(EXTENT) };
    assert_eq!(export.step(ExportEvent::Edit(outside)), Outcome::refuse(BAD_CROP));
    let crop = Crop { x: 0.25, y: 0.25, width: 0.5, height: 0.5 };
    export.step(ExportEvent::Edit(ExportConfig { crop, ..ExportConfig::new(EXTENT) }));
    assert!(matches!(export.state(), Exporting::Configuring { preview: Preview::Stale, .. }), "a crop changes the output frame's preview");
    export.step(ExportEvent::Viewport([3200, 1800]));
    let [ExportEffect::RenderPreview { token, ref job }] = export.step(ExportEvent::PreviewWhole).effects()[..] else { panic!() };
    assert_eq!((job.config.crop, [job.config.width, job.config.height]), (Crop::FULL, [1280, 720]), "the whole frame is drawn uncropped, at the view's shape within the preview's bound");
    export.step(ExportEvent::PreviewShown { token });
    assert!(matches!(export.state(), Exporting::Configuring { preview: Preview::Whole, .. }));
    export.step(ExportEvent::Edit(ExportConfig { crop: Crop::fit([3200, 1800], [1080, 1080]), ..ExportConfig::new(EXTENT) }));
    assert!(matches!(export.state(), Exporting::Configuring { preview: Preview::Whole, .. }), "a crop drawn on the whole frame keeps that frame");
    export.step(ExportEvent::Edit(ExportConfig { fps: crate::export::Fps::Thirty, ..ExportConfig::new(EXTENT) }));
    assert!(matches!(export.state(), Exporting::Configuring { preview: Preview::Stale, .. }));
    assert_eq!(export.step(ExportEvent::Closed(RecordingId("r1".into()))), Outcome::Ignored(Ignored::NotNow));
    export.step(ExportEvent::Closed(RecordingId("r0".into())));
    assert_eq!(export.kind(), "idle", "closing the recording ends its export configuration");
}

#[test]
fn cancelling_the_picker_starts_zero_jobs_and_a_chosen_name_gets_its_extension() {
    let mut export = Export::default();
    export.step(ExportEvent::Configure { recording: RecordingId("r0".into()), branch: 0, extent: EXTENT, target: Target::Widget(PageId("overview".into()), PlacementId(3)), framed: crate::export::Framed::default() });
    let [ExportEffect::Pick { token, ref name, output: Output::Video }] = export.step(ExportEvent::Start).effects()[..] else { panic!("without a destination Start asks for one") };
    assert_eq!(name, "battleplan-overview-3.mp4");
    assert_eq!(export.step(ExportEvent::Start), Outcome::Ignored(Ignored::NotNow), "one picker at a time");
    let [ExportEffect::RenderPreview { token: preview, .. }] = export.step(ExportEvent::Preview).effects()[..] else { panic!("a preview renders beside the picker") };
    assert_eq!(export.step(ExportEvent::PreviewFailed { token, why: "no".into() }), Outcome::Ignored(Ignored::Stale), "the picker's token answers no preview");
    assert_eq!(export.step(ExportEvent::Picked { token: preview, path: None }), Outcome::Ignored(Ignored::Stale), "the preview's token answers no picker");
    assert!(matches!(export.state(), Exporting::Configuring { preview: Preview::Rendering(rendering), picking: Some(picking), .. } if *rendering == preview && *picking == token), "both still wait: {:?}", export.state());
    export.step(ExportEvent::PreviewShown { token: preview });
    assert!(export.step(ExportEvent::Picked { token, path: None }).effects().is_empty(), "a cancelled picker starts nothing");
    assert_eq!(export.kind(), "configuring");
    assert!(!export.running());
    let [ExportEffect::Pick { token, .. }] = export.step(ExportEvent::Start).effects()[..] else { panic!() };
    let [ExportEffect::Start { ref job, .. }] = export.step(ExportEvent::Picked { token, path: Some(PathBuf::from("clip")) }).effects()[..] else { panic!("a chosen file starts the job") };
    assert_eq!(job.destination.as_deref(), Some(std::path::Path::new("clip.mp4")));
    assert_eq!(export.step(ExportEvent::Destination(PathBuf::from("clip.png"))), Outcome::Ignored(Ignored::NotNow));
}

#[test]
fn a_4k_request_is_refused_by_name_and_1440p_is_the_largest_size() {
    let mut export = Export::default();
    export.step(configure(0));
    for (width, height) in [(3840, 2160), (2160, 3840), (2562, 1440), (2560, 1442)] {
        assert_eq!(export.step(ExportEvent::Edit(ExportConfig { width, height, ..ExportConfig::new(EXTENT) })), Outcome::refuse(UHD_LEFT_OUT), "{width}x{height}");
    }
    for (_, [width, height]) in crate::export::PRESETS {
        assert!(ExportConfig { width, height, ..ExportConfig::new(EXTENT) }.check(EXTENT).is_ok(), "{width}x{height} is offered");
    }
    assert_eq!(export.step(ExportEvent::Destination(PathBuf::from("clip.png"))), Outcome::refuse("The file name must end in .mp4."));
}
