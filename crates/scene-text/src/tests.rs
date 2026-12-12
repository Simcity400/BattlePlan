use crate::{GlyphAtlas, Ink, InkedGlyph, TextSystem};
use scene_marks::{ShapedText, TextMeasure};
use scene_style::TypeStyle;

fn style(size: f32, weight: u16, tabular: bool) -> TypeStyle {
    TypeStyle { size, line_height: size * 1.4, weight, tracking: 0.0, tabular, family: scene_style::TypeFamily::Interface }
}

#[test]
fn a_changing_tabular_digit_moves_none_of_its_neighbours() {
    let text = TextSystem::bundled_only();
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let data = style(12.0 * scale, 500, true);
        let a = text.shape("3,177,878", &data, None);
        let b = text.shape("3,177,879", &data, None);
        let c = text.shape("8,111,111", &data, None);
        assert_eq!(a.glyphs.len(), 9);
        assert_eq!(a.width, b.width);
        assert_eq!(a.width, c.width);
        let xs = |s: &ShapedText| s.glyphs.iter().map(|g| g.x).collect::<Vec<_>>();
        assert_eq!(xs(&a), xs(&b));
        assert_eq!(xs(&a), xs(&c));
        let changed: Vec<usize> = (0..9).filter(|&i| a.glyphs[i].id != b.glyphs[i].id).collect();
        assert_eq!(changed, vec![8]);
    }
}

#[test]
fn pens_are_whole_pixels_and_track_the_exact_advance_at_fractional_scale() {
    let text = TextSystem::bundled_only();
    let one = text.shape("Kesprais Union", &style(12.5, 400, false), None);
    for scale in [1.25f32, 1.5, 1.75] {
        let s = text.shape("Kesprais Union", &style(12.5 * scale, 400, false), None);
        assert_eq!(s.glyphs.len(), one.glyphs.len());
        assert!((s.width - one.width * scale).abs() < 0.05, "{scale}: {} vs {}", s.width, one.width * scale);
        let mut exact = 0.0f32;
        for (k, (g, g1)) in s.glyphs.iter().zip(&one.glyphs).enumerate() {
            assert!((g.x as f32 - g1.x as f32 * scale).abs() <= 0.5 * scale + 0.5, "{scale}: {} vs {}", g.x, g1.x);
            if k > 0 {
                assert!(g.x > s.glyphs[k - 1].x || g.x == s.glyphs[k - 1].x);
            }
            exact = exact.max(g.x as f32);
        }
        assert!(exact <= s.width);
    }
}

#[test]
fn names_truncate_with_an_ellipsis_inside_the_width() {
    let text = TextSystem::bundled_only();
    let body = style(12.5 * 1.25, 400, false);
    let full = text.shape("Federated Union of Kesprais and Valbel Republics", &body, None);
    let cut = text.shape("Federated Union of Kesprais and Valbel Republics", &body, Some(112.0));
    let ellipsis = text.shape("\u{2026}", &body, None);
    assert!(!full.truncated && cut.truncated);
    assert!(cut.width <= 112.0 + 1e-3, "{}", cut.width);
    assert!(cut.width > 80.0);
    assert_eq!(cut.glyphs.last().map(|g| g.id), ellipsis.glyphs.first().map(|g| g.id));
    assert!(!text.shape("Ostor", &body, Some(112.0)).truncated);
}

#[test]
fn bundled_inter_covers_latin_cyrillic_greek_and_vietnamese() {
    let text = TextSystem::bundled_only();
    for s in ["Österreich", "Россия", "Ελλάδα", "Việt Nam", "Łódź"] {
        let shaped = text.shape(s, &style(12.5, 400, false), None);
        assert!(!shaped.glyphs.is_empty());
        for g in &shaped.glyphs {
            assert!(text.raster(g.id, Ink::Dark).width > 0 || s.contains(' '), "{s} has a blank glyph");
        }
    }
}

