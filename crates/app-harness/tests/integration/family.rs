use app_harness::ctx_revision;
use scene_style::Mode;

#[test]
fn contexts_for_different_themes_or_scales_have_different_revisions() {
    let built = [(Mode::Dark, 1.0), (Mode::Light, 1.0), (Mode::Dark, 1.5), (Mode::Light, 1.5)].map(|(mode, scale)| ctx_revision(mode, scale));
    let distinct: std::collections::HashSet<u64> = built.into_iter().collect();
    assert_eq!(distinct.len(), built.len());
    assert_eq!(ctx_revision(Mode::Light, 1.5), built[3], "the same theme and scale promise the same drawing inputs");
}
