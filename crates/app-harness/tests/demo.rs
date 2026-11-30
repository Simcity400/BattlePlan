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