#[test]
fn rasters_are_deterministic_and_weight_changes_them() {
    let text = TextSystem::bundled_only().with_stem_darkening(0.0, 0.0);
    let regular = text.shape("R", &style(13.0, 400, false), None).glyphs[0].id;
    let bold = text.shape("R", &style(13.0, 700, false), None).glyphs[0].id;
    assert_ne!(regular, bold);
    let a = text.raster(regular, Ink::Dark);
    assert_eq!(a, text.raster(regular, Ink::Dark));
    let ink = |b: &crate::GlyphBitmap| b.data.iter().map(|&v| u32::from(v)).sum::<u32>();
    assert!(ink(&text.raster(bold, Ink::Dark)) > ink(&a) * 11 / 10);
}

#[test]
fn light_ink_rasters_carry_the_stem_darkening_and_dark_ink_rasters_do_not() {
    let text = TextSystem::bundled_only().with_stem_darkening(0.0, 0.5);
    let id = text.shape("e", &style(12.0, 400, false), None).glyphs[0].id;
    let ink = |b: &crate::GlyphBitmap| b.data.iter().map(|&v| u32::from(v)).sum::<u32>();
    let dark = text.raster(id, Ink::Dark);
    let light = text.raster(id, Ink::Light);
    assert!(ink(&light) > ink(&dark) * 115 / 100, "{} vs {}", ink(&light), ink(&dark));
    assert_eq!(Ink::of_tint(scene_marks::Color::hex(0xe9edf3).0), Ink::Light);
    assert_eq!(Ink::of_tint(scene_marks::Color::hex(0x161a21).0), Ink::Dark);
    assert_eq!(Ink::of_tint(scene_marks::Color::rgba(30, 153, 162, 255).0), Ink::Dark, "a luminance of exactly one half is not light");
    assert_eq!(InkedGlyph { id, ink: Ink::Light }.index(), id.0 * 2 + 1);
}

#[test]
fn the_atlas_evicts_unreferenced_glyphs_under_its_budget_and_refuses_when_all_are_held() {
    let text = std::sync::Arc::new(TextSystem::bundled_only());
    let shaped = text.shape("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz", &style(12.0, 400, false), None);
    let mut atlas = GlyphAtlas::new(64, 64 * 64, text);
    for g in &shaped.glyphs {
        let e = atlas.acquire(InkedGlyph { id: g.id, ink: Ink::Dark });
        assert!(e.w > 0);
        atlas.release(InkedGlyph { id: g.id, ink: Ink::Dark });
    }
    let s = atlas.stats();
    assert_eq!(s.pages, 1);
    assert!(s.evictions > 0);
    assert_eq!(s.refused, 0);
    let mut held = 0;
    for g in &shaped.glyphs {
        if atlas.acquire(InkedGlyph { id: g.id, ink: Ink::Dark }).w > 0 {
            held += 1;
        }
    }
    assert!(held < shaped.glyphs.len());
    assert!(atlas.stats().refused > 0);
    assert_eq!(atlas.stats().referenced, held);
}

#[test]
fn a_refused_glyph_keeps_its_reference_and_is_placed_when_space_opens() {
    let text = std::sync::Arc::new(TextSystem::bundled_only());
    let ids: Vec<InkedGlyph> = text.shape("ABC", &style(12.0, 400, false), None).glyphs.iter().map(|g| InkedGlyph { id: g.id, ink: Ink::Dark }).collect();
    let [a, b, c] = ids[..] else { panic!("three glyphs") };
    let mut atlas = GlyphAtlas::new(16, 16 * 16, text);
    assert!(atlas.acquire(a).w > 0);
    assert_eq!(atlas.acquire(b).w, 0);
    atlas.release(a);
    assert!(atlas.acquire(b).w > 0);
    atlas.release(b);
    assert_eq!(atlas.stats().referenced, 1);
    assert_eq!(atlas.acquire(c).w, 0, "b is still held once, so c may not evict it");
}

#[test]
fn an_ellipsis_wider_than_the_space_truncates_to_nothing() {
    let text = TextSystem::bundled_only();
    let body = style(12.5, 400, false);
    for max in [0.0, 3.0] {
        let cut = text.shape("Kesprais", &body, Some(max));
        assert!(cut.truncated);
        assert!(cut.glyphs.is_empty(), "{max}: {} glyphs", cut.glyphs.len());
        assert_eq!(cut.width, 0.0);
    }
}

