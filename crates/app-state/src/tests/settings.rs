use crate::check::{token, Explore};
use crate::document::{Persisted, SaveEffect, SaveEvent, WriteStatus};
use crate::machine::{Machine, Outcome};
use crate::settings::{CatalogueLook, CatalogueView, GalleryColumns, Half, Settings, Theme, ThemeEditor, ThemeEffect, ThemeEvent, NAME_A_THEME};

fn theme(id: &str, name: &str, accent: &str) -> Theme {
    let mut theme = crate::look::built_in_theme(crate::look::reference());
    theme.id = id.into();
    theme.name = name.into();
    theme.dark.accent = accent.into();
    theme
}

fn settings(n: u32) -> Settings {
    let mut value = Settings::default();
    value.typography.size = [16, 12, 20, 18][n as usize % 4];
    value.sidebar.shown = n / 4 % 2 == 0;
    value
}

#[test]
fn settings_round_trip_and_refuse_an_unknown_version() {
    let mut value = Settings::default().with_theme(theme("dusk", "Dusk", "#ff8800"), None);
    value.folders.game = Some("game".into());
    super::document::unknown_version_is_refused_by_name(value);
}

#[test]
fn the_recordings_and_user_folders_live_in_the_shared_store_and_leave_the_settings_file() {
    let mut value = Settings::default();
    value.folders = crate::settings::Folders { game: Some(r"C:\Game".into()), user: Some(r"C:\User".into()), recordings: Some(r"D:\Recordings".into()) };
    let text = serde_json::to_string(&crate::document::Stored(value)).unwrap();
    assert!(text.contains("\"game\"") && !text.contains("\"user\"") && !text.contains("\"recordings\""), "{text}");
    let older = text.replacen("\"game\":", "\"user\":\"/old\",\"recordings\":\"/library\",\"game\":", 1);
    let restored: crate::document::Stored<Settings> = serde_json::from_str(&older).unwrap();
    assert_eq!((restored.0.folders.user, restored.0.folders.recordings), (None, None), "an older file’s folders are read only by the shared store’s migration");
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
fn settings_saved_before_themes_held_their_style_read_with_the_dark_theme_chosen_and_the_text_size_kept() {
    use crate::document::{Document, Stored};
    let old = r##"{"version":2,"document":{"appearance":{"scheme":"System","dark_theme":"theme-1","light_theme":"battleplan","contrast":90.0,"glass":60.0,"chrome_glass":70.0,"radius":4.0,"motion":"Full","chart_motion":"Snappy","frame_rate":"Thirty","backdrop":{"kind":"Ambient","dim":55,"blur":0},"workspace_backdrop":null},"fonts":{"interface":"Segoe UI","display":"","tables":"","diagnostics":""},"typography":{"advanced":false,"interface_size":18,"display_size":14,"diagnostics_size":12,"smoothing":true,"word_wrap":false},"sidebar_icons":{},"widget_icons":{},"themes":[{"id":"theme-1","name":"Dusk","dark":{"canvas":"#101010","accent":"#ff8800","glow":"#ff8800"},"light":{"canvas":"#fafafa","accent":"#aa5500","glow":"#aa5500"}}],"sidebar":{"shown":true,"width":232,"library_open":true},"folders":{"game":null,"user":null,"recordings":null},"map":{"vsync":true,"interface_scale":100,"map_scale":100,"frame_limit":null,"fog":true,"diagnostics":false,"muted":false},"channel":"Stable","export_backend":"Auto"}}"##;
    let read = serde_json::from_str::<Stored<Settings>>(old).unwrap().0;
    assert_eq!(read.appearance.theme, "theme-1", "the dark scheme's theme is the one theme now");
    assert_eq!((read.appearance.chart_motion, read.typography.size, read.typography.word_wrap), (crate::settings::ChartMotion::Snappy, 18, false));
    assert!(!read.show_hidden, "settings saved before hidden game content could be shown keep it hidden");
    let dusk = &read.themes[0];
    assert_eq!((dusk.dark.accent.as_str(), dusk.dark.contrast, *dusk.style.clone()), ("#ff8800", crate::look::REFERENCE_CONTRAST, crate::settings::ThemeStyle::default()), "an older theme reads with the reference contrast and style");
    assert!(dusk.dark.colours.is_empty() && dusk.light.series.is_empty());
    assert_eq!(read.check(), Ok(()));
    let saved = serde_json::to_string(&Stored(read.clone())).unwrap();
    assert!(saved.starts_with(&format!("{{\"version\":{},", Settings::VERSION)), "{saved}");
    assert_eq!(serde_json::from_str::<Stored<Settings>>(&saved).unwrap().0, read);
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
    bad.typography.size = 30;
    assert_eq!(slot.step(SaveEvent::Change(bad)), Outcome::refuse("The text size runs from 12 to 20."));
}

#[test]
fn the_theme_editor_holds_one_draft_and_saves_only_a_change() {
    Explore::<ThemeEditor> {
        seed: 0x7e3e_0001,
        cases: 256,
        start: || ThemeEditor::Closed,
        decode: |_, choice, pick| match choice % 5 {
            0 => ThemeEvent::Begin { base: (pick % 2 == 0).then(|| theme("dusk", "Dusk", "#111111")), draft: theme("dusk", "Dusk", "#111111"), half: [Half::Dark, Half::Light][pick as usize % 2] },
            1 => ThemeEvent::Edit(theme("dusk", ["Dusk", "Dawn", " "][pick as usize % 3], ["#111111", "#222222"][pick as usize / 3 % 2])),
            2 => ThemeEvent::Save,
            3 => ThemeEvent::Half([Half::Dark, Half::Light][pick as usize % 2]),
            _ => ThemeEvent::Cancel,
        },
        users: |_| vec![ThemeEvent::Cancel],
        holds: |editor| assert_eq!(editor.unsaved().is_some(), matches!(editor, ThemeEditor::Editing { base, draft, .. } if base.as_ref() != Some(draft))),
    }
    .run();
    let mut editor = ThemeEditor::Closed;
    editor.step(ThemeEvent::Begin { base: Some(theme("dusk", "Dusk", "#111111")), draft: theme("dusk", "Dusk", "#111111"), half: Half::Dark });
    assert_eq!((editor.step(ThemeEvent::Half(Half::Light)).applied(), editor.half()), (true, Some(Half::Light)), "the half being edited changes and nothing is unsaved by it");
    assert_eq!(editor.unsaved(), None);
    editor.step(ThemeEvent::Edit(theme("dusk", " ", "#222222")));
    assert_eq!(editor.step(ThemeEvent::Save), Outcome::refuse(NAME_A_THEME));
    let mut clear = theme("dusk", "Dawn", "#222222");
    clear.style.backdrop = crate::settings::Backdrop::Clear;
    editor.step(ThemeEvent::Edit(clear));
    assert_eq!(editor.step(ThemeEvent::Save), Outcome::refuse(crate::settings::CLEAR_NOT_AVAILABLE), "a theme is never saved with a clear backdrop it can't draw");
    editor.step(ThemeEvent::Edit(theme("dusk", "Dawn", "#222222")));
    assert_eq!(editor.unsaved(), Some("Dawn"));
    assert_eq!(editor.step(ThemeEvent::Save).effects(), [ThemeEffect::Save { theme: theme("dusk", "Dawn", "#222222"), replacing: Some("dusk".into()) }]);
}

#[test]
fn a_theme_s_style_round_trips_and_is_refused_by_name_outside_what_the_app_draws() {
    use crate::document::{Document, Stored};
    use crate::settings::{Backdrop, Corner, CornerRole, Panels, Pattern};
    let mut atlas = crate::look::built_in_theme(crate::look::built_in("atlas").unwrap());
    atlas.id = "theme-1".into();
    atlas.name = "Atlas Copy".into();
    atlas.style.backdrop = Backdrop::Image("abc.png".into());
    atlas.dark.colours.insert("negative".into(), "rgba(200,40,40,0.9)".into());
    atlas.light.series.insert(19, "#123456".into());
    assert_eq!((atlas.style.pattern, atlas.style.panels, atlas.style.fonts.titles.as_str()), (Pattern::Contours, Panels::Flat, "Fraunces"));
    let value = Settings::default().with_theme(atlas.clone(), None);
    let text = serde_json::to_string(&Stored(value.clone())).unwrap();
    assert_eq!(serde_json::from_str::<Stored<Settings>>(&text).unwrap().0, value);
    let refused = |edit: &dyn Fn(&mut Theme)| {
        let mut bad = atlas.clone();
        edit(&mut bad);
        Settings::default().with_theme(bad, None).check().unwrap_err().0
    };
    assert_eq!(refused(&|theme| theme.style.glass = 20), "The theme “Atlas Copy”: glass runs from 40 to 100");
    assert_eq!(refused(&|theme| theme.style.corners.scale = 201), "The theme “Atlas Copy”: the corner scale runs from 0% to 200%");
    assert_eq!(refused(&|theme| theme.style.corners = theme.style.corners.with(CornerRole::Chip, Corner::Points(29))), "The theme “Atlas Copy”: Chips And Buttons corners run from 0 to 28 points, or round");
    assert_eq!(value.without_theme("theme-1").themes, Vec::new());
    let chosen = Settings { appearance: crate::settings::Appearance { theme: "theme-1".into(), ..value.appearance.clone() }, ..value };
    assert_eq!(chosen.without_theme("theme-1").appearance.theme, crate::settings::DEFAULT_THEME, "deleting the chosen theme goes back to BattlePlan");
}

#[test]
fn a_version_5_document_reads_with_no_key_overrides_and_saves_only_the_overrides() {
    use crate::document::{Document, Stored};
    use crate::keys::{self, Action, GameDefaults};
    let text = serde_json::to_string(&Stored(Settings::default())).unwrap();
    assert!(!text.contains("\"keys\""), "no overrides, no keys field: {text}");
    let older = text.replacen(&format!("\"version\":{}", Settings::VERSION), "\"version\":5", 1);
    let read = serde_json::from_str::<Stored<Settings>>(&older).unwrap().0;
    assert!(read.keys.is_empty());
    let mut value = Settings::default();
    value.keys = keys::set(&value.keys, &GameDefaults::new(), Action::Search, vec!["Ctrl+K".parse().unwrap()]);
    value.keys = keys::set(&value.keys, &GameDefaults::new(), Action::Sidebar, vec!["Ctrl+B".parse().unwrap()]);
    value.keys = keys::set(&value.keys, &GameDefaults::new(), Action::CameraNext, Vec::new());
    let saved = serde_json::to_string(&Stored(value.clone())).unwrap();
    assert!(saved.contains("\"keys\":{\"app.search\":[\"Ctrl+K\"],\"camera.next\":[]}"), "only the changes are written, a cleared action as none: {saved}");
    assert_eq!(serde_json::from_str::<Stored<Settings>>(&saved).unwrap().0, value);
    assert_eq!(value.check(), Ok(()));
}
