use app_harness::family_page::FamilyPage;
use app_harness::page::{DemoPage, PageConfig};
use scene_text::TextSystem;

fn small(family: bool) -> PageConfig {
    PageConfig { size: (1920, 1080), scale: 1.0, family, ..PageConfig::default() }
}

#[test]
fn figures_sample_the_game_hour_at_their_tick() {
    let text = TextSystem::bundled_only();
    let cfg = small(false);
    let mut page = DemoPage::new(cfg);
    for _ in 0..10 {
        page.step(1.0 / 60.0, &text, |_, _, _| {});
    }
    let hours: Vec<i32> = page.widgets.iter().flat_map(|w| w.scene.semantics()).filter_map(|n| n.hour).collect();
    assert!(!hours.is_empty());
    let now = page.hour;
    assert!(hours.iter().all(|&h| f64::from(h) <= now && now - f64::from(h) < cfg.hours_per_second), "figures sampled hours {hours:?} at game hour {now}");
}

#[test]
fn the_family_page_reports_the_bytes_and_rebuilds_it_measures() {
    let text = TextSystem::bundled_only();
    let mut page = FamilyPage::new(small(true));
    let s = page.step(1.0 / 60.0, &text, |_, _, _| {});
    assert!(s.patch_bytes > 0);
    assert_eq!(s.family_bytes.iter().map(|f| f.0).sum::<usize>(), s.patch_bytes, "patch bytes by family");
    assert_eq!(s.rebuilt, page.widgets.len(), "every widget builds its first picture");
}

#[test]
fn immediate_presentation_advances_by_the_time_that_passed() {
    use app_harness::present::{Pace, Pacer};
    let mut pacer = Pacer::new(false);
    let mut played = 0.0;
    for k in 1..=120 {
        if let Pace::Step { dt, .. } = pacer.pace(f64::from(k) / 120.0) {
            played += dt;
        }
    }
    assert!((played - 1.0).abs() < 1e-9, "one second at 120 pictures a second played {played} seconds");
}

#[test]
fn each_surface_failure_takes_its_own_path_and_a_persistent_loss_ends_the_run() {
    use app_harness::present::{Acquired, SurfaceAction, SurfaceState};
    let mut s = SurfaceState::default();
    let seen: Vec<SurfaceAction> = [
        Acquired::Outdated,
        Acquired::Timeout,
        Acquired::Occluded,
        Acquired::Suboptimal,
        Acquired::Lost,
        Acquired::Frame,
        Acquired::Lost,
        Acquired::Lost,
        Acquired::Validation,
    ]
    .into_iter()
    .map(|a| s.after(a))
    .collect();
    assert_eq!(
        seen,
        [
            SurfaceAction::Reconfigure,
            SurfaceAction::Skip,
            SurfaceAction::Skip,
            SurfaceAction::DrawThenReconfigure,
            SurfaceAction::Recreate,
            SurfaceAction::Draw,
            SurfaceAction::Recreate,
            SurfaceAction::End("surface lost"),
            SurfaceAction::End("surface validation error"),
        ]
    );
}

#[test]
fn a_lost_surface_is_recreated_once_until_a_picture_reaches_the_screen() {
    use app_harness::present::{Acquired, SurfaceAction, SurfaceState};
    let mut s = SurfaceState::default();
    let seen: Vec<SurfaceAction> = [Acquired::Lost, Acquired::Timeout, Acquired::Lost].into_iter().map(|a| s.after(a)).collect();
    assert_eq!(seen, [SurfaceAction::Recreate, SurfaceAction::Skip, SurfaceAction::End("surface lost")]);
}

#[test]
fn fifo_playback_starts_at_elapsed_zero() {
    use app_harness::present::{Pace, Pacer};
    assert_eq!(Pacer::new(true).pace(0.0), Pace::Step { dt: 0.0, skipped: 0 }, "the first due attempt advanced playback before any time passed");
}

#[test]
fn an_unsupported_present_mode_is_named() {
    use app_harness::present::present_mode;
    use wgpu::PresentMode::{Fifo, Immediate};
    assert!(present_mode(false, &[Fifo]).is_err(), "immediate was requested of a surface that offers only FIFO");
    assert_eq!(present_mode(false, &[Fifo, Immediate]), Ok(Immediate));
    assert_eq!(present_mode(true, &[Fifo]), Ok(Fifo));
}