#[test]
fn the_fallback_face_for_a_character_does_not_depend_on_what_was_shaped_before() {
    let body = style(12.5, 400, false);
    let arrow = |text: &TextSystem| {
        let shaped = text.shape("\u{2192}", &body, None);
        shaped.glyphs.iter().map(|g| text.raster(g.id, Ink::Dark)).collect::<Vec<_>>()
    };
    let fresh = TextSystem::new();
    let alone = arrow(&fresh);
    let after_cjk = TextSystem::new();
    let _ = after_cjk.shape("\u{4e2d}\u{6587}", &body, None);
    assert_eq!(arrow(&after_cjk), alone, "faces loaded {:?} vs {:?}", after_cjk.face_names(), fresh.face_names());
}

fn whole_string(text: &TextSystem, s: &str, data: &TypeStyle) -> (Vec<scene_marks::PlacedGlyph>, f32) {
    use harfrust::BufferFlags;
    let st = crate::Style::of(data);
    let mut inner = text.lock();
    let mut laid = crate::Laid::default();
    inner.shape_run(0, s, BufferFlags::BEGINNING_OF_TEXT | BufferFlags::END_OF_TEXT, crate::Segment { rtl: false, script: None, measure_from: None }, &st, &mut laid);
    (laid.glyphs, laid.pen)
}

#[test]
fn figures_compose_from_digit_advances_exactly_as_shaping_places_them_and_skip_the_cache() {
    let text = TextSystem::bundled_only();
    for scale in [1.0, 1.25, 1.5] {
        for weight in [400, 500, 600] {
            let data = style(12.0 * scale, weight, true);
            for figure in ["0", "3,177,878", "12.5%", "1,204k", "1/3", "4.2M B", "17 K"] {
                let before = text.stats();
                let composed = text.shape(figure, &data, None);
                let after = text.stats();
                assert_eq!(after.composed, before.composed + 1, "{figure} was composed");
                assert_eq!(after.shaped, before.shaped, "{figure} was not shaped");
                let (glyphs, width) = whole_string(&text, figure, &data);
                assert_eq!((&composed.glyphs, composed.width), (&glyphs, width), "{figure} at {scale} weight {weight}");
                assert_eq!(text.width(figure, &data), width);
            }
        }
    }
    let narrow = text.shape("3,177,878", &style(12.0, 500, true), Some(20.0));
    assert!(narrow.truncated);
}

#[test]
fn composed_figures_match_shaping_the_whole_string_in_every_neighbouring_context() {
    let text = TextSystem::bundled_only();
    let primary = crate::fonts::Fonts::new(false);
    let (covered, missing): (Vec<char>, Vec<char>) = crate::TABULAR_SAFE.chars().partition(|&c| primary.primary().covers(c));
    assert!(covered.len() >= 14, "{covered:?}");
    let edges: Vec<Option<char>> = std::iter::once(None).chain(covered.iter().copied().map(Some)).collect();
    let (mut wrong, mut declined) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
    for data in [style(12.0, 500, true), style(15.0, 400, true), style(18.0, 400, true)] {
        for &c in &covered {
            for &l in &edges {
                for &r in &edges {
                    let s: String = l.into_iter().chain([c]).chain(r).collect();
                    let before = text.stats().composed;
                    let fast = text.shape(&s, &data, None);
                    if text.stats().composed == before {
                        declined.insert(s);
                        continue;
                    }
                    if (fast.glyphs, fast.width) != whole_string(&text, &s, &data) {
                        wrong.insert(s);
                    }
                }
            }
        }
        for &c in &missing {
            let s: String = ['1', c, '2'].into_iter().collect();
            let before = text.stats();
            let _ = text.shape(&s, &data, None);
            let after = text.stats();
            assert_eq!((after.composed, after.shaped), (before.composed, before.shaped + 1), "{s:?} has a character the primary face lacks and is shaped");
        }
    }
    assert!(declined.is_empty(), "{} covered strings declined to compose, e.g. {:?}", declined.len(), declined.iter().take(40).collect::<Vec<_>>());
    assert!(wrong.is_empty(), "{} composed strings differ from shaping, e.g. {:?}", wrong.len(), wrong.iter().take(40).collect::<Vec<_>>());
}

