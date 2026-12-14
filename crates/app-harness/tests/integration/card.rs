use app_harness::card_page::{CARDS, CardPage, focus_view};
use app_harness::family_page::JAN_1936;
use app_harness::page::PageConfig;
use scene_text::TextSystem;

#[test]
fn the_card_page_steps_every_view_and_keeps_its_rows_between_frames() {
    let text = TextSystem::bundled_only();
    let mut page = CardPage::new(PageConfig { size: (1500, 700), scale: 1.0, hours_per_second: 0.25, ..PageConfig::default() });
    let mut first = 0;
    let stats = page.step(1.0 / 60.0, &text, |_, _, p| first += p.bytes());
    assert_eq!(stats.rebuilt, CARDS.len());
    assert!(first > 0);
    let mut later = 0;
    let _ = page.step(1.0 / 60.0, &text, |_, _, p| later += p.bytes());
    assert!(later < first / 4, "a frame inside the same reading patches little: {later} of {first}");
}

#[test]
fn the_national_focus_view_is_declared_with_the_builder() {
    let m = focus_view(JAN_1936 + 2000);
    assert_eq!(m.rows.len(), 4, "current focus, one dated completion, the undated heading and its completion");
}
