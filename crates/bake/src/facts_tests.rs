use std::path::PathBuf;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let path = std::env::temp_dir().join(format!("bake-facts-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    Dir(path)
}

const NAMES: (&str, &str) = ("localisation/english/zz_l_english.yml", "\u{feff}l_english:\n ZZA:0 \"Zedland\"\n");

#[test]
fn facts_with_no_folders_are_the_recordings_own() {
    dashboard_base::test_fixtures::game::enter();
    let root = dir("no-folders");
    let (path, options) = dashboard_base::test_fixtures::recording_with_facts(&root.0, &[NAMES]);
    let without = crate::open_with(&path, &crate::Inputs { content_cache: root.0.join("bake-content"), ..crate::Inputs::default() }).unwrap();
    let source = &without.source;
    let installed = dashboard_base::products::LoadContext { content: Some(dashboard_base::products::ContentOptions { allow_unverified: false, ..options }) };
    let facts = source.in_scope(|| dataset::Facts {
        identities: std::sync::Arc::new(dashboard_world::datasets::identities(source, &installed, without.branch)),
        groups: std::sync::Arc::new(dashboard_land::products::army::groups(source, &installed)),
    });
    let language = dashboard_base::content::recorded_language(source.replay_ref());
    assert!(without.recording.content.is_some(), "a bake with no game folder keys the recording's facts");
    assert_eq!(without.recording.content, Some((crate::facts_key(&facts, &language), language)), "and they are the facts read with the game folder chosen");
}