#[test]
fn canonically_equivalent_text_shapes_the_same() {
    let text = TextSystem::bundled_only();
    let body = style(12.5, 400, false);
    let precomposed = text.shape("\u{1eaf}", &body, None);
    let decomposed = text.shape("a\u{306}\u{301}", &body, None);
    assert_eq!(decomposed, precomposed);
    assert!(text.raster(precomposed.glyphs[0].id, Ink::Dark).width > 0);
}

#[test]
fn a_combining_cluster_that_needs_a_fallback_face_stays_in_one_face() {
    let text = TextSystem::new();
    let shaped = text.shape("q\u{306}",&style(12.5, 400, false), None);
    let inner = text.lock();
    let faces: Vec<u16> = shaped.glyphs.iter().map(|g| inner.keys[&g.id.0].face).collect();
    assert!(!faces.is_empty() && faces.iter().all(|&f| f == faces[0]), "the cluster was split across faces {faces:?}");
}

#[test]
fn truncation_keeps_a_logical_prefix_and_shapes_it_with_the_ellipsis() {
    let text = TextSystem::new();
    let body = style(12.5, 400, false);
    let name = "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd}";
    let kept = text.shape("\u{5e9}\u{5dc}\u{5d5}\u{5dd}\u{2026}", &body, None);
    let cut = text.shape(name, &body, Some(kept.width + 0.01));
    assert!(cut.truncated);
    let rtl = (&cut.glyphs, cut.width) == (&kept.glyphs, kept.width);

    let tracked = TypeStyle { tracking: 2.0, ..body };
    let a = text.shape("A\u{2026}", &tracked, None);
    let cut = text.shape("ABCDE", &tracked, Some(a.width));
    let ltr = (&cut.glyphs, cut.width) == (&a.glyphs, a.width);
    assert!(rtl && ltr, "the right-to-left name kept its logical prefix: {rtl}; the tracking before the ellipsis was kept: {ltr}");
}

#[test]
fn digits_inside_a_right_to_left_name_read_left_to_right() {
    let text = TextSystem::bundled_only();
    let body = style(12.5, 400, false);
    let one = text.shape("1", &body, None).glyphs[0].id;
    let two = text.shape("2", &body, None).glyphs[0].id;
    let s = text.shape("\u{5d0}\u{5d1}12\u{5d2}\u{5d3}", &body, None);
    let x = |id| s.glyphs.iter().find(|g| g.id == id).map(|g| g.x).expect("the digit is drawn");
    assert!(x(one) < x(two), "12 inside a Hebrew name was painted as 21: {:?}", s.glyphs);
}

#[test]
fn truncation_keeps_extended_grapheme_clusters_whole() {
    let text = TextSystem::new();
    let body = style(12.5, 400, false);
    let ka = text.shape("\u{915}\u{2026}", &body, None);
    let ell = text.shape("\u{2026}", &body, None);
    let cut = text.shape("\u{915}\u{93e}ZZZZ", &body, Some(ka.width + 0.01));
    assert_eq!((cut.glyphs, cut.width), (ell.glyphs, ell.width), "a vowel sign was cut from its consonant");
}

#[test]
fn truncation_of_long_labels_avoids_reshaping_the_discarded_tail_for_each_cut() {
    let text = TextSystem::new();
    let body = style(12.5, 400, false);
    for (prefix, tail) in [("WWW", "W"), ("\u{645}\u{631}\u{62d}\u{628}\u{627} 12", "W"), ("A\u{915}\u{93e}", "W"), ("\u{628}\u{628}", "\u{628}")] {
        let expected = text.shape(&format!("{prefix}\u{2026}"), &body, None);
        let label = format!("{prefix}{}", tail.repeat(512));
        let before = text.lock().laid_bytes;
        let cut = text.shape(&label, &body, Some(expected.width + 0.01));
        let work = text.lock().laid_bytes - before;
        assert!(cut.truncated);
        assert_eq!((&cut.glyphs, cut.width), (&expected.glyphs, expected.width));
        assert!(work <= label.len() * 8, "laid out {work} bytes to fit {} bytes", label.len());
    }
}

