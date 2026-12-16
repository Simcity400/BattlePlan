use crate::check::{token, Explore};
use crate::document::{Persisted, SaveEffect, SaveEvent, WriteStatus};
use crate::machine::{Machine, Outcome};
use crate::settings::{CatalogueLook, CatalogueView, GalleryColumns, Half, Settings, Theme, ThemeEditor, ThemeEffect, ThemeEvent, NAME_A_THEME};

fn theme(id: &str, name: &str, accent: &str) -> Theme {
    let mut theme = crate::look::built_in_theme(crate::look::reference());
    theme.id = id.into();
    theme.name = name.into();
    theme.dark.as_deref_mut().unwrap().accent = accent.into();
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
    assert!(value.map.muted, "the map starts silent");
    value.map.muted = false;
    let saved = serde_json::to_string(&crate::document::Stored(value.clone())).unwrap();
    let older = saved.replacen("\"muted\":false,", "", 1);
    let read: crate::document::Stored<Settings> = serde_json::from_str(&older).unwrap();
    assert!(read.0.map.muted, "a settings file with no audio preference starts silent");
    value.folders.game = Some("game".into());
    super::document::unknown_version_is_refused_by_name(value);
}

#[test]
fn the_recordings_and_user_folders_live_in_the_shared_store_and_leave_the_settings_file() {
    let mut value = Settings::default();
    value.folders = crate::settings::Folders { game: Some(r"C:\Game".into()), user: Some(r"C:\User".into()), recordings: Some(r"D:\Recordings".into()) };
    let text = serde_json::to_string(&crate::document::Stored(value)).unwrap();
    assert!(text.contains("\"game\"") && !text.contains("\"user\"") && !text.contains("\"recordings\""), "{text}");
    let held = text.replacen("\"game\":", "\"user\":\"/old\",\"recordings\":\"/library\",\"game\":", 1);
    let restored: crate::document::Stored<Settings> = serde_json::from_str(&held).unwrap();
    assert_eq!((restored.0.folders.user, restored.0.folders.recordings), (None, None), "the settings file never supplies the shared folders");
}

#[test]
fn a_settings_document_holding_dropped_appearance_fields_restores_without_them() {
    let value = Settings::default();
    let text = serde_json::to_string(&crate::document::Stored(value.clone())).unwrap();
    let old = text.replacen("\"smooth_numbers\":true,", "\"header_flag\":\"Large\",", 1);
    assert_ne!(old, text);
    let restored: crate::document::Stored<Settings> = serde_json::from_str(&old).unwrap();
    assert_eq!(restored.0, value);
    let earlier = |stored: &str| serde_json::from_str::<crate::document::Stored<Settings>>(&text.replacen("\"country_colours\":\"Fixed\"", &format!("\"country_colours\":\"{stored}\""), 1)).unwrap().0.appearance.country_colours;
    assert_eq!((earlier("Fixed"), earlier("Raw")), (crate::settings::CountryColours::Adjusted, crate::settings::CountryColours::Raw), "a choice earlier builds saved reads as the choice it was");
    let before = text.replacen(",\"expanded_align\":\"TopCentre\"", "", 1);
    assert_ne!(before, text);
    assert_eq!(serde_json::from_str::<crate::document::Stored<Settings>>(&before).unwrap().0.appearance.expanded_align, crate::settings::ExpandedAlign::TopCentre, "a file saved before the alignment choice expands widgets top centre");
    let unsaturated = text.replacen(",\"colour_saturation\":120", "", 1);
    assert_ne!(unsaturated, text);
    assert_eq!(serde_json::from_str::<crate::document::Stored<Settings>>(&unsaturated).unwrap().0.appearance.colour_saturation, 120, "a file saved before the saturation slider opens at the default 120%");
    let mut intense = value;
    intense.appearance.colour_saturation = 201;
    assert!(crate::document::Document::check(&intense).is_err(), "a saturation past the slider's range is refused");
}

