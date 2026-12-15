use app_harness::page::PageConfig;
use app_harness::timeline_page::{TIMELINES, TimelinePage};
use scene_text::TextSystem;

#[test]
fn the_timeline_page_steps_every_view_and_keeps_its_lanes_between_frames() {
    let text = TextSystem::bundled_only();
    let mut page = TimelinePage::new(PageConfig { size: (1500, 700), scale: 1.0, hours_per_second: 0.25, ..PageConfig::default() });
    let mut first = 0;
    let stats = page.step(1.0 / 60.0, &text, |_, _, p| first += p.bytes());
    assert_eq!(stats.rebuilt, TIMELINES.len());
    assert!(first > 0);
    let mut later = 0;
    let _ = page.step(1.0 / 60.0, &text, |_, _, p| later += p.bytes());
    assert!(later < first / 4, "a frame inside the same reading patches little: {later} of {first}");
}