#[test]
fn truncation_picks_the_longest_candidate_that_fits_when_width_does_not_grow_with_length() {
    let text = TextSystem::bundled_only();
    let tight = TypeStyle { tracking: -8.0, ..style(16.0, 400, false) };
    let wii = text.shape("Wii\u{2026}", &tight, None);
    let cut = text.shape("WiiW", &tight, Some(15.0));
    assert_eq!((&cut.glyphs, cut.width), (&wii.glyphs, wii.width), "the longer prefix that fits was discarded");
    let i = text.shape("i\u{2026}", &tight, None);
    let cut = text.shape("iWWW", &tight, Some(10.0));
    assert_eq!((&cut.glyphs, cut.width), (&i.glyphs, i.width), "a prefix narrower than the ellipsis alone was not tried");
}

#[test]
fn canonically_equal_strings_share_one_cache_entry() {
    let text = TextSystem::bundled_only();
    let body = style(12.5, 400, false);
    let _ = text.shape("\u{1eaf}", &body, None);
    let before = text.stats();
    let _ = text.shape("a\u{306}\u{301}", &body, None);
    let after = text.stats();
    assert_eq!((after.shaped, after.cached), (before.shaped, before.cached + 1), "the decomposed spelling was shaped again");
}

#[test]
fn the_bundled_faces_cover_every_symbol_the_widgets_print() {
    let fonts = crate::fonts::Fonts::new(false);
    let symbols = ['\u{b7}', '\u{d7}', '\u{2007}', '\u{2013}', '\u{2014}', '\u{2019}', '\u{2026}', '\u{2212}', '\u{2265}'];
    let missing: Vec<String> = symbols.iter().filter(|&&c| !fonts.faces.iter().any(|f| f.covers(c))).map(|c| format!("U+{:04X}", u32::from(*c))).collect();
    assert!(missing.is_empty(), "no bundled face holds {missing:?}");
    let text = TextSystem::bundled_only();
    let at_least = text.shape("\u{2265}", &style(12.5, 400, false), None);
    assert!(text.raster(at_least.glyphs[0].id, Ink::Dark).width > 0, "the at-least sign rasterised blank");
}

#[test]
fn a_comparison_keeps_its_meaning_in_both_directions() {
    let text = TextSystem::bundled_only();
    let body = style(12.5, 400, false);
    let id = |s: &str| text.shape(s, &body, None).glyphs[0].id;
    let (one, two, ge, le) = (id("1"), id("2"), id("\u{2265}"), id("\u{2264}"));
    let order = |s: &ShapedText| s.glyphs.iter().map(|g| g.id).filter(|g| [one, two, ge, le].contains(g)).collect::<Vec<_>>();
    let rtl = text.shape("1\u{2265}2 \u{5d0}\u{5d1}", &body, None);
    assert_eq!(order(&rtl), [two, le, one], "1 at least 2 inside a Hebrew name must read 2 at most 1");
    let ltr = text.shape("1\u{2265}2 ab", &body, None);
    assert_eq!(order(&ltr), [one, ge, two]);
}

#[test]
fn a_truncated_right_to_left_name_keeps_its_paragraph_direction() {
    let text = TextSystem::bundled_only();
    let body = style(12.5, 400, false);
    let digits = text.shape("-12\u{2026}", &body, None);
    let ellipsis = text.shape("\u{2026}", &body, None).glyphs[0].id;
    let cut = text.shape("-12\u{5d0}\u{5d1}\u{5d2}\u{5d3}", &body, Some(digits.width + 0.5));
    assert!(cut.truncated);
    assert_eq!(cut.glyphs.first().map(|g| g.id), Some(ellipsis), "the ellipsis of a right-to-left name sits on its left: {:?}", cut.glyphs);
}

