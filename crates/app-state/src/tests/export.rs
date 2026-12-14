use std::path::PathBuf;

use playback_clock::Extent;

use crate::check::{token, Explore};
use crate::export::{
    advanced_summary, auto_scale, default_speed, interface_held, layout_width, map_interface_scale, parse_size_limit, regions, toggle_widget, widget_scale, CameraMode, CameraSpec, Corner, Crop, Export, ExportConfig, ExportEffect, ExportEvent,
    Exporting, FollowTarget, Fps, Framing, InterfaceScale, KeyFraming, LayoutSpec, Output, Preview, Progress, Quality, Shape, Target, Template, UnitRef, BAD_CROP, BUSY, CHOOSE_A_UNIT, MAP_INTERFACE_HELD, SIZE_LIMIT_INVALID,
    TALL_WIDGETS, TOO_LARGE, Placed, MIN_PLACED, Gesture,
};
use crate::map::Place;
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
        cases: 32768,
        start: Export::default,
        decode: |export, choice, pick| {
            let t = token(&export.awaiting(), pick);
            match choice % 20 {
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
                18 if pick % 8 == 5 => ExportEvent::Camera(CameraSpec { mode: [CameraMode::Fixed, CameraMode::Scripted, CameraMode::Follow][pick as usize / 8 % 3], country: Some("SPR".into()), ..CameraSpec::default() }),
                18 if pick % 8 == 6 => ExportEvent::Layout(LayoutSpec { template: Template::ALL[pick as usize / 8 % 5], ..LayoutSpec::default() }),
                18 if pick % 8 == 7 && pick % 3 == 0 => ExportEvent::Widgets((0..pick % 5).map(PlacementId).collect()),
                18 if pick % 8 == 7 => ExportEvent::Advanced(pick / 8 % 2 == 0),
                18 => ExportEvent::Edit(ExportConfig { output: [Output::Video, Output::Picture, Output::Loop(crate::export::LoopFormat::Gif)][pick as usize % 3], ..ExportConfig::new(EXTENT) }),
                19 => match pick % 5 {
                    0 => ExportEvent::Seek((pick % 7) as i32 * 80),
                    1 => ExportEvent::Frame(Place { x: 10.0, z: 20.0, height: (pick % 3 + 1) as f32 * 100.0 }),
                    2 => ExportEvent::Refix(Place { x: 10.0, z: 20.0, height: (pick % 3 + 1) as f32 * 100.0 }),
                    3 => ExportEvent::ResetFraming,
                    _ => ExportEvent::Reframe(Gesture { from: Place { x: 1.0, z: 1.0, height: 300.0 }, drag: None, notches: (pick % 3) as i32 - 1, at: [0.0, 0.0], frame: [1920, 1080] }),
                },
                13 if pick % 4 == 1 => ExportEvent::Drilled((pick % 8 == 1).then(|| crate::export::Drill { path: vec!["r:land".into()], title: "Land Spending".into(), drawn: None })),
                13 if pick % 2 == 0 => ExportEvent::Moved { recording: RecordingId(format!("r{}", pick / 2 % 2)), branch: u64::from(pick / 4 % 2), extent: EXTENT, hour: (pick % 3) as i32 * 200, span: None, reader: None, map: Box::default() },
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
    export.step(ExportEvent::Moved { recording: RecordingId("r0".into()), branch: 1, extent: EXTENT, hour: 140, span: None, reader: None, map: Box::default() });
    let Exporting::Configuring { job, .. } = export.state() else { panic!() };
    assert_eq!((job.config.at, job.framed.hour), (140.0, 140), "another branch takes the playhead's hour there");
}

#[test]
fn a_widget_export_keeps_the_drill_it_was_opened_with_and_another_target_takes_none() {
    let land = crate::export::Drill { path: vec!["r:land".into()], title: "Land Spending".into(), drawn: None };
    let mut export = Export::default();
    export.step(ExportEvent::Configure { recording: RecordingId("r0".into()), branch: 0, extent: EXTENT, target: Target::Widget(PageId("overview".into()), PlacementId(3)), framed: crate::export::Framed::default() });
    assert_eq!(export.step(ExportEvent::Drilled(Some(land.clone()))), Outcome::none());
    export.step(ExportEvent::Moved { recording: RecordingId("r0".into()), branch: 1, extent: EXTENT, hour: 40, span: None, reader: None, map: Box::default() });
    export.step(ExportEvent::Destination(PathBuf::from("land.mp4")));
    let [ExportEffect::Start { ref job, .. }] = export.step(ExportEvent::Start).effects()[..] else { panic!() };
    assert_eq!(job.framed.drill.as_ref(), Some(&land), "the drill rides with the job, across a branch change, into the export");
    let mut export = Export::default();
    export.step(configure(0));
    assert_eq!(export.step(ExportEvent::Drilled(Some(land))), Outcome::Ignored(Ignored::NotNow), "only a widget drills");
}

#[test]
fn a_picture_starts_at_its_own_hour_not_at_the_start_of_the_range() {
    let only = Extent { first: 300, last: 300 };
    for extent in [EXTENT, only] {
        let mut export = Export::default();
        export.step(ExportEvent::Configure { recording: RecordingId("r0".into()), branch: 0, extent, target: Target::Map, framed: crate::export::Framed::default() });
        let picture = ExportConfig { output: Output::Picture, at: 300.0, ..ExportConfig::new(extent) };
        assert_eq!(export.step(ExportEvent::Edit(picture)), Outcome::none());
        export.step(ExportEvent::Destination(PathBuf::from("army.png")));
        export.step(ExportEvent::Start);
        assert!(matches!(export.state(), Exporting::Running { progress: Progress { hour: 300, .. }, .. }), "{:?}", export.state());
    }
    let config = ExportConfig::new(only);
    assert!(ExportConfig { output: Output::Picture, at: 301.0, ..config }.check(only).is_err());
    for output in [Output::Video, Output::Loop(crate::export::LoopFormat::Gif), Output::Loop(crate::export::LoopFormat::Webp)] {
        assert!(ExportConfig { output, ..config }.check(only).is_err(), "{output:?} requires a positive duration");
    }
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
fn every_shape_offers_2160p_and_a_size_past_it_is_refused_by_the_new_limit() {
    let mut export = Export::default();
    export.step(configure(0));
    for (width, height) in [(4096, 2160), (2160, 4096), (3842, 2160), (3840, 2162)] {
        assert_eq!(export.step(ExportEvent::Edit(ExportConfig { width, height, ..ExportConfig::new(EXTENT) })), Outcome::refuse(TOO_LARGE), "{width}x{height}");
    }
    for shape in Shape::ALL {
        for (_, [width, height]) in shape.sizes() {
            assert!(ExportConfig { width: *width, height: *height, ..ExportConfig::new(EXTENT) }.check(EXTENT).is_ok(), "{width}x{height} is offered");
        }
    }
    for (shape, uhd) in [(Shape::Wide, [3840, 2160]), (Shape::Tall, [2160, 3840]), (Shape::Square, [2160, 2160])] {
        assert!(shape.sizes().iter().any(|(_, size)| *size == uhd), "{} lists {uhd:?}", shape.label());
    }
    assert_eq!(export.step(ExportEvent::Destination(PathBuf::from("clip.png"))), Outcome::refuse("The file name must end in .mp4."));
}

#[test]
fn each_tile_lists_only_its_own_shape_s_sizes() {
    for shape in [Shape::Wide, Shape::Tall, Shape::Square] {
        let aspect = shape.aspect(None).unwrap();
        for [width, height] in shape.sizes().iter().map(|(_, size)| *size).chain(shape.loop_sizes().iter().copied()) {
            assert!((width as f32 / height as f32 - aspect).abs() < 0.01, "{} holds {width}x{height}", shape.label());
        }
    }
    assert!(Shape::View.sizes().is_empty(), "View offers Match The View and Custom, not fixed sizes");
    assert_eq!(Shape::View.aspect(Some([1600, 900])), Some(16.0 / 9.0));
}

#[test]
fn a_fresh_job_opens_as_a_normal_1080p60_video_of_the_timeline_s_span_at_about_a_minute() {
    let mut export = Export::default();
    export.step(configure(0));
    let Exporting::Configuring { job, .. } = export.state() else { panic!() };
    let config = job.config;
    assert_eq!((config.shape, [config.width, config.height], config.fps, config.quality), (Shape::Wide, [1920, 1080], Fps::Sixty, Quality::High));
    assert_eq!((config.interface, config.size_limit, config.audio, config.date_stamp, config.output), (InterfaceScale::Auto, None, false, true, Output::Video));
    assert_eq!((job.framed.camera.mode, job.framed.layout.template), (CameraMode::Fixed, Template::MapOnly));
    assert!(!export.advanced(), "Advanced opens closed");
    export.step(ExportEvent::Configure { recording: RecordingId("r0".into()), branch: 0, extent: EXTENT, target: Target::Widget(PageId("overview".into()), PlacementId(3)), framed: crate::export::Framed::default() });
    let Exporting::Configuring { job, .. } = export.state() else { panic!() };
    assert_eq!((job.config.shape, [job.config.width, job.config.height]), (Shape::Wide, [1920, 1080]), "a widget opens at 16:9 1080p, not View");
    export.step(ExportEvent::Configure { recording: RecordingId("r0".into()), branch: 0, extent: EXTENT, target: Target::Page(PageId("army".into())), framed: crate::export::Framed::default() });
    let Exporting::Configuring { job, .. } = export.state() else { panic!() };
    assert_eq!(job.config.framing, Framing::Viewport, "a page opens at Viewport");
}

#[test]
fn the_opening_range_is_the_timeline_s_visible_span_clamped_to_the_branch() {
    let open = |span| {
        let mut export = Export::default();
        export.step(ExportEvent::Configure { recording: RecordingId("r0".into()), branch: 0, extent: EXTENT, target: Target::Map, framed: crate::export::Framed { span, ..crate::export::Framed::default() } });
        let Exporting::Configuring { job, .. } = export.state() else { panic!() };
        (job.config.from, job.config.to)
    };
    assert_eq!(open(None), (EXTENT.first, EXTENT.last), "unzoomed, the whole branch");
    assert_eq!(open(Some(Extent { first: 120, last: 360 })), (120, 360));
    assert_eq!(open(Some(Extent { first: -50, last: 900 })), (EXTENT.first, EXTENT.last), "clamped to the branch");
}

#[test]
fn the_opening_speed_aims_for_a_minute_never_below_one_hour_a_second_until_the_user_types_one() {
    assert_eq!(default_speed(0, 64_799), 1080.0, "the Spain copy plays at 1,080 game hours a second");
    assert_eq!((f64::from(64_799) / 1080.0 * 60.0).round(), 3600.0, "3,600 frames at 60 fps");
    assert_eq!(default_speed(0, 12), 1.0, "a 12-hour span plays at one game hour a second");
    let opened = ExportConfig::new(Extent { first: 0, last: 6_000 });
    assert_eq!(opened.hours_per_second, 100.0);
    let narrowed = opened.edited(ExportConfig { to: 3_000, ..opened });
    assert_eq!(narrowed.hours_per_second, 50.0, "the speed follows the range until the user types one");
    let typed = narrowed.edited(ExportConfig { hours_per_second: 24.0, ..narrowed });
    assert!(typed.speed_kept);
    let later = typed.edited(ExportConfig { from: 1_000, ..typed });
    assert_eq!(later.hours_per_second, 24.0, "a typed speed survives a later From or To edit");
}

#[test]
fn the_closed_advanced_row_lists_every_setting_changed_under_it() {
    let config = ExportConfig::new(EXTENT);
    assert_eq!(advanced_summary(&config), None);
    assert_eq!(advanced_summary(&ExportConfig { size_limit: Some(20.0), interface: InterfaceScale::Percent(150), ..config }).as_deref(), Some("20 MB · 150%"));
    assert_eq!(advanced_summary(&ExportConfig { size_limit: Some(7.5), ..config }).as_deref(), Some("7.5 MB"));
    let mut export = Export::default();
    export.step(ExportEvent::Advanced(true));
    export.step(configure(0));
    assert!(export.advanced(), "Advanced is remembered for the session");
}

#[test]
fn a_custom_size_limit_takes_any_size_above_zero_and_refuses_the_rest_by_name() {
    assert_eq!(parse_size_limit("7.5"), Ok(7.5));
    assert_eq!(parse_size_limit("40"), Ok(40.0));
    for bad in ["0", "", "-3", "abc", "1.2.3", "1e3"] {
        assert_eq!(parse_size_limit(bad).map_err(|refusal| refusal.0), Err(SIZE_LIMIT_INVALID.to_owned()), "{bad:?}");
    }
    assert_eq!(ExportConfig { size_limit: Some(0.0), ..ExportConfig::new(EXTENT) }.check(EXTENT).map_err(|refusal| refusal.0), Err(SIZE_LIMIT_INVALID.to_owned()));
}

#[test]
fn auto_interface_scale_follows_the_output_s_short_side_and_steps_multiply_it() {
    for (size, auto) in [([1280, 720], 0.667), ([1920, 1080], 1.0), ([2560, 1440], 1.333), ([3840, 2160], 2.0), ([1080, 1920], 1.0), ([2160, 3840], 2.0)] {
        assert!((auto_scale(size) - auto).abs() < 1e-3, "{size:?}");
    }
    assert!((widget_scale(Shape::Wide, [3840, 2160], InterfaceScale::Percent(125)) - 2.5).abs() < 1e-6, "125% at 2160p is 2.5 for widgets");
    assert!((map_interface_scale([3840, 2160], InterfaceScale::Percent(125)) - 2.5).abs() < 1e-6, "and for the map interface");
    assert!((layout_width(Shape::Tall, [2160, 3840], InterfaceScale::Auto) - 390.0).abs() < 1e-3, "a 9:16 2160 x 3840 page lays out at 390 logical px");
    assert!((layout_width(Shape::Tall, [1080, 1920], InterfaceScale::Auto) - 390.0).abs() < 1e-3, "and so does 1080 x 1920");
    assert!((layout_width(Shape::Square, [1080, 1080], InterfaceScale::Auto) - 540.0).abs() < 1e-3);
}

#[test]
fn the_map_interface_holds_a_step_past_300_percent_and_allows_its_floor() {
    assert_eq!(interface_held([3840, 2160], InterfaceScale::Percent(200), true), Some(MAP_INTERFACE_HELD), "200% at 2160p would be 400%");
    assert_eq!(interface_held([3840, 2160], InterfaceScale::Percent(150), true), None, "150% at 2160p is exactly 300%");
    assert_eq!(interface_held([3840, 2160], InterfaceScale::Percent(200), false), None, "widget and page exports hold no step");
    assert_eq!(interface_held([1280, 720], InterfaceScale::Percent(75), true), None);
    assert!((map_interface_scale([1280, 720], InterfaceScale::Percent(75)) - 0.5).abs() < 1e-6, "75% at 720p is the range's floor");
}

#[test]
fn a_tall_frame_holds_three_chosen_widgets_in_page_order_and_names_why_it_holds_a_fourth() {
    let order: Vec<PlacementId> = (1..=6).map(PlacementId).collect();
    let mut chosen = vec![PlacementId(3), PlacementId(1)];
    chosen = toggle_widget(&chosen, &order, PlacementId(2), Shape::Tall).unwrap();
    assert_eq!(chosen, [PlacementId(1), PlacementId(2), PlacementId(3)], "chosen widgets keep page order");
    assert_eq!(toggle_widget(&chosen, &order, PlacementId(5), Shape::Tall), Err(TALL_WIDGETS));
    assert_eq!(toggle_widget(&chosen, &order, PlacementId(5), Shape::Square).map(|chosen| chosen.len()), Ok(4), "a 1:1 frame holds four");
    assert_eq!(toggle_widget(&chosen, &order, PlacementId(2), Shape::Tall).unwrap(), [PlacementId(1), PlacementId(3)], "ticking a chosen one lets it go");
}

#[test]
fn a_beside_layout_gives_the_widget_a_third_and_at_9_16_lays_out_below() {
    let beside = LayoutSpec { template: Template::Beside, ..LayoutSpec::default() };
    let wide = regions(&beside, Shape::Wide, [1920, 1080]);
    assert_eq!((wide.map.w, wide.widgets[0].map(|widget| (widget.x, widget.w))), (1280.0, Some((1280.0, 640.0))));
    let tall = regions(&beside, Shape::Tall, [1080, 1920]);
    let below = tall.widgets[0].unwrap();
    assert_eq!((tall.map.h, below.y, below.w), (1920.0 - 806.0, 1114.0, 1080.0), "Below takes the lower 42%");
    assert_eq!(Template::Beside.label(Shape::Tall), "Below");
    assert_eq!(Template::TwoBeside.label(Shape::Tall), "Two Below");
    let corner = regions(&LayoutSpec { template: Template::Corner, corner: Corner::BottomRight, ..LayoutSpec::default() }, Shape::Wide, [1920, 1080]);
    assert!(corner.stamp_left, "a corner widget at the bottom right moves the date stamp to the bottom left");
    assert_eq!(corner.map.w, 1920.0, "a corner widget sits over the whole map");
    let dragged = LayoutSpec { template: Template::Corner, corner: Corner::BottomRight, ..LayoutSpec::default() }.place(0, Placed { x: 0.1, y: 0.05, w: 0.3, h: 0.4 });
    let moved = regions(&dragged, Shape::Wide, [1920, 1080]);
    assert_eq!(moved.widgets[0].map(|rect| (rect.x, rect.y, rect.w, rect.h)), Some((192.0, 54.0, 576.0, 432.0)), "a dragged widget sits where it was put");
    assert!(!moved.stamp_left, "the date stamp returns to the bottom right once no widget covers it");
    let pushed = Placed { x: 0.9, y: 0.9, w: 0.05, h: 0.5 }.clamped();
    assert_eq!((pushed.w, pushed.h, pushed.x, pushed.y), (MIN_PLACED, 0.5, 1.0 - MIN_PLACED, 0.5), "a widget keeps a least size and stays inside the frame");
    assert_eq!(Placed { x: 0.5, y: 0.5, w: 0.3, h: 0.3 }.resized([0.4, 0.1]).w, 0.5, "resizing stops at the frame's edge");
    assert!(dragged.with_template(Template::Beside).placed.is_empty(), "choosing a template starts its widgets from the template's places");
}

#[test]
fn frame_this_date_is_held_where_a_framing_already_is_and_follow_unit_waits_for_a_unit() {
    let place = |height| Place { x: 2775.0, z: 1240.0, height };
    let mut camera = CameraSpec { mode: CameraMode::Scripted, ..CameraSpec::default() };
    assert!(camera.add_framing(KeyFraming { hour: 30, place: place(380.0) }));
    assert!(camera.add_framing(KeyFraming { hour: 10, place: place(600.0) }));
    assert!(!camera.add_framing(KeyFraming { hour: 30, place: place(900.0) }), "that date already has a framing");
    assert_eq!(camera.framings.iter().map(|framing| framing.hour).collect::<Vec<_>>(), [10, 30]);
    assert!(camera.reframe(30, place(200.0)) && camera.framings[1].place.height == 200.0, "moving the map at a framing's date reframes it");
    let mut follow = CameraSpec { mode: CameraMode::Follow, follow: FollowTarget::Unit, unit: Some(UnitRef::Army(2)), country: Some("SPR".into()), country_slot: Some(365), ..CameraSpec::default() };
    assert_eq!(follow.refusal(), None);
    assert_eq!(CameraSpec { mode: CameraMode::Follow, ..CameraSpec::default() }.refusal(), Some(crate::export::CHOOSE_A_COUNTRY), "Follow is held until a country is chosen");
    follow.choose_country(Some("SPB".into()), Some(366));
    assert_eq!((follow.unit, follow.refusal()), (None, Some(CHOOSE_A_UNIT)), "changing country empties the unit");
    let mut export = Export::default();
    export.step(configure(0));
    export.step(ExportEvent::Camera(follow));
    export.step(ExportEvent::Destination(PathBuf::from("follow.mp4")));
    assert_eq!(export.step(ExportEvent::Start), Outcome::refuse(CHOOSE_A_UNIT), "Export is held until a unit is chosen");
}

#[test]
fn switching_to_loop_opens_a_six_second_square_gif_whose_camera_closes_the_loop() {
    use crate::export::{LoopFormat, Seam};
    let video = ExportConfig { seam: Seam::PingPong, ..ExportConfig::new(Extent { first: 0, last: 600 }) };
    let looped = video.edited(ExportConfig { output: Output::Loop(LoopFormat::Gif), ..video });
    assert_eq!((looped.shape, [looped.width, looped.height], looped.loop_fps, looped.seam), (Shape::Square, [480, 480], 15, Seam::StartEqualsEnd));
    assert!((looped.seconds() - 6.0).abs() < 1e-9, "a loop opens at 0:06");
    assert_eq!(Output::Loop(LoopFormat::Gif).extension(), "gif");
    let webp = ExportConfig { output: Output::Loop(LoopFormat::Webp), ..looped };
    assert_eq!((webp.output.extension(), webp.check(Extent { first: 0, last: 600 })), ("webp", Ok(())), "a WebP loop is a .webp file");
    let narrowed = webp.edited(ExportConfig { from: 300, ..webp });
    assert_eq!(narrowed.hours_per_second, 50.0, "the automatic speed keeps a six-second loop after a range edit");
    let typed = narrowed.edited(ExportConfig { hours_per_second: 20.0, ..narrowed });
    assert_eq!(typed.edited(ExportConfig { to: 500, ..typed }).hours_per_second, 20.0);
    assert_eq!(narrowed.edited(ExportConfig { output: Output::Video, ..narrowed }).hours_per_second, 5.0, "returning to video restores its one-minute target");
    let odd = ExportConfig { loop_fps: 30, ..looped };
    assert!(odd.check(Extent { first: 0, last: 600 }).is_err(), "a loop runs at 10, 15, 20 or 25 frames a second");
}

#[test]
fn the_preview_seeks_inside_the_range_and_moving_the_map_frames_a_date_or_holds_a_pending_framing() {
    let place = |height| Place { x: 2775.0, z: 1240.0, height };
    let mut export = Export::default();
    let framed = crate::export::Framed { place: Some(place(500.0)), viewport: Some([1600, 900]), ..crate::export::Framed::default() };
    export.step(ExportEvent::Configure { recording: RecordingId("r".into()), branch: 0, extent: EXTENT, target: Target::Map, framed });
    let job = |export: &Export| match export.state() {
        Exporting::Configuring { job, .. } => job.clone(),
        _ => panic!("configuring"),
    };
    export.step(ExportEvent::Seek(9_999));
    assert_eq!(job(&export).preview_hour(), EXTENT.last, "a seek past To stops at To");
    assert_eq!(export.step(ExportEvent::Frame(place(300.0))), Outcome::Ignored(crate::machine::Ignored::NotNow), "a Fixed camera is framed by its crop, not a framing");
    let scripted = CameraSpec { mode: CameraMode::Scripted, framings: vec![KeyFraming { hour: 100, place: place(400.0) }], ..CameraSpec::default() };
    export.step(ExportEvent::Camera(scripted));
    export.step(ExportEvent::Seek(100));
    export.step(ExportEvent::Frame(place(250.0)));
    assert_eq!((job(&export).framed.camera.framings[0].place.height, job(&export).framed.pending), (250.0, None), "moving the map at a framing's date reframes it");
    export.step(ExportEvent::Seek(200));
    export.step(ExportEvent::Frame(place(150.0)));
    assert_eq!(job(&export).framed.pending, Some(place(150.0)), "elsewhere the preview holds a pending framing");
    assert!(job(&export).framing_changed());
    let before = export.clone();
    let shorter = ExportConfig { to: 150, ..job(&export).config };
    export.step(ExportEvent::Edit(shorter));
    assert_eq!((job(&export).preview_hour(), job(&export).framed.pending), (150, None), "trimming the clip moves an out-of-range preview and drops its pending framing");
    let picture = ExportConfig { output: Output::Picture, at: 30.0, ..shorter };
    export.step(ExportEvent::Edit(picture));
    assert_eq!(job(&export).preview_hour(), 30, "switching to a picture follows At after a video scrub");
    export.step(ExportEvent::Frame(place(70.0)));
    export.step(ExportEvent::Edit(ExportConfig { at: 50.0, ..picture }));
    assert_eq!((job(&export).preview_hour(), job(&export).framed.pending), (50, None), "a new picture date leaves the old pending framing behind");
    export.step(ExportEvent::Seek(60));
    assert_eq!((job(&export).preview_hour(), job(&export).config.at), (60, 60.0), "seeking a camera key in a picture moves its actual date");
    export = before;
    export.step(ExportEvent::Seek(210));
    assert_eq!(job(&export).framed.pending, None, "seeking drops a pending framing");
    export.step(ExportEvent::Seek(100));
    export.step(ExportEvent::ResetFraming);
    assert_eq!(job(&export).framed.camera.framings[0].place, place(500.0), "Reset Framing returns the framing at the preview's date to the opened view");
    let gesture = Gesture { from: place(500.0), drag: Some(([10.0, 10.0], [40.0, 20.0])), notches: 0, at: [40.0, 20.0], frame: [1920, 1080] };
    assert!(matches!(export.step(ExportEvent::Reframe(gesture)).effects().as_slice(), [ExportEffect::Reframe { .. }]), "a gesture asks the map to solve the camera");
    export.step(ExportEvent::Camera(CameraSpec { mode: CameraMode::Follow, zoom: 1.8, ..CameraSpec::default() }));
    export.step(ExportEvent::ResetFraming);
    assert_eq!(job(&export).framed.camera.zoom, 1.0, "Reset Framing returns Follow to its own framing");
    export.step(ExportEvent::Destination(PathBuf::from("framed.mp4")));
    export.step(ExportEvent::Camera(CameraSpec { mode: CameraMode::Scripted, ..CameraSpec::default() }));
    export.step(ExportEvent::Seek(300));
    export.step(ExportEvent::Frame(place(120.0)));
    let started = export.step(ExportEvent::Start);
    assert!(started.effects().iter().any(|effect| matches!(effect, ExportEffect::Start { job, .. } if job.framed.pending.is_none() && job.framed.preview.is_none())), "the export never carries the preview's own date or pending framing");
}

#[test]
fn a_fixed_camera_resets_to_the_largest_frame_at_the_preset_s_aspect_in_the_view() {
    let mut export = Export::default();
    let framed = crate::export::Framed { place: Some(Place { x: 1.0, z: 1.0, height: 400.0 }), viewport: Some([1600, 1000]), ..crate::export::Framed::default() };
    export.step(ExportEvent::Configure { recording: RecordingId("r".into()), branch: 0, extent: EXTENT, target: Target::Map, framed });
    let Exporting::Configuring { job, .. } = export.state() else { panic!("configuring") };
    let zoomed = ExportConfig { crop: Crop { x: 0.3, y: 0.3, width: 0.2, height: 0.2 * 1600.0 / 1000.0 * 9.0 / 16.0 }, ..job.config };
    export.step(ExportEvent::Edit(zoomed));
    export.step(ExportEvent::ResetFraming);
    let Exporting::Configuring { job, .. } = export.state() else { panic!("configuring") };
    assert_eq!(job.config.crop, Crop::fit([1600, 1000], [1920, 1080]));
    assert!(!job.framing_changed(), "Reset Framing hides once the default framing is reached");
}

#[test]
fn a_fixed_framing_zooms_out_past_the_opened_view_and_resets_to_it() {
    let opened = Place { x: 2775.0, z: 1240.0, height: 400.0 };
    let mut export = Export::default();
    let framed = crate::export::Framed { place: Some(opened), viewport: Some([1600, 900]), ..crate::export::Framed::default() };
    export.step(ExportEvent::Configure { recording: RecordingId("r".into()), branch: 0, extent: EXTENT, target: Target::Map, framed });
    let job = |export: &Export| match export.state() {
        Exporting::Configuring { job, .. } => job.clone(),
        _ => panic!("configuring"),
    };
    let fit = job(&export).default_crop();
    let wider = Place { height: 900.0, ..opened };
    let inside = Crop { x: 0.1, y: 0.1, width: 0.5, height: 0.5 };
    assert!(matches!(job(&export).fixed_framing(inside, wider, fit.height), ExportEvent::Edit(config) if config.crop == inside), "a framing inside the opened view stays its crop");
    let past = Crop { x: -0.2, y: -0.2, width: 1.4, height: 1.4 };
    let refix = job(&export).fixed_framing(past, wider, fit.height);
    assert_eq!(refix, ExportEvent::Refix(Place { height: 900.0 / fit.height, ..opened }), "zooming out past the view moves the framing's own camera");
    export.step(refix);
    assert_eq!((job(&export).framed.place.map(|place| place.height), job(&export).config.crop), (Some(900.0 / fit.height), fit));
    assert!(job(&export).framing_changed());
    export.step(ExportEvent::ResetFraming);
    assert_eq!((job(&export).framed.place, job(&export).config.crop), (Some(opened), fit), "Reset Framing returns to the opened view");
    assert!(!job(&export).framing_changed());
}

#[test]
fn a_framing_s_thumbnail_is_a_still_of_that_camera_at_its_date() {
    let place = Place { x: 2775.0, z: 1240.0, height: 380.0 };
    let mut export = Export::default();
    export.step(configure(0));
    export.step(ExportEvent::Camera(CameraSpec { mode: CameraMode::Scripted, framings: vec![KeyFraming { hour: 120, place }], ..CameraSpec::default() }));
    let Exporting::Configuring { job, .. } = export.state() else { panic!("configuring") };
    let still = job.thumb(&job.framed.camera.framings[0]);
    assert_eq!((still.config.output, still.config.at, [still.config.width, still.config.height]), (Output::Picture, 120.0, crate::export::THUMB_SIZE));
    assert_eq!((still.framed.camera.mode, still.framed.place, still.config.date_stamp), (CameraMode::Fixed, Some(place), false), "the row shows the framing's own camera, with no chrome");
    assert_eq!(still.framed.layout.template, Template::MapOnly);
    assert_eq!(still.config.check(still.extent), Ok(()));
}

#[test]
fn continuous_seeking_lets_a_running_preview_finish_and_coalesces_to_the_latest_hour() {
    let mut export = Export::default();
    export.step(configure(0));
    export.step(ExportEvent::Seek(20));
    let [ExportEffect::RenderPreview { token: first, ref job }] = export.step(ExportEvent::Preview).effects()[..] else { panic!("first preview") };
    assert_eq!(job.preview_hour(), 20);

    for hour in [40, 80, 120] {
        assert_eq!(export.step(ExportEvent::Seek(hour)), Outcome::none());
        assert!(matches!(export.state(), Exporting::Configuring { preview: Preview::Rendering(token), .. } if *token == first), "seeking to {hour} keeps the compatible in-flight render");
    }

    let [ExportEffect::RenderPreview { token: second, ref job }] = export.step(ExportEvent::PreviewShown { token: first }).effects()[..] else {
        panic!("finishing the first render accepts it and immediately starts one coalesced render for the latest hour")
    };
    assert_ne!(second, first);
    assert_eq!(job.preview_hour(), 120);

    export.step(ExportEvent::Seek(200));
    export.step(ExportEvent::Seek(120));
    assert_eq!(export.step(ExportEvent::PreviewShown { token: second }), Outcome::none(), "seeking away and back to the rendered hour finishes without a redundant render");
    assert!(matches!(export.state(), Exporting::Configuring { preview: Preview::Shown, .. }));

    export.step(ExportEvent::Seek(260));
    let [ExportEffect::RenderPreview { token: third, .. }] = export.step(ExportEvent::Preview).effects()[..] else { panic!("third preview") };
    export.step(ExportEvent::Edit(ExportConfig { fps: Fps::Thirty, ..ExportConfig::new(EXTENT) }));
    assert!(matches!(export.state(), Exporting::Configuring { preview: Preview::Stale, .. }), "an incompatible edit invalidates the running render");
    assert_eq!(export.step(ExportEvent::PreviewShown { token: third }), Outcome::Ignored(Ignored::Stale));
}
