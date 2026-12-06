use std::collections::BTreeMap;

use crate::check::{token, Explore};
use crate::document::{Persisted, SaveEffect, SaveEvent, WriteStatus};
use crate::machine::{Machine, Outcome};
use crate::settings::{CatalogueLook, CatalogueView, GalleryColumns, Settings, Theme, ThemeEditor, ThemeEffect, ThemeEvent, NAME_A_THEME};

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
fn the_catalogue_reopens_in_the_view_last_used_and_older_settings_open_it_as_a_list() {
    let mut value = Settings::default();
    value.catalogue = CatalogueView { look: CatalogueLook::Gallery, columns: GalleryColumns::Three };
    let text = serde_json::to_string(&crate::document::Stored(value.clone())).unwrap();
    let restored: crate::document::Stored<Settings> = serde_json::from_str(&text).unwrap();
    assert_eq!(restored.0.catalogue, value.catalogue);
    let older = text.replacen(",\"catalogue\":{\"look\":\"Gallery\",\"columns\":\"Three\"}", "", 1);
    assert_ne!(older, text, "the catalogue view is written with the settings");
    let restored: crate::document::Stored<Settings> = serde_json::from_str(&older).unwrap();
    assert_eq!(restored.0.catalogue, CatalogueView { look: CatalogueLook::List, columns: GalleryColumns::Two }, "settings saved before the gallery open the catalogue as a list");
}

#[test]
fn a_contrast_of_100_saved_before_version_2_reads_as_75_and_a_100_chosen_since_is_kept() {
    use crate::document::{Document, Stored};
    let at = |contrast: f32| Settings { appearance: crate::settings::Appearance { contrast, ..Settings::default().appearance }, ..Settings::default() };
    let written = |value: &Settings, version: u32| serde_json::to_string(&Stored(value.clone())).unwrap().replacen(&format!("\"version\":{}", Settings::VERSION), &format!("\"version\":{version}"), 1);
    let read = |text: &str| serde_json::from_str::<Stored<Settings>>(text).unwrap().0;
    assert_eq!(read(&written(&at(100.0), 1)), Settings::default(), "the old default of 100 becomes the new default of 75");
    assert_eq!(read(&written(&at(90.0), 1)).appearance.contrast, 90.0, "any other saved contrast is kept");
    let mut slot = Persisted::loaded(read(&written(&at(100.0), 1)));
    let [SaveEffect::Write { document, .. }] = &slot.step(SaveEvent::Change(at(100.0))).effects()[..] else { panic!("choosing 100 again writes") };
    let saved = serde_json::to_string(document).unwrap();
    assert!(saved.starts_with("{\"version\":2,"), "{saved}");
    assert_eq!(read(&saved).appearance.contrast, 100.0, "a 100 chosen after the change is kept");
    let restored = crate::notice::restored::<Settings>(Ok(crate::notice::Version { version: 1 }), || serde_json::from_str(&written(&at(100.0), 1)).map_err(|e| e.to_string()));
    assert_eq!(restored, crate::notice::Restored::Read(Settings::default()), "the start-up restore reads version 1");
    let older = crate::notice::restored::<Settings>(Ok(crate::notice::Version { version: 0 }), || unreachable!("version 0 is refused before it is read"));
    assert_eq!(older, crate::notice::Restored::Unreadable(crate::notice::Unreadable::UnknownVersion(0)));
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

#[test]
fn fonts_per_role_persist_reset_one_role_or_all_and_name_the_family_each_role_draws() {
    use crate::settings::{FontRole, Typography};
    let defaults = Settings::default();
    assert_eq!(defaults.drawn_families(), [None, None, None, None], "the defaults draw Inter everywhere");
    assert!(!defaults.typography_changed() && FontRole::ALL.iter().all(|&role| !defaults.role_changed(role)));
    let chosen = defaults.with_font(FontRole::Interface, " Segoe UI ").with_size(FontRole::Interface, 20).with_font(FontRole::Tables, "Consolas").with_size(FontRole::Display, 12).with_size(FontRole::Tables, 9);
    assert_eq!((chosen.fonts.interface.as_str(), chosen.typography.interface_size, chosen.typography.display_size), ("Segoe UI", 20, 12));
    assert_eq!(chosen.typography.size(FontRole::Tables), None, "tables have no size of their own");
    let interface = Some("Segoe UI".to_owned());
    assert_eq!(chosen.drawn_families(), [interface.clone(), interface, Some("Consolas".into()), None], "headings inherit the interface family, tables keep their own");
    let mut slot = Persisted::loaded(defaults.clone());
    let [SaveEffect::Write { token, document }] = &slot.step(SaveEvent::Change(chosen.clone())).effects()[..] else { panic!("one write") };
    let text = serde_json::to_string(document).unwrap();
    slot.step(SaveEvent::Written(*token));
    let restored: crate::document::Stored<Settings> = serde_json::from_str(&text).unwrap();
    assert_eq!(restored.0, chosen, "fonts and sizes survive a save and a restart");
    let mut advanced = chosen.with_font(FontRole::Diagnostics, "Cascadia Mono").with_size(FontRole::Diagnostics, 9);
    assert_eq!((advanced.drawn_families()[3].as_deref(), advanced.drawn_diagnostics_size()), (None, Typography::default().diagnostics_size), "diagnostics apply only with Advanced on, as before");
    advanced.typography.advanced = true;
    assert_eq!((advanced.drawn_families()[3].as_deref(), advanced.drawn_diagnostics_size()), (Some("Cascadia Mono"), 9));
    let one = advanced.with_role_reset(FontRole::Interface);
    assert_eq!((one.fonts.interface.as_str(), one.typography.interface_size), ("", Typography::default().interface_size));
    assert_eq!((one.fonts.tables.as_str(), one.typography.display_size, one.typography.diagnostics_size), ("Consolas", 12, 9), "resetting one role leaves the others");
    assert!(!one.role_changed(FontRole::Interface) && one.role_changed(FontRole::Display));
    let all = advanced.with_typography_reset();
    assert_eq!((all.fonts.clone(), all.typography), (crate::settings::Fonts::default(), Typography { advanced: true, ..Typography::default() }), "every font, size and wrap returns to its default; Advanced stays open");
    assert!(!all.typography_changed());
    let mut wrap = defaults.clone();
    wrap.typography.word_wrap = false;
    assert!(wrap.typography_changed() && !wrap.with_typography_reset().typography_changed());
    let mut too_big = defaults;
    too_big.typography.interface_size = 21;
    assert_eq!(crate::document::Document::check(&too_big), Err(crate::machine::Refusal::new("The interface text size runs from 12 to 20.")));
}