#[test]
fn a_run_changes_with_the_script_so_arabic_keeps_its_joining_forms() {
    let text = TextSystem::new();
    let body = style(12.5, 400, false);
    let arabic = "\u{645}\u{631}\u{62d}\u{628}\u{627}";
    let alone: Vec<_> = text.shape(arabic, &body, None).glyphs.iter().map(|g| g.id).collect();
    let mixed: std::collections::HashSet<_> = text.shape(&format!("\u{5e9}\u{5dc}\u{5d5}\u{5dd} {arabic}"), &body, None).glyphs.iter().map(|g| g.id).collect();
    assert!(alone.iter().all(|g| mixed.contains(g)), "the Arabic word after a Hebrew one lost its joining forms");
}

#[test]
fn a_variation_selector_stays_with_its_base() {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    if !db.faces().any(|f| f.families.iter().any(|(n, _)| n.starts_with("Yu Gothic"))) {
        eprintln!("skipped: no system face named Yu Gothic");
        return;
    }
    let text = TextSystem::new();
    let shaped = text.shape("\u{8fbb}\u{e0100}", &style(16.0, 400, false), None);
    let names = text.face_names();
    let inner = text.lock();
    let faces: Vec<&str> = shaped.glyphs.iter().map(|g| names[usize::from(inner.keys[&g.id.0].face)].as_str()).collect();
    assert!(faces.len() == 1 && faces[0].starts_with("Yu Gothic"), "the ideograph and its selector were drawn as {faces:?}");
}

#[test]
fn the_glyph_atlas_rasterises_with_its_own_text_system() {
    let a = std::sync::Arc::new(TextSystem::bundled_only());
    let b = TextSystem::bundled_only();
    let id = a.shape("A", &style(12.0, 400, false), None).glyphs[0].id;
    let foreign = InkedGlyph { id: b.shape("A", &style(12.0, 400, false), None).glyphs[0].id, ink: Ink::Dark };
    let mut atlas = GlyphAtlas::new(64, 64 * 64, a);
    assert_eq!(atlas.acquire(foreign), crate::AtlasEntry::default());
    assert_eq!(atlas.stats().resident, 0, "a glyph its text system never interned was cached");
    assert!(atlas.acquire(InkedGlyph { id, ink: Ink::Dark }).w > 0);
}

#[test]
fn each_paragraph_of_a_newline_then_alef_bet_bang_takes_its_own_direction() {
    let text = TextSystem::bundled_only();
    let body = style(12.5, 400, false);
    let bang = text.shape("!", &body, None).glyphs[0].id;
    let hebrew = text.shape("\u{5d0}", &body, None).glyphs[0].id;
    let s = text.shape("A\n\u{5d0}\u{5d1}!", &body, None);
    assert_eq!(s.glyphs.last().map(|g| g.id), Some(hebrew), "the right-to-left second paragraph drew its ! after its letters: {:?} (! is {bang:?})", s.glyphs);
}

#[test]
fn a_tatweel_between_hebrew_alef_and_arabic_beh_joins_the_arabic() {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    if !db.faces().any(|f| f.families.iter().any(|(n, _)| n == "Segoe UI")) {
        eprintln!("skipped: no system face named Segoe UI");
        return;
    }
    let text = TextSystem::new();
    let body = style(12.5, 400, false);
    let joined: Vec<_> = text.shape("\u{640}\u{628}", &body, None).glyphs.iter().map(|g| g.id).collect();
    let mixed: std::collections::HashSet<_> = text.shape("\u{628} \u{5d0} \u{640}\u{628}", &body, None).glyphs.iter().map(|g| g.id).collect();
    assert!(joined.iter().all(|g| mixed.contains(g)), "the tatweel went to the Hebrew run and the final beh lost its joining form");
}

#[test]
fn ideograph_8fbb_with_selector_e0100_and_tone_mark_302a_keeps_the_pair_in_its_variant_face() {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    if !db.faces().any(|f| f.families.iter().any(|(n, _)| n.starts_with("Yu Gothic"))) {
        eprintln!("skipped: no system face named Yu Gothic");
        return;
    }
    let text = TextSystem::new();
    let body = style(16.0, 400, false);
    let pair = text.shape("\u{8fbb}\u{e0100}", &body, None).glyphs[0].id;
    let shaped = text.shape("\u{8fbb}\u{e0100}\u{302a}", &body, None);
    assert_eq!(shaped.glyphs.first().map(|g| g.id), Some(pair), "a trailing mark split the ideograph from its selector: {:?}", text.face_names());
}

