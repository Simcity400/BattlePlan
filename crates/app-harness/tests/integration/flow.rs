use app_harness::flow_page::{self, SHAPES};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;

#[test]
fn the_flow_page_steps_every_view_and_keeps_what_did_not_change() {
    let text = TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = widget_core::Ctx::new(&tokens, &styles, &text, app_harness::ctx_revision(Mode::Dark, 1.0)).with_art(&app_harness::family_page::Flags);
    for shape in SHAPES {
        let mut live = flow_page::FlowLive::new(shape, shape.size());
        let clock = widget_core::Clock::still(0.0);
        let h = f64::from(flow_page::hour());
        let (first, _) = live.step(&cx, h, &clock, scene_marks::Fades::NONE, false);
        let (again, rebuilt) = live.step(&cx, h, &clock, scene_marks::Fades::NONE, false);
        assert!(first.bytes() > 0, "{}", shape.name());
        assert!(!rebuilt && again.bytes() == 0, "{}: a frame inside the same reading patches nothing ({} bytes)", shape.name(), again.bytes());
        let (later, _) = live.step(&cx, h + 240.0, &clock, scene_marks::Fades::NONE, false);
        assert!(later.bytes() > 0, "{}: the next reading changes the picture", shape.name());
    }
}
