use std::collections::BTreeMap;

use crate::check::{token, Explore};
use crate::document::{Persisted, SaveEffect, SaveEvent, WriteStatus};
use crate::machine::{Machine, Outcome};
use crate::settings::{Settings, Theme, ThemeEditor, ThemeEffect, ThemeEvent, NAME_A_THEME};

fn theme(id: &str, name: &str, accent: &str) -> Theme {
    Theme { id: id.into(), name: name.into(), dark: BTreeMap::from([("accent".into(), accent.into())]), light: BTreeMap::new() }
}

fn settings(n: u32) -> Settings {
    let mut value = Settings::default();
    value.appearance.contrast = [100.0, 75.0, 50.0, 20.0][n as usize % 4];
    value.sidebar.shown = n / 4 % 2 == 0;
    value
}

#[test]
fn settings_round_trip_and_refuse_an_unknown_version() {
    let mut value = Settings::default().with_theme(theme("dusk", "Dusk", "#ff8800"), None);
    value.folders.recordings = Some("recordings".into());
    super::document::unknown_version_is_refused_by_name(value);
}

#[test]
fn a_settings_document_holding_dropped_appearance_fields_restores_without_them() {
    let value = Settings::default();
    let text = serde_json::to_string(&crate::document::Stored(value.clone())).unwrap();
    let old = text.replacen("\"chart_motion\":", "\"header_flag\":\"Large\",\"country_colours\":\"Fixed\",\"chart_motion\":", 1);
    assert_ne!(old, text);
    let restored: crate::document::Stored<Settings> = serde_json::from_str(&old).unwrap();
    assert_eq!(restored.0, value);
}

#[test]
fn settings_writes_keep_the_newest_value_refuse_bad_ones_and_never_stick() {
    Explore::<Persisted<Settings>> {
        seed: 0x5e77_1495,
        cases: 384,
        start: || Persisted::loaded(Settings::default()),
        decode: |slot, choice, pick| match choice % 5 {
            0 | 1 => SaveEvent::Change(settings(pick)),
            2 => SaveEvent::Retry,
            3 => SaveEvent::Written(token(&slot.awaiting(), pick)),
            _ => SaveEvent::NotWritten(token(&slot.awaiting(), pick), "Access is denied.".into()),
        },
        users: |_| vec![SaveEvent::Retry],
        holds: |slot| crate::document::Document::check(slot.value()).unwrap(),
    }
    .run();
}

#[test]
fn a_switch_flipped_twice_while_saving_ends_on_the_newest_value() {
    let mut slot = Persisted::loaded(Settings::default());
    let on = |shown| Settings { sidebar: crate::settings::Sidebar { shown, ..Settings::default().sidebar }, ..Settings::default() };
    let [SaveEffect::Write { token, .. }] = slot.step(SaveEvent::Change(on(false))).effects()[..] else { panic!() };
    slot.step(SaveEvent::Change(on(true)));
    let rewrite = slot.step(SaveEvent::Written(token)).effects();
    assert!(matches!(&rewrite[..], [SaveEffect::Write { document, .. }] if document.0 == on(true)), "the disk holds the older value, so the newest is written next");
    let [SaveEffect::Write { token, .. }] = rewrite[..] else { panic!() };
    slot.step(SaveEvent::Written(token));
    assert_eq!((slot.status(), slot.value().sidebar.shown), (WriteStatus::Saved, true));
    let mut bad = Settings::default();
    bad.appearance.radius = 30.0;
    assert_eq!(slot.step(SaveEvent::Change(bad)), Outcome::refuse("Corner radius runs from 0 to 18."));
}

#[test]
fn the_theme_editor_holds_one_draft_and_saves_only_a_change() {
    Explore::<ThemeEditor> {
        seed: 0x7e3e_0001,
        cases: 256,
        start: || ThemeEditor::Closed,
        decode: |_, choice, pick| match choice % 4 {
            0 => ThemeEvent::Begin { base: (pick % 2 == 0).then(|| theme("dusk", "Dusk", "#111111")), draft: theme("dusk", "Dusk", "#111111") },
            1 => ThemeEvent::Edit(theme("dusk", ["Dusk", "Dawn", " "][pick as usize % 3], ["#111111", "#222222"][pick as usize / 3 % 2])),
            2 => ThemeEvent::Save,
            _ => ThemeEvent::Cancel,
        },
        users: |_| vec![ThemeEvent::Cancel],
        holds: |editor| assert_eq!(editor.unsaved().is_some(), matches!(editor, ThemeEditor::Editing { base, draft } if base.as_ref() != Some(draft))),
    }
    .run();
    let mut editor = ThemeEditor::Closed;
    editor.step(ThemeEvent::Begin { base: Some(theme("dusk", "Dusk", "#111111")), draft: theme("dusk", "Dusk", "#111111") });
    editor.step(ThemeEvent::Edit(theme("dusk", " ", "#222222")));
    assert_eq!(editor.step(ThemeEvent::Save), Outcome::refuse(NAME_A_THEME));
    editor.step(ThemeEvent::Edit(theme("dusk", "Dawn", "#222222")));
    assert_eq!(editor.unsaved(), Some("Dawn"));
    assert_eq!(editor.step(ThemeEvent::Save).effects(), [ThemeEffect::Save { theme: theme("dusk", "Dawn", "#222222"), replacing: Some("dusk".into()) }]);
}