#[test]
fn every_face_a_text_system_registers_is_a_bundled_font() {
    let text = TextSystem::bundled_only();
    let bundled = crate::bundled_fonts();
    let inner = text.lock();
    let registered: Vec<(&str, *const u8, usize)> = inner.fonts.faces.iter().map(|f| (f.name.as_str(), (*f.data).as_ref().as_ptr(), (*f.data).as_ref().len())).collect();
    let listed: Vec<(&str, *const u8, usize)> = bundled.iter().map(|f| (f.name, f.bytes.as_ptr(), f.bytes.len())).collect();
    assert_eq!(registered, listed);
    assert_eq!(inner.fonts.primary().name, bundled.iter().find(|f| f.role == crate::FontRole::Primary).map(|f| f.name).unwrap_or_default());
    assert_eq!(bundled.iter().filter(|f| f.role == crate::FontRole::Primary).count(), 1);
}

#[test]
fn tabular_primary_font_maps_ascii_digits_to_equal_width_tnum_glyphs_at_every_weight() {
    use skrifa::instance::Size;
    use skrifa::{FontRef, MetadataProvider, Tag};

    let bytes = crate::tabular_primary_font().expect("primary font produces a tabular variant");
    let font = FontRef::new(&bytes).expect("tabular font parses");
    assert!(font.axes().iter().any(|axis| axis.tag() == Tag::new(b"wght")), "weight axis is preserved");
    let map = font.charmap();
    for weight in [400.0f32, 600.0, 800.0] {
        let loc = font.axes().location([("wght", weight)]);
        let metrics = font.glyph_metrics(Size::new(17.0), &loc);
        let one = metrics.advance_width(map.map('1').unwrap()).unwrap();
        for digit in '0'..='9' {
            let adv = metrics.advance_width(map.map(digit).unwrap()).unwrap();
            assert!((adv - one).abs() < 1e-3, "weight {weight}: digit {digit} advance {adv} != {one}");
        }
    }
}

fn chosen_catalogue() -> std::sync::Arc<crate::Catalogue> {
    let greek = crate::bundled_fonts().iter().find(|f| f.name == "Inter greek").expect("a bundled Greek subset").bytes;
    let tabular = crate::tabular_primary_font().expect("a tabular Inter");
    std::sync::Arc::new(crate::Catalogue::named([("Test Tabular", std::sync::Arc::new(tabular) as crate::FontData), ("Test Greek", std::sync::Arc::new(greek) as crate::FontData)]))
}

fn face_of(text: &TextSystem, id: scene_marks::GlyphId) -> (String, u32) {
    let inner = text.lock();
    let key = inner.keys[&id.0];
    (inner.fonts.faces[usize::from(key.face)].name.clone(), key.glyph)
}

fn roles(interface: Option<&str>, display: Option<&str>, tables: Option<&str>) -> crate::Families {
    [interface.map(str::to_owned), display.map(str::to_owned), tables.map(str::to_owned), None, None]
}

#[test]
fn a_chosen_family_measures_and_draws_its_role_in_its_own_face_at_its_own_size() {
    use scene_style::TypeFamily;
    let text = TextSystem::over(chosen_catalogue());
    let body = style(12.0, 400, false);
    let heading = body.in_family(TypeFamily::Display);
    let before = (text.width("1111", &body), text.width("1111", &heading));
    assert_eq!(before.0, before.1, "no family is chosen, so both roles draw Inter");
    assert!(text.choose(roles(None, Some("Test Tabular"), None)));
    assert_eq!(text.width("1111", &body), before.0, "the interface keeps Inter");
    let chosen = text.width("1111", &heading);
    assert!(chosen > before.1 + 1.0, "the headings role measures with the chosen face's tabular ones: {chosen} vs {}", before.1);
    let shaped = text.shape("1111", &heading, None);
    assert!(shaped.glyphs.iter().all(|g| face_of(&text, g.id).0 == "Test Tabular"), "every glyph is drawn from the chosen face");
    assert!(text.raster(shaped.glyphs[0].id, Ink::Dark).width > 0);
    let large = text.width("1111", &style(20.0, 400, false).in_family(TypeFamily::Display));
    assert!((large / chosen - 20.0 / 12.0).abs() < 0.05, "a larger size measures larger in the same face: {large} vs {chosen}");
    let fitted = text.shape("1111111111", &heading, Some(chosen * 1.5));
    assert!(fitted.truncated && fitted.width <= chosen * 1.5, "fitting truncates with the chosen face's widths");
}

