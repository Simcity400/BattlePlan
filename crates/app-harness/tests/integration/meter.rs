use app_harness::meter_page::{METERS, MeterPage};
use app_harness::page::PageConfig;
use scene_text::TextSystem;

#[test]
fn the_meter_page_steps_every_view_and_keeps_its_rows_between_frames() {
    let text = TextSystem::bundled_only();
    let mut page = MeterPage::new(PageConfig { size: (1500, 700), scale: 1.0, hours_per_second: 0.25, ..PageConfig::default() });
    let mut first = 0;
    let stats = page.step(1.0 / 60.0, &text, |_, _, p| first += p.bytes());
    assert_eq!(stats.rebuilt, METERS.len());
    assert!(first > 0);
    let mut later = 0;
    let _ = page.step(1.0 / 60.0, &text, |_, _, p| later += p.bytes());
    assert!(later < first / 4, "a frame inside the same reading patches little: {later} of {first}");
}