#[test]
fn a_crop_outside_the_target_is_refused() {
    let shot = app_harness::Shot { width: 100, height: 100, rgba: vec![0; 100 * 100 * 4] };
    assert!(shot.crop(99, 0, 2, 1).is_err(), "a crop past the right edge took a pixel from the next row");
    assert!(shot.crop(0, 99, 1, 2).is_err() && shot.crop(0, 0, 0, 1).is_err());
    assert_eq!(shot.crop(99, 99, 1, 1).map(|c| c.rgba.len()), Ok(4));
}

#[test]
fn the_demo_fails_by_name_when_its_stats_cannot_be_written() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_scene-demo"))
        .args(["--size", "320x180", "--scale", "1", "--seconds", "0.2", "--hold", "0", "--page", "family", "--stats"])
        .arg(std::env::temp_dir())
        .output()
        .expect("the demo runs");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success() && !said.contains("DONE"), "an unwritable stats path ended {:?} and said {said}", out.status);
}

#[test]
fn the_bench_requires_a_positive_count_and_prints_only_what_it_measured() {
    let run = |args: &[&str]| std::process::Command::new(env!("CARGO_BIN_EXE_scene-shot")).args(args).output().expect("scene-shot runs");
    let zero = run(&["--size", "320x180", "--scale", "1", "--bench", "0"]);
    assert!(!zero.status.success(), "--bench 0 printed a result without measuring");
    let family = run(&["--size", "320x180", "--scale", "1", "--page", "family", "--bench", "1"]);
    let said = String::from_utf8_lossy(&family.stdout);
    assert!(family.status.success() && !said.contains("layout+build"), "the family bench printed phases it never measured: {said}");
}

#[test]
fn a_picture_that_cannot_be_written_is_a_failure() {
    struct Full;
    impl std::io::Write for Full {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("the volume is full"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("the volume is full"))
        }
    }
    let shot = app_harness::Shot { width: 4, height: 4, rgba: vec![7; 64] };
    assert!(shot.png_into(Full).is_err(), "a picture that never reached the volume was reported written");
}

#[test]
fn the_screenshot_tool_refuses_outputs_that_share_a_path() {
    let dir = std::env::temp_dir().join(format!("bp-scene-shot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    let out = dir.join("sample.json");
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_scene-shot")).args(["--text-sample", "dark", "--out"]).arg(&out).output().expect("scene-shot runs");
    let written = out.exists();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!run.status.success() && !written, "the picture and its layout were both written to {}", out.display());
}

#[test]
fn intervals_from_fewer_than_two_pictures_are_unavailable() {
    use app_harness::present::interval_summary;
    assert_eq!(interval_summary(&mut []), None, "no interval was reported as zero");
    assert_eq!(interval_summary(&mut [16.0, 17.0]).map(|s| s[3]), Some(17.0));
}

#[test]
fn the_demo_refuses_a_present_mode_it_does_not_know() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_scene-demo"))
        .args(["--size", "320x180", "--scale", "1", "--seconds", "0.2", "--hold", "0", "--page", "family", "--present", "mailbox"])
        .output()
        .expect("the demo runs");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success() && said.contains("mailbox"), "--present mailbox ended {:?} and said {said}", out.status);
}

#[test]
fn the_screenshot_tool_refuses_a_layout_named_sample_upper_json_over_its_picture() {
    let dir = std::env::temp_dir().join(format!("bp-scene-shot-case-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    std::fs::write(dir.join("probe.txt"), b"x").expect("a probe file");
    let folds_case = dir.join("PROBE.TXT").exists();
    let out = dir.join("sample.JSON");
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_scene-shot")).args(["--text-sample", "dark", "--out"]).arg(&out).output().expect("scene-shot runs");
    let picture = std::fs::read(&out).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    if folds_case {
        assert!(!run.status.success(), "the layout was written over the picture under another spelling");
        assert!(picture.starts_with(b"\x89PNG"), "the picture was overwritten");
    } else {
        assert!(run.status.success() && picture.starts_with(b"\x89PNG"), "two distinct files were refused: {}", String::from_utf8_lossy(&run.stderr));
    }
}