#[test]
fn a_family_no_longer_installed_draws_inter_and_says_nothing() {
    let text = TextSystem::over(chosen_catalogue());
    let body = style(12.0, 500, false);
    let inter: Vec<_> = text.shape("Campaign overview", &body, None).glyphs;
    assert!(text.choose(roles(Some("A Font Since Removed"), Some("A Font Since Removed"), None)));
    assert_eq!(text.shape("Campaign overview", &body, None).glyphs, inter, "the same Inter glyphs, placed the same");
    assert_eq!(text.face_names().len(), crate::bundled_fonts().len(), "nothing was loaded for the missing family");
}

#[test]
fn a_glyph_the_chosen_family_lacks_falls_back_to_the_bundled_face_for_that_glyph_never_a_box() {
    let text = TextSystem::over(chosen_catalogue());
    let body = style(12.0, 400, false);
    assert!(text.choose(roles(Some("Test Greek"), None, None)));
    let line = "\u{39b}\u{3b1} 12 \u{2212}3 \u{2265} \u{2013}\u{b7}\u{d7}";
    let shaped = text.shape(line, &body, None);
    let bundled: Vec<&str> = crate::bundled_fonts().iter().map(|f| f.name).collect();
    let chosen_index = text.lock().fonts.first(scene_style::TypeFamily::Interface, 400.0).expect("the Greek face loads");
    let chosen_covers = |c: char| text.lock().fonts.faces[usize::from(chosen_index)].covers(c);
    let faces: Vec<(String, u32)> = shaped.glyphs.iter().map(|g| face_of(&text, g.id)).collect();
    assert!(faces.iter().all(|(_, glyph)| *glyph != 0), "no glyph is the missing box: {faces:?}");
    assert_eq!(face_of(&text, shaped.glyphs[0].id).0, "Test Greek", "capital lambda comes from the chosen face");
    for c in ['\u{2212}', '\u{2265}', '\u{2013}', '\u{d7}', '\u{b7}'] {
        let alone = text.shape(&c.to_string(), &body, None);
        let (face, glyph) = face_of(&text, alone.glyphs[0].id);
        assert_ne!(glyph, 0, "U+{:04X} is a box", u32::from(c));
        if chosen_covers(c) {
            assert_eq!(face, "Test Greek");
        } else {
            assert!(bundled.contains(&face.as_str()), "U+{:04X} came from {face}, not a bundled Inter face", u32::from(c));
        }
    }
}

#[test]
fn one_face_is_loaded_once_however_many_roles_and_shapes_use_it() {
    use scene_style::TypeFamily;
    let text = TextSystem::over(chosen_catalogue());
    assert!(text.choose(roles(Some("Test Tabular"), Some("Test Tabular"), Some("Test Tabular"))));
    for family in [TypeFamily::Interface, TypeFamily::Display, TypeFamily::Tables] {
        for line in ["Equipment production across all active lines", "12,345.67", "Coverage 98.5%"] {
            let _ = text.shape(line, &style(12.0, 400, false).in_family(family), None);
            let _ = text.width(line, &style(13.0, 400, true).in_family(family));
        }
    }
    let names = text.face_names();
    assert_eq!(names.iter().filter(|n| *n == "Test Tabular").count(), 1, "faces loaded: {names:?}");
    assert!(!text.choose(roles(Some("Test Tabular"), Some("Test Tabular"), Some("Test Tabular"))), "the same choice changes nothing");
    assert!(text.choose([None, None, None, None, None]));
    let body = style(12.0, 400, false);
    assert!(text.shape("1111", &body, None).glyphs.iter().all(|g| face_of(&text, g.id).0 == "Inter latin"), "cleared, the role draws Inter again");
}