#[test]
fn the_interface_scale_keeps_any_saved_percent_from_50_to_300_offers_browser_steps_and_holds_to_what_the_window_fits() {
    use crate::document::Document;
    use crate::settings::{fitted_scale, INTERFACE_SCALES};
    let value = Settings::default();
    assert_eq!((value.map.interface_scale, INTERFACE_SCALES), (100, [50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300]));
    let text = serde_json::to_string(&crate::document::Stored(value.clone())).unwrap();
    assert!(text.contains("\"map\":{\"vsync\":true,\"interface_scale\":100,"), "the scale stays where every existing settings file holds it: {text}");
    for kept in [50, 75, 115, 200, 300] {
        let older = text.replacen("\"interface_scale\":100", &format!("\"interface_scale\":{kept}"), 1);
        let restored: crate::document::Stored<Settings> = serde_json::from_str(&older).unwrap();
        assert_eq!((restored.0.map.interface_scale, restored.0.check()), (kept, Ok(())), "a saved {kept}% opens as it was, step or not");
    }
    for off in [49, 301] {
        let mut refused = value.clone();
        refused.map.interface_scale = off;
        assert_eq!(refused.check(), Err(crate::machine::Refusal::new("Interface scale runs from 50 to 300.")), "{off}%");
    }
    let held = [
        ([1920, 1080], 150, 150),
        ([1920, 1080], 200, 175),
        ([1920, 1080], 300, 175),
        ([3840, 2160], 300, 300),
        ([2560, 1440], 300, 200),
        ([1280, 800], 150, 125),
        ([1280, 800], 160, 125),
        ([1920, 1080], 115, 115),
        ([1000, 700], 150, 110),
        ([800, 600], 150, 100),
        ([640, 360], 125, 100),
        ([640, 360], 75, 75),
        ([640, 360], 50, 50),
    ];
    for (room, chosen, applied) in held {
        assert_eq!(fitted_scale(chosen, room), applied, "{chosen}% in a window of {room:?} points");
    }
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
    let mut free = Settings::default();
    assert!(free.windows.designers_unlocked_only, "designers offer only the country's unlocks until the player turns that off");
    free.windows.designers_unlocked_only = false;
    let text = serde_json::to_string(&crate::document::Stored(free)).unwrap();
    let restored: crate::document::Stored<Settings> = serde_json::from_str(&text).unwrap();
    assert!(!restored.0.windows.designers_unlocked_only, "turning the limit off is kept");
    let older = text.replacen(",\"designers_unlocked_only\":false", "", 1);
    assert_ne!(older, text, "the designer limit is written with the settings");
    let restored: crate::document::Stored<Settings> = serde_json::from_str(&older).unwrap();
    assert!(restored.0.windows.designers_unlocked_only, "settings saved before the designer limit open with it on");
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
fn removing_the_edited_variant_moves_to_the_other_and_a_theme_keeps_at_least_one() {
    use crate::document::Document;
    use crate::settings::{no_variant, NO_VARIANT};
    let mut editor = ThemeEditor::Closed;
    let both = theme("dusk", "Dusk", "#111111");
    editor.step(ThemeEvent::Begin { base: Some(both.clone()), draft: both.clone(), half: Half::Light });
    let dark_only = both.with_half(Half::Light, None);
    assert!(editor.step(ThemeEvent::Edit(dark_only.clone())).applied());
    assert_eq!(editor.half(), Some(Half::Dark), "with its light variant gone the editor edits the dark one");
    assert_eq!(editor.step(ThemeEvent::Half(Half::Light)), Outcome::refuse(no_variant(Half::Light)), "a variant the theme lacks can't be edited until it is added");
    assert_eq!(editor.step(ThemeEvent::Edit(dark_only.with_half(Half::Dark, None))), Outcome::refuse(NO_VARIANT));
    assert_eq!(editor.step(ThemeEvent::Save).effects(), [ThemeEffect::Save { theme: dark_only.clone(), replacing: Some("dusk".into()) }]);
    let mut opened = ThemeEditor::Closed;
    opened.step(ThemeEvent::Begin { base: None, draft: dark_only.clone(), half: Half::Light });
    assert_eq!(opened.half(), Some(Half::Dark), "a one-variant theme opens on the variant it has");
    let saved = Settings::default().with_theme(dark_only.clone(), None);
    assert_eq!(saved.check(), Ok(()));
    assert_eq!(Settings::default().with_theme(dark_only.with_half(Half::Dark, None), None).check().unwrap_err().0, format!("The theme “Dusk”: {NO_VARIANT}"));
    let chosen = Settings { appearance: crate::settings::Appearance { theme: "dusk".into(), ..saved.appearance.clone() }, ..saved };
    assert_eq!(crate::look::shown_mode(&chosen, scene_style::Mode::Light), scene_style::Mode::Dark, "a dark-only theme keeps the app dark whatever the scheme");
    let text = serde_json::to_string(&crate::document::Stored(chosen.clone())).unwrap();
    assert!(!text.contains("\"light\""), "a missing variant isn't written: {text}");
    assert_eq!(serde_json::from_str::<crate::document::Stored<Settings>>(&text).unwrap().0, chosen);
}

#[test]
fn a_theme_s_style_round_trips_and_is_refused_by_name_outside_what_the_app_draws() {
    use crate::document::{Document, Stored};
    use crate::settings::{Backdrop, Corner, CornerRole, Panels, Pattern, SurfaceOpacity};
    let mut atlas = crate::look::built_in_theme(crate::look::built_in("atlas").unwrap());
    atlas.id = "theme-1".into();
    atlas.name = "Atlas Copy".into();
    atlas.style.backdrop = Backdrop::Image("abc.png".into());
    atlas.style.opacity = SurfaceOpacity { menus: 93, hovers: 50, popups: 75, dialogs: 100 };
    atlas.dark.as_deref_mut().unwrap().colours.insert("negative".into(), "rgba(200,40,40,0.9)".into());
    atlas.light.as_deref_mut().unwrap().series.insert(19, "#123456".into());
    assert_eq!((atlas.style.pattern, atlas.style.panels, atlas.style.fonts.titles.as_str()), (Pattern::Contours, Panels::Flat, "Fraunces"));
    let value = Settings::default().with_theme(atlas.clone(), None);
    let text = serde_json::to_string(&Stored(value.clone())).unwrap();
    assert_eq!(serde_json::from_str::<Stored<Settings>>(&text).unwrap().0, value);
    let mut older = serde_json::to_value(&atlas.style).unwrap();
    older.as_object_mut().unwrap().remove("opacity");
    let style: crate::settings::ThemeStyle = serde_json::from_value(older).unwrap();
    assert_eq!(style.opacity, SurfaceOpacity::default());
    let refused = |edit: &dyn Fn(&mut Theme)| {
        let mut bad = atlas.clone();
        edit(&mut bad);
        Settings::default().with_theme(bad, None).check().unwrap_err().0
    };
    assert_eq!(refused(&|theme| theme.style.glass = 20), "The theme “Atlas Copy”: glass runs from 40 to 100");
    assert_eq!(refused(&|theme| theme.style.opacity.hovers = 49), "The theme “Atlas Copy”: hover opacity runs from 50% to 100%");
    assert_eq!(refused(&|theme| theme.style.opacity.dialogs = 101), "The theme “Atlas Copy”: dialog opacity runs from 50% to 100%");
    assert_eq!(refused(&|theme| theme.style.corners.scale = 201), "The theme “Atlas Copy”: the corner scale runs from 0% to 200%");
    assert_eq!(refused(&|theme| theme.style.corners = theme.style.corners.with(CornerRole::Chip, Corner::Points(29))), "The theme “Atlas Copy”: Chips And Buttons corners run from 0 to 28 points, or round");
    assert_eq!(refused(&|theme| theme.style.image.dim = 91), "The theme “Atlas Copy”: the backdrop image dim runs from 0% to 90%");
    assert_eq!(refused(&|theme| theme.style.main = Some(crate::settings::Ground { backdrop: Backdrop::Image("../outside.png".into()), image: Default::default() })), "The theme “Atlas Copy”: the main view’s backdrop image “../outside.png” isn’t one BattlePlan stored");
    assert_eq!(refused(&|theme| theme.style.main = Some(crate::settings::Ground { backdrop: Backdrop::Solid, image: crate::settings::ImageLook { dim: 10, blur: 41 } })), "The theme “Atlas Copy”: the main view’s backdrop image blur runs from 0 to 40 px");
    assert_eq!(value.without_theme("theme-1").themes, Vec::new());
    let chosen = Settings { appearance: crate::settings::Appearance { theme: "theme-1".into(), ..value.appearance.clone() }, ..value };
    assert_eq!(chosen.without_theme("theme-1").appearance.theme, crate::settings::DEFAULT_THEME, "deleting the chosen theme goes back to BattlePlan");
}

#[test]
fn a_document_without_keys_reads_with_no_key_overrides_and_saves_only_the_overrides() {
    use crate::document::{Document, Stored};
    use crate::keys::{self, Action, GameDefaults};
    let text = serde_json::to_string(&Stored(Settings::default())).unwrap();
    assert!(!text.contains("\"keys\""), "no overrides, no keys field: {text}");
    let read = serde_json::from_str::<Stored<Settings>>(&text).unwrap().0;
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
