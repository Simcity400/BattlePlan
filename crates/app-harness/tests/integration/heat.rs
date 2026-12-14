use scene_style::RampKind;

#[test]
fn the_heat_ramps_are_the_renderer_ramps_the_page_registers() {
    assert_eq!(widget_core::paint::ramp_id(RampKind::Sequential), app_harness::page::SEQUENTIAL);
    assert_eq!(widget_core::paint::ramp_id(RampKind::Diverging), app_harness::page::DIVERGING);
}
