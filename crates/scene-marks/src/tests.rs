use crate::motion::{AxisFollower, AxisRules};
use crate::record::{Record, SlotRecord};
use crate::text::{GlyphId, PlacedGlyph, ShapedText};
use crate::*;
use proptest::prelude::*;

#[derive(Clone, Debug)]
struct MarkSpec {
    key: u8,
    slot: u8,
    kind: u8,
    geom: [i16; 4],
    color: u8,
    glyphs: Vec<u8>,
}

#[derive(Clone, Debug)]
struct SceneSpec {
    marks: Vec<MarkSpec>,
    slot_offsets: [i16; 6],
}

fn mark_spec() -> impl Strategy<Value = MarkSpec> {
    (0u8..48, 0u8..6, 0u8..5, any::<[i16; 4]>(), any::<u8>(), proptest::collection::vec(0u8..12, 0..6)).prop_map(
        |(key, slot, kind, geom, color, glyphs)| MarkSpec { key, slot, kind, geom, color, glyphs },
    )
}

fn scene_spec() -> impl Strategy<Value = SceneSpec> {
    (proptest::collection::vec(mark_spec(), 0..40), any::<[i16; 6]>()).prop_map(|(mut marks, slot_offsets)| {
        let mut seen = std::collections::HashSet::new();
        marks.retain(|m| seen.insert(m.key));
        SceneSpec { marks, slot_offsets }
    })
}

fn build(spec: &SceneSpec) -> Build {
    let mut b = SceneBuilder::new();
    let clip = b.clip(Rect::new(0.0, 0.0, 400.0, 300.0));
    for m in &spec.marks {
        let slot = if m.slot == 0 {
            SlotId::NONE
        } else {
            b.slot(Key::of(("slot", m.slot)), Transform::translate(0.0, f32::from(spec.slot_offsets[usize::from(m.slot)])))
        };
        b.set_slot(slot);
        b.set_clip(if m.key % 3 == 0 { clip } else { ClipId::WIDGET });
        let g = m.geom.map(f32::from);
        let c = Color::rgba(m.color, 255 - m.color, 7, 255);
        let key = Key::of(("mark", m.key));
        match m.kind {
            0 => b.rect(key, Rect::new(g[0], g[1], g[2], g[3]), &RectStyle::fill(c).radius(3.0)),
            1 => b.rect(
                key,
                Tween::new(Rect::new(g[0], g[1], g[2], g[3]), Rect::new(g[0], g[1], g[2] + 5.0, g[3])),
                &RectStyle::fill(c),
            ),
            2 => {
                let text = ShapedText {
                    glyphs: m
                        .glyphs
                        .iter()
                        .enumerate()
                        .map(|(i, &id)| PlacedGlyph { id: GlyphId(u32::from(id)), x: i as i32 * 7, y: 0 })
                        .collect(),
                    width: m.glyphs.len() as f32 * 7.0,
                    ..ShapedText::default()
                };
                b.text(key, Point::new(g[0], g[1]), &text, c);
            }
            3 => b.line(key, (Point::new(g[0], g[1]), Point::new(g[2], g[3])), 1.75, c),
            _ => b.sector(key, Point::new(g[0], g[1]), (10.0, 20.0), (0.0, f32::from(m.color) / 40.0), 1.5, c),
        }
    }
    b.finish()
}

fn resolved(list: Vec<(Record, SlotRecord)>) -> Vec<(Record, SlotRecord)> {
    list.into_iter().map(|(r, s)| (Record { slot: 0, ..r }, s)).collect()
}

fn expected(b: &Build) -> Vec<(Record, SlotRecord)> {
    let mut out = Vec::new();
    for m in &b.marks {
        for r in &b.records[m.start as usize..(m.start + m.len) as usize] {
            let s = if r.slot == 0 {
                SlotRecord::IDENTITY
            } else {
                let t = b.slots[usize::from(r.slot) - 1].1;
                SlotRecord {
                    translate: [t.translate.x, t.translate.y],
                    scale: [t.scale.x, t.scale.y],
                    opacity: t.opacity,
                    ..SlotRecord::IDENTITY
                }
            };
            out.push((Record { slot: 0, ..*r }, s));
        }
    }
    out
}

fn bytes(list: &[(Record, SlotRecord)]) -> Vec<u8> {
    list.iter().flat_map(|(r, s)| bytemuck::bytes_of(r).iter().chain(bytemuck::bytes_of(s)).copied().collect::<Vec<_>>()).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn patch_from_a_to_b_turns_a_presented_copy_into_b(a in scene_spec(), b in scene_spec()) {
        let mut scene = Scene::new();
        let mut shown = Presented::default();
        scene.reconcile(build(&a), Fades::NONE);
        shown.apply(&scene.patch());
        prop_assert_eq!(bytes(&resolved(shown.draw_list())), bytes(&expected(&build(&a))));
        let mut unseen = SceneBuilder::new();
        unseen.rect(Key::of("unseen"), Rect::new(0.0, 0.0, 0.0, 0.0), &RectStyle::fill(Color::TRANSPARENT));
        for next in [build(&b), SceneBuilder::new().finish(), unseen.finish()] {
            let mut fresh = Scene::new();
            fresh.reconcile(next, Fades::NONE);
            let first = fresh.patch();
            let (mut reused, mut blank) = (shown.clone(), Presented::default());
            reused.apply(&first);
            blank.apply(&first);
            prop_assert_eq!(reused, blank);
        }
        let b_build = build(&b);
        let want = expected(&b_build);
        scene.reconcile(b_build, Fades::NONE);
        shown.apply(&scene.patch());
        prop_assert_eq!(bytes(&resolved(shown.draw_list())), bytes(&want));
        prop_assert_eq!(bytes(&shown.draw_list()), bytes(&scene.draw_list()));
    }

    #[test]
    fn reconciling_a_scene_with_itself_yields_an_empty_patch(a in scene_spec()) {
        let mut scene = Scene::new();
        scene.reconcile(build(&a), Fades::NONE);
        let _ = scene.patch();
        scene.reconcile(build(&a), Fades::NONE);
        let p = scene.patch();
        prop_assert!(p.is_empty(), "{:?}", p);
    }

    #[test]
    fn one_changed_value_touches_only_its_record(a in scene_spec(), pick in any::<prop::sample::Index>(), colour in any::<u8>()) {
        prop_assume!(!a.marks.is_empty());
        let i = pick.index(a.marks.len());
        prop_assume!(a.marks[i].color != colour && !(a.marks[i].kind == 2 && a.marks[i].glyphs.is_empty()));
        let mut b = a.clone();
        b.marks[i].color = colour;
        let mut scene = Scene::new();
        let mut shown = Presented::default();
        scene.reconcile(build(&a), Fades::NONE);
        shown.apply(&scene.patch());
        scene.reconcile(build(&b), Fades::NONE);
        let p = scene.patch();
        let changed = if a.marks[i].kind == 2 { a.marks[i].glyphs.len() } else { 1 };
        prop_assert_eq!(p.records.len(), changed);
        prop_assert!(p.order_runs.is_empty() && p.order_len.is_none());
        prop_assert!(p.slot_runs.is_empty() && p.clips.is_none() && p.widget.is_none());
        prop_assert!(p.bytes() <= changed * 64 + 16);
        shown.apply(&p);
        prop_assert_eq!(bytes(&resolved(shown.draw_list())), bytes(&expected(&build(&b))));
    }

    #[test]
    fn reordering_keys_moves_draw_order_and_rewrites_no_record(a in scene_spec(), seed in any::<u64>()) {
        let mut b = a.clone();
        let n = b.marks.len();
        let mut s = seed | 1;
        for i in (1..n).rev() {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            b.marks.swap(i, (s % (i as u64 + 1)) as usize);
        }
        let mut scene = Scene::new();
        let mut shown = Presented::default();
        scene.reconcile(build(&a), Fades::NONE);
        shown.apply(&scene.patch());
        scene.reconcile(build(&b), Fades::NONE);
        let p = scene.patch();
        prop_assert!(p.records.is_empty());
        prop_assert!(p.order.len() <= shown.order.len());
        shown.apply(&p);
        prop_assert_eq!(bytes(&resolved(shown.draw_list())), bytes(&expected(&build(&b))));
    }

    #[test]
    fn with_fades_the_presented_copy_matches_the_scene_and_settles_to_b(a in scene_spec(), b in scene_spec(), steps in 1usize..6) {
        let fades = Fades { enter: 0.2, exit: 0.15 };
        let mut scene = Scene::new();
        let mut shown = Presented::default();
        scene.reconcile(build(&a), Fades::NONE);
        shown.apply(&scene.patch());
        let b_build = build(&b);
        let want = expected(&b_build);
        scene.reconcile(b_build, fades);
        for _ in 0..steps {
            shown.apply(&scene.patch());
            prop_assert_eq!(bytes(&shown.draw_list()), bytes(&scene.draw_list()));
            scene.advance(0.05);
        }
        scene.advance(1.0);
        shown.apply(&scene.patch());
        prop_assert!(scene.is_settled());
        prop_assert_eq!(bytes(&resolved(shown.draw_list())), bytes(&want));
    }
}

fn row(b: &mut SceneBuilder, key: u32, y: f32) {
    let s = b.slot(Key::of(("row", key)), Transform::translate(0.0, y));
    b.set_slot(s);
    b.rect(Key::of(("bar", key)), Rect::new(0.0, 0.0, 50.0, 10.0), &RectStyle::fill(Color::hex(0x3d8bf0)));
    b.hit_area(Key::of(("row", key)), Rect::new(0.0, 0.0, 100.0, 20.0));
    b.node(Node::new(Key::of(("row", key)), Role::Row, Rect::new(0.0, 0.0, 100.0, 20.0)).name(format!("row {key}")).value("1,204", "1204 divisions").hour(7));
    b.set_slot(SlotId::NONE);
}

fn window(rows: std::ops::Range<u32>) -> Build {
    let mut b = SceneBuilder::new();
    for k in rows {
        let s = b.slot(Key::of(("row", k)), Transform::translate(0.0, k as f32 * 20.0));
        b.set_slot(s);
        for j in 0..6u8 {
            let x = f32::from(j) * 10.0;
            b.rect(Key::of(("bar", k, j)), Rect::new(x, 0.0, x + 8.0, 10.0), &RectStyle::fill(Color::hex(0x3d8bf0)));
        }
        b.set_slot(SlotId::NONE);
    }
    b.finish()
}

#[test]
fn a_row_leaving_the_front_and_one_arriving_at_the_back_rewrite_only_their_own_order() {
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    scene.reconcile(window(0..40), Fades::NONE);
    shown.apply(&scene.patch());
    let (live, marks) = (40 * 6, 40 * 6);
    let mut compactions = 0;
    for s in 1..400u32 {
        let before = scene.order_len();
        scene.reconcile(window(s..s + 40), Fades::NONE);
        let p = scene.patch();
        if scene.order_len() < before {
            compactions += 1;
        } else {
            assert!(p.order.len() <= 2 * 6, "step {s}: {} order entries rewritten for one row out and one in", p.order.len());
        }
        shown.apply(&p);
        assert_eq!(bytes(&resolved(shown.draw_list())), bytes(&expected(&window(s..s + 40))), "step {s}");
        assert!(scene.order_len() <= 2 * (live + marks) + 64 + 6, "step {s}: the order holds {} entries for {live} live records", scene.order_len());
    }
    assert!((1..=8).contains(&compactions), "a steadily sliding window grows by its new rows and compacts now and then, not every step: {compactions} compactions in 399 steps");
}

#[test]
fn an_exiting_row_fades_through_its_slot_and_keeps_its_place_until_gone() {
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    let mut a = SceneBuilder::new();
    for k in 0..3 {
        row(&mut a, k, k as f32 * 20.0);
    }
    scene.reconcile(a.finish(), Fades::NONE);
    shown.apply(&scene.patch());
    let mut b = SceneBuilder::new();
    row(&mut b, 0, 0.0);
    row(&mut b, 2, 20.0);
    scene.reconcile(b.finish(), Fades { enter: 0.2, exit: 0.2 });
    shown.apply(&scene.patch());
    let list = shown.draw_list();
    assert_eq!(list.len(), 3);
    assert_eq!(list[1].1.translate, [0.0, 20.0]);
    assert_eq!(list[1].1.opacity, 1.0);
    assert_eq!(list[2].1.translate, [0.0, 20.0]);
    scene.advance(0.1);
    shown.apply(&scene.patch());
    assert!((shown.draw_list()[1].1.opacity - 0.5).abs() < 1e-6);
    scene.advance(0.1);
    let p = scene.patch();
    shown.apply(&p);
    assert!(p.records.is_empty() && p.order.len() <= 1, "{p:?}");
    assert_eq!(shown.draw_list().len(), 2);
    assert!(scene.is_settled());

    let mut c = SceneBuilder::new();
    row(&mut c, 0, 0.0);
    scene.reconcile(c.finish(), Fades { enter: 0.2, exit: 0.2 });
    scene.advance(0.1);
    assert!(scene.hold_exit(Key::of(("row", 2))) && !scene.hold_exit(Key::of(("row", 0))), "only an exiting slot can be held");
    scene.set_transform(Key::of(("row", 2)), Transform::translate(0.0, 90.0));
    scene.advance(1.0);
    shown.apply(&scene.patch());
    assert_eq!(shown.draw_list()[1].1.opacity, 1.0, "a held exit stays whole past its fade while its owner moves it");
    assert_eq!(shown.draw_list()[1].1.translate, [0.0, 90.0]);
    scene.end_exits([Key::of(("row", 2))]);
    shown.apply(&scene.patch());
    assert_eq!(shown.draw_list().len(), 1, "and goes at once when its owner ends it");
    assert!(scene.transform(Key::of(("row", 2))).is_none() && scene.is_settled());
}

#[test]
fn an_entering_row_fades_in_and_a_returning_row_revives() {
    let fades = Fades { enter: 0.25, exit: 0.25 };
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    let mut a = SceneBuilder::new();
    row(&mut a, 0, 0.0);
    scene.reconcile(a.finish(), Fades::NONE);
    shown.apply(&scene.patch());
    assert_eq!((shown.opacity, shown.fraction), (1.0, 1.0));
    assert_eq!(shown.draw_list().len(), 1);
    let mut b = SceneBuilder::new();
    row(&mut b, 0, 0.0);
    row(&mut b, 1, 20.0);
    scene.reconcile(b.finish(), fades);
    shown.apply(&scene.patch());
    assert_eq!(shown.draw_list()[1].1.opacity, 0.0);
    scene.advance(0.125);
    shown.apply(&scene.patch());
    assert!((shown.draw_list()[1].1.opacity - 0.5).abs() < 1e-6);
    let mut c = SceneBuilder::new();
    row(&mut c, 0, 0.0);
    scene.reconcile(c.finish(), fades);
    scene.advance(0.0625);
    shown.apply(&scene.patch());
    assert_eq!(shown.draw_list().len(), 2, "the exiting row stays while it fades");
    assert!((shown.draw_list()[1].1.opacity - 0.25).abs() < 1e-6);
    let mut d = SceneBuilder::new();
    row(&mut d, 0, 0.0);
    row(&mut d, 1, 20.0);
    scene.reconcile(d.finish(), fades);
    scene.advance(0.0625);
    shown.apply(&scene.patch());
    assert_eq!(shown.draw_list().len(), 2);
    assert!((shown.draw_list()[1].1.opacity - 0.5).abs() < 1e-6);
    scene.advance(1.0);
    shown.apply(&scene.patch());
    assert_eq!(shown.opacity, 1.0);
    assert!(shown.draw_list().iter().all(|(_, s)| s.opacity == 1.0));
    assert_eq!(bytes(&shown.draw_list()), bytes(&scene.draw_list()));
}

fn layers(names: &[&str], grouped: bool) -> Build {
    let mut b = SceneBuilder::new();
    for &name in names {
        let s = b.slot(Key::of(("layer", name)), Transform::IDENTITY);
        b.set_slot(s);
        let draw = |b: &mut SceneBuilder| {
            b.rect(Key::of(("paint", name)), Rect::new(0.0, 0.0, 40.0, 20.0), &RectStyle::fill(Color::hex(0x3d8bf0)));
            b.hit_area(Key::of(("layer", name)), Rect::new(0.0, 0.0, 40.0, 20.0));
        };
        if grouped {
            if b.group(Key::of(("group", name)), Stamp::fresh()) {
                continue;
            }
            draw(&mut b);
            b.end_group();
        } else {
            draw(&mut b);
        }
        b.set_slot(SlotId::NONE);
    }
    b.finish()
}

#[test]
fn overlapping_rows_respect_visible_paint_order_during_entry_and_exit() {
    let fades = Fades { enter: 0.2, exit: 0.2 };
    let at = Point::new(20.0, 10.0);
    let layer = |name: &str| Some(Key::of(("layer", name)));
    for grouped in [false, true] {
        let mut scene = Scene::new();
        scene.reconcile(layers(&["b", "a"], grouped), Fades::NONE);
        assert_eq!(scene.hit(at), layer("a"), "A is drawn over B, grouped {grouped}");
        scene.reconcile(layers(&["b"], grouped), fades);
        assert_eq!(scene.draw_list().last().map(|(_, s)| s.opacity), Some(1.0), "A is still drawn at full opacity");
        assert_eq!(scene.hit(at), layer("a"), "an exiting row still painted over B keeps the click, grouped {grouped}");
        assert_eq!(scene.extent(Key::of(("layer", "a"))), Some(Rect::new(0.0, 0.0, 40.0, 20.0)));
        scene.advance(0.2);
        assert_eq!(scene.hit(at), layer("b"), "once A is gone B takes the click, grouped {grouped}");
        scene.reconcile(layers(&["b", "c"], grouped), fades);
        assert_eq!(scene.draw_list().last().map(|(_, s)| s.opacity), Some(0.0), "C enters unpainted");
        assert_eq!(scene.hit(at), layer("b"), "an entering row not yet painted lets the click through to B, grouped {grouped}");
        scene.advance(0.2);
        assert_eq!(scene.hit(at), layer("c"), "grouped {grouped}");
    }
}

fn owned_layers(names: &[&str]) -> Build {
    let mut b = SceneBuilder::new();
    for &name in names {
        let s = b.slot(Key::of(("layer", name)), Transform::IDENTITY);
        b.set_slot(s);
        b.own(Some((Key::of(("layer", name)), Reach::EXACT)));
        b.rect(Key::of(("paint", name)), Rect::new(0.0, 0.0, 40.0, 20.0), &RectStyle::fill(Color::hex(0x3d8bf0)));
        b.own(None);
        b.set_slot(SlotId::NONE);
    }
    b.finish()
}

#[test]
fn an_exiting_lower_layer_cannot_steal_a_click_from_an_opaque_survivor() {
    let fades = Fades { enter: 0.25, exit: 0.25 };
    let at = Point::new(20.0, 10.0);
    let layer = |name: &str| Some(Key::of(("layer", name)));
    let mut scene = Scene::new();
    scene.reconcile(owned_layers(&["a", "b"]), Fades::NONE);
    scene.reconcile(owned_layers(&["c", "b"]), fades);
    scene.advance(0.125);
    let painted: Vec<u32> = scene.draw_list().iter().map(|(_, s)| s.opacity.to_bits()).collect();
    assert_eq!(painted, [0.5f32, 0.5, 1.0].map(f32::to_bits), "A fading out and C fading in are painted beneath the opaque B");
    assert_eq!(scene.hit(at), layer("b"), "B, fully opaque above both, takes the click");
    let mut scene = Scene::new();
    scene.reconcile(owned_layers(&["a"]), Fades::NONE);
    scene.reconcile(owned_layers(&["c"]), fades);
    scene.advance(0.125);
    assert_eq!(scene.hit(at), layer("c"), "at the exact half-opacity tie C, painted above A, wins as it is painted");
}

#[test]
fn the_pick_epoch_moves_only_when_a_pick_at_a_resting_point_can_change() {
    let fades = Fades { enter: 0.25, exit: 0.25 };
    let mut scene = Scene::new();
    scene.reconcile(layers(&["b", "a"], false), Fades::NONE);
    let mut last = scene.pick_epoch();
    let mut moved = |scene: &Scene, what: &str, want: bool| {
        assert_eq!(scene.pick_epoch() != last, want, "{what}");
        last = scene.pick_epoch();
    };
    scene.set_fraction(1.0);
    scene.set_transform(Key::of(("layer", "a")), Transform::IDENTITY);
    scene.advance(0.25);
    moved(&scene, "the same fraction, the same transform and no fade", false);
    scene.set_fraction(0.5);
    moved(&scene, "a new fraction", true);
    scene.set_transform(Key::of(("layer", "a")), Transform::translate(1.0, 0.0));
    moved(&scene, "a slot that moved", true);
    scene.reconcile(layers(&["b"], false), fades);
    moved(&scene, "a reconcile", true);
    scene.advance(0.0625);
    moved(&scene, "a fade that stays above half", false);
    scene.advance(0.125);
    moved(&scene, "a fade that crosses half", true);
    scene.advance(1.0);
    moved(&scene, "a fade that ends below half", false);
}

#[test]
fn a_fading_row_takes_input_while_it_is_at_least_half_painted() {
    let fades = Fades { enter: 0.25, exit: 0.25 };
    let at = Point::new(20.0, 10.0);
    let (a, b, c) = (Key::of(("layer", "a")), Key::of(("layer", "b")), Key::of(("layer", "c")));
    let mut scene = Scene::new();
    scene.reconcile(layers(&["b", "a"], false), Fades::NONE);
    scene.reconcile(layers(&["b"], false), fades);
    scene.advance(0.125);
    assert_eq!((scene.hit(at), scene.extent(a).is_some()), (Some(a), true), "half faded out, A still takes input");
    scene.advance(0.0078125);
    assert_eq!((scene.hit(at), scene.extent(a)), (Some(b), None), "past half faded out, A takes none");
    scene.advance(1.0);
    scene.reconcile(layers(&["b", "c"], false), fades);
    scene.advance(0.1171875);
    assert_eq!((scene.hit(at), scene.extent(c)), (Some(b), None), "short of half faded in, C takes none");
    scene.advance(0.0078125);
    assert_eq!((scene.hit(at), scene.extent(c).is_some()), (Some(c), true), "half faded in, C takes input");
}

fn clipped(b: &mut SceneBuilder, key: u32, y: f32, clip: Rect, colour: u32) {
    let s = b.slot(Key::of(("row", key)), Transform::translate(0.0, y));
    b.set_slot(s);
    let c = b.clip(clip);
    b.set_clip(c);
    b.rect(Key::of(("bar", key)), Rect::new(0.0, 0.0, 50.0, 10.0), &RectStyle::fill(Color::hex(colour)));
    b.hit_area(Key::of(("row", key)), Rect::new(0.0, 0.0, 100.0, 20.0));
    b.node(Node::new(Key::of(("row", key)), Role::Row, Rect::new(0.0, 0.0, 100.0, 20.0)));
    b.set_clip(ClipId::WIDGET);
    b.set_slot(SlotId::NONE);
}

#[test]
fn a_fading_record_keeps_the_clip_it_was_drawn_with() {
    let (first, second) = (Rect::new(0.0, 0.0, 100.0, 50.0), Rect::new(0.0, 60.0, 100.0, 200.0));
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    let mut a = SceneBuilder::new();
    clipped(&mut a, 1, 0.0, first, 0x111111);
    scene.reconcile(a.finish(), Fades::NONE);
    shown.apply(&scene.patch());
    let mut b = SceneBuilder::new();
    clipped(&mut b, 2, 70.0, second, 0x222222);
    scene.reconcile(b.finish(), Fades { enter: 0.2, exit: 0.2 });
    shown.apply(&scene.patch());
    let fading = shown.draw_list().into_iter().find(|(r, _)| r.color == Color::hex(0x111111).0).expect("the fading record is still drawn");
    assert!(fading.0.clip != 0);
    assert_eq!(shown.clips.get(usize::from(fading.0.clip) - 1), Some(&first));
    let entering = shown.draw_list().into_iter().find(|(r, _)| r.color == Color::hex(0x222222).0).expect("the new record");
    assert_eq!(shown.clips.get(usize::from(entering.0.clip) - 1), Some(&second));
    scene.advance(1.0);
    shown.apply(&scene.patch());
    assert_eq!(shown.draw_list().len(), 1);
    let fades = Fades { enter: 0.0, exit: 0.5 };
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    let mut b = SceneBuilder::new();
    clipped(&mut b, 1, 0.0, first, 0x111111);
    scene.reconcile_from(&mut b, fades);
    shown.apply(&scene.patch());
    scene.reconcile_from(&mut b, fades);
    shown.apply(&scene.patch());
    b.clip(second);
    scene.reconcile_from(&mut b, fades);
    shown.apply(&scene.patch());
    let drawn = shown.draw_list();
    assert_eq!(drawn.len(), 1, "the record still fades");
    assert_eq!(shown.clips.get(usize::from(drawn[0].0.clip) - 1), Some(&first), "a clip declared alone does not take the fading record's place");
    assert_eq!(bytes(&drawn), bytes(&scene.draw_list()));
}

#[test]
fn hits_and_nodes_stop_at_the_clip_they_were_drawn_in() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    clipped(&mut b, 1, -15.0, Rect::new(0.0, 0.0, 400.0, 100.0), 0x333333);
    scene.reconcile(b.finish(), Fades::NONE);
    assert_eq!(scene.hit(Point::new(5.0, -10.0)), None, "the scrolled-off part of the row takes no click");
    assert_eq!(scene.hit(Point::new(5.0, 2.0)), Some(Key::of(("row", 1u32))));
    let node = &scene.semantics()[0];
    assert_eq!(node.bounds, Rect::new(0.0, 0.0, 100.0, 5.0));
}

#[test]
fn a_zero_time_step_leaves_a_fade_running() {
    let fades = Fades { enter: 0.25, exit: 0.25 };
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    let mut a = SceneBuilder::new();
    row(&mut a, 0, 0.0);
    scene.reconcile(a.finish(), fades);
    scene.advance(0.0);
    scene.advance(1.0);
    shown.apply(&scene.patch());
    assert_eq!(shown.draw_list()[0].1.opacity, 1.0, "the entering row arrives");
    scene.reconcile(SceneBuilder::new().finish(), fades);
    scene.advance(0.0);
    scene.advance(1.0);
    shown.apply(&scene.patch());
    assert!(shown.draw_list().is_empty(), "the exiting row leaves");
    assert!(scene.is_settled());
}

#[test]
fn a_huge_axis_jump_snaps_instead_of_overflowing() {
    let rules = AxisRules { settle: 0.32, grow: 0.4, shrink_ratio: 0.18, shrink_delay: 0.4 };
    let mut axis = AxisFollower::at(0.0);
    for _ in 0..30 {
        let v = axis.step(3.0e38, 0.0, &rules, 1.0 / 60.0);
        assert!(v.is_finite(), "{v}");
    }
    let v = axis.step(10.0, 0.0, &rules, 1.0 / 60.0);
    assert!(v.is_finite(), "{v}");
}

#[test]
fn an_area_tween_with_a_moving_baseline_is_refused_by_name() {
    let from = Area { x0: 0.0, x1: 10.0, top0: 0.0, top1: 0.0, bottom: 20.0 };
    let to = Area { bottom: 30.0, ..from };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    b.area(Key::of("area"), Tween::new(from, to), &AreaPaint::Solid(Color::hex(0x3d8bf0)));
    rect_in(&mut b, "after", 0x111111);
    if !b.group(Key::of("g"), Stamp::fresh()) {
        rect_in(&mut b, "inside", 0x222222);
        b.tiled_area(Key::of("tiled"), Tween::new(from, to), &AreaPaint::Solid(Color::hex(0x3d8bf0)));
        assert_eq!(b.end_group(), GroupEnd::Dropped);
    }
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(scene.draw_list().iter().map(|(r, _)| r.color).collect::<Vec<_>>(), colours(&[0x111111]));
    assert_eq!(&*scene.faults(), [fault(FaultKind::MovingBaseline, Key::of("area"), None), fault(FaultKind::MovingBaseline, Key::of("tiled"), Some(Key::of("g")))]);
}

#[test]
fn a_rank_glide_and_a_domain_change_are_slot_writes_only() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let series = b.slot(Key::of("series"), Transform::project((0.0, 100.0), (0.0, 300.0), (0.0, 10.0), (200.0, 0.0)));
    b.set_slot(series);
    for h in 0..400u32 {
        let (x0, x1) = (h as f32, h as f32 + 1.0);
        b.line(Key::of(("seg", h)), (Point::new(x0, (x0 * 0.1).sin()), Point::new(x1, (x1 * 0.1).sin())), 1.75, Color::hex(0x3d8bf0));
    }
    b.set_slot(SlotId::NONE);
    for k in 0..28 {
        row(&mut b, k, k as f32 * 20.0);
    }
    scene.reconcile(b.finish(), Fades::NONE);
    let first = scene.patch();
    assert!(first.bytes() > 400 * 64);
    scene.set_transform(Key::of("series"), Transform::project((10.0, 110.0), (0.0, 300.0), (0.0, 12.0), (200.0, 0.0)));
    scene.set_transform(Key::of(("row", 3)), Transform::translate(0.0, 47.5));
    scene.set_fraction(0.25);
    let p = scene.patch();
    assert!(p.records.is_empty() && p.order.is_empty());
    assert_eq!(p.slots.len(), 2);
    assert!(p.widget.is_some(), "the fraction is the widget's own state");
    assert_eq!(p.bytes(), 2 * (8 + std::mem::size_of::<SlotRecord>()) + 8, "two slot records in their runs and the widget state, nothing else");
}

#[test]
fn riding_slots_move_with_their_parent_which_alone_is_written_when_it_moves() {
    let mut scene = Scene::new();
    let ride = |window: Transform| {
        let mut b = SceneBuilder::new();
        b.slot(Key::of("window"), window);
        for k in 0..400u32 {
            let s = b.ride(Key::of(("line", k)), Key::of("window"), Transform::translate(0.0, k as f32 * 20.0).with_opacity(0.5));
            b.set_slot(s);
            b.rect(Key::of(("bar", k)), Rect::new(0.0, 0.0, 50.0, 10.0), &RectStyle::fill(Color::hex(0x3d8bf0)));
            b.hit_area(Key::of(("line", k)), Rect::new(0.0, 0.0, 50.0, 10.0));
        }
        b.set_slot(SlotId::NONE);
        b.finish()
    };
    scene.reconcile(ride(Transform::translate(100.0, 0.0)), Fades::NONE);
    let first = scene.patch();
    let parent = first.slots.iter().filter(|s| s.parent != 0).map(|s| s.parent).next().expect("the lines ride the window");
    assert!(first.slots.iter().filter(|s| s.parent != 0).all(|s| s.parent == parent && s.opacity == 0.5), "every line rides the one window and keeps its own opacity");
    assert_eq!(scene.hit(Point::new(105.0, 25.0)), Some(Key::of(("line", 1))), "a hit composes the window and the line");
    let mut shown = Presented::default();
    shown.apply(&first);
    let drawn = scene.draw_list();
    assert!(drawn.iter().all(|(_, s)| s.parent == 0), "a drawn slot names no slot index");
    assert_eq!((drawn[1].1.translate, drawn[1].1.opacity), ([100.0, 20.0], 0.5), "the second line is drawn where the window puts it");
    assert_eq!(bytes(&shown.draw_list()), bytes(&drawn), "the presented copy draws the same");
    scene.reconcile(ride(Transform::translate(300.0, 0.0)), Fades::NONE);
    let moved = scene.patch();
    assert_eq!(moved.slots.len(), 1, "moving the window writes the window alone: {} slots", moved.slots.len());
    assert_eq!(scene.hit(Point::new(105.0, 25.0)), None);
    assert_eq!(scene.hit(Point::new(305.0, 25.0)), Some(Key::of(("line", 1))));
}

#[test]
fn hits_and_semantics_follow_the_slot_the_picture_uses() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    row(&mut b, 0, 0.0);
    row(&mut b, 1, 20.0);
    scene.reconcile(b.finish(), Fades::NONE);
    assert_eq!(scene.hit(Point::new(5.0, 25.0)), Some(Key::of(("row", 1))));
    scene.set_transform(Key::of(("row", 1)), Transform::translate(0.0, 60.0));
    assert_eq!(scene.hit(Point::new(5.0, 25.0)), None);
    assert_eq!(scene.hit(Point::new(5.0, 65.0)), Some(Key::of(("row", 1))));
    let nodes = scene.semantics();
    assert_eq!(nodes[1].bounds, Rect::new(0.0, 60.0, 100.0, 80.0));
    assert_eq!(nodes[1].value.as_ref().map(|v| v.spoken.as_str()), Some("1204 divisions"));
    assert_eq!(nodes[1].hour, Some(7));
}

#[test]
fn the_axis_never_clips_data_and_shrinks_only_after_its_delay() {
    let rules = AxisRules { settle: 0.32, grow: 0.4, shrink_ratio: 0.18, shrink_delay: 0.4 };
    let mut axis = AxisFollower::at(100.0);
    assert_eq!(axis.step(200.0, 150.0, &rules, 1.0 / 60.0), 150.0);
    for _ in 0..60 {
        axis.step(200.0, 150.0, &rules, 1.0 / 60.0);
    }
    assert!((axis.value() - 200.0).abs() < 1.0);
    for _ in 0..20 {
        axis.step(100.0, 90.0, &rules, 1.0 / 60.0);
    }
    assert!((axis.value() - 200.0).abs() < 1.0);
    for _ in 0..120 {
        axis.step(100.0, 90.0, &rules, 1.0 / 60.0);
    }
    assert!((axis.value() - 100.0).abs() < 3.0, "{}", axis.value());
    assert_eq!(axis.step(190.0, 185.0, &rules, 1.0 / 60.0), 185.0);
}



fn emit(b: &mut SceneBuilder, space: u8, m: &MarkSpec) {
    let g = m.geom.map(f32::from);
    let c = Color::rgba(m.color, 255 - m.color, 7, 255);
    let key = Key::of(("mark", space, m.key));
    match m.kind {
        0 => b.rect(key, Rect::new(g[0], g[1], g[2], g[3]), &RectStyle::fill(c).radius(3.0)),
        1 => b.rect(key, Tween::new(Rect::new(g[0], g[1], g[2], g[3]), Rect::new(g[0], g[1], g[2] + 5.0, g[3])), &RectStyle::fill(c)),
        2 => {
            let text = ShapedText {
                glyphs: m.glyphs.iter().enumerate().map(|(i, &id)| PlacedGlyph { id: GlyphId(u32::from(id)), x: i as i32 * 7, y: 0 }).collect(),
                width: m.glyphs.len() as f32 * 7.0,
                ..ShapedText::default()
            };
            b.text(key, Point::new(g[0], g[1]), &text, c);
        }
        3 => b.line(key, (Point::new(g[0], g[1]), Point::new(g[2], g[3])), 1.75, c),
        _ => b.sector(key, Point::new(g[0], g[1]), (10.0, 20.0), (0.0, f32::from(m.color) / 40.0), 1.5, c),
    }
}

#[derive(Clone, Debug)]
struct GroupSpec {
    variants: [Vec<MarkSpec>; 2],
}

#[derive(Clone, Debug)]
struct StepSpec {
    groups: Vec<(usize, usize, i16)>,
    loose: Vec<MarkSpec>,
}

fn unique(marks: Vec<MarkSpec>) -> Vec<MarkSpec> {
    let mut seen = std::collections::HashSet::new();
    marks.into_iter().filter(|m| seen.insert(m.key)).collect()
}

fn group_specs() -> impl Strategy<Value = Vec<GroupSpec>> {
    let marks = || proptest::collection::vec(mark_spec(), 0..6).prop_map(unique);
    proptest::collection::vec((marks(), marks()).prop_map(|(a, b)| GroupSpec { variants: [a, b] }), 1..8)
}

fn step_specs() -> impl Strategy<Value = Vec<StepSpec>> {
    let step = (
        proptest::collection::vec((0usize..8, 0usize..2, any::<i16>()), 0..8),
        proptest::collection::vec(mark_spec(), 0..4).prop_map(unique),
    )
        .prop_map(|(mut groups, loose)| {
            let mut seen = std::collections::HashSet::new();
            groups.retain(|g| seen.insert(g.0));
            StepSpec { groups, loose }
        });
    proptest::collection::vec(step, 1..6)
}

fn grouped(b: &mut SceneBuilder, groups: &[GroupSpec], stamps: &[[Stamp; 2]], step: &StepSpec) {
    let list = b.node(Node::new(Key::of("list"), Role::List, Rect::new(0.0, 0.0, 400.0, 300.0)).hour(9));
    b.set_parent(Some(list));
    for m in &step.loose {
        emit(b, 255, m);
    }
    for &(g, v, y) in &step.groups {
        let Some(spec) = groups.get(g) else { continue };
        let slot = b.slot(Key::of(("row", g)), Transform::translate(0.0, f32::from(y)));
        b.set_slot(slot);
        let space = g as u8;
        if !b.group(Key::of(("group", g)), stamps[g][v]) {
            let clip = b.clip(Rect::new(0.0, f32::from(space), 300.0, 200.0));
            for (k, m) in spec.variants[v].iter().enumerate() {
                b.set_clip(if k % 2 == 0 { clip } else { ClipId::WIDGET });
                emit(b, space, m);
            }
            b.hit_area(Key::of(("hit", g)), Rect::new(0.0, 0.0, 100.0, 20.0));
            b.node(Node::new(Key::of(("node", g)), Role::ListItem, Rect::new(0.0, 0.0, 100.0, 20.0)).name(format!("g{g} v{v}")));
            b.end_group();
        }
        b.set_slot(SlotId::NONE);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn kept_groups_give_the_same_scene_as_a_full_rebuild(groups in group_specs(), steps in step_specs(), fade in any::<bool>()) {
        let stamps: Vec<[Stamp; 2]> = groups.iter().map(|_| [Stamp::fresh(), Stamp::fresh()]).collect();
        let fades = if fade { Fades { enter: 0.2, exit: 0.15 } } else { Fades::NONE };
        let (mut kept, mut full) = (Scene::new(), Scene::new());
        let mut shown = Presented::default();
        let mut builder = SceneBuilder::new();
        let mut before: Vec<(usize, usize)> = Vec::new();
        for step in &steps {
            let now: Vec<(usize, usize)> = step.groups.iter().filter(|g| g.0 < groups.len()).map(|g| (g.0, g.1)).collect();
            let same_clips = |i: usize| before.len() > i && before[..i].iter().map(|g| g.0).eq(now[..i].iter().map(|g| g.0));
            let expect_kept = now.iter().enumerate().filter(|(i, g)| same_clips(*i) && before[*i] == **g).count();
            before = now;
            grouped(&mut builder, &groups, &stamps, step);
            kept.reconcile_from(&mut builder, fades);
            prop_assert_eq!(kept.last_reconcile().groups_kept, expect_kept);
            let mut fresh = SceneBuilder::new();
            grouped(&mut fresh, &groups, &stamps, step);
            prop_assert_eq!(fresh.finish().kept_groups(), 0);
            let mut fresh = SceneBuilder::new();
            grouped(&mut fresh, &groups, &stamps, step);
            full.reconcile(fresh.finish(), fades);
            shown.apply(&kept.patch());
            let _ = full.patch();
            prop_assert_eq!(bytes(&resolved(kept.draw_list())), bytes(&resolved(full.draw_list())));
            prop_assert_eq!(bytes(&shown.draw_list()), bytes(&kept.draw_list()));
            prop_assert_eq!(kept.semantics(), full.semantics());
            for y in [-30_000.0f32, -10.0, 5.0, 15.0, 120.0, 30_000.0] {
                prop_assert_eq!(kept.hit(Point::new(50.0, y)), full.hit(Point::new(50.0, y)));
            }
            kept.advance(0.1);
            full.advance(0.1);
        }
    }

    #[test]
    fn a_text_length_change_within_its_reserve_patches_a_bounded_amount_wherever_it_sits(a in scene_spec(), pick in any::<prop::sample::Index>(), grow in any::<prop::sample::Index>(), glyph in 0u8..12) {
        let texts: Vec<usize> = (0..a.marks.len()).filter(|&i| a.marks[i].kind == 2).collect();
        prop_assume!(!texts.is_empty());
        let i = texts[pick.index(texts.len())];
        let len = a.marks[i].glyphs.len();
        let reserve = len + len / 4 + 2;
        let new_len = grow.index(reserve + 1);
        let mut b = a.clone();
        b.marks[i].glyphs.resize(new_len, glyph);
        let mut scene = Scene::new();
        let mut shown = Presented::default();
        scene.reconcile(build(&a), Fades::NONE);
        shown.apply(&scene.patch());
        scene.reconcile(build(&b), Fades::NONE);
        let p = scene.patch();
        prop_assert!(p.records.len() <= new_len, "{} records for {} glyphs", p.records.len(), new_len);
        prop_assert!(p.order.len() <= reserve, "{} order entries for a reserve of {}", p.order.len(), reserve);
        prop_assert!(p.order_len.is_none(), "the order kept its length");
        prop_assert!(p.bytes() <= new_len * 64 + reserve * 4 + 64, "{} bytes", p.bytes());
        shown.apply(&p);
        prop_assert_eq!(bytes(&resolved(shown.draw_list())), bytes(&expected(&build(&b))));
    }
}

fn rect_in(b: &mut SceneBuilder, key: &str, colour: u32) {
    b.rect(Key::of(key), Rect::new(0.0, 0.0, 20.0, 10.0), &RectStyle::fill(Color::hex(colour)));
}

fn same_as_fresh(kept: &Scene, fresh: Build) {
    let mut full = Scene::new();
    full.reconcile(fresh, Fades::NONE);
    assert_eq!(bytes(&resolved(kept.draw_list())), bytes(&resolved(full.draw_list())));
    assert_eq!(kept.semantics(), full.semantics());
}

#[test]
fn a_group_is_kept_only_under_the_slot_and_clip_it_was_drawn_under() {
    let stamp = Stamp::fresh();
    let (one, two) = (Rect::new(0.0, 0.0, 100.0, 100.0), Rect::new(0.0, 50.0, 100.0, 100.0));
    let draw = |b: &mut SceneBuilder, later: bool| {
        let a = b.slot(Key::of("a"), Transform::translate(0.0, 0.0));
        let s = b.slot(Key::of("b"), Transform::translate(0.0, 40.0));
        let c1 = b.clip(one);
        let c2 = b.clip(two);
        b.set_slot(if later { s } else { a });
        b.set_clip(if later { c2 } else { c1 });
        let kept = b.group(Key::of("g"), stamp);
        if !kept {
            rect_in(b, "r", 0x123456);
            b.end_group();
        }
        kept
    };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    assert!(!draw(&mut b, false));
    scene.reconcile_from(&mut b, Fades::NONE);
    assert!(!draw(&mut b, true), "a different slot or clip is a different picture");
    scene.reconcile_from(&mut b, Fades::NONE);
    let mut fresh = SceneBuilder::new();
    draw(&mut fresh, true);
    same_as_fresh(&scene, fresh.finish());
}

#[test]
fn a_mark_returning_while_its_old_copy_fades_is_drawn_once() {
    let fades = Fades { enter: 0.0, exit: 0.5 };
    let (one, two) = (Stamp::fresh(), Stamp::fresh());
    let draw = |b: &mut SceneBuilder, step: u32| {
        let stamp = if step == 0 { one } else { two };
        if !b.group(Key::of("g"), stamp) {
            if step == 0 {
                let a = b.slot(Key::of("a"), Transform::translate(0.0, 10.0));
                b.set_slot(a);
                rect_in(b, "k", 0x111111);
            }
            b.end_group();
        }
        if step == 2 {
            rect_in(b, "k", 0x222222);
        }
    };
    let (mut kept, mut full) = (Scene::new(), Scene::new());
    let mut b = SceneBuilder::new();
    for step in 0..3 {
        draw(&mut b, step);
        kept.reconcile_from(&mut b, fades);
        let mut fresh = SceneBuilder::new();
        draw(&mut fresh, step);
        full.reconcile(fresh.finish(), fades);
        assert_eq!(bytes(&resolved(kept.draw_list())), bytes(&resolved(full.draw_list())), "step {step}");
        kept.advance(0.1);
        full.advance(0.1);
    }
    assert_eq!(kept.last_reconcile().groups_kept, 1);
    let colours: Vec<u32> = kept.draw_list().iter().map(|(r, _)| r.color).collect();
    assert_eq!(colours, [Color::hex(0x222222).0]);
}

#[test]
fn a_kept_group_keeps_the_slots_it_declared_and_wrote() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder| {
        b.slot(Key::of("earlier"), Transform::translate(0.0, 1.0));
        if !b.group(Key::of("g"), stamp) {
            let s = b.slot(Key::of("inner"), Transform::translate(0.0, 5.0));
            b.set_slot(s);
            rect_in(b, "r", 0x123456);
            let e = b.slot(Key::of("earlier"), Transform::translate(0.0, 9.0));
            b.set_slot(e);
            rect_in(b, "q", 0x654321);
            b.end_group();
        }
    };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    draw(&mut b);
    scene.reconcile_from(&mut b, Fades::NONE);
    draw(&mut b);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(scene.last_reconcile().groups_kept, 1);
    let mut fresh = SceneBuilder::new();
    draw(&mut fresh);
    let mut full = Scene::new();
    full.reconcile(fresh.finish(), Fades::NONE);
    assert_eq!(bytes(&resolved(scene.draw_list())), bytes(&resolved(full.draw_list())));
    assert_eq!(scene.transform(Key::of("earlier")), Some(Transform::translate(0.0, 9.0)));
}

#[test]
fn a_builder_keeps_groups_only_for_the_scene_it_is_bound_to() {
    let (old, new) = (Stamp::fresh(), Stamp::fresh());
    let draw = |b: &mut SceneBuilder, stamp: Stamp, colour: u32| {
        if !b.group(Key::of("g"), stamp) {
            rect_in(b, "r", colour);
            b.end_group();
        }
    };
    let colours = |scene: &Scene| scene.draw_list().iter().map(|(r, _)| r.color).collect::<Vec<u32>>();
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    draw(&mut b, old, 0x111111);
    scene.reconcile_from(&mut b, Fades::NONE);
    let held = scene.clone();
    draw(&mut b, new, 0x222222);
    scene.reconcile_from(&mut b, Fades::NONE);
    scene = held;
    b.clear();
    b.bind(&scene);
    draw(&mut b, new, 0x222222);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!((scene.last_reconcile().groups_kept, colours(&scene)), (0, vec![Color::hex(0x222222).0]), "a scene put back from an earlier copy is drawn again, not kept from");
    b.clear();
    b.bind(&scene);
    draw(&mut b, new, 0x222222);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(scene.last_reconcile().groups_kept, 1, "the scene it last filled keeps the group");
    b.clear();
    draw(&mut b, new, 0x222222);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!((scene.last_reconcile().groups_kept, colours(&scene)), (0, vec![Color::hex(0x222222).0]), "a build begun without naming its scene keeps nothing");
}

#[test]
#[should_panic(expected = "a build keeps groups only for the scene its builder was bound to")]
fn a_build_bound_to_one_scene_is_refused_by_another() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder| {
        if !b.group(Key::of("g"), stamp) {
            rect_in(b, "r", 0x123456);
            b.end_group();
        }
    };
    let (mut one, mut other) = (Scene::new(), Scene::new());
    let mut b = SceneBuilder::new();
    draw(&mut b);
    one.reconcile_from(&mut b, Fades::NONE);
    draw(&mut b);
    other.reconcile_from(&mut b, Fades::NONE);
}

fn kept_and_fresh(draw: &dyn Fn(&mut SceneBuilder, usize), steps: usize) -> Vec<(Vec<u32>, usize)> {
    let mut kept = Scene::new();
    let mut b = SceneBuilder::new();
    let mut out = Vec::new();
    for step in 0..steps {
        draw(&mut b, step);
        kept.reconcile_from(&mut b, Fades::NONE);
        let mut fresh = SceneBuilder::new();
        draw(&mut fresh, step);
        let mut full = Scene::new();
        full.reconcile(fresh.finish(), Fades::NONE);
        assert_eq!(bytes(&resolved(kept.draw_list())), bytes(&resolved(full.draw_list())), "step {step}");
        assert_eq!(kept.semantics(), full.semantics(), "step {step}");
        assert_eq!(kept.faults(), full.faults(), "step {step}");
        out.push((kept.draw_list().iter().map(|(r, _)| r.color).collect(), kept.faults().len()));
    }
    out
}

fn colours(hex: &[u32]) -> Vec<u32> {
    hex.iter().map(|&h| Color::hex(h).0).collect()
}

#[test]
fn a_duplicate_mark_key_is_not_drawn_and_is_counted() {
    let (red, green, blue) = (0xff0000, 0x00ff00, 0x0000ff);
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    rect_in(&mut b, "k", red);
    rect_in(&mut b, "k", green);
    b.rect(Key::of("k").child(2u32), Rect::new(0.0, 0.0, 20.0, 10.0), &RectStyle::fill(Color::hex(blue)));
    scene.reconcile_from(&mut b, Fades::NONE);
    let drawn: Vec<u32> = scene.draw_list().iter().map(|(r, _)| r.color).collect();
    assert_eq!(drawn, colours(&[red, blue]));
    assert_eq!(scene.faults().len(), 1);
    let _ = scene.patch();
    rect_in(&mut b, "k", green);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(scene.faults().len(), 0);
    let p = scene.patch();
    assert_eq!(p.records.len(), 1, "the second key that now appears alone is the same mark");
    assert!(p.order_runs.iter().all(|r| r.first == 0), "{p:?}");
    scene.reconcile_from(&mut b, Fades::NONE);
    assert!(scene.draw_list().is_empty());
    assert_eq!(scene.faults().len(), 0);
}

#[test]
fn a_loose_mark_reusing_a_kept_groups_key_is_not_drawn() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder, step: usize| {
        if !b.group(Key::of("g"), stamp) {
            rect_in(b, "k", 0x111111);
            b.end_group();
        }
        if step == 1 || step == 2 {
            rect_in(b, "k", 0x222222);
        }
    };
    let steps = kept_and_fresh(&draw, 4);
    assert_eq!(steps[1], (colours(&[0x111111]), 1));
    assert_eq!(steps[2], (colours(&[0x111111]), 1));
    assert_eq!(steps[3], (colours(&[0x111111]), 0));
}

#[test]
fn a_loose_mark_before_a_kept_group_takes_its_key_and_the_group_is_rebuilt_next() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder, step: usize| {
        if step == 1 {
            rect_in(b, "k", 0x222222);
        }
        if !b.group(Key::of("g"), stamp) {
            rect_in(b, "k", 0x111111);
            rect_in(b, "other", 0x333333);
            b.end_group();
        }
    };
    let steps = kept_and_fresh(&draw, 4);
    assert_eq!(steps[1], (colours(&[0x222222]), 1), "the group that loses its key is dropped whole");
    assert_eq!(steps[2], (colours(&[0x111111, 0x333333]), 0));
    assert_eq!(steps[3], (colours(&[0x111111, 0x333333]), 0));
}

#[test]
fn a_group_whose_duplicate_was_dropped_draws_it_once_the_first_copy_leaves() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder, step: usize| {
        if step == 0 {
            rect_in(b, "k", 0x222222);
        }
        if !b.group(Key::of("g"), stamp) {
            rect_in(b, "k", 0x111111);
            b.end_group();
        }
    };
    let steps = kept_and_fresh(&draw, 3);
    assert_eq!(steps[0], (colours(&[0x222222]), 1));
    assert_eq!(steps[1], (colours(&[0x111111]), 0));
    assert_eq!(steps[2], (colours(&[0x111111]), 0));
}

#[test]
fn a_duplicate_group_key_is_not_drawn_and_is_counted() {
    let (one, two) = (Stamp::fresh(), Stamp::fresh());
    let draw = |b: &mut SceneBuilder, _: usize| {
        if !b.group(Key::of("g"), one) {
            rect_in(b, "a", 0x111111);
            b.end_group();
        }
        if !b.group(Key::of("g"), two) {
            rect_in(b, "b", 0x222222);
            b.end_group();
        }
    };
    let steps = kept_and_fresh(&draw, 3);
    assert!(steps.iter().all(|s| *s == (colours(&[0x111111]), 1)), "{steps:?}");
}

#[test]
fn a_child_finds_its_parent_wherever_the_parent_sits() {
    let (p, c) = (Stamp::fresh(), Stamp::fresh());
    let draw = |b: &mut SceneBuilder, parent_first: bool| {
        for which in if parent_first { [0, 1] } else { [1, 0] } {
            if which == 0 {
                if !b.group(Key::of("p"), p) {
                    b.node(Node::new(Key::of("parent"), Role::List, Rect::new(0.0, 0.0, 10.0, 10.0)).hour(4));
                    b.end_group();
                }
            } else if !b.group(Key::of("c"), c) {
                b.node_in(Node::new(Key::of("child"), Role::ListItem, Rect::new(0.0, 0.0, 5.0, 5.0)), Key::of("parent"));
                b.end_group();
            }
        }
    };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    draw(&mut b, true);
    scene.reconcile_from(&mut b, Fades::NONE);
    draw(&mut b, false);
    scene.reconcile_from(&mut b, Fades::NONE);
    let nodes = scene.semantics();
    let child = nodes.iter().find(|n| n.key == Key::of("child")).expect("child");
    let parent = child.parent.expect("the child keeps its parent");
    assert_eq!(nodes[parent.0 as usize].key, Key::of("parent"));
    assert_eq!(child.hour, Some(4));
}

#[test]
fn retired_slots_are_reclaimed_on_the_in_place_path() {
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    for k in 0..200u32 {
        let mut b = SceneBuilder::new();
        let s = b.slot(Key::of(("slot", k)), Transform::translate(0.0, 1.0));
        b.set_slot(s);
        rect_in(&mut b, "r", 0x123456);
        scene.reconcile(b.finish(), Fades::NONE);
        shown.apply(&scene.patch());
    }
    assert!(shown.slots.len() <= 4, "{} slots after 200 builds of one mark", shown.slots.len());
}

#[test]
fn a_shrunk_mark_gives_back_its_order_range() {
    let text = |n: usize| ShapedText {
        glyphs: (0..n).map(|i| PlacedGlyph { id: GlyphId(1), x: i as i32, y: 0 }).collect(),
        ..ShapedText::default()
    };
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    for n in [1000, 1] {
        let mut b = SceneBuilder::new();
        b.text(Key::of("label"), Point::new(0.0, 0.0), &text(n), Color::hex(0x123456));
        scene.reconcile(b.finish(), Fades::NONE);
        shown.apply(&scene.patch());
    }
    assert!(shown.order.len() <= 2 * 2 + 64, "{} order entries for one glyph", shown.order.len());
    assert_eq!(shown.draw_list().len(), 1);
}

#[test]
fn an_unchanged_build_checks_each_clip_once() {
    let stamps: Vec<Stamp> = (0..300).map(|_| Stamp::fresh()).collect();
    let draw = |b: &mut SceneBuilder| {
        for (k, s) in stamps.iter().enumerate() {
            let c = b.clip(Rect::new(0.0, k as f32, 10.0, k as f32 + 1.0));
            b.set_clip(c);
            if !b.group(Key::of(("g", k)), *s) {
                rect_in(b, &format!("r{k}"), 0x123456);
                b.end_group();
            }
        }
    };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    draw(&mut b);
    scene.reconcile_from(&mut b, Fades::NONE);
    let compares = crate::work::take(&crate::work::CLIP_COMPARES);
    assert!(compares <= 2 * stamps.len(), "{compares} clip comparisons to declare {} clips", stamps.len());
    draw(&mut b);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(scene.last_reconcile().groups_kept, stamps.len());
    let compares = crate::work::take(&crate::work::CLIP_COMPARES);
    assert!(compares <= 2 * stamps.len(), "{compares} clip comparisons for {} groups", stamps.len());
}

#[test]
fn the_slot_patch_carries_a_run_of_every_slot_a_widget_can_hold() {
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    let mut b = SceneBuilder::new();
    for k in 0..u32::from(u16::MAX) {
        b.slot(Key::of(("slot", k)), Transform::translate(0.0, k as f32));
    }
    scene.reconcile_from(&mut b, Fades::NONE);
    let p = scene.patch();
    assert_eq!(p.slot_runs, [Run { first: 0, count: 65_536 }]);
    shown.apply(&p);
    let last = Key::of(("slot", u32::from(u16::MAX) - 1));
    assert!(scene.set_transform(last, Transform::translate(0.0, -1.0)));
    let p = scene.patch();
    assert_eq!(p.slot_runs, [Run { first: 65_535, count: 1 }]);
    shown.apply(&p);
    assert_eq!(shown.slots[65_535].translate, [0.0, -1.0]);
}

fn slot_rows(b: &mut SceneBuilder, space: u32, count: u32) {
    for k in 0..count {
        let s = b.slot(Key::of(("slot", space, k)), Transform::translate(0.0, k as f32));
        b.set_slot(s);
        b.rect(Key::of(("bar", k)), Rect::new(0.0, 0.0, 1.0, 1.0), &RectStyle::fill(Color::hex(0x123456)));
    }
    b.set_slot(SlotId::NONE);
}

#[test]
fn replacing_half_the_slot_space_with_as_many_other_slots_fits() {
    for fades in [Fades::NONE, Fades { enter: 0.0, exit: 0.5 }] {
        let mut scene = Scene::new();
        let mut shown = Presented::default();
        for space in 0..3 {
            let mut b = SceneBuilder::new();
            slot_rows(&mut b, space, 32_768);
            scene.reconcile_from(&mut b, fades);
            shown.apply(&scene.patch());
            let mut fresh = SceneBuilder::new();
            slot_rows(&mut fresh, space, 32_768);
            let want = expected(&fresh.finish());
            let live: Vec<(Record, SlotRecord)> = scene.draw_list().into_iter().filter(|(_, s)| s.opacity == 1.0).collect();
            assert_eq!(bytes(&resolved(live)), bytes(&want), "{fades:?} step {space}");
            assert_eq!(bytes(&shown.draw_list()), bytes(&scene.draw_list()));
            assert_eq!(scene.faults().len(), 0);
        }
    }
}

#[test]
fn a_slot_beyond_the_widget_limit_is_refused_by_name_and_draws_nothing() {
    let limit = u32::from(u16::MAX);
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    slot_rows(&mut b, 0, limit + 1);
    let s = b.slot(Key::of("another"), Transform::translate(0.0, 1.0));
    b.set_slot(s);
    b.hit_area(Key::of("refused hit"), Rect::new(0.0, 0.0, 10.0, 10.0));
    b.node(Node::new(Key::of("refused node"), Role::Row, Rect::new(0.0, 0.0, 10.0, 10.0)));
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(scene.faults().len(), 2);
    assert_eq!(scene.draw_list().len(), limit as usize);
    assert_eq!(scene.hit(Point::new(5.0, 5.0)), None);
    assert!(scene.semantics().is_empty());
}

fn glyphs(n: usize) -> ShapedText {
    ShapedText { glyphs: (0..n).map(|i| PlacedGlyph { id: GlyphId(1), x: i as i32, y: 0 }).collect(), ..ShapedText::default() }
}

#[test]
fn a_finished_fade_gives_back_the_order_it_held() {
    let fades = Fades { enter: 0.0, exit: 0.2 };
    let draw = |b: &mut SceneBuilder, text: bool| {
        if text {
            let a = b.slot(Key::of("a"), Transform::IDENTITY);
            b.set_slot(a);
            b.text(Key::of("label"), Point::new(0.0, 0.0), &glyphs(1000), Color::hex(0x123456));
            b.set_slot(SlotId::NONE);
        }
        rect_in(b, "rect", 0x654321);
    };
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    let mut b = SceneBuilder::new();
    for text in [true, false] {
        draw(&mut b, text);
        scene.reconcile_from(&mut b, fades);
        shown.apply(&scene.patch());
    }
    while !scene.is_settled() {
        scene.advance(0.05);
        shown.apply(&scene.patch());
    }
    assert_eq!(scene.draw_list().len(), 1);
    assert!(scene.order_len() <= 2 + 64, "{} order entries for one rect", scene.order_len());
    assert_eq!(shown.order.len(), scene.order_len());
    assert_eq!(bytes(&shown.draw_list()), bytes(&scene.draw_list()));
}

#[test]
fn an_unchanged_build_sweeps_no_slots_and_a_dropped_slot_one_sweep() {
    use crate::work::{SLOT_SCANS, take};
    let draw = |b: &mut SceneBuilder, from: u32| {
        for k in from..100 {
            row(b, k, k as f32 * 20.0);
        }
    };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    draw(&mut b, 0);
    scene.reconcile_from(&mut b, Fades::NONE);
    take(&SLOT_SCANS);
    draw(&mut b, 0);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(take(&SLOT_SCANS), 0, "an unchanged build");
    draw(&mut b, 1);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(take(&SLOT_SCANS), 1, "a build that drops one slot");
    assert!(scene.last_reconcile().restructured);
}

#[test]
fn identical_builds_keep_their_order_while_a_fade_runs() {
    use crate::work::{PLACES, take};
    let fades = Fades { enter: 0.0, exit: 1.0 };
    let draw = |b: &mut SceneBuilder, from: u32| {
        for k in from..50 {
            row(b, k, k as f32 * 20.0);
        }
    };
    let (mut scene, mut full) = (Scene::new(), Scene::new());
    let mut shown = Presented::default();
    let mut b = SceneBuilder::new();
    for (step, from) in [0, 1, 1, 1, 1].into_iter().enumerate() {
        take(&PLACES);
        draw(&mut b, from);
        scene.reconcile_from(&mut b, fades);
        let places = take(&PLACES);
        let mut fresh = SceneBuilder::new();
        draw(&mut fresh, from);
        full.reconcile(fresh.finish(), fades);
        shown.apply(&scene.patch());
        assert_eq!(bytes(&scene.draw_list()), bytes(&full.draw_list()), "step {step}");
        assert_eq!(bytes(&shown.draw_list()), bytes(&scene.draw_list()), "step {step}");
        if step >= 2 {
            assert!(!scene.last_reconcile().restructured, "step {step} restructured");
            assert_eq!(places, 0, "step {step}");
        }
        assert_eq!(scene.draw_list().len(), 50, "step {step}: the exiting row is still drawn");
        scene.advance(0.1);
        full.advance(0.1);
    }
}

#[test]
fn a_re_emitted_loose_mark_writes_only_the_order_it_changed() {
    use crate::work::{ORDER_PUTS, take};
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    for (n, puts) in [(1000, None), (1000, Some(0)), (1001, Some(1)), (999, Some(2))] {
        b.text(Key::of("label"), Point::new(0.0, 0.0), &glyphs(n), Color::hex(0x123456));
        take(&ORDER_PUTS);
        scene.reconcile_from(&mut b, Fades::NONE);
        let _ = scene.patch();
        if let Some(puts) = puts {
            assert_eq!(take(&ORDER_PUTS), puts, "{n} glyphs");
        }
    }
}

#[test]
fn semantics_resolve_each_inherited_hour_once() {
    use crate::work::{ANCESTORS, take};
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let mut parent = b.node(Node::new(Key::of(("n", 0u32)), Role::Group, Rect::new(0.0, 0.0, 1.0, 1.0)).hour(3));
    for k in 1..1500u32 {
        parent = b.node(Node::new(Key::of(("n", k)), Role::Group, Rect::new(0.0, 0.0, 1.0, 1.0)).parent(parent));
    }
    scene.reconcile_from(&mut b, Fades::NONE);
    take(&ANCESTORS);
    let nodes = scene.semantics();
    let visits = take(&ANCESTORS);
    assert!(nodes.iter().all(|n| n.hour == Some(3)));
    assert!(visits <= 2 * nodes.len(), "{visits} ancestor visits for {} nodes", nodes.len());
}

#[test]
fn a_clocked_node_and_what_inherits_from_it_read_the_scene_clock_and_moving_the_clock_patches_nothing() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    b.clock(40);
    let list = b.node(Node::new(Key::of("list"), Role::List, Rect::new(0.0, 0.0, 10.0, 10.0)).clocked());
    b.node(Node::new(Key::of("row"), Role::Row, Rect::new(0.0, 0.0, 10.0, 1.0)).parent(list));
    b.node(Node::new(Key::of("dated"), Role::Row, Rect::new(0.0, 1.0, 10.0, 2.0)).parent(list).hour(7));
    b.rect(Key::of("bar"), Rect::new(0.0, 0.0, 5.0, 1.0), &RectStyle::fill(Color::hex(0x3d8bf0)));
    scene.reconcile_from(&mut b, Fades::NONE);
    scene.patch();
    let hours = |s: &Scene| s.semantics().iter().map(|n| n.hour).collect::<Vec<_>>();
    assert_eq!(hours(&scene), [Some(40), Some(40), Some(7)]);
    scene.set_clock(64);
    assert_eq!(hours(&scene), [Some(64), Some(64), Some(7)], "the tree reads the clock when it is asked for");
    assert!(scene.patch().is_empty(), "moving the clock changes no mark");
    b.clock(88);
    b.node(Node::new(Key::of("list"), Role::List, Rect::new(0.0, 0.0, 10.0, 10.0)).clocked());
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(hours(&scene), [Some(88)], "a build sets the clock it was given");
    b.node(Node::new(Key::of("list"), Role::List, Rect::new(0.0, 0.0, 10.0, 10.0)).clocked());
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(hours(&scene), [None], "a build that gives no clock leaves a clocked node without an hour");
}

#[test]
fn a_waving_slot_is_written_once_and_its_opacity_is_the_clock_s_value() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let slot = b.slot(Key::of("pulse"), Transform::IDENTITY.with_opacity(0.5));
    b.set_slot(slot);
    b.rect(Key::of("halo"), Rect::new(0.0, 0.0, 8.0, 8.0), &RectStyle::fill(Color::hex(0x336699)));
    scene.reconcile_from(&mut b, Fades::NONE);
    let mut shown = Presented::default();
    shown.apply(&scene.patch());
    let wave = Wave::between(0.0, 0.5, 2.0);
    assert!(scene.set_wave(Key::of("pulse"), Some(wave)));
    let declared = scene.patch();
    assert_eq!(declared.slots.len(), 1, "declaring the wave writes its slot once");
    shown.apply(&declared);
    for _ in 0..3 {
        scene.set_wave(Key::of("pulse"), Some(wave));
        scene.set_transform(Key::of("pulse"), Transform::IDENTITY.with_opacity(0.5));
        assert!(scene.patch().is_empty(), "the same wave again writes nothing");
    }
    let (_, s) = shown.draw_list()[0];
    assert_eq!(s.wave(), Some(wave));
    assert_eq!(s.opacity_at(0.0), 0.5, "at its start it is at its high");
    assert_eq!(s.opacity_at(2.0), 0.5, "a whole period later it is back at its high");
    assert!(s.opacity_at(1.0) < 1e-6, "half a period on it is at its low");
    assert_eq!(s.opacity_at(0.5), s.opacity_at(4.5), "it is the clock's value, not the number of frames that passed");
    let half = wave.phased(0.5);
    assert!(scene.set_wave(Key::of("pulse"), Some(half)), "a new phase is a new wave");
    shown.apply(&scene.patch());
    let (_, s) = shown.draw_list()[0];
    assert_eq!(s.wave(), Some(half), "the phase reaches the drawn slot");
    assert!(s.opacity_at(0.0) < 1e-6, "half a period out of phase it starts at its low");
    assert_eq!(s.opacity_at(1.0), 0.5, "and is at its high where the unphased wave is at its low");
    assert!(scene.set_wave(Key::of("pulse"), None));
    shown.apply(&scene.patch());
    assert_eq!(shown.draw_list()[0].1.opacity_at(1.0), 0.5, "a stilled wave rests at its high");
    assert!(!scene.set_wave(Key::of("gone"), None), "a slot the scene does not hold is not waved");
}

#[test]
fn a_parent_cycle_is_refused_and_counted() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    b.node_in(Node::new(Key::of("a"), Role::Group, Rect::new(0.0, 0.0, 1.0, 1.0)).hour(5), Key::of("b"));
    b.node_in(Node::new(Key::of("b"), Role::Group, Rect::new(0.0, 0.0, 1.0, 1.0)), Key::of("a"));
    b.node_in(Node::new(Key::of("c"), Role::Group, Rect::new(0.0, 0.0, 1.0, 1.0)), Key::of("b"));
    scene.reconcile_from(&mut b, Fades::NONE);
    let nodes = scene.semantics();
    assert_eq!(nodes[0].parent, Some(NodeId::listed(1)));
    assert_eq!(nodes[1].parent, None, "the later node in the cycle keeps no parent");
    assert_eq!(nodes[2].parent, Some(NodeId::listed(1)));
    assert_eq!(nodes.iter().map(|n| n.hour).collect::<Vec<_>>(), [Some(5), None, None]);
    assert_eq!(scene.faults().len(), 1);
}

#[test]
fn a_joined_mark_draws_what_its_primitives_draw_and_grows_in_place() {
    let draw = |join: bool, extra: bool| {
        let mut b = SceneBuilder::new();
        if join {
            b.join(Key::of("joined"));
        }
        b.line(Key::of(1), (Point::new(1.0, 2.0), Point::new(30.0, 4.0)), 2.0, Color::hex(0x336699));
        b.rect(Key::of(2), Rect::new(4.0, 4.0, 20.0, 9.0), &RectStyle::fill(Color::hex(0x996633)));
        b.tiled_area(Key::of(3), Area { x0: 2.0, x1: 9.0, top0: 3.0, top1: 7.0, bottom: 12.0 }, &AreaPaint::Solid(Color::hex(0x123456)));
        if extra {
            b.line(Key::of(5), (Point::new(9.0, 7.0), Point::new(12.0, 1.0)), 2.0, Color::hex(0x336699));
        }
        if join {
            b.end_join();
        }
        b.rect(Key::of(4), Rect::new(40.0, 4.0, 60.0, 9.0), &RectStyle::fill(Color::hex(0x654321)));
        b.finish()
    };
    let scene = |build: Build| {
        let mut s = Scene::new();
        s.reconcile(build, Fades::NONE);
        s
    };
    let (apart, joined) = (scene(draw(false, false)), scene(draw(true, false)));
    assert_eq!(apart.draw_list(), joined.draw_list());
    assert_eq!((apart.mark_count(), joined.mark_count()), (4, 2));
    let mut grown = joined;
    let _ = grown.patch();
    grown.reconcile(draw(true, true), Fades::NONE);
    assert!(!grown.last_reconcile().restructured, "a joined mark grows within its reserve");
    assert_eq!(grown.draw_list(), scene(draw(false, true)).draw_list());
}

#[test]
fn a_polyline_tells_each_segment_its_neighbours_so_a_translucent_line_covers_its_joints_once() {
    let mut b = SceneBuilder::new();
    let ink = Color::rgba(40, 90, 200, 80);
    b.join(Key::of("line"));
    for (i, (from, to)) in [((0.0, 0.0), (10.0, 0.0)), ((10.0, 0.0), (10.0, 10.0)), ((10.0, 10.0), (20.0, 10.0))].into_iter().enumerate() {
        b.line(Key::of(("line", i)), (Point::new(from.0, from.1), Point::new(to.0, to.1)), 2.0, ink);
    }
    b.end_join();
    b.line(Key::of("thicker"), (Point::new(20.0, 10.0), Point::new(30.0, 0.0)), 3.0, ink);
    b.line(Key::of("apart"), (Point::new(40.0, 0.0), Point::new(50.0, 0.0)), 3.0, ink);
    let build = b.finish();
    let joints: Vec<(u32, u32)> = build.records.iter().map(|r| (r.color2 & 0xffff, r.color2 >> 16)).collect();
    let (start, end) = (joints[0], joints[2]);
    assert!(start.0 == 0 && start.1 != 0 && end.0 != 0 && end.1 == 0, "the ends of the run have one neighbour each: {joints:?}");
    assert!(joints[1].0 != 0 && joints[1].1 != 0, "a middle segment knows both: {joints:?}");
    assert_eq!(start.1, end.0, "both neighbours of the upright middle segment are told its direction");
    assert_eq!(&joints[3..], &[(0, 0), (0, 0)], "a segment of another width, or one that does not meet, is drawn whole");

    let seamed = |slots: [&str; 2], grouped: bool| {
        let mut b = SceneBuilder::new();
        b.slot(Key::of("first"), Transform::IDENTITY);
        b.slot(Key::of("second"), Transform { translate: Point::new(10.0, 0.0), ..Transform::IDENTITY });
        if !grouped {
            b.group(Key::of("chunks"), Stamp::fresh());
        }
        for (i, slot) in slots.into_iter().enumerate() {
            if grouped {
                b.group(Key::of(("chunk", i)), Stamp::fresh());
            }
            b.select_slot(Key::of(slot));
            let x = if slot == "first" { 10.0 * i as f32 } else { 0.0 };
            b.line(Key::of(("seam", i)), (Point::new(x, 0.0), Point::new(x + 10.0, i as f32)), 2.0, ink);
            if grouped {
                b.end_group();
            }
        }
        if !grouped {
            b.end_group();
        }
        b.finish().records.iter().map(|r| r.color2).collect::<Vec<_>>()
    };
    let one = seamed(["first", "first"], false);
    assert!(one[0] >> 16 != 0 && one[1] & 0xffff != 0, "segments of one slot in one group join where they meet: {one:?}");
    assert_eq!(seamed(["first", "second"], false), [0, 0], "a joint is read in its slot's own space, so segments meeting only through two slots' transforms keep their caps and a moved slot keeps its records");
    assert_eq!(seamed(["first", "first"], true), [0, 0], "a group's records depend only on what it draws, so a kept group draws what a full rebuild draws: segments in two groups keep their own caps");
}

fn joined_run(b: &mut SceneBuilder, key: &str, ys: &[f32]) {
    b.join(Key::of(key));
    for (i, y) in ys.iter().enumerate() {
        b.line(Key::of((key, i)), (Point::new(i as f32, *y), Point::new(i as f32 + 1.0, *y)), 2.0, Color::hex(0x336699));
    }
    b.end_join();
}

fn joined_scene(ys: &[f32], stamp: Stamp) -> Build {
    let mut b = SceneBuilder::new();
    b.group(Key::of("g"), stamp);
    joined_run(&mut b, "run", ys);
    b.end_group();
    rect_in(&mut b, "after", 0x654321);
    b.finish()
}

#[test]
fn a_joined_mark_in_a_kept_group_builds_nothing_and_one_changed_member_patches_one_record() {
    let stamp = Stamp::fresh();
    let mut b = SceneBuilder::new();
    let mut scene = Scene::new();
    let build = |b: &mut SceneBuilder, ys: &[f32], stamp: Stamp| {
        if !b.group(Key::of("g"), stamp) {
            joined_run(b, "run", ys);
            b.end_group();
        }
        rect_in(b, "after", 0x654321);
    };
    let ys = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    build(&mut b, &ys, stamp);
    scene.reconcile_from(&mut b, Fades::NONE);
    let _ = scene.patch();
    let work = || [crate::work::take(&crate::work::PLACES), crate::work::take(&crate::work::ORDER_PUTS), crate::work::take(&crate::work::SLOT_SCANS)];
    work();
    build(&mut b, &ys, stamp);
    scene.reconcile_from(&mut b, Fades::NONE);
    let r = scene.last_reconcile();
    assert_eq!((r.groups_kept, r.records_built - 1), (1, 0), "{r:?}");
    assert!(!r.restructured);
    assert_eq!(work(), [0, 0, 0], "an unchanged build around a kept join places, writes and sweeps nothing");
    assert!(scene.patch().is_empty());
    let mut changed = ys;
    changed[3] = 9.0;
    build(&mut b, &changed, Stamp::fresh());
    scene.reconcile_from(&mut b, Fades::NONE);
    let p = scene.patch();
    assert!(!scene.last_reconcile().restructured);
    assert_eq!(work(), [0, 0, 0], "a member that changes in place writes no order");
    assert_eq!(p.records.len(), 1, "only the changed member's record is sent");
    same_as_fresh(&scene, joined_scene(&changed, Stamp::fresh()));
}

#[test]
fn a_joined_mark_shrinks_in_place_and_grows_past_its_reserve_by_restructuring() {
    let mut scene = Scene::new();
    let ys: Vec<f32> = (0..8).map(|i| i as f32).collect();
    scene.reconcile(joined_scene(&ys, Stamp::fresh()), Fades::NONE);
    let _ = scene.patch();
    scene.reconcile(joined_scene(&ys[..3], Stamp::fresh()), Fades::NONE);
    assert!(!scene.last_reconcile().restructured, "a joined mark that shrinks keeps its range");
    let _ = scene.patch();
    same_as_fresh(&scene, joined_scene(&ys[..3], Stamp::fresh()));
    let long: Vec<f32> = (0..40).map(|i| i as f32).collect();
    scene.reconcile(joined_scene(&long, Stamp::fresh()), Fades::NONE);
    assert!(scene.last_reconcile().restructured, "growing past the reserve moves the mark");
    same_as_fresh(&scene, joined_scene(&long, Stamp::fresh()));
    let mut empty = SceneBuilder::new();
    empty.join(Key::of("nothing"));
    empty.end_join();
    let mut s = Scene::new();
    s.reconcile(empty.finish(), Fades::NONE);
    assert_eq!(s.mark_count(), 0, "a join with no primitive makes no mark");
}

#[test]
#[should_panic(expected = "a scene group cannot open inside an open joined mark")]
fn opening_a_group_inside_a_join_is_a_structure_error() {
    let mut b = SceneBuilder::new();
    b.join(Key::of("run"));
    rect_in(&mut b, "a", 0x111111);
    b.group(Key::of("g"), Stamp::fresh());
}

#[test]
#[should_panic(expected = "a scene group cannot close with a joined mark open inside it")]
fn closing_a_group_with_a_join_open_inside_it_is_a_structure_error() {
    let mut b = SceneBuilder::new();
    if !b.group(Key::of("g"), Stamp::fresh()) {
        b.join(Key::of("run"));
        rect_in(&mut b, "a", 0x111111);
        b.end_group();
    }
}

#[test]
fn a_group_tells_its_caller_whether_it_was_built_kept_or_dropped() {
    let stamp = Stamp::fresh();
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let outside = b.slot(Key::of("outside"), Transform::IDENTITY);
    assert!(!b.group(Key::of("g"), stamp));
    rect_in(&mut b, "r", 0x111111);
    assert_eq!(b.end_group(), GroupEnd::Built);
    assert!(!b.group(Key::of("h"), stamp));
    b.set_slot(outside);
    rect_in(&mut b, "q", 0x222222);
    assert_eq!(b.end_group(), GroupEnd::Dropped);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert!(b.group(Key::of("g"), stamp), "an unchanged group is kept and its body is not run");
    assert!(!b.group(Key::of("g"), stamp), "a duplicate's body runs and draws nothing");
    rect_in(&mut b, "dup", 0x333333);
    assert_eq!(b.end_group(), GroupEnd::Dropped);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(scene.draw_list().iter().map(|(r, _)| r.color).collect::<Vec<_>>(), colours(&[0x111111]));
    assert_eq!(&*scene.faults(), [fault(FaultKind::DuplicateGroup, Key::of("g"), Some(Key::of("g")))]);
}

#[test]
fn a_join_in_a_group_selecting_an_outside_slot_is_a_fault() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder, step: usize| {
        let s = b.slot(Key::of(if step == 0 { "a" } else { "b" }), Transform::translate(0.0, 40.0));
        if !b.group(Key::of("g"), stamp) {
            b.join(Key::of("run"));
            b.set_slot(s);
            rect_in(b, "first", 0x111111);
            rect_in(b, "second", 0x222222);
            b.end_join();
            b.end_group();
        }
    };
    outside_steps(&draw, 3);
}

#[test]
fn a_join_key_is_one_mark_key_and_its_members_keys_are_not() {
    let run = |b: &mut SceneBuilder, key: &str, colour: u32| {
        b.join(Key::of(key));
        rect_in(b, "member", colour);
        rect_in(b, "member", colour);
        b.end_join();
    };
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder, step: usize| match step {
        0 => {
            run(b, "k", 0x111111);
            run(b, "k", 0x222222);
        }
        1 => {
            rect_in(b, "k", 0x333333);
            run(b, "k", 0x111111);
        }
        2 => {
            run(b, "k", 0x111111);
            rect_in(b, "k", 0x333333);
            rect_in(b, "member", 0x444444);
        }
        _ => {
            if !b.group(Key::of("g"), stamp) {
                run(b, "k", 0x111111);
                b.end_group();
            }
            rect_in(b, "k", 0x333333);
        }
    };
    let steps = kept_and_fresh(&draw, 6);
    assert_eq!(steps[0], (colours(&[0x111111, 0x111111]), 1), "two joins with one key");
    assert_eq!(steps[1], (colours(&[0x333333]), 1), "a join whose key a loose mark took first");
    assert_eq!(steps[2], (colours(&[0x111111, 0x111111, 0x444444]), 1), "a member's own key is free");
    assert_eq!(steps[3], (colours(&[0x111111, 0x111111]), 1));
    assert_eq!(steps[4], (colours(&[0x111111, 0x111111]), 1), "a loose mark reusing a kept group's join key");
    assert_eq!(steps[5], (colours(&[0x111111, 0x111111]), 1));
}

fn compaction_run(steps: u32, draw: impl Fn(&mut SceneBuilder, u32)) -> (usize, usize, usize) {
    use crate::work::{COMPACTIONS, take};
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    let mut b = SceneBuilder::new();
    let (mut sent, mut most) = (0, 0);
    take(&COMPACTIONS);
    for step in 0..steps {
        draw(&mut b, step);
        scene.reconcile_from(&mut b, Fades::NONE);
        let p = scene.patch();
        if step > 0 {
            sent += p.bytes();
        }
        shown.apply(&p);
        assert_eq!(bytes(&shown.draw_list()), bytes(&scene.draw_list()), "step {step}");
        most = most.max(scene.order_len());
    }
    (take(&COMPACTIONS), sent, most)
}

#[test]
fn a_label_alternating_long_and_short_compacts_once_and_then_stays_in_place() {
    let (compactions, sent, most) = compaction_run(300, |b, step| {
        b.text(Key::of("label"), Point::new(0.0, 0.0), &glyphs(if step % 2 == 0 { 120 } else { 1 }), Color::hex(0x123456));
        for k in 0..10u32 {
            b.rect(Key::of(("r", k)), Rect::new(0.0, 0.0, 1.0, 1.0), &RectStyle::fill(Color::hex(0x654321)));
        }
    });
    assert!(compactions <= 1, "{compactions} compactions in 300 steps");
    assert!(sent <= 300 * (120 * 4 + 64), "{sent} patch bytes in 300 steps");
    assert!(most <= 2 * (152 + 10 + 11) + 64, "the order reached {most}");
}

#[test]
fn removing_empty_labels_from_the_front_compacts_a_few_times() {
    let (compactions, sent, most) = compaction_run(300, |b, step| {
        for k in step..300 {
            b.text(Key::of(("label", k)), Point::new(0.0, 0.0), &glyphs(0), Color::hex(0x123456));
        }
    });
    assert!(compactions <= 3, "{compactions} compactions in 300 steps");
    assert!(sent <= 300 * 64 + 4 * 600, "{sent} patch bytes in 300 steps");
    assert!(most <= 600, "the order reached {most}");
}

#[test]
fn the_axis_ceiling_comes_from_the_step_not_the_tick_list() {
    use crate::motion::{nice_ceiling, nice_step};
    assert_eq!(nice_ceiling(1500.0, 1500, true), 1500.0);
    assert_eq!(nice_ceiling(1501.0, 1500, true), 1502.0);
    assert_eq!(nice_step(3e38, 1, false), None, "a step of 5e38 does not fit the decimal");
    assert_eq!(nice_step(1e-300, 1, false), None, "nor does one of 1e-300");
    assert_eq!(nice_ceiling(3e38, 1, false), 3e38);
}

proptest! {
    #[test]
    fn the_axis_ceiling_is_the_first_step_at_or_above_the_value(value in 1e-300f64..1e300, count in 1u32..2000, whole in any::<bool>()) {
        let ceiling = crate::motion::nice_ceiling(value, count, whole);
        prop_assert!(ceiling >= value, "{ceiling} below {value}");
        if let Some(step) = crate::motion::nice_step(value, count, whole) {
            let step = step.to_f64();
            prop_assert!(ceiling < value + step, "{ceiling} a whole step of {step} above {value}");
        }
    }
}

#[test]
fn a_join_with_a_member_under_another_slot_is_dropped_whatever_the_member_order() {
    for (first, second) in [("a", "b"), ("b", "a")] {
        let mut b = SceneBuilder::new();
        let a = b.slot(Key::of("a"), Transform::IDENTITY);
        let s = b.slot(Key::of("b"), Transform::IDENTITY);
        let pick = |name: &str| if name == "a" { a } else { s };
        b.join(Key::of("run"));
        b.set_slot(pick(first));
        rect_in(&mut b, "first", 0xff0000);
        b.set_slot(pick(second));
        rect_in(&mut b, "second", 0x0000ff);
        b.end_join();
        let mut scene = Scene::new();
        scene.reconcile_from(&mut b, Fades { enter: 0.0, exit: 0.5 });
        assert!(scene.draw_list().is_empty(), "{first} then {second}");
        assert_eq!(&*scene.faults(), [fault(FaultKind::JoinOffSlot, Key::of("second"), Some(Key::of("run")))], "{first} then {second}");
    }
}

fn outside_steps(draw: &dyn Fn(&mut SceneBuilder, usize), steps: usize) -> Vec<(Vec<u32>, usize)> {
    let out = kept_and_fresh(draw, steps);
    for (step, (_, faults)) in out.iter().enumerate() {
        assert!(*faults >= 1, "step {step}: an outside selection inside a group is a fault");
    }
    out
}
#[test]
fn a_group_body_selecting_an_outside_slot_handle_is_a_fault() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder, step: usize| {
        b.slot(Key::of("a"), Transform::translate(0.0, 10.0));
        let s = b.slot(Key::of(if step == 0 { "a" } else { "b" }), Transform::translate(0.0, 40.0));
        if !b.group(Key::of("g"), stamp) {
            b.set_slot(s);
            rect_in(b, "r", 0x123456);
            b.end_group();
        }
    };
    outside_steps(&draw, 3);
}

#[test]
fn a_group_body_naming_an_outside_parent_handle_is_a_fault() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder, step: usize| {
        let p = if step == 0 {
            b.node(Node::new(Key::of("p"), Role::List, Rect::new(0.0, 0.0, 9.0, 9.0)).hour(4))
        } else {
            b.node(Node::new(Key::of("q"), Role::List, Rect::new(0.0, 0.0, 9.0, 9.0)))
        };
        if !b.group(Key::of("g"), stamp) {
            b.node(Node::new(Key::of("c"), Role::ListItem, Rect::new(0.0, 0.0, 5.0, 5.0)).parent(p));
            b.end_group();
        }
    };
    outside_steps(&draw, 3);
}

#[test]
fn a_group_body_selecting_an_outside_clip_handle_is_a_fault() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder, step: usize| {
        let c = b.clip(if step == 0 { Rect::new(0.0, 0.0, 9.0, 9.0) } else { Rect::new(0.0, 0.0, 4.0, 4.0) });
        if !b.group(Key::of("g"), stamp) {
            b.set_clip(c);
            rect_in(b, "r", 0x123456);
            b.end_group();
        }
    };
    outside_steps(&draw, 3);
}

#[test]
fn a_group_body_selecting_a_refused_slot_handle_is_a_fault_and_stays_one_when_it_would_fit() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder, step: usize| {
        let filler = u32::from(u16::MAX) - u32::from(step > 0);
        for k in 0..filler {
            b.slot(Key::of(("slot", k)), Transform::IDENTITY);
        }
        let s = b.slot(Key::of("x"), Transform::translate(0.0, 40.0));
        if !b.group(Key::of("g"), stamp) {
            b.set_slot(s);
            rect_in(b, "r", 0x123456);
            b.end_group();
        }
    };
    outside_steps(&draw, 2);
}

fn fault(kind: FaultKind, key: Key, dropped: Option<Key>) -> Fault {
    Fault { kind, key, dropped }
}

#[test]
fn a_fault_inside_a_group_drops_the_whole_group_and_names_it() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder| {
        let outside = b.slot(Key::of("outside"), Transform::translate(0.0, 40.0));
        rect_in(b, "loose", 0x111111);
        if !b.group(Key::of("g"), stamp) {
            rect_in(b, "first", 0x222222);
            b.hit_area(Key::of("h"), Rect::new(0.0, 0.0, 20.0, 10.0));
            b.node(Node::new(Key::of("n"), Role::Row, Rect::new(0.0, 0.0, 20.0, 10.0)));
            b.set_slot(outside);
            rect_in(b, "second", 0x333333);
            b.end_group();
        }
    };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    for step in 0..2 {
        draw(&mut b);
        scene.reconcile_from(&mut b, Fades::NONE);
        assert_eq!(scene.last_reconcile().groups_kept, 0, "step {step}: a faulted group is rebuilt");
        let drawn: Vec<u32> = scene.draw_list().iter().map(|(r, _)| r.color).collect();
        assert_eq!(drawn, colours(&[0x111111]), "step {step}");
        assert_eq!(scene.hit(Point::new(5.0, 5.0)), None, "step {step}");
        assert!(scene.semantics().is_empty(), "step {step}");
        assert_eq!(&*scene.faults(), [fault(FaultKind::OutsideSelection, Key::of("outside"), Some(Key::of("g")))], "step {step}");
    }
}

#[test]
fn an_off_slot_join_member_leaves_no_invisible_control_behind() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let a = b.slot(Key::of("a"), Transform::IDENTITY);
    let s = b.slot(Key::of("b"), Transform::IDENTITY);
    b.join(Key::of("j"));
    b.set_slot(a);
    rect_in(&mut b, "m1", 0x111111);
    b.set_slot(s);
    b.rect(Key::of("m2"), Rect::new(50.0, 50.0, 60.0, 60.0), &RectStyle::fill(Color::hex(0x222222)));
    b.hit_area(Key::of("h"), Rect::new(50.0, 50.0, 60.0, 60.0));
    b.node(Node::new(Key::of("n"), Role::Button, Rect::new(50.0, 50.0, 60.0, 60.0)));
    b.end_join();
    b.hit_area(Key::of("loose"), Rect::new(80.0, 80.0, 90.0, 90.0));
    scene.reconcile_from(&mut b, Fades::NONE);
    assert!(scene.draw_list().is_empty());
    assert_eq!(scene.hit(Point::new(55.0, 55.0)), None);
    assert_eq!(scene.hit(Point::new(85.0, 85.0)), Some(Key::of("loose")), "a loose hit stays its own declaration");
    assert!(scene.semantics().is_empty());
    assert_eq!(&*scene.faults(), [fault(FaultKind::JoinOffSlot, Key::of("m2"), Some(Key::of("j")))]);
}

#[test]
fn a_duplicate_join_after_a_group_is_one_fault_built_or_kept() {
    let stamp = Stamp::fresh();
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let mut lists = Vec::new();
    for _ in 0..2 {
        let a = b.slot(Key::of("a"), Transform::IDENTITY);
        let s = b.slot(Key::of("b"), Transform::IDENTITY);
        if !b.group(Key::of("g"), stamp) {
            rect_in(&mut b, "k", 0x111111);
            b.end_group();
        }
        b.join(Key::of("k"));
        b.set_slot(a);
        rect_in(&mut b, "m1", 0x222222);
        b.set_slot(s);
        rect_in(&mut b, "m2", 0x333333);
        b.end_join();
        scene.reconcile_from(&mut b, Fades::NONE);
        lists.push(scene.faults());
    }
    assert_eq!(scene.last_reconcile().groups_kept, 1);
    assert_eq!(lists[0], lists[1]);
    assert_eq!(&*lists[0], [fault(FaultKind::DuplicateMark, Key::of("k"), Some(Key::of("k")))]);
}

#[test]
fn a_parent_cycle_is_a_fault_before_semantics_is_asked() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    b.node_in(Node::new(Key::of("a"), Role::Group, Rect::new(0.0, 0.0, 1.0, 1.0)), Key::of("b"));
    b.node_in(Node::new(Key::of("b"), Role::Group, Rect::new(0.0, 0.0, 1.0, 1.0)), Key::of("a"));
    scene.reconcile_from(&mut b, Fades::NONE);
    let before = scene.faults();
    let _ = scene.semantics();
    assert_eq!(before, scene.faults());
    assert_eq!(&*before, [fault(FaultKind::ParentCycle, Key::of("b"), None)]);
}

#[test]
fn a_duplicate_node_key_is_not_exposed_and_the_first_wins() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    b.node(Node::new(Key::of("k"), Role::Group, Rect::new(0.0, 0.0, 1.0, 1.0)).hour(1));
    let p = b.node(Node::new(Key::of("k"), Role::Group, Rect::new(0.0, 0.0, 1.0, 1.0)).hour(2));
    b.node(Node::new(Key::of("c"), Role::Group, Rect::new(0.0, 0.0, 1.0, 1.0)).parent(p));
    scene.reconcile_from(&mut b, Fades::NONE);
    let nodes = scene.semantics();
    assert_eq!(nodes.iter().map(|n| (n.key, n.parent, n.hour)).collect::<Vec<_>>(), [(Key::of("k"), None, Some(1)), (Key::of("c"), Some(NodeId::listed(0)), Some(1))]);
    assert_eq!(&*scene.faults(), [fault(FaultKind::DuplicateNode, Key::of("k"), None)]);
}

#[test]
fn a_clip_beyond_the_widget_limit_is_refused_by_name_and_draws_nothing() {
    let limit = u32::from(u16::MAX);
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    for k in 0..limit {
        b.clip(Rect::new(0.0, k as f32, 10.0, k as f32 + 1.0));
    }
    let over = Rect::new(0.0, -5.0, 10.0, -4.0);
    let c = b.clip(over);
    b.set_clip(c);
    rect_in(&mut b, "under", 0x111111);
    b.hit_area(Key::of("h"), Rect::new(0.0, 0.0, 10.0, 10.0));
    b.set_clip(ClipId::WIDGET);
    rect_in(&mut b, "free", 0x222222);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(scene.draw_list().iter().map(|(r, _)| r.color).collect::<Vec<_>>(), colours(&[0x222222]));
    assert_eq!(scene.hit(Point::new(5.0, 5.0)), None);
    assert_eq!(scene.faults().len(), 1);
    assert_eq!(scene.faults()[0].kind, FaultKind::ClipLimit);
}

#[test]
fn two_rectangles_with_colliding_hashes_are_two_clips() {
    let (p, q) = (Rect::new(0.0, 1.0, 262_144.0, 10.0), Rect::new(0.0, -1.0, 262_144.5, 10.0));
    let (first, second) = (Key::of(crate::builder::clip_bits(p)), Key::of(crate::builder::clip_bits(q)));
    crate::key::with_key_remap(second, first, || {
        assert_eq!(Key::of(crate::builder::clip_bits(p)), Key::of(crate::builder::clip_bits(q)), "the two share a 64-bit key");
        let mut b = SceneBuilder::new();
        let ids: Vec<ClipId> = (0..70_000).map(|i| b.clip(if i % 2 == 0 { p } else { q })).collect();
        assert_ne!(ids[0], ids[1]);
        assert!(ids.iter().step_by(2).all(|&id| id == ids[0]) && ids.iter().skip(1).step_by(2).all(|&id| id == ids[1]));
        let build = b.finish();
        assert_eq!(build.clips, [p, q]);
        assert!(build.faults().is_empty());
    });
}

#[test]
fn every_slot_index_retired_early_reaches_the_presented_copy() {
    let fades = Fades { enter: 0.0, exit: 0.5 };
    let draw = |b: &mut SceneBuilder, with_pair: bool, extra: bool| {
        for k in 0..u32::from(u16::MAX) - 2 {
            b.slot(Key::of(("slot", k)), Transform::IDENTITY);
        }
        for (name, y) in [("a", 10.0), ("b", 20.0)] {
            if with_pair {
                let s = b.slot(Key::of(name), Transform::translate(0.0, y));
                b.set_slot(s);
                rect_in(b, name, 0x123456);
            }
        }
        b.set_slot(SlotId::NONE);
        if extra {
            b.slot(Key::of("c"), Transform::translate(0.0, 30.0));
        }
    };
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    for (pair, extra) in [(true, false), (false, false), (false, true)] {
        let mut b = SceneBuilder::new();
        draw(&mut b, pair, extra);
        scene.reconcile_from(&mut b, fades);
        shown.apply(&scene.patch());
    }
    for (i, s) in shown.slots.iter().enumerate() {
        assert_eq!(bytemuck::bytes_of(s), bytemuck::bytes_of(&scene.slot_record(i)), "slot {i}");
    }
}

#[test]
fn a_shrunk_label_keeps_its_mark_through_unrelated_compactions() {
    let (compactions, _, _) = compaction_run(150, |b, step| {
        let (cycle, phase) = (step / 3, step % 3);
        let (a, other) = [(1000, 100), (1, 100), (1, 1)][phase as usize];
        b.text(Key::of("a"), Point::new(0.0, 0.0), &glyphs(a), Color::hex(0x123456));
        b.text(Key::of(("b", cycle)), Point::new(0.0, 0.0), &glyphs(other), Color::hex(0x654321));
    });
    assert!(compactions <= 4, "{compactions} compactions in 50 cycles");
}

#[test]
fn a_group_redeclaring_an_existing_slot_is_kept_in_a_full_slot_table() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder| {
        for k in 0..u32::from(u16::MAX) {
            b.slot(Key::of(("slot", k)), Transform::IDENTITY);
        }
        if !b.group(Key::of("g"), stamp) {
            let s = b.slot(Key::of(("slot", 7u32)), Transform::translate(0.0, 5.0));
            b.set_slot(s);
            rect_in(b, "r", 0x123456);
            b.end_group();
        }
    };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    for step in 0..2 {
        draw(&mut b);
        scene.reconcile_from(&mut b, Fades::NONE);
        assert_eq!(scene.last_reconcile().groups_kept, step, "step {step}");
        assert!(scene.faults().is_empty());
    }
}

#[test]
fn a_record_with_a_nan_pattern_equals_its_own_copy() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let glass = Glass { tint: Color::hex(0x101010), flat_tint: Color::hex(0x202020), highlight: Color(0xffff_ffff), edge: Color(0xffff_ffff), edge_width: 1.0, blur: 16.0, source: GlassSource::Backdrop };
    b.glass(Key::of("glass"), Rect::new(0.0, 0.0, 10.0, 10.0), 2.0, &glass);
    scene.reconcile_from(&mut b, Fades::NONE);
    let p = scene.patch();
    assert_eq!(p.records[0], p.records[0]);
    assert_eq!(p, p.clone());
    assert_eq!(scene.draw_list(), scene.draw_list());
}

#[test]
fn a_glass_surface_lays_its_shadows_beneath_one_record_that_carries_the_whole_material() {
    let t = scene_style::Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Dark), scene_style::Scale::ONE);
    let m = t.material(scene_style::GlassSurface::Overlay);
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    b.glass_surface(Key::of("pop"), Rect::new(10.0, 10.0, 90.0, 70.0), &m);
    scene.reconcile_from(&mut b, Fades::NONE);
    let drawn: Vec<Record> = scene.draw_list().into_iter().map(|(r, _)| r).collect();
    let shadows = m.shadow.iter().filter(|s| s.colour.alpha > 0.0).count();
    assert_eq!(drawn.len(), shadows + 1);
    assert!(drawn[..shadows].iter().all(|r| r.kind == crate::record::kind::SHADOW), "the shadows lie beneath the glass");
    let g = drawn[shadows];
    assert_eq!((g.kind, g.color, g.color2), (crate::record::kind::GLASS, Color::from(m.tint).0, Color::from(m.flat_tint).0));
    assert_eq!((g.f[2], g.f[3], g.b[0], g.b[1], g.b[2]), (1.0, m.blur, m.radius, m.edge_width, m.saturation));
    let packed = g.b[3].to_bits();
    assert!(crate::record::glass::is_material(packed));
    let window = [packed & 0xff, (packed >> 8) & 0xff].map(|v| v as f32 / 255.0);
    assert_eq!(window, m.window, "the window is carried exactly as the material quantised it");
    assert_eq!(packed & crate::record::glass::SOLID != 0, m.solid);
    assert!(!f32::from_bits(packed).is_nan(), "the packed material is never a NaN pattern");
    let solid = t.material(scene_style::GlassSurface::Chrome);
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    b.glass_surface(Key::of("bar"), Rect::new(0.0, 0.0, 10.0, 10.0), &solid);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert!(solid.solid && scene.draw_list().iter().any(|(r, _)| r.kind == crate::record::kind::GLASS && r.b[3].to_bits() & crate::record::glass::SOLID != 0));
}

#[test]
fn sliding_a_window_of_joined_rows_writes_order_only_for_the_rows_that_moved() {
    use crate::work::{ORDER_PUTS, take};
    let window = |b: &mut SceneBuilder, from: u32| {
        for k in from..from + 1500 {
            let s = b.slot(Key::of(("row", k)), Transform::translate(0.0, k as f32));
            b.set_slot(s);
            b.join(Key::of(("run", k)));
            for j in 0..100u32 {
                b.rect(Key::of(("m", j)), Rect::new(j as f32, 0.0, j as f32 + 1.0, 1.0), &RectStyle::fill(Color::hex(0x123456)));
            }
            b.end_join();
        }
        b.set_slot(SlotId::NONE);
    };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    for from in 0..3 {
        window(&mut b, from);
        take(&ORDER_PUTS);
        scene.reconcile_from(&mut b, Fades::NONE);
        let puts = take(&ORDER_PUTS);
        let _ = scene.patch();
        if from > 0 {
            assert!(puts <= 4 * 128, "step {from}: {puts} order puts for one row out and one in");
        }
    }
}

#[test]
fn a_fading_slot_of_distinctly_clipped_records_remaps_each_clip_once() {
    use crate::work::{CLIP_REMAP, take};
    let fades = Fades { enter: 0.0, exit: 0.5 };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let s = b.slot(Key::of("rows"), Transform::IDENTITY);
    b.set_slot(s);
    for k in 0..1500u32 {
        let c = b.clip(Rect::new(0.0, k as f32, 10.0, k as f32 + 1.0));
        b.set_clip(c);
        b.rect(Key::of(("r", k)), Rect::new(0.0, k as f32, 10.0, k as f32 + 1.0), &RectStyle::fill(Color::hex(0x123456)));
    }
    scene.reconcile_from(&mut b, fades);
    take(&CLIP_REMAP);
    scene.reconcile_from(&mut b, fades);
    let lookups = take(&CLIP_REMAP);
    assert_eq!(scene.draw_list().len(), 1500, "the rows fade with their clips");
    assert!(lookups <= 2 * 1500, "{lookups} clip lookups for 1,500 fading records");
}

#[test]
fn an_unchanged_build_with_every_group_kept_visits_its_items_once() {
    use crate::work::{ITEM_VISITS, take};
    let stamps: Vec<Stamp> = (0..300).map(|_| Stamp::fresh()).collect();
    let draw = |b: &mut SceneBuilder| {
        for (k, s) in stamps.iter().enumerate() {
            if !b.group(Key::of(("g", k)), *s) {
                rect_in(b, &format!("r{k}"), 0x123456);
                b.end_group();
            }
        }
    };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    draw(&mut b);
    scene.reconcile_from(&mut b, Fades::NONE);
    draw(&mut b);
    take(&ITEM_VISITS);
    scene.reconcile_from(&mut b, Fades::NONE);
    let visits = take(&ITEM_VISITS);
    assert_eq!(scene.last_reconcile().groups_kept, 300);
    assert!(visits <= 300, "{visits} item visits for 300 kept groups");
}

#[test]
fn a_settled_scene_advances_without_visiting_its_slots() {
    use crate::work::{MOTION_VISITS, take};
    let fades = Fades { enter: 0.2, exit: 0.2 };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    for k in 0..1000u32 {
        row(&mut b, k, k as f32);
    }
    scene.reconcile_from(&mut b, fades);
    while !scene.is_settled() {
        scene.advance(0.1);
    }
    take(&MOTION_VISITS);
    scene.advance(0.1);
    assert!(scene.is_settled());
    assert_eq!(take(&MOTION_VISITS), 0);
    let mut scene = Scene::new();
    for k in 0..1000u32 {
        row(&mut b, k, k as f32);
    }
    scene.reconcile_from(&mut b, fades);
    scene.reconcile_from(&mut b, Fades::NONE);
    take(&MOTION_VISITS);
    assert!(scene.is_settled());
    scene.advance(0.1);
    assert_eq!(take(&MOTION_VISITS), 0, "slots removed before they finished entering are not visited");
}

fn tick_values(lo: f64, hi: f64, count: u32, whole: bool) -> Vec<f64> {
    crate::motion::ticks(lo, hi, count, whole).into_iter().map(crate::motion::Decimal::to_f64).collect()
}

#[test]
fn ticks_cover_the_domain_when_the_count_exceeds_the_output_budget() {
    let t = tick_values(0.0, 1500.0, 1500, true);
    assert!(t.len() <= 1000, "{} ticks", t.len());
    assert_eq!(t.first(), Some(&0.0));
    assert_eq!(t.last(), Some(&1500.0), "the last third of the axis has its ticks");
}

#[test]
fn ticks_handle_a_span_that_overflows_and_ends_beyond_the_decimal() {
    assert!(tick_values(-f64::MAX, f64::MAX, 5, false).is_empty(), "an overflowing span has no representable ticks");
    assert_eq!(crate::motion::nice_step(f64::INFINITY, 5, false), None);
    let t = tick_values(-2e38, 0.0, 10, false);
    assert_eq!(t.last(), Some(&0.0), "the ticks through zero survive an unrepresentable lower end: {t:?}");
    assert!(t.len() > 1 && t.iter().all(|&v| (-2e38..=0.0).contains(&v)), "{t:?}");
}

#[test]
fn ticks_stay_inside_both_ends() {
    assert_eq!(tick_values(1.000_000_000_1, 2.000_000_000_1, 1, false), [2.0]);
    assert_eq!(tick_values(0.999_999_999_9, 1.999_999_999_9, 1, false), [1.0]);
}

proptest! {
    #[test]
    fn every_tick_lies_inside_the_domain(lo in -1e12f64..1e12, span in 1e-6f64..1e12, count in 1u32..50, whole in any::<bool>()) {
        let hi = lo + span;
        for v in tick_values(lo, hi, count, whole) {
            prop_assert!(v >= lo && v <= hi, "{v} outside {lo}..{hi}");
        }
    }
}

#[test]
fn a_negative_axis_does_not_start_shrinking_for_a_tiny_inward_change() {
    let rules = AxisRules { settle: 0.32, grow: 0.4, shrink_ratio: 0.18, shrink_delay: 0.4 };
    let mut axis = AxisFollower::at(-100.0);
    for _ in 0..120 {
        axis.step(-100.1, -100.1, &rules, 1.0 / 60.0);
    }
    assert_eq!(axis.value(), -100.0, "a 0.1% change stays inside the shrink threshold");
}

#[test]
fn a_single_value_axis_projects_to_its_centre() {
    let t = Transform::project((0.0, 0.0), (0.0, 100.0), (0.0, 1.0), (100.0, 0.0));
    assert!([t.translate.x, t.translate.y, t.scale.x, t.scale.y].iter().all(|v| v.is_finite()), "{t:?}");
    assert_eq!(t.apply(Point::new(0.0, 0.5)), Point::new(50.0, 50.0));
}

#[test]
fn an_empty_rect_intersects_nothing() {
    assert!(!Rect::new(1.0, 1.0, 1.0, 2.0).intersects(&Rect::new(0.0, 0.0, 3.0, 3.0)));
    assert!(!Rect::new(0.0, 0.0, 3.0, 3.0).intersects(&Rect::new(1.0, 1.0, 1.0, 2.0)));
    assert!(Rect::new(0.0, 0.0, 3.0, 3.0).intersects(&Rect::new(2.0, 2.0, 4.0, 4.0)));
}

fn kept_against_fresh(draw: &dyn Fn(&mut SceneBuilder, usize), steps: usize) -> Vec<(usize, Faults)> {
    let mut kept = Scene::new();
    let mut b = SceneBuilder::new();
    let mut out = Vec::new();
    for step in 0..steps {
        draw(&mut b, step);
        kept.reconcile_from(&mut b, Fades::NONE);
        let mut fresh = SceneBuilder::new();
        draw(&mut fresh, step);
        let mut full = Scene::new();
        full.reconcile(fresh.finish(), Fades::NONE);
        assert_eq!(bytes(&resolved(kept.draw_list())), bytes(&resolved(full.draw_list())), "step {step}");
        assert_eq!(kept.semantics(), full.semantics(), "step {step}");
        assert_eq!(kept.faults(), full.faults(), "step {step}");
        out.push((kept.last_reconcile().groups_kept, kept.faults()));
    }
    out
}

#[test]
fn a_group_selecting_an_outside_slot_by_key_follows_its_transform() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder, step: usize| {
        b.slot(Key::of("row"), Transform::translate(0.0, 10.0 * step as f32));
        if !b.group(Key::of("g"), stamp) {
            b.select_slot(Key::of("row"));
            rect_in(b, "r", 0x123456);
            b.end_group();
        }
    };
    let steps = kept_against_fresh(&draw, 3);
    assert_eq!(steps.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1, 1]);
    assert!(steps.iter().all(|s| s.1.is_empty()), "{steps:?}");
}

#[test]
fn a_group_selecting_a_key_this_build_did_not_declare_is_a_named_fault() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder, step: usize| {
        if step == 0 {
            b.slot(Key::of("row"), Transform::translate(0.0, 10.0));
        }
        if !b.group(Key::of("g"), stamp) {
            b.select_slot(Key::of("row"));
            rect_in(b, "r", 0x123456);
            b.end_group();
        }
    };
    let steps = kept_against_fresh(&draw, 3);
    assert!(steps[0].1.is_empty());
    for (kept, faults) in &steps[1..] {
        assert_eq!(*kept, 0, "a group whose key is gone is rebuilt");
        assert_eq!(&**faults, [fault(FaultKind::UndeclaredSlot, Key::of("row"), Some(Key::of("g")))]);
    }
}

#[test]
fn a_group_redeclaring_an_outside_clip_by_its_rectangle_follows_it() {
    let stamp = Stamp::fresh();
    let rect = |step: usize| if step < 2 { Rect::new(0.0, 0.0, 50.0, 50.0) } else { Rect::new(0.0, 0.0, 20.0, 20.0) };
    let draw = |b: &mut SceneBuilder, step: usize| {
        b.clip(rect(step));
        if !b.group(Key::of("g"), stamp) {
            let c = b.clip(rect(step));
            b.set_clip(c);
            rect_in(b, "r", 0x123456);
            b.end_group();
        }
    };
    let steps = kept_against_fresh(&draw, 3);
    assert_eq!(steps.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1, 0], "a changed outside clip rebuilds the group");
    assert!(steps.iter().all(|s| s.1.is_empty()), "{steps:?}");
}

#[test]
fn a_slot_handle_from_an_earlier_build_is_an_outside_selection() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let a = b.slot(Key::of("a"), Transform::translate(0.0, 10.0));
    b.set_slot(a);
    rect_in(&mut b, "first", 0x111111);
    scene.reconcile_from(&mut b, Fades::NONE);
    b.slot(Key::of("b"), Transform::translate(0.0, 40.0));
    b.set_slot(a);
    rect_in(&mut b, "second", 0x222222);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert!(scene.draw_list().is_empty(), "{:?}", scene.draw_list());
    assert_eq!(&*scene.faults(), [fault(FaultKind::OutsideSelection, Key::default(), None)]);
}

#[test]
fn a_raw_handle_equal_to_the_entry_slot_rebuilds_the_group_and_the_entry_itself_keeps() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder, step: usize| {
        let a = b.slot(Key::of("a"), Transform::translate(0.0, 10.0));
        let s = if step == 0 { a } else { b.slot(Key::of("b"), Transform::translate(0.0, 40.0)) };
        b.set_slot(a);
        if !b.group(Key::of("g"), stamp) {
            b.set_slot(s);
            rect_in(b, "r", 0x123456);
            b.end_group();
        }
    };
    let steps = kept_against_fresh(&draw, 3);
    assert_eq!(steps.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 0, 0]);
    assert!(steps[0].1.is_empty());
    assert_eq!(&*steps[1].1, [fault(FaultKind::OutsideSelection, Key::of("b"), Some(Key::of("g")))]);
    let implicit = |b: &mut SceneBuilder, _: usize| {
        let a = b.slot(Key::of("a"), Transform::translate(0.0, 10.0));
        b.set_slot(a);
        if !b.group(Key::of("g"), stamp) {
            rect_in(b, "r", 0x123456);
            b.end_group();
        }
    };
    assert_eq!(kept_against_fresh(&implicit, 3).iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1, 1]);
}

#[test]
fn a_duplicate_of_a_kept_node_resolves_to_the_winner_built_or_kept() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder, _: usize| {
        if !b.group(Key::of("g"), stamp) {
            b.node(Node::new(Key::of("p"), Role::List, Rect::new(0.0, 0.0, 9.0, 9.0)).hour(4));
            b.end_group();
        }
        let p = b.node(Node::new(Key::of("p"), Role::List, Rect::new(0.0, 0.0, 9.0, 9.0)).hour(9));
        b.node(Node::new(Key::of("c"), Role::ListItem, Rect::new(0.0, 0.0, 5.0, 5.0)).parent(p));
    };
    let steps = kept_against_fresh(&draw, 2);
    assert_eq!(steps.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1]);
    assert_eq!(&*steps[1].1, [fault(FaultKind::DuplicateNode, Key::of("p"), None)]);
}

#[test]
fn an_abandoned_build_gives_back_the_keys_it_claimed() {
    let stamp = Stamp::fresh();
    let g = |b: &mut SceneBuilder| {
        if !b.group(Key::of("g"), stamp) {
            rect_in(b, "k", 0x111111);
            b.end_group();
        }
    };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    g(&mut b);
    scene.reconcile_from(&mut b, Fades::NONE);
    if !b.group(Key::of("h"), Stamp::fresh()) {
        rect_in(&mut b, "k", 0x222222);
        b.end_group();
    }
    b.clear();
    b.bind(&scene);
    g(&mut b);
    rect_in(&mut b, "k", 0x333333);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(scene.last_reconcile().groups_kept, 1);
    let mut fresh = SceneBuilder::new();
    g(&mut fresh);
    rect_in(&mut fresh, "k", 0x333333);
    let mut full = Scene::new();
    full.reconcile(fresh.finish(), Fades::NONE);
    assert_eq!(bytes(&resolved(scene.draw_list())), bytes(&resolved(full.draw_list())));
    assert_eq!(scene.faults(), full.faults());
    assert_eq!(&*scene.faults(), [fault(FaultKind::DuplicateMark, Key::of("k"), None)]);
}

#[test]
fn a_dropped_group_gives_back_the_keys_it_claimed() {
    let (h, g) = (Stamp::fresh(), Stamp::fresh());
    let draw = |b: &mut SceneBuilder, step: usize| {
        let outside = b.slot(Key::of("outside"), Transform::IDENTITY);
        if step > 0 && !b.group(Key::of("h"), h) {
            rect_in(b, "k", 0x222222);
            b.set_slot(outside);
            rect_in(b, "late", 0x333333);
            b.end_group();
        }
        if !b.group(Key::of("g"), g) {
            rect_in(b, "k", 0x111111);
            b.end_group();
        }
    };
    let steps = kept_against_fresh(&draw, 4);
    assert_eq!(steps.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1, 1, 1]);
    assert!(steps[1..].iter().all(|s| s.1.len() == 1), "{steps:?}");
}

#[test]
fn a_refused_selection_reports_when_something_is_emitted_under_it() {
    let stamp = Stamp::fresh();
    let unused = |b: &mut SceneBuilder, _: usize| {
        if !b.group(Key::of("g"), stamp) {
            rect_in(b, "m", 0x111111);
            b.select_slot(Key::of("missing"));
            b.set_slot(SlotId::NONE);
            b.end_group();
        }
    };
    let steps = kept_against_fresh(&unused, 3);
    assert_eq!(steps.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1, 1]);
    assert!(steps.iter().all(|s| s.1.is_empty()), "{steps:?}");
    let entered = |b: &mut SceneBuilder, _: usize| {
        b.select_slot(Key::of("missing"));
        if !b.group(Key::of("g"), stamp) {
            rect_in(b, "m", 0x111111);
            b.end_group();
        }
    };
    let steps = kept_against_fresh(&entered, 2);
    for (_, faults) in &steps {
        assert_eq!(&**faults, [fault(FaultKind::UndeclaredSlot, Key::of("missing"), Some(Key::of("g")))]);
    }
}

#[test]
fn a_group_selecting_its_own_slot_by_key_is_kept() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder, _: usize| {
        if !b.group(Key::of("g"), stamp) {
            b.slot(Key::of("own"), Transform::translate(0.0, 5.0));
            b.select_slot(Key::of("own"));
            rect_in(b, "r", 0x123456);
            b.end_group();
        }
    };
    let steps = kept_against_fresh(&draw, 3);
    assert_eq!(steps.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1, 1]);
    assert!(steps.iter().all(|s| s.1.is_empty()), "{steps:?}");
}

#[test]
fn a_join_hit_or_node_off_the_join_slot_drops_the_join() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let a = b.slot(Key::of("a"), Transform::IDENTITY);
    let s = b.slot(Key::of("b"), Transform::translate(100.0, 0.0));
    b.join(Key::of("j"));
    b.set_slot(a);
    rect_in(&mut b, "m", 0x111111);
    b.set_slot(s);
    b.hit_area(Key::of("h"), Rect::new(0.0, 0.0, 20.0, 10.0));
    b.node(Node::new(Key::of("n"), Role::Button, Rect::new(0.0, 0.0, 20.0, 10.0)));
    b.end_join();
    scene.reconcile_from(&mut b, Fades::NONE);
    assert!(scene.draw_list().is_empty());
    assert_eq!(scene.hit(Point::new(101.0, 5.0)), None);
    assert!(scene.semantics().is_empty(), "{:?}", scene.semantics());
    assert_eq!(&*scene.faults(), [fault(FaultKind::JoinOffSlot, Key::of("h"), Some(Key::of("j")))]);
}

#[test]
fn a_dropped_loose_join_gives_back_the_slots_and_clips_it_declared() {
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    let mut b = SceneBuilder::new();
    let s = b.slot(Key::of("s"), Transform::IDENTITY);
    b.set_slot(s);
    rect_in(&mut b, "loose", 0x111111);
    b.join(Key::of("j"));
    let moved = b.slot(Key::of("s"), Transform::translate(20.0, 0.0));
    b.set_slot(moved);
    let c = b.clip(Rect::new(0.0, 0.0, 5.0, 5.0));
    b.set_clip(c);
    rect_in(&mut b, "m1", 0x222222);
    let t = b.slot(Key::of("t"), Transform::IDENTITY);
    b.set_slot(t);
    rect_in(&mut b, "m2", 0x333333);
    b.end_join();
    b.set_slot(SlotId::NONE);
    b.set_clip(ClipId::WIDGET);
    scene.reconcile_from(&mut b, Fades::NONE);
    shown.apply(&scene.patch());
    let drawn = shown.draw_list();
    assert_eq!(drawn.iter().map(|(r, s)| (r.color, s.translate)).collect::<Vec<_>>(), [(Color::hex(0x111111).0, [0.0, 0.0])]);
    assert!(shown.clips.is_empty(), "{:?}", shown.clips);
    assert_eq!(scene.transform(Key::of("t")), None);
    assert_eq!(&*scene.faults(), [fault(FaultKind::JoinOffSlot, Key::of("m2"), Some(Key::of("j")))]);
}

#[test]
fn a_dropped_groups_earlier_marks_are_retired_at_once() {
    let fades = Fades { enter: 0.0, exit: 0.5 };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    for (step, stamp) in [Stamp::fresh(), Stamp::fresh()].into_iter().enumerate() {
        if !b.group(Key::of("g"), stamp) {
            let own = b.slot(Key::of("own"), Transform::translate(0.0, 10.0));
            b.set_slot(own);
            for _ in 0..=step {
                rect_in(&mut b, "m", 0x111111);
            }
            b.end_group();
        }
        scene.reconcile_from(&mut b, fades);
    }
    assert!(scene.draw_list().is_empty(), "{:?}", scene.draw_list());
    assert_eq!(&*scene.faults(), [fault(FaultKind::DuplicateMark, Key::of("m"), Some(Key::of("g")))]);
}

#[test]
fn a_parent_cycle_is_cut_at_one_node_named_and_reported_again_while_its_group_is_kept() {
    let stamp = Stamp::fresh();
    let leaf = |key: &str| Node::new(Key::of(key), Role::Group, Rect::new(0.0, 0.0, 1.0, 1.0));
    let draw = |b: &mut SceneBuilder, step: usize| {
        if !b.group(Key::of("g"), stamp) {
            let a = leaf("a");
            b.node_in(a, Key::of("b"));
            rect_in(b, "r", 0x123456);
            b.end_group();
        }
        let n = leaf("b");
        if step == 1 {
            b.node_in(n, Key::of("a"));
        } else {
            b.node(n);
        }
    };
    let steps = kept_against_fresh(&draw, 4);
    assert_eq!(steps.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1, 1, 1]);
    assert!(steps[0].1.is_empty() && steps[2].1.is_empty() && steps[3].1.is_empty(), "{steps:?}");
    assert_eq!(&*steps[1].1, [fault(FaultKind::ParentCycle, Key::of("b"), None)]);
    let inside = |b: &mut SceneBuilder, _: usize| {
        if !b.group(Key::of("g"), stamp) {
            b.node_in(leaf("a"), Key::of("b"));
            b.node_in(leaf("b"), Key::of("a"));
            rect_in(b, "r", 0x123456);
            b.end_group();
        }
    };
    let steps = kept_against_fresh(&inside, 3);
    assert_eq!(steps.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1, 1]);
    for (_, faults) in &steps {
        assert_eq!(&**faults, [fault(FaultKind::ParentCycle, Key::of("b"), None)], "the cut edge is named and nothing is dropped");
    }
    assert_eq!(FaultKind::ParentCycle.name(), "a parent cycle, cut at the named node, which keeps everything but its parent");
}

#[test]
fn a_fading_mark_may_take_the_last_clip_index() {
    let fades = Fades { enter: 0.0, exit: 0.5 };
    let a = Rect::new(0.0, 0.0, 5.0, 5.0);
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    let mut b = SceneBuilder::new();
    let s = b.slot(Key::of("s"), Transform::IDENTITY);
    b.set_slot(s);
    let c = b.clip(a);
    b.set_clip(c);
    rect_in(&mut b, "m", 0x111111);
    scene.reconcile_from(&mut b, fades);
    shown.apply(&scene.patch());
    for k in 0..u32::from(u16::MAX) - 1 {
        b.clip(Rect::new(10.0, k as f32, 20.0, k as f32 + 1.0));
    }
    scene.reconcile_from(&mut b, fades);
    shown.apply(&scene.patch());
    let drawn = shown.draw_list();
    assert_eq!(drawn.len(), 1, "the fading mark is drawn");
    assert_eq!(drawn[0].0.clip, u16::MAX);
    assert_eq!(shown.clips.len(), 65_535);
    assert_eq!(shown.clips[65_534], a);
    assert!(scene.faults().is_empty());
}

#[test]
fn a_fading_join_that_does_not_fit_takes_no_clip_from_the_marks_after_it() {
    let fades = Fades { enter: 0.0, exit: 0.5 };
    let last = Rect::new(0.0, 30.0, 5.0, 35.0);
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    let mut b = SceneBuilder::new();
    let s = b.slot(Key::of("s"), Transform::IDENTITY);
    b.set_slot(s);
    b.join(Key::of("j"));
    for k in 0..3u32 {
        let c = b.clip(Rect::new(0.0, k as f32 * 10.0, 5.0, k as f32 * 10.0 + 5.0));
        b.set_clip(c);
        b.rect(Key::of(("m", k)), Rect::new(0.0, 0.0, 1.0, 1.0), &RectStyle::fill(Color::hex(0x111111)));
    }
    b.end_join();
    let t = b.slot(Key::of("t"), Transform::IDENTITY);
    b.set_slot(t);
    let c = b.clip(last);
    b.set_clip(c);
    rect_in(&mut b, "n", 0x222222);
    scene.reconcile_from(&mut b, fades);
    shown.apply(&scene.patch());
    for k in 0..u32::from(u16::MAX) - 2 {
        b.clip(Rect::new(10.0, k as f32, 20.0, k as f32 + 1.0));
    }
    scene.reconcile_from(&mut b, fades);
    shown.apply(&scene.patch());
    let drawn = shown.draw_list();
    assert_eq!(drawn.iter().map(|(r, _)| r.color).collect::<Vec<_>>(), colours(&[0x222222]), "the join that needs three clips is retired, the mark that needs one fades");
    assert_eq!(shown.clips[usize::from(drawn[0].0.clip) - 1], last);
    assert_eq!(shown.clips.len(), 65_534);
}

#[test]
fn the_last_fade_takes_its_clips_with_it() {
    let fades = Fades { enter: 0.0, exit: 0.2 };
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    let mut b = SceneBuilder::new();
    clipped(&mut b, 1, 0.0, Rect::new(0.0, 0.0, 100.0, 50.0), 0x111111);
    scene.reconcile_from(&mut b, fades);
    shown.apply(&scene.patch());
    scene.reconcile_from(&mut b, fades);
    shown.apply(&scene.patch());
    assert_eq!(shown.clips.len(), 1, "the fading record keeps its clip");
    scene.advance(1.0);
    let p = scene.patch();
    shown.apply(&p);
    assert!(shown.draw_list().is_empty());
    assert_eq!(p.clips, Some(Vec::new()));
    assert!(shown.clips.is_empty());
}

#[test]
fn a_translation_turning_to_negative_zero_reaches_the_presented_copy() {
    let draw = |b: &mut SceneBuilder, x: f32| {
        let s = b.slot(Key::of("s"), Transform::translate(x, 5.0));
        b.set_slot(s);
        rect_in(b, "r", 0x111111);
    };
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    let mut b = SceneBuilder::new();
    draw(&mut b, 0.0);
    scene.reconcile_from(&mut b, Fades::NONE);
    shown.apply(&scene.patch());
    draw(&mut b, -0.0);
    scene.reconcile_from(&mut b, Fades::NONE);
    shown.apply(&scene.patch());
    let mut fresh = SceneBuilder::new();
    draw(&mut fresh, -0.0);
    let mut full = Scene::new();
    full.reconcile(fresh.finish(), Fades::NONE);
    assert_eq!(bytes(&shown.draw_list()), bytes(&full.draw_list()));
    assert!(scene.set_transform(Key::of("s"), Transform::translate(0.0, 5.0)));
    shown.apply(&scene.patch());
    assert_eq!(shown.draw_list()[0].1.translate[0].to_bits(), 0.0f32.to_bits());
}

#[test]
fn a_raw_none_under_another_entry_rebuilds_the_group() {
    let stamp = Stamp::fresh();
    let slot = |b: &mut SceneBuilder, step: usize| {
        let a = b.slot(Key::of("a"), Transform::translate(100.0, 0.0));
        b.set_slot(a);
        if !b.group(Key::of("g"), stamp) {
            b.set_slot(if step == 0 { SlotId::NONE } else { a });
            rect_in(b, "m", 0x123456);
            b.end_group();
        }
    };
    let clip = |b: &mut SceneBuilder, step: usize| {
        let c = b.clip(Rect::new(0.0, 0.0, 5.0, 5.0));
        b.set_clip(c);
        if !b.group(Key::of("g"), stamp) {
            b.set_clip(if step == 0 { ClipId::WIDGET } else { c });
            rect_in(b, "m", 0x123456);
            b.end_group();
        }
    };
    let parent = |b: &mut SceneBuilder, step: usize| {
        let p = b.node(Node::new(Key::of("p"), Role::List, Rect::new(0.0, 0.0, 9.0, 9.0)));
        b.set_parent(Some(p));
        if !b.group(Key::of("g"), stamp) {
            b.set_parent(if step == 0 { None } else { Some(p) });
            b.node(Node::new(Key::of("c"), Role::ListItem, Rect::new(0.0, 0.0, 5.0, 5.0)));
            b.end_group();
        }
    };
    for draw in [&slot as &dyn Fn(&mut SceneBuilder, usize), &clip, &parent] {
        let steps = kept_against_fresh(draw, 2);
        assert_eq!(steps.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 0]);
        assert!(steps.iter().all(|s| s.1.is_empty()), "{steps:?}");
    }
}

#[test]
fn a_group_entered_under_a_stale_parent_is_not_kept() {
    let stamp = Stamp::fresh();
    let saved = std::cell::Cell::new(None);
    let draw = |b: &mut SceneBuilder, step: usize| {
        if step == 0 {
            saved.set(Some(b.node(Node::new(Key::of("p"), Role::List, Rect::new(0.0, 0.0, 9.0, 9.0)))));
        } else {
            b.set_parent(saved.get());
        }
        if !b.group(Key::of("g"), stamp) {
            b.node(Node::new(Key::of("c"), Role::ListItem, Rect::new(0.0, 0.0, 5.0, 5.0)));
            b.end_group();
        }
    };
    let steps = kept_against_fresh(&draw, 2);
    assert_eq!(steps.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 0]);
    assert!(steps[0].1.is_empty());
    assert_eq!(&*steps[1].1, [fault(FaultKind::OutsideSelection, Key::default(), Some(Key::of("g")))]);
}

#[test]
fn two_duplicates_of_a_kept_node_are_one_parent() {
    let (g, h) = (Stamp::fresh(), Stamp::fresh());
    let p = || Node::new(Key::of("p"), Role::List, Rect::new(0.0, 0.0, 9.0, 9.0));
    let draw = |b: &mut SceneBuilder, _: usize| {
        if !b.group(Key::of("g"), g) {
            b.node(p().hour(4));
            b.end_group();
        }
        let first = b.node(p());
        let second = b.node(p());
        b.set_parent(Some(first));
        if !b.group(Key::of("h"), h) {
            b.node(Node::new(Key::of("c"), Role::ListItem, Rect::new(0.0, 0.0, 5.0, 5.0)).parent(second));
            b.end_group();
        }
    };
    let steps = kept_against_fresh(&draw, 2);
    assert_eq!(steps.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1]);
    for (_, faults) in &steps {
        assert_eq!(&**faults, [fault(FaultKind::DuplicateNode, Key::of("p"), None); 2]);
    }
}

#[test]
fn a_dropped_join_gives_back_the_selection_it_opened_with() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let a = b.slot(Key::of("a"), Transform::translate(100.0, 0.0));
    b.set_slot(a);
    let outer = b.clip(Rect::new(0.0, 0.0, 500.0, 500.0));
    b.set_clip(outer);
    let root = b.node(Node::new(Key::of("root"), Role::List, Rect::new(0.0, 0.0, 9.0, 9.0)));
    b.set_parent(Some(root));
    b.join(Key::of("j"));
    rect_in(&mut b, "m", 0x111111);
    let inner = b.node(Node::new(Key::of("inner"), Role::Group, Rect::new(0.0, 0.0, 9.0, 9.0)));
    b.set_parent(Some(inner));
    let c = b.clip(Rect::new(0.0, 0.0, 5.0, 5.0));
    b.set_clip(c);
    let s = b.slot(Key::of("b"), Transform::translate(0.0, 50.0));
    b.set_slot(s);
    b.hit_area(Key::of("h"), Rect::new(0.0, 0.0, 20.0, 10.0));
    b.end_join();
    rect_in(&mut b, "loose", 0x222222);
    b.node(Node::new(Key::of("leaf"), Role::ListItem, Rect::new(0.0, 0.0, 5.0, 5.0)));
    scene.reconcile_from(&mut b, Fades::NONE);
    let drawn = scene.draw_list();
    assert_eq!(drawn.iter().map(|(r, s)| (r.color, r.clip, s.translate)).collect::<Vec<_>>(), [(Color::hex(0x222222).0, 1, [100.0, 0.0])]);
    assert_eq!(scene.semantics().iter().map(|n| (n.key, n.parent.map(|p| p.0))).collect::<Vec<_>>(), [(Key::of("root"), None), (Key::of("leaf"), Some(0))]);
    assert_eq!(&*scene.faults(), [fault(FaultKind::JoinOffSlot, Key::of("h"), Some(Key::of("j")))]);
}

#[test]
fn a_dropped_group_retires_an_exit_already_in_flight() {
    let fades = Fades { enter: 0.0, exit: 0.5 };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    for step in 0..3 {
        if !b.group(Key::of("g"), Stamp::fresh()) {
            let (slot, mark, copies) = if step == 0 { ("s", "m", 1) } else { ("t", "n", step) };
            let s = b.slot(Key::of(slot), Transform::translate(0.0, 10.0));
            b.set_slot(s);
            for _ in 0..copies {
                rect_in(&mut b, mark, 0x111111 * (step as u32 + 1));
            }
            b.end_group();
        }
        scene.reconcile_from(&mut b, fades);
        if step == 1 {
            assert_eq!(scene.draw_list().len(), 2, "M fades while N is drawn");
        }
    }
    assert!(scene.draw_list().is_empty(), "{:?}", scene.draw_list());
    assert_eq!(&*scene.faults(), [fault(FaultKind::DuplicateMark, Key::of("n"), Some(Key::of("g")))]);
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    for step in 0..3 {
        if step != 1 && !b.group(Key::of("g"), Stamp::fresh()) {
            let s = b.slot(Key::of("s"), Transform::translate(0.0, 10.0));
            b.set_slot(s);
            let (mark, copies) = if step == 0 { ("m", 1) } else { ("n", 2) };
            for _ in 0..copies {
                rect_in(&mut b, mark, 0x111111);
            }
            b.end_group();
        }
        scene.reconcile_from(&mut b, fades);
    }
    assert!(scene.draw_list().is_empty(), "an omitted group's fading mark goes when the group is dropped: {:?}", scene.draw_list());
    assert_eq!(&*scene.faults(), [fault(FaultKind::DuplicateMark, Key::of("n"), Some(Key::of("g")))]);
}

#[test]
fn a_refused_node_handle_from_an_earlier_build_is_stale() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    b.select_slot(Key::of("missing"));
    let refused = b.node(Node::new(Key::of("p"), Role::List, Rect::new(0.0, 0.0, 9.0, 9.0)));
    b.clear();
    b.node(Node::new(Key::of("c"), Role::ListItem, Rect::new(0.0, 0.0, 5.0, 5.0)).parent(refused));
    scene.reconcile_from(&mut b, Fades::NONE);
    assert!(scene.semantics().is_empty(), "{:?}", scene.semantics());
    assert_eq!(&*scene.faults(), [fault(FaultKind::OutsideSelection, Key::default(), None)]);
}

fn band_from() -> BandEdges {
    BandEdges { a0: 10.0, a1: 30.0, b0: 80.0, b1: 100.0 }
}

fn band_to() -> BandEdges {
    BandEdges { a0: 60.0, a1: 64.0, b0: 20.0, b1: 50.0 }
}

fn banded(b: &mut SceneBuilder, edges: Tween<BandEdges>, colour: u32) {
    let style = BandStyle::solid(Color::hex(colour)).curvature(0.5);
    b.own(Some((Key::of("band hit"), Reach::EXACT)));
    b.band(Key::of("band"), (20.0, 220.0), edges, &style);
    b.own(None);
}

#[test]
fn a_band_tweens_all_four_edges_as_one_record_and_is_never_refused_for_a_moving_baseline() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    banded(&mut b, Tween::new(band_from(), band_to()), 0x3d8bf0);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert!(scene.faults().is_empty(), "{}", scene.faults());
    let list = scene.draw_list();
    assert_eq!(list.len(), 1);
    let r = list[0].0;
    assert_eq!((r.kind, r.flags & record::flag::TWO_STATE), (record::kind::BAND, record::flag::TWO_STATE));
    assert_eq!((r.f, r.a, r.b[..3].to_vec()), ([10.0, 30.0, 80.0, 100.0], [60.0, 64.0, 20.0, 50.0], vec![20.0, 220.0, 0.5]));
}

#[test]
fn a_kept_band_draws_and_hits_what_a_fresh_build_does() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder, kept: bool| {
        if !b.group(Key::of("g"), stamp) || !kept {
            banded(b, Tween::new(band_from(), band_to()), 0x3d8bf0);
            b.end_group();
        }
    };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    draw(&mut b, false);
    scene.reconcile_from(&mut b, Fades::NONE);
    draw(&mut b, true);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(scene.last_reconcile().records_built, 0, "the band is kept");
    let mut fresh = SceneBuilder::new();
    banded(&mut fresh, Tween::new(band_from(), band_to()), 0x3d8bf0);
    let fresh = fresh.finish();
    let mut full = Scene::new();
    full.reconcile(fresh.clone(), Fades::NONE);
    same_as_fresh(&scene, fresh);
    for fraction in [0.0, 0.5, 1.0] {
        scene.set_fraction(fraction);
        full.set_fraction(fraction);
        for x in (20..220).step_by(7) {
            for y in (0..110).step_by(3) {
                let p = Point::new(x as f32 + 0.5, y as f32 + 0.5);
                assert_eq!(scene.hit(p), full.hit(p), "at {p:?}, fraction {fraction}");
            }
        }
    }
}

#[test]
fn a_band_patch_leaves_nothing_stale() {
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    let mut b = SceneBuilder::new();
    banded(&mut b, Tween::new(band_from(), band_to()), 0x3d8bf0);
    scene.reconcile_from(&mut b, Fades::NONE);
    shown.apply(&scene.patch());
    let mut b = SceneBuilder::new();
    banded(&mut b, Tween::from(band_to()), 0xe0794a);
    rect_in(&mut b, "after", 0x111111);
    scene.reconcile_from(&mut b, Fades::NONE);
    let p = scene.patch();
    shown.apply(&p);
    assert_eq!(bytes(&shown.draw_list()), bytes(&scene.draw_list()));
    let band = shown.draw_list()[0].0;
    assert_eq!((band.flags & record::flag::TWO_STATE, band.f, band.color), (0, [0.0; 4], Color::hex(0xe0794a).0), "a band that stops moving keeps no trace of its old reading");
    scene.reconcile_from(&mut SceneBuilder::new(), Fades::NONE);
    shown.apply(&scene.patch());
    assert!(shown.draw_list().iter().all(|(r, _)| r.kind != record::kind::BAND), "a removed band leaves no record");
}

#[test]
fn a_band_hit_is_its_true_extent_at_the_posed_fraction() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let row = b.slot(Key::of("row"), Transform::translate(5.0, 7.0));
    b.set_slot(row);
    banded(&mut b, Tween::new(band_from(), band_to()), 0x3d8bf0);
    scene.reconcile_from(&mut b, Fades::NONE);
    let key = Some(Key::of("band hit"));
    let at = |u: f32, edges: BandEdges, along: f32| {
        let (top, bottom) = edges.at(u, 0.5);
        Point::new(20.0 + 200.0 * u + 5.0, top + (bottom - top) * along + 7.0)
    };
    for u in [0.05, 0.25, 0.5, 0.75, 0.95] {
        scene.set_fraction(0.0);
        assert_eq!(scene.hit(at(u, band_from(), 0.5)), key, "inside the first reading at {u}");
        assert_eq!(scene.hit(at(u, band_from(), -0.2)), None, "above it at {u}");
        assert_eq!(scene.hit(at(u, band_from(), 1.2)), None, "below it at {u}");
        scene.set_fraction(1.0);
        assert_eq!(scene.hit(at(u, band_to(), 0.5)), key, "inside the second reading at {u}");
        scene.set_fraction(0.5);
        assert_eq!(scene.hit(at(u, band_from().lerp(band_to(), 0.5), 0.5)), key, "inside the posed band at {u}");
    }
    scene.set_fraction(0.5);
    let (lo, hi) = band_from().lerp(band_to(), 0.5).span();
    assert_eq!(scene.pick(at(0.5, band_from().lerp(band_to(), 0.5), 0.5)).map(|h| h.rect), Some(Rect::new(25.0, lo + 7.0, 225.0, hi + 7.0)), "the band's posed bounds");
    let chord = |u: f32| 10.0 + 70.0 * u;
    let (top, _) = band_from().at(0.25, 0.5);
    assert!(top < chord(0.25) - 1.0, "the curve is not its chord");
    scene.set_fraction(0.0);
    assert_eq!(scene.hit(Point::new(20.0 + 50.0 + 5.0, f32::midpoint(top, chord(0.25)) + 7.0 - 0.0)), key, "a point between the chord and the curve is on the band");
}

#[test]
fn a_band_translated_from_a_large_origin_hits_its_shaded_pixel() {
    let far = 2f32.powi(24);
    let flat = |top: f32, bottom: f32| BandEdges { a0: top, a1: bottom, b0: top, b1: bottom };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let slot = b.slot(Key::of("far"), Transform::translate(0.0, -far));
    b.set_slot(slot);
    b.own(Some((Key::of("band hit"), Reach::EXACT)));
    b.band(Key::of("band"), (0.0, 10.0), Tween::new(flat(far, far + 2.0), flat(far + 2.0, far + 4.0)), &BandStyle::solid(Color::hex(0x3d8bf0)));
    b.own(None);
    scene.reconcile_from(&mut b, Fades::NONE);
    scene.set_fraction(0.5);
    assert_eq!(scene.hit(Point::new(5.5, 0.5)), Some(Key::of("band hit")), "the shader mixes the edges to 0 and 4 before it translates them");
    assert_eq!(scene.extent(Key::of("band hit")), Some(Rect::new(0.0, 0.0, 10.0, 4.0)));
}

#[test]
fn band_ease_is_exact_when_straight_and_monotone_and_flat_ended_when_curved() {
    for k in 0..=20 {
        let u = k as f32 / 20.0;
        assert_eq!(band_ease(u, 0.0), (u, 1.0));
    }
    let mut last = -1.0;
    for k in 0..=200 {
        let (e, slope) = band_ease(k as f32 / 200.0, 0.5);
        assert!(e >= last - 1e-6 && slope >= 0.0, "monotone at {k}");
        last = e;
    }
    assert!(band_ease(0.0, 0.5).0.abs() < 1e-6 && (band_ease(1.0, 0.5).0 - 1.0).abs() < 1e-6);
    assert!(band_ease(0.0, 0.5).1 < 1e-3 && band_ease(1.0, 0.5).1 < 1e-3, "horizontal at both ends");
    assert!((band_ease(0.5, 0.5).0 - 0.5).abs() < 1e-4, "symmetric about the middle");
}

#[test]
fn crossed_band_is_empty() {
    let style = BandStyle::solid(Color::hex(0x3d8bf0));
    let band = |edges: Tween<BandEdges>| {
        let mut scene = Scene::new();
        let mut b = SceneBuilder::new();
        b.own(Some((Key::of("band hit"), Reach::EXACT)));
        b.band(Key::of("band"), (0.0, 100.0), edges, &style);
        b.own(None);
        scene.reconcile_from(&mut b, Fades::NONE);
        scene
    };
    let crossed = band(Tween::from(BandEdges { a0: 10.0, a1: 30.0, b0: 30.0, b1: 10.0 }));
    assert_eq!(crossed.hit(Point::new(25.0, 20.0)), None, "a crossed band hits nothing");
    assert!(crossed.draw_list().iter().all(|(r, _)| r.kind != record::kind::BAND), "and draws nothing");
    assert_eq!(&*crossed.faults(), [fault(FaultKind::CrossedBand, Key::of("band"), None)]);
    let turning = band(Tween::new(BandEdges { a0: 10.0, a1: 30.0, b0: 20.0, b1: 40.0 }, BandEdges { a0: 30.0, a1: 10.0, b0: 40.0, b1: 20.0 }));
    assert!(turning.faults().iter().all(|f| f.kind == FaultKind::CrossedBand) && turning.faults().len() == 1, "edges that swap between readings cross on the way: {}", turning.faults());
    for (a0, a1, b0, b1) in [(10.0, 30.0, 20.0, 40.0), (30.0, 10.0, 40.0, 20.0), (20.0, 20.0, 10.0, 30.0)] {
        let valid = band(Tween::from(BandEdges { a0, a1, b0, b1 }));
        assert!(valid.faults().is_empty(), "either edge may be the upper one: {}", valid.faults());
        assert_eq!(valid.hit(Point::new(50.0, f32::midpoint(f32::midpoint(a0, b0), f32::midpoint(a1, b1)) + 0.25)), Some(Key::of("band hit")));
        assert_eq!(valid.draw_list().iter().filter(|(r, _)| r.kind == record::kind::BAND).count(), 1);
    }
}

#[test]
fn scaled_narrow_band_hits_its_midpoint() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let slot = b.slot(Key::of("narrow"), Transform { scale: Point::new(2f32.powi(27), 1.0), ..Transform::IDENTITY });
    b.set_slot(slot);
    b.own(Some((Key::of("band hit"), Reach::EXACT)));
    b.band(Key::of("band"), (0.0, 2f32.powi(-21)), BandEdges { a0: 10.0, a1: 20.0, b0: 70.0, b1: 80.0 }, &BandStyle::solid(Color::hex(0x3d8bf0)));
    b.own(None);
    scene.reconcile_from(&mut b, Fades::NONE);
    let key = Some(Key::of("band hit"));
    assert_eq!(scene.hit(Point::new(32.0, 45.0)), key, "64 px wide on screen, the band covers 40 to 50 at x = 32");
    assert_eq!(scene.hit(Point::new(32.0, 15.0)), None, "15 is under the band's left end, not under its middle");
    assert_eq!(scene.hit(Point::new(1.0, 15.0)), key);
    assert_eq!(scene.hit(Point::new(63.0, 75.0)), key);
}

#[test]
fn infinite_band_endpoint_has_no_hit() {
    let flat = BandEdges { a0: 10.0, a1: 20.0, b0: 10.0, b1: 20.0 };
    let style = BandStyle::solid(Color::hex(0x3d8bf0));
    let cases: [(&str, (f32, f32), Tween<BandEdges>, f32); 5] = [
        ("an infinite right end", (0.0, f32::INFINITY), Tween::from(flat), 0.0),
        ("a not-a-number left end", (f32::NAN, 100.0), Tween::from(flat), 0.0),
        ("an infinite edge", (0.0, 100.0), Tween::from(BandEdges { b1: f32::INFINITY, ..flat }), 0.0),
        ("a not-a-number edge in the first reading", (0.0, 100.0), Tween::new(BandEdges { a0: f32::NAN, ..flat }, flat), 0.0),
        ("a not-a-number curvature", (0.0, 100.0), Tween::from(flat), f32::NAN),
    ];
    for (what, x, edges, curvature) in cases {
        let mut scene = Scene::new();
        let mut b = SceneBuilder::new();
        b.own(Some((Key::of("band hit"), Reach::EXACT)));
        b.band(Key::of("band"), x, edges, &style.curvature(curvature));
        b.own(None);
        scene.reconcile_from(&mut b, Fades::NONE);
        assert_eq!(scene.hit(Point::new(50.0, 15.0)), None, "{what}: hits nothing");
        assert!(scene.draw_list().iter().all(|(r, _)| r.kind != record::kind::BAND), "{what}: draws nothing");
        assert!(scene.faults().is_empty(), "{what}: no other mark names a non-finite input as a fault: {}", scene.faults());
    }
}

fn posed_regions(b: &mut SceneBuilder) {
    let row = b.slot(Key::of("posed row"), Transform { translate: Point::new(10.0, 40.0), scale: Point::new(2.0, 1.0), opacity: 1.0 });
    b.set_slot(row);
    let (from, to) = (Rect::new(0.0, 0.0, 20.0, 10.0), Rect::new(30.0, 5.0, 80.0, 25.0));
    b.rect(Key::of("posed bar"), Tween::new(from, to), &RectStyle::fill(Color::hex(0x3d8bf0)));
    b.hit_area(Key::of("posed bar"), Tween::new(from, to));
    b.node(Node::new(Key::of("posed bar"), Role::Row, from).name("bar"));
    b.set_slot(SlotId::NONE);
    let turn = std::f32::consts::TAU;
    let quarter = -std::f32::consts::FRAC_PI_2;
    let angles = Tween::new((quarter, quarter + turn * 0.25), (quarter, quarter + turn * 0.75));
    b.own(Some((Key::of("posed slice"), Reach::EXACT)));
    b.sector(Key::of("posed slice"), Point::new(300.0, 200.0), (40.0, 80.0), angles, 0.0, Color::hex(0xe0794a));
    b.own(None);
}

#[test]
fn a_kept_tweened_rect_and_sector_hit_what_a_fresh_build_hits() {
    let stamp = Stamp::fresh();
    let draw = |b: &mut SceneBuilder| {
        if !b.group(Key::of("g"), stamp) {
            posed_regions(b);
            b.end_group();
        }
    };
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    draw(&mut b);
    scene.reconcile_from(&mut b, Fades::NONE);
    draw(&mut b);
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(scene.last_reconcile().records_built, 0, "the regions are kept");
    let mut fresh = SceneBuilder::new();
    posed_regions(&mut fresh);
    let mut full = Scene::new();
    full.reconcile(fresh.finish(), Fades::NONE);
    let mut found = 0;
    for fraction in [0.0, 0.5, 1.0] {
        scene.set_fraction(fraction);
        full.set_fraction(fraction);
        for x in (0..400).step_by(5) {
            for y in (0..300).step_by(5) {
                let p = Point::new(x as f32 + 0.5, y as f32 + 0.5);
                assert_eq!(scene.pick(p), full.pick(p), "at {p:?}, fraction {fraction}");
                found += usize::from(scene.pick(p).is_some());
            }
        }
        for key in [Key::of("posed bar"), Key::of("posed slice")] {
            assert_eq!(scene.extent(key), full.extent(key), "{key:?} at fraction {fraction}");
        }
    }
    assert!(found > 100, "the probe crossed the regions: {found}");
}

#[test]
fn a_tweened_rect_hit_is_its_true_extent_at_the_posed_fraction_under_its_slot() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    posed_regions(&mut b);
    scene.reconcile_from(&mut b, Fades::NONE);
    let key = Key::of("posed bar");
    let shown = |f: f32| {
        let r = Rect::new(30.0 * f, 5.0 * f, 20.0 + 60.0 * f, 10.0 + 15.0 * f);
        Rect::new(10.0 + 2.0 * r.x0, 40.0 + r.y0, 10.0 + 2.0 * r.x1, 40.0 + r.y1)
    };
    for f in [0.0, 0.25, 0.5, 1.0] {
        scene.set_fraction(f);
        let r = shown(f);
        let hit = scene.pick(r.centre()).expect("the posed centre is on the bar");
        assert_eq!((hit.key, hit.rect), (key, r), "fraction {f}");
        assert_eq!(hit.local, Point::new((r.centre().x - 10.0) / 2.0, r.centre().y - 40.0), "the pointer in the slot's own coordinates at {f}");
        assert_eq!(scene.extent(key), Some(r), "fraction {f}");
        for outside in [Point::new(r.x1 + 0.5, r.centre().y), Point::new(r.x0 - 0.5, r.centre().y), Point::new(r.centre().x, r.y1 + 0.5), Point::new(r.centre().x, r.y0 - 0.5)] {
            assert_eq!(scene.hit(outside), None, "{outside:?} is beside the bar at {f}");
        }
    }
    scene.set_fraction(0.5);
    assert_eq!(scene.hit(Point::new(shown(0.0).x0 + 1.0, shown(0.0).y0 + 1.0)), None, "where the bar started is not where it is halfway");
    scene.set_transform(Key::of("posed row"), Transform::translate(0.0, 100.0));
    let moved = Rect::new(15.0, 102.5, 50.0, 117.5);
    assert_eq!(scene.pick(moved.centre()).map(|h| h.rect), Some(moved), "a hit is found where its slot now is");
    assert_eq!(scene.semantics()[0].bounds, Rect::new(0.0, 100.0, 20.0, 110.0), "the node describes the settled picture under its slot, not the posed region");
}

#[test]
fn a_sector_hit_is_its_true_extent_at_the_posed_fraction() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    posed_regions(&mut b);
    scene.reconcile_from(&mut b, Fades::NONE);
    let key = Some(Key::of("posed slice"));
    let on = |turns: f32, r: f32| {
        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * turns;
        Point::new(300.0 + r * a.cos(), 200.0 + r * a.sin())
    };
    let near = |r: Rect, want: Rect| [r.x0 - want.x0, r.y0 - want.y0, r.x1 - want.x1, r.y1 - want.y1].iter().all(|d| d.abs() < 1e-3);
    scene.set_fraction(0.0);
    assert_eq!(scene.hit(on(0.125, 60.0)), key);
    assert_eq!(scene.hit(on(0.375, 60.0)), None, "three-eighths of a turn is past the first reading's quarter");
    let first = scene.extent(Key::of("posed slice")).expect("an extent");
    assert!(near(first, Rect::new(300.0, 120.0, 380.0, 200.0)), "a quarter turn from the top: {first:?}");
    scene.set_fraction(0.5);
    assert_eq!(scene.hit(on(0.375, 60.0)), key, "halfway the slice spans half a turn");
    assert_eq!(scene.hit(on(0.625, 60.0)), None);
    assert_eq!(scene.hit(on(0.25, 30.0)), None, "inside the hole");
    assert_eq!(scene.hit(on(0.25, 85.0)), None, "outside the rim");
    let half = scene.pick(on(0.25, 60.0)).expect("on the slice");
    assert_eq!(half.local, on(0.25, 60.0), "a slice under no slot is in panel coordinates");
    assert!(near(half.rect, Rect::new(300.0, 120.0, 380.0, 280.0)), "the posed half turn's bounds: {:?}", half.rect);
    scene.set_fraction(1.0);
    assert_eq!(scene.hit(on(0.625, 60.0)), key);
    assert_eq!(scene.hit(on(0.875, 60.0)), None);
}

#[test]
fn a_fully_clipped_sector_cannot_mask_another_extent_for_the_same_target() {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let (key, seen) = (Key::of("target"), Key::of("seen"));
    let visible = Rect::new(100.0, 100.0, 140.0, 120.0);
    let colour = Color::hex(0x3d8bf0);
    let hidden: [(&str, Rect, &dyn Fn(&mut SceneBuilder)); 3] = [
        ("a ring clipped inside its hole", Rect::new(45.0, 45.0, 55.0, 55.0), &|b| {
            b.own(Some((key, Reach::EXACT)));
            b.sector(Key::of("hidden"), Point::new(50.0, 50.0), (20.0, 30.0), (0.0, TAU), 0.0, colour);
            b.own(None);
        }),
        ("a slice clipped beside its first angle", Rect::new(77.0, 50.0, 80.0, 52.5), &|b| {
            b.own(Some((key, Reach::EXACT)));
            b.sector(Key::of("hidden"), Point::new(50.0, 50.0), (20.0, 30.0), Tween::new((0.1, FRAC_PI_2 - 0.1), (0.1, FRAC_PI_2 - 0.1)), 0.0, colour);
            b.own(None);
        }),
        ("a sloping band clipped below its rise", Rect::new(0.0, 110.0, 30.0, 160.0), &|b| {
            b.own(Some((key, Reach::EXACT)));
            b.band(Key::of("hidden"), (0.0, 100.0), BandEdges { a0: 60.0, a1: 70.0, b0: 160.0, b1: 170.0 }, &BandStyle::solid(colour));
            b.own(None);
        }),
    ];
    for (what, clip, draw) in hidden {
        let mut scene = Scene::new();
        let mut b = SceneBuilder::new();
        b.hit_area(key, visible);
        let c = b.clip(clip);
        b.set_clip(c);
        draw(&mut b);
        let c = b.clip(Rect::new(75.0, 40.0, 90.0, 60.0));
        b.set_clip(c);
        b.own(Some((seen, Reach::EXACT)));
        b.sector(Key::of("seen mark"), Point::new(50.0, 50.0), (20.0, 30.0), (0.0, TAU), 0.0, colour);
        b.own(None);
        scene.reconcile_from(&mut b, Fades::NONE);
        for f in [0.0, 0.5, 1.0] {
            scene.set_fraction(f);
            assert_eq!(scene.extent(key), Some(visible), "{what} has no extent, at {f}");
            assert_eq!(scene.extent(seen), Some(Rect::new(75.0, 40.0, 80.0, 60.0)), "a ring that shows a sliver in its clip answers with its clipped bounds, at {f}");
        }
    }
}

#[test]
fn an_annulus_touching_only_an_excluded_clip_corner_has_no_extent() {
    let key = Key::of("slice");
    let visible = Rect::new(50.0, 50.0, 90.0, 70.0);
    let mut b = SceneBuilder::new();
    b.hit_area(key, visible);
    let c = b.clip(Rect::new(0.0, 0.0, 6.0, 8.0));
    b.set_clip(c);
    b.own(Some((key, Reach::EXACT)));
    b.sector(Key::of("ring"), Point::new(0.0, 0.0), (10.0, 20.0), (0.0, std::f32::consts::TAU), 0.0, Color::hex(0x3d8bf0));
    b.own(None);
    b.set_clip(ClipId::WIDGET);
    let mut scene = Scene::new();
    scene.reconcile_from(&mut b, Fades::NONE);
    assert_eq!(scene.extent(key), Some(visible), "every point of the clip lies in the ring's hole");
}

#[test]
fn sector_extent_terminates_for_large_finite_angles() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let colour = Color::hex(0x3d8bf0);
    b.own(Some((Key::of("far slice"), Reach::EXACT)));
    b.sector(Key::of("far slice"), Point::new(0.0, 0.0), (10.0, 20.0), (54_000_000.0, 54_000_004.0), 0.0, colour);
    b.own(Some((Key::of("many turns"), Reach::EXACT)));
    b.sector(Key::of("many turns"), Point::new(100.0, 0.0), (10.0, 20.0), (-3.0e9, 5.0e9), 0.0, colour);
    b.own(None);
    scene.reconcile_from(&mut b, Fades::NONE);
    let far = scene.pick(Point::new(15.0, 0.0)).map(|h| h.key);
    assert!(far.is_none() || far == Some(Key::of("far slice")), "a pick at a slice's angle ends: {far:?}");
    let extent = scene.extent(Key::of("far slice")).expect("four radians of a ring have an extent");
    assert!(extent.width() > 0.0 && extent.height() > 0.0 && Rect::new(-20.0, -20.0, 20.0, 20.0).inset(-0.01).contains(extent.centre()), "{extent:?}");
    assert_eq!(scene.extent(Key::of("many turns")), Some(Rect::new(80.0, -20.0, 120.0, 20.0)), "more than a turn is the whole ring");
    assert_eq!(scene.pick(Point::new(85.0, 0.0)).map(|h| h.key), Some(Key::of("many turns")));
}

#[test]
fn degenerate_and_non_finite_regions_hit_nothing() {
    let colour = Color::hex(0x3d8bf0);
    let regions: [(&str, &dyn Fn(&mut SceneBuilder)); 7] = [
        ("a not-a-number corner", &|b| b.hit_area(Key::of("h"), Rect::new(f32::NAN, 0.0, 100.0, 100.0))),
        ("an infinite second reading", &|b| b.hit_area(Key::of("h"), Tween::new(Rect::new(0.0, 0.0, 100.0, 100.0), Rect::new(f32::NEG_INFINITY, 0.0, f32::INFINITY, 100.0)))),
        ("a rect of no width", &|b| b.hit_area(Key::of("h"), Rect::new(50.0, 0.0, 50.0, 100.0))),
        ("a slice of no angle", &|b| {
            b.own(Some((Key::of("h"), Reach::EXACT)));
            b.sector(Key::of("h"), Point::new(50.0, 50.0), (0.0, 80.0), (1.0, 1.0), 0.0, colour);
            b.own(None);
        }),
        ("a slice whose hole is wider than its rim", &|b| {
            b.own(Some((Key::of("h"), Reach::EXACT)));
            b.sector(Key::of("h"), Point::new(50.0, 50.0), (80.0, 10.0), (0.0, 6.0), 0.0, colour);
            b.own(None);
        }),
        ("a slice with a not-a-number angle", &|b| {
            b.own(Some((Key::of("h"), Reach::EXACT)));
            b.sector(Key::of("h"), Point::new(50.0, 50.0), (0.0, 80.0), Tween::new((0.0, 6.0), (0.0, f32::NAN)), 0.0, colour);
            b.own(None);
        }),
        ("a rect under a slot of no width", &|b| {
            let s = b.slot(Key::of("flat"), Transform { scale: Point::new(0.0, 1.0), ..Transform::IDENTITY });
            b.set_slot(s);
            b.hit_area(Key::of("h"), Rect::new(0.0, 0.0, 100.0, 100.0));
        }),
    ];
    for (what, draw) in regions {
        let mut scene = Scene::new();
        let mut b = SceneBuilder::new();
        draw(&mut b);
        scene.reconcile_from(&mut b, Fades::NONE);
        for f in [0.0, 0.5, 1.0] {
            scene.set_fraction(f);
            for p in [Point::new(50.0, 50.0), Point::new(10.0, 60.0), Point::new(0.0, 0.0), Point::new(90.0, 20.0)] {
                assert_eq!(scene.pick(p), None, "{what} at {p:?}, fraction {f}");
            }
            assert_eq!(scene.extent(Key::of("h")), None, "{what} has no extent at {f}");
        }
        assert!(scene.faults().is_empty(), "{what}: {}", scene.faults());
    }
}

#[test]
fn a_pick_tests_each_hit_once_and_stops_at_the_topmost() {
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    for i in 0..1500u32 {
        row(&mut b, i, i as f32 * 20.0);
    }
    scene.reconcile_from(&mut b, Fades::NONE);
    work::take(&work::HIT_TESTS);
    assert_eq!(scene.pick(Point::new(5.0, 5.0)).map(|h| h.key), Some(Key::of(("row", 0u32))));
    assert_eq!(work::take(&work::HIT_TESTS), 1500, "the bottom row is found after every row above it is tested once");
    assert_eq!(scene.pick(Point::new(5.0, 1499.0 * 20.0 + 5.0)).map(|h| h.key), Some(Key::of(("row", 1499u32))));
    assert_eq!(work::take(&work::HIT_TESTS), 1, "the topmost row is found first");
    assert_eq!(scene.pick(Point::new(500.0, 5.0)), None);
    assert_eq!(work::take(&work::HIT_TESTS), 1500);
}

fn distinct_count(mut keys: Vec<Key>) -> usize {
    keys.sort_unstable();
    keys.dedup();
    keys.len()
}

#[test]
fn breakdown_mosaic_node_keys_are_distinct() {
    let mut actual = Vec::with_capacity(1501);
    actual.push(Key::of(("breakdown", "node", "Whole")));
    let mut wrapped = Vec::with_capacity(1501);
    wrapped.push(Key::of(("breakdown", "node", "Whole")));
    for i in 0..1500 {
        let a = format!("Row(\"p{i:04}\")");
        actual.push(Key::of(("breakdown", "node", a.as_str())));
        let w = format!("Row(RowKey(\"p{i:04}\"))");
        wrapped.push(Key::of(("breakdown", "node", w.as_str())));
    }
    let distinct_actual = distinct_count(actual);
    let distinct_wrapped = distinct_count(wrapped);
    assert_eq!((distinct_actual, distinct_wrapped), (1501, 1501), "expected 1501 distinct keys for both forms, got ({distinct_actual}, {distinct_wrapped})");
    assert_ne!(Key::of(b"abcdefg".as_slice()), Key::of(b"abcdefg\x0f".as_slice()));
}

#[test]
fn family_key_shapes_are_distinct_across_one_hundred_thousand_items() {
    const N: usize = 100_000;
    let formatted_breakdown: Vec<Key> = (0..N)
        .map(|i| {
            let name = format!("Row(RowKey(\"p{i:05}\"))");
            Key::of(("breakdown", "node", name.as_str()))
        })
        .collect();
    assert_eq!(distinct_count(formatted_breakdown), N, "formatted breakdown node keys");

    let formatted_names: Vec<Key> = (0..N)
        .map(|i| {
            let name = format!("country_{i:05}");
            Key::of(("table", "line", name.as_str())).child("group")
        })
        .collect();
    assert_eq!(distinct_count(formatted_names), N, "table line child keys");

    let matrix_cells: Vec<Key> = (0..N)
        .map(|i| {
            let row = format!("r{:04}", i / 100);
            let col = format!("c{:02}", i % 100);
            Key::of(("heat-matrix", row.as_str(), "cell", col.as_str())).child("node")
        })
        .collect();
    assert_eq!(distinct_count(matrix_cells), N, "heat-matrix cell keys");

    let arc_tuples: Vec<Key> = (0..N)
        .map(|i| {
            let name = format!("Row(RowKey(\"p{i:05}\"))");
            Key::of(("breakdown", "arc", i as u64, name.as_str()))
        })
        .collect();
    assert_eq!(distinct_count(arc_tuples), N, "breakdown arc (tuple, index, string) keys");

    let bar_indexed: Vec<Key> = (0..N).map(|i| Key::of(("bars", "GER", "seg", i as u32))).collect();
    assert_eq!(distinct_count(bar_indexed), N, "bars (tuple, index) keys");

    let tc_chunks: Vec<Key> = (0..N).map(|i| Key::of(("tc", "line", "GER")).child(("chunk", i as u64)).child(i as u32)).collect();
    assert_eq!(distinct_count(tc_chunks), N, "time-chart nested child (tuple, index) keys");

    let flow_marks: Vec<Key> = (0..N).map(|i| Key::of(("flow", "node", "GER")).child("marks").child(i as u32)).collect();
    assert_eq!(distinct_count(flow_marks), N, "flow child index keys");

    assert_ne!(Key::of(("ab", "c")), Key::of(("a", "bc")));
    assert_ne!(Key::of(("bars", "row", "p0000")), Key::of(("bars", "bar", "p0000")));
    assert_ne!(Key::of(("bars", "row", "p0000")).child("a"), Key::of(("bars", "row", "p0000")).child("b"));
}

#[test]
fn stable_hasher_matches_siphash_2_4_test_vectors() {
    use std::hash::Hasher;
    let k0 = 0x0706_0504_0302_0100;
    let k1 = 0x0f0e_0d0c_0b0a_0908;
    let hash = |data: &[u8]| {
        let mut h = crate::key::StableHasher::with_keys(k0, k1);
        h.write(data);
        h.finish()
    };
    let bytes: Vec<u8> = (0u8..64).collect();
    assert_eq!(hash(&bytes[..0]), 0x726f_db47_dd0e_0e31);
    assert_eq!(hash(&bytes[..1]), 0x74f8_39c5_93dc_67fd);
    assert_eq!(hash(&bytes[..7]), 0xab02_00f5_8b01_d137);
    assert_eq!(hash(&bytes[..8]), 0x93f5_f579_9a93_2462);
    assert_eq!(hash(&bytes[..15]), 0xa129_ca61_49be_45e5);
    assert_eq!(hash(&bytes[..63]), 0x958a_324c_eb06_4572);

    let mut split = crate::key::StableHasher::with_keys(k0, k1);
    for chunk in [&bytes[..3], &bytes[3..5], &bytes[5..15], &bytes[15..16], &bytes[16..40], &bytes[40..63]] {
        split.write(chunk);
    }
    assert_eq!(split.finish(), hash(&bytes[..63]), "streaming writes match single write");

    let base = Key::of(("avalanche", 0u64, 0u64)).0;
    let mut flipped_bits = 0u32;
    for bit in 0..64 {
        let other = Key::of(("avalanche", 1u64 << bit, 0u64)).0;
        flipped_bits += (base ^ other).count_ones();
    }
    let avg = f64::from(flipped_bits) / 64.0;
    assert!((24.0..=40.0).contains(&avg), "expected near-32-bit avalanche per flipped input bit, got {avg}");
}

#[test]
fn forced_key_collision_reports_named_fault_in_scene() {
    let a = Key::of(("breakdown", "node", "Row(\"p0000\")"));
    let b = Key::of(("breakdown", "node", "Row(\"p0001\")"));
    assert_ne!(a, b);
    let group_key = Key::of(("breakdown", "picture"));
    let mut scene = Scene::new();
    let mut builder = SceneBuilder::new();
    crate::key::with_key_remap(b, a, || {
        if !builder.group(group_key, Stamp::fresh()) {
            builder.own(Some((Key::of(("hit", "p0000")), Reach::EXACT)));
            builder.rect(Key::of(("tile", "p0000")), Rect::new(0.0, 0.0, 20.0, 20.0), &RectStyle::fill(Color::hex(0x3d8bf0)));
            builder.own(None);
            builder.node(Node::new(Key::of(("breakdown", "node", "Row(\"p0000\")")), Role::ListItem, Rect::new(0.0, 0.0, 20.0, 20.0)));
            builder.node(Node::new(Key::of(("breakdown", "node", "Row(\"p0001\")")), Role::ListItem, Rect::new(20.0, 0.0, 40.0, 20.0)));
            assert_eq!(builder.end_group(), GroupEnd::Dropped);
        }
    });
    scene.reconcile_from(&mut builder, Fades::NONE);
    assert_eq!(&*scene.faults(), [Fault { kind: FaultKind::DuplicateNode, key: a, dropped: Some(group_key) }]);
    assert!(scene.owned_points().is_empty());

    let ma = Key::of(("tile", "p0000"));
    let mb = Key::of(("tile", "p0001"));
    assert_ne!(ma, mb);
    crate::key::with_key_remap(mb, ma, || {
        if !builder.group(group_key, Stamp::fresh()) {
            builder.rect(Key::of(("tile", "p0000")), Rect::new(0.0, 0.0, 20.0, 20.0), &RectStyle::fill(Color::hex(0x3d8bf0)));
            builder.rect(Key::of(("tile", "p0001")), Rect::new(20.0, 0.0, 40.0, 20.0), &RectStyle::fill(Color::hex(0x3d8bf0)));
            assert_eq!(builder.end_group(), GroupEnd::Dropped);
        }
    });
    scene.reconcile_from(&mut builder, Fades::NONE);
    assert_eq!(&*scene.faults(), [Fault { kind: FaultKind::DuplicateMark, key: ma, dropped: Some(group_key) }]);
}

fn ring_1500_scene() -> Scene {
    let mut b = SceneBuilder::new();
    let centre = Point::new(200.0, 200.0);
    let step = std::f32::consts::TAU / 1500.0;
    let fill = Color::hex(0x3d8bf0);
    let tint = Color::hex(0x60a5fa);
    for i in 0..1500u32 {
        let a0 = i as f32 * step;
        let a1 = (i + 1) as f32 * step;
        b.own(Some((Key::of(("slice", i)), Reach::EXACT)));
        b.sector(Key::of(("inner", i)), centre, (80.0, 140.0), (a0, a1), 0.0, fill);
        b.sector(Key::of(("outer", i)), centre, (140.0, 148.0), (a0, a1), 0.0, tint);
    }
    b.own(Some((Key::of("whole"), Reach::EXACT)));
    b.rect(Key::of(("centre", 0u32)), Rect::new(160.0, 180.0, 240.0, 204.0), &RectStyle::fill(fill));
    b.rect(Key::of(("centre", 1u32)), Rect::new(170.0, 206.0, 230.0, 222.0), &RectStyle::fill(fill));
    for r in 0..19u32 {
        let y = 10.0 + r as f32 * 20.0;
        let target = Key::of(("slice", r));
        b.own(Some((target, Reach::EXACT)));
        b.rect(Key::of(("leg-swatch", r)), Rect::new(400.0, y + 4.0, 412.0, y + 16.0), &RectStyle::fill(fill));
        b.rect(Key::of(("leg-name", r)), Rect::new(420.0, y + 2.0, 620.0, y + 18.0), &RectStyle::fill(fill));
        b.rect(Key::of(("leg-val", r)), Rect::new(640.0, y + 2.0, 760.0, y + 18.0), &RectStyle::fill(fill));
        b.rect(Key::of(("leg-share", r)), Rect::new(780.0, y + 2.0, 880.0, y + 18.0), &RectStyle::fill(fill));
        b.own(None);
        b.hit_area(target, Rect::new(396.0, y, 884.0, y + 20.0));
    }
    let mut scene = Scene::new();
    scene.reconcile_from(&mut b, Fades::NONE);
    scene
}

fn table_visible_20_scene(placed_rows: u32) -> Scene {
    let mut b = SceneBuilder::new();
    let clip = b.clip(Rect::new(0.0, 0.0, 900.0, 400.0));
    b.set_clip(clip);
    let fill = RectStyle::fill(Color::hex(0x3d8bf0));
    for r in 0..placed_rows {
        let y = r as f32 * 20.0;
        let target = Key::of(("row", r));
        b.own(Some((target, Reach::EXACT)));
        b.rect(Key::of(("flag", r)), Rect::new(10.0, y + 4.0, 26.0, y + 16.0), &fill);
        b.rect(Key::of(("name", r)), Rect::new(34.0, y + 2.0, 220.0, y + 18.0), &fill);
        b.rect(Key::of(("c0", r)), Rect::new(260.0, y + 2.0, 420.0, y + 18.0), &fill);
        b.rect(Key::of(("c1", r)), Rect::new(460.0, y + 2.0, 620.0, y + 18.0), &fill);
        b.rect(Key::of(("c2", r)), Rect::new(660.0, y + 2.0, 860.0, y + 18.0), &fill);
        b.own(None);
        b.hit_area(target, Rect::new(0.0, y, 900.0, y + 20.0));
    }
    let mut scene = Scene::new();
    scene.reconcile_from(&mut b, Fades::NONE);
    scene
}

fn ten_line_chart_scene() -> Scene {
    let mut b = SceneBuilder::new();
    let fill = Color::hex(0x3d8bf0);
    let style = RectStyle::fill(fill);
    let x0 = 60.0f32;
    let dx = 740.0 / 50.0;
    for s in 0..10u32 {
        let target = Key::of(("series", s));
        b.own(Some((target, Reach::EXACT.pad(4.0))));
        let base_y = 60.0 + s as f32 * 28.0;
        for i in 0..50u32 {
            let xa = x0 + i as f32 * dx;
            let xb = x0 + (i + 1) as f32 * dx;
            let ya = base_y + ((i as f32 * 0.35 + s as f32 * 0.7).sin()) * 14.0;
            let yb = base_y + (((i + 1) as f32 * 0.35 + s as f32 * 0.7).sin()) * 14.0;
            b.line(Key::of(("seg", s, i)), (Point::new(xa, ya), Point::new(xb, yb)), 2.0, fill);
        }
        let end_y = base_y + ((50.0 * 0.35 + s as f32 * 0.7).sin()) * 14.0;
        b.rect(Key::of(("dot", s)), Rect::new(796.0, end_y - 4.0, 804.0, end_y + 4.0), &style);
        b.rect(Key::of(("label", s)), Rect::new(812.0, end_y - 8.0, 890.0, end_y + 8.0), &style);
    }
    let mut scene = Scene::new();
    scene.reconcile_from(&mut b, Fades::NONE);
    scene
}

fn count_pick(scene: &Scene, point: Point) -> (Option<Hit>, usize, usize) {
    work::take(&work::OWNED_PICK_VISITS);
    work::take(&work::OWNED_EXTENT_VISITS);
    let hit = scene.pick(point);
    (hit, work::take(&work::OWNED_PICK_VISITS), work::take(&work::OWNED_EXTENT_VISITS))
}

#[test]
fn pointer_move_region_visits_are_bounded_by_local_density() {
    let ring = ring_1500_scene();
    let step = std::f32::consts::TAU / 1500.0;
    let on_slice = |i: u32| {
        let a = (i as f32 + 0.5) * step;
        Point::new(200.0 + 110.0 * a.cos(), 200.0 + 110.0 * a.sin())
    };
    let (h0, p0, e0) = count_pick(&ring, on_slice(0));
    let (h750, p750, e750) = count_pick(&ring, on_slice(750));
    let (h1499, p1499, e1499) = count_pick(&ring, on_slice(1499));
    let (hmiss, pmiss, emiss) = count_pick(&ring, Point::new(200.0, 150.0));
    let (h0_again, p0_again, e0_again) = count_pick(&ring, on_slice(0));
    assert_eq!(h0.map(|h| h.key), Some(Key::of(("slice", 0u32))));
    assert_eq!(h750.map(|h| h.key), Some(Key::of(("slice", 750u32))));
    assert_eq!(h1499.map(|h| h.key), Some(Key::of(("slice", 1499u32))));
    assert_eq!(hmiss, None);
    assert_eq!(h0_again.map(|h| h.key), Some(Key::of(("slice", 0u32))));

    let table20 = table_visible_20_scene(20);
    let (th, tp, te) = count_pick(&table20, Point::new(100.0, 10.0));
    let (th_miss, tp_miss, te_miss) = count_pick(&table20, Point::new(240.0, 10.0));
    assert_eq!(th.map(|h| h.key), Some(Key::of(("row", 0u32))));
    assert_eq!(th_miss.map(|h| h.key), Some(Key::of(("row", 0u32))));

    let table1500 = table_visible_20_scene(1500);
    let (t15h, t15p, t15e) = count_pick(&table1500, Point::new(100.0, 10.0));
    assert_eq!(t15h.map(|h| h.key), Some(Key::of(("row", 0u32))));

    let chart = ten_line_chart_scene();
    let probe_y = 60.0 + ((10.5f32 * 0.35).sin()) * 14.0;
    let probe_x = 60.0 + 10.5 * (740.0 / 50.0);
    let (ch, cp, ce) = count_pick(&chart, Point::new(probe_x, probe_y));
    let (ch_again, cp_again, ce_again) = count_pick(&chart, Point::new(probe_x, probe_y));
    assert_eq!(ch.map(|h| h.key), Some(Key::of(("series", 0u32))));
    assert_eq!(ch_again.map(|h| h.key), Some(Key::of(("series", 0u32))));

    assert!(
        p0 <= 60 && p0_again <= 60 && e0 == 6 && e0_again == 0 && p750 <= 60 && e750 == 2 && p1499 <= 10 && e1499 == 2 && pmiss == 0 && emiss == 0,
        "ring(s0: pick={p0} ext={e0} repeat_pick={p0_again} repeat_ext={e0_again}, s750: pick={p750} ext={e750}, s1499: pick={p1499} ext={e1499}, miss: pick={pmiss} ext={emiss})"
    );
    assert!(
        tp <= 4 && te == 5 && tp_miss == 0 && te_miss == 0 && t15p <= 4 && t15e == 5,
        "table20(hit: pick={tp} ext={te}, area: pick={tp_miss} ext={te_miss}); table1500_clipped(hit: pick={t15p} ext={t15e})"
    );
    assert!(
        cp <= 10 && cp_again <= 10 && ce == 52 && ce_again == 0,
        "chart10(hit: pick={cp} ext={ce} repeat_pick={cp_again} repeat_ext={ce_again})"
    );
}

#[test]
fn binned_pick_matches_linear_oracle_across_grid_and_tweens() {
    let mut b = SceneBuilder::new();
    let moving_slot = b.slot(Key::of("moving"), Transform::translate(20.0, 10.0));
    let deco_slot = b.slot(Key::of("deco"), Transform::IDENTITY);
    let fading_slot = b.slot(Key::of("fading"), Transform::IDENTITY);
    let flipped_slot = b.slot(Key::of("flipped"), Transform::project((0.0, 100.0), (50.0, 250.0), (0.0, 100.0), (350.0, 200.0)));
    let clip = b.clip(Rect::new(20.0, 20.0, 380.0, 360.0));
    let fill = Color::hex(0x3d8bf0);

    b.own(Some((Key::of("bg"), Reach::EXACT)));
    b.rect(Key::of("bg-rect"), Rect::new(0.0, 0.0, 420.0, 380.0), &RectStyle::fill(fill));

    b.set_clip(clip);
    b.own(Some((Key::of("rect"), Reach::EXACT.pad(3.0).at_least(18.0))));
    b.rect(
        Key::of("rect-mark"),
        Tween::new(Rect::new(30.0, 30.0, 42.0, 42.0), Rect::new(150.0, 80.0, 210.0, 110.0)),
        &RectStyle::fill(fill).radius(6.0),
    );

    b.own(Some((Key::of("hatch"), Reach::EXACT)));
    b.hatch(
        Key::of("hatch-mark"),
        Tween::new(Rect::new(60.0, 140.0, 140.0, 180.0), Rect::new(100.0, 120.0, 180.0, 160.0)),
        &Hatch { pitch: 6.0, width: 2.0, radius: 4.0, line: fill, ground: Color::TRANSPARENT },
    );

    b.own(Some((Key::of("line"), Reach::EXACT.pad(4.0).at_least(10.0))));
    b.line(
        Key::of("line-mark"),
        Tween::new((Point::new(40.0, 220.0), Point::new(160.0, 280.0)), (Point::new(120.0, 200.0), Point::new(260.0, 320.0))),
        2.0,
        fill,
    );

    b.own(Some((Key::of("trap"), Reach::EXACT.at_least(14.0))));
    b.area(
        Key::of("trap-mark"),
        Tween::new(
            Area { x0: 200.0, x1: 280.0, top0: 120.0, top1: 130.0, bottom: 180.0 },
            Area { x0: 220.0, x1: 310.0, top0: 90.0, top1: 150.0, bottom: 180.0 },
        ),
        &AreaPaint::Solid(fill),
    );

    b.own(Some((Key::of("band"), Reach::EXACT.pad(2.0))));
    b.band(
        Key::of("band-mark"),
        (180.0, 340.0),
        Tween::new(BandEdges { a0: 210.0, a1: 240.0, b0: 230.0, b1: 270.0 }, BandEdges { a0: 250.0, a1: 290.0, b0: 200.0, b1: 240.0 }),
        &BandStyle::solid(fill).curvature(0.4),
    );

    b.own(Some((Key::of("sector"), Reach::EXACT.pad(2.0))));
    b.sector(
        Key::of("sector-mark"),
        Point::new(290.0, 100.0),
        (30.0, 70.0),
        Tween::new((0.0, 0.35), (std::f32::consts::PI, std::f32::consts::PI + 0.35)),
        2.0,
        fill,
    );

    b.own(Some((Key::of("abut-left"), Reach::EXACT)));
    b.rect(Key::of("abut-left-mark"), Rect::new(163.69466_f32, 40.0, 167.66412_f32, 64.0), &RectStyle::fill(fill));
    b.own(Some((Key::of("abut-right"), Reach::EXACT)));
    b.rect(Key::of("abut-right-mark"), Rect::new(167.66412_f32, 40.0, 169.64885_f32, 64.0), &RectStyle::fill(fill));

    b.set_slot(moving_slot);
    b.own(Some((Key::of("text"), Reach::EXACT.pad(1.0))));
    b.text(Key::of("text-mark"), Tween::new(Point::new(30.0, 310.0), Point::new(90.0, 290.0)), &glyphs(5), fill);

    b.set_slot(flipped_slot);
    b.own(Some((Key::of("flipped"), Reach::EXACT)));
    b.rect(Key::of("flipped-mark"), Tween::new(Rect::new(10.0, 10.0, 40.0, 40.0), Rect::new(50.0, 40.0, 90.0, 80.0)), &RectStyle::fill(fill));

    b.set_slot(fading_slot);
    b.own(Some((Key::of("fading"), Reach::EXACT)));
    b.rect(Key::of("fading-mark"), Rect::new(260.0, 260.0, 340.0, 330.0), &RectStyle::fill(fill));

    b.set_slot(deco_slot);
    b.own(None);
    b.rect(Key::of("deco-mark"), Rect::new(0.0, 0.0, 20.0, 20.0), &RectStyle::fill(fill));
    b.set_slot(SlotId::NONE);
    b.set_clip(ClipId::WIDGET);
    b.hit_area(Key::of("free-area"), Rect::new(0.0, 0.0, 420.0, 380.0));

    let mut scene = Scene::new();
    scene.reconcile_from(&mut b, Fades { enter: 1.0, exit: 1.0 });

    let probe_all = |scene: &Scene, tag: &str| {
        for gx in 0..=42 {
            for gy in 0..=38 {
                let p = Point::new(gx as f32 * 10.0, gy as f32 * 10.0);
                assert_eq!(scene.pick(p), scene.pick_linear_oracle(p), "{tag} at {p:?}");
            }
        }
        let seam = 167.66412_f32;
        for x in [163.69466_f32, seam.next_down(), seam, seam.next_up(), 169.64885_f32] {
            for y in [40.0_f32, 52.0_f32, 64.0_f32] {
                let p = Point::new(x, y);
                assert_eq!(scene.pick(p), scene.pick_linear_oracle(p), "{tag} shared edge at {p:?}");
            }
        }
    };

    work::take(&work::OWNED_GRID_BUILDS);
    for f in [0.0f32, 0.5, 0.75, 1.0] {
        scene.set_fraction(f);
        probe_all(&scene, &format!("f={f}"));
    }
    assert_eq!(work::take(&work::OWNED_GRID_BUILDS), 1, "swept grid is built once across all fractions in [0, 1]");

    scene.set_transform(Key::of("deco"), Transform::translate(50.0, 50.0));
    probe_all(&scene, "after decorative slot move");
    assert_eq!(work::take(&work::OWNED_GRID_BUILDS), 0, "moving a decorative slot does not rebuild the owned grid");

    scene.advance(0.6);
    probe_all(&scene, "after fading slot crosses 0.5");
    assert_eq!(work::take(&work::OWNED_GRID_BUILDS), 0, "fade crossing 0.5 reuses the grid and refreshes extents");

    scene.set_transform(Key::of("moving"), Transform::translate(120.0, -40.0));
    probe_all(&scene, "after owned slot move");
    assert_eq!(work::take(&work::OWNED_GRID_BUILDS), 1, "moving an owned slot rebuilds the grid once");

    scene.set_fraction(1.25);
    probe_all(&scene, "out-of-range fraction 1.25");
}

#[test]
fn ring_1500_binned_pick_matches_oracle_across_fractions() {
    let mut b = SceneBuilder::new();
    let centre = Point::new(200.0, 200.0);
    let step = std::f32::consts::TAU / 1500.0;
    let shift = step * 3.0;
    let fill = Color::hex(0x3d8bf0);
    let tint = Color::hex(0x60a5fa);
    for i in 0..1500u32 {
        let a0 = i as f32 * step;
        let a1 = (i + 1) as f32 * step;
        let angles = Tween::new((a0, a1), (a0 + shift, a1 + shift));
        b.own(Some((Key::of(("slice", i)), Reach::EXACT)));
        b.sector(Key::of(("inner", i)), centre, (80.0, 140.0), angles, 0.0, fill);
        b.sector(Key::of(("outer", i)), centre, (140.0, 148.0), angles, 0.0, tint);
    }
    b.own(Some((Key::of("whole"), Reach::EXACT)));
    b.rect(Key::of("centre"), Rect::new(160.0, 180.0, 240.0, 220.0), &RectStyle::fill(fill));
    let mut scene = Scene::new();
    scene.reconcile_from(&mut b, Fades::NONE);

    work::take(&work::OWNED_GRID_BUILDS);
    let mut max_pick_visits = 0usize;
    for f in [0.0f32, 0.5, 0.75, 1.0] {
        scene.set_fraction(f);
        for gx in 0..=20 {
            for gy in 0..=20 {
                let p = Point::new(40.0 + gx as f32 * 16.0, 40.0 + gy as f32 * 16.0);
                work::take(&work::OWNED_PICK_VISITS);
                let got = scene.pick(p);
                max_pick_visits = max_pick_visits.max(work::take(&work::OWNED_PICK_VISITS));
                let want = scene.pick_linear_oracle(p);
                assert_eq!(got, want, "ring mismatch at f={f}, p={p:?}");
            }
        }
    }
    assert_eq!(work::take(&work::OWNED_GRID_BUILDS), 1, "one grid build across all four fractions");
    assert!(max_pick_visits <= 120, "max pick visits on 1,500-slice tweening ring: {max_pick_visits}");
}

#[test]
fn abutting_owned_boxes_never_drop_the_pointer_at_a_shared_edge() {
    let a = 163.69466_f32;
    let seam = 167.66412_f32;
    let b = 169.64885_f32;
    let fill = Color::hex(0x3d8bf0);

    for radius in [0.0_f32, 2.0_f32] {
        let mut vb = SceneBuilder::new();
        vb.own(Some((Key::of("first"), Reach::EXACT)));
        vb.rect(Key::of("first-box"), Rect::new(a, 0.0, seam, 20.0), &RectStyle::fill(fill).radius(radius));
        vb.own(Some((Key::of("second"), Reach::EXACT)));
        vb.rect(Key::of("second-box"), Rect::new(seam, 0.0, b, 20.0), &RectStyle::fill(fill).radius(radius));
        let mut scene = Scene::new();
        scene.reconcile_from(&mut vb, Fades::NONE);

        let mut xs: Vec<f32> = (0..=60).map(|i| a + (b - a) * (i as f32 / 60.0)).collect();
        xs.extend([seam.next_down().next_down(), seam.next_down(), seam, seam.next_up(), seam.next_up().next_up()]);
        for x in xs {
            let p = Point::new(x, 10.0);
            let got = scene.pick(p);
            assert_eq!(got, scene.pick_linear_oracle(p), "vertical radius={radius} oracle mismatch at {p:?}");
            let key = got.map(|h| h.key);
            assert!(
                key == Some(Key::of("first")) || key == Some(Key::of("second")),
                "vertical radius={radius} fell through at x={x:?}: got {key:?}"
            );
        }
        assert_eq!(scene.pick(Point::new(seam, 10.0)).map(|h| h.key), Some(Key::of("second")), "vertical radius={radius} later mark wins on shared edge");
        assert_eq!(scene.pick(Point::new(seam.next_down(), 10.0)).map(|h| h.key), Some(Key::of("first")), "vertical radius={radius} left neighbour picks first");
        assert_eq!(scene.pick(Point::new(seam.next_up(), 10.0)).map(|h| h.key), Some(Key::of("second")), "vertical radius={radius} right neighbour picks second");

        let mut hb = SceneBuilder::new();
        hb.own(Some((Key::of("top"), Reach::EXACT)));
        hb.rect(Key::of("top-box"), Rect::new(0.0, a, 20.0, seam), &RectStyle::fill(fill).radius(radius));
        hb.own(Some((Key::of("bottom"), Reach::EXACT)));
        hb.rect(Key::of("bottom-box"), Rect::new(0.0, seam, 20.0, b), &RectStyle::fill(fill).radius(radius));
        let mut hscene = Scene::new();
        hscene.reconcile_from(&mut hb, Fades::NONE);

        let mut ys: Vec<f32> = (0..=60).map(|i| a + (b - a) * (i as f32 / 60.0)).collect();
        ys.extend([seam.next_down().next_down(), seam.next_down(), seam, seam.next_up(), seam.next_up().next_up()]);
        for y in ys {
            let p = Point::new(10.0, y);
            let got = hscene.pick(p);
            assert_eq!(got, hscene.pick_linear_oracle(p), "horizontal radius={radius} oracle mismatch at {p:?}");
            let key = got.map(|h| h.key);
            assert!(
                key == Some(Key::of("top")) || key == Some(Key::of("bottom")),
                "horizontal radius={radius} fell through at y={y:?}: got {key:?}"
            );
        }
        assert_eq!(hscene.pick(Point::new(10.0, seam)).map(|h| h.key), Some(Key::of("bottom")), "horizontal radius={radius} later mark wins on shared edge");
        assert_eq!(hscene.pick(Point::new(10.0, seam.next_down())).map(|h| h.key), Some(Key::of("top")), "horizontal radius={radius} upper neighbour picks top");
        assert_eq!(hscene.pick(Point::new(10.0, seam.next_up())).map(|h| h.key), Some(Key::of("bottom")), "horizontal radius={radius} lower neighbour picks bottom");
    }
}

#[test]
fn abutting_owned_bands_areas_and_capsules_hold_their_shared_seams() {
    let a = 163.69466_f32;
    let seam = 167.66412_f32;
    let b = 169.64885_f32;
    let fill = Color::hex(0x3d8bf0);

    let mut bb = SceneBuilder::new();
    bb.own(Some((Key::of("band-left"), Reach::EXACT)));
    bb.band(Key::of("bl"), (a, seam), BandEdges { a0: -100.0, a1: 40.0, b0: 0.000007_f32, b1: 40.0 }, &BandStyle::solid(fill).curvature(0.3));
    let mut bl_only = Scene::new();
    bl_only.reconcile_from(&mut bb, Fades::NONE);
    assert_eq!(bl_only.pick(Point::new(seam, 0.000007_f32)).map(|h| h.key), Some(Key::of("band-left")), "band right-end top edge is exact at u=1");

    let mut bb2 = SceneBuilder::new();
    bb2.own(Some((Key::of("band-left"), Reach::EXACT)));
    bb2.band(Key::of("bl"), (a, seam), BandEdges { a0: 10.0, a1: 40.0, b0: 15.0, b1: 45.0 }, &BandStyle::solid(fill).curvature(0.3));
    bb2.own(Some((Key::of("band-right"), Reach::EXACT)));
    bb2.band(Key::of("br"), (seam, b), BandEdges { a0: 15.0, a1: 45.0, b0: 10.0, b1: 50.0 }, &BandStyle::solid(fill).curvature(0.3));
    let mut bscene = Scene::new();
    bscene.reconcile_from(&mut bb2, Fades::NONE);
    for x in [seam.next_down(), seam, seam.next_up()] {
        let p = Point::new(x, 20.0);
        let got = bscene.pick(p);
        assert_eq!(got, bscene.pick_linear_oracle(p));
        assert!(got.is_some(), "abutting bands fell through at {p:?}");
    }
    assert_eq!(bscene.pick(Point::new(seam, 20.0)).map(|h| h.key), Some(Key::of("band-right")), "later band wins on shared x edge");
    assert_eq!(bscene.pick(Point::new(seam.next_down(), 20.0)).map(|h| h.key), Some(Key::of("band-left")));
    assert_eq!(bscene.pick(Point::new(seam.next_up(), 20.0)).map(|h| h.key), Some(Key::of("band-right")));

    let mut sb = SceneBuilder::new();
    sb.own(Some((Key::of("stack-top"), Reach::EXACT)));
    sb.band(Key::of("st"), (a, b), BandEdges { a0: 10.0, a1: 30.0, b0: 20.0, b1: 50.0 }, &BandStyle::solid(fill).curvature(0.4));
    sb.own(Some((Key::of("stack-bot"), Reach::EXACT)));
    sb.band(Key::of("sb"), (a, b), BandEdges { a0: 30.0, a1: 60.0, b0: 50.0, b1: 80.0 }, &BandStyle::solid(fill).curvature(0.4));
    let mut sscene = Scene::new();
    sscene.reconcile_from(&mut sb, Fades::NONE);
    for i in 0..=20 {
        let u = i as f32 / 20.0;
        let x = a + (b - a) * u;
        let e = band_ease((x - a) / (b - a), 0.4).0;
        let y = if e == 1.0 { 50.0 } else { 30.0 + (50.0 - 30.0) * e };
        let p = Point::new(x, y);
        assert_eq!(sscene.pick(p), sscene.pick_linear_oracle(p));
        assert_eq!(sscene.pick(p).map(|h| h.key), Some(Key::of("stack-bot")), "stacked band shared curve at {p:?}");
        assert_eq!(sscene.pick(Point::new(x, y.next_down())).map(|h| h.key), Some(Key::of("stack-top")));
        assert_eq!(sscene.pick(Point::new(x, y.next_up())).map(|h| h.key), Some(Key::of("stack-bot")));
    }

    let mut ab_only = SceneBuilder::new();
    ab_only.own(Some((Key::of("area-left"), Reach::EXACT)));
    ab_only.area(Key::of("al"), Area { x0: a, x1: seam, top0: -100.0, top1: 0.000007_f32, bottom: 120.0 }, &AreaPaint::Solid(fill));
    let mut a_only = Scene::new();
    a_only.reconcile_from(&mut ab_only, Fades::NONE);
    assert_eq!(a_only.pick(Point::new(seam, 0.000007_f32)).map(|h| h.key), Some(Key::of("area-left")), "trapezoid right-end top edge is exact at u=1");

    let mut ab = SceneBuilder::new();
    ab.own(Some((Key::of("area-left"), Reach::EXACT)));
    ab.area(Key::of("al"), Area { x0: a, x1: seam, top0: 10.0, top1: 15.0, bottom: 120.0 }, &AreaPaint::Solid(fill));
    ab.own(Some((Key::of("area-right"), Reach::EXACT)));
    ab.area(Key::of("ar"), Area { x0: seam, x1: b, top0: 15.0, top1: 25.0, bottom: 120.0 }, &AreaPaint::Solid(fill));
    let mut ascene = Scene::new();
    ascene.reconcile_from(&mut ab, Fades::NONE);
    for x in [seam.next_down(), seam, seam.next_up()] {
        let p = Point::new(x, 40.0);
        assert_eq!(ascene.pick(p), ascene.pick_linear_oracle(p));
    }
    assert_eq!(ascene.pick(Point::new(seam, 40.0)).map(|h| h.key), Some(Key::of("area-right")), "later area wins on shared x edge");
    assert_eq!(ascene.pick(Point::new(seam.next_down(), 40.0)).map(|h| h.key), Some(Key::of("area-left")));
    assert_eq!(ascene.pick(Point::new(seam.next_up(), 40.0)).map(|h| h.key), Some(Key::of("area-right")));

    let mut cb = SceneBuilder::new();
    cb.own(Some((Key::of("cap-a"), Reach::EXACT)));
    cb.line(Key::of("ca"), (Point::new(a, 10.0), Point::new(seam, 20.0)), 4.0, fill);
    cb.own(Some((Key::of("cap-b"), Reach::EXACT)));
    cb.line(Key::of("cb"), (Point::new(seam, 20.0), Point::new(b, 15.0)), 4.0, fill);
    let mut cscene = Scene::new();
    cscene.reconcile_from(&mut cb, Fades::NONE);
    let joint = Point::new(seam, 20.0);
    assert_eq!(cscene.pick(joint), cscene.pick_linear_oracle(joint));
    assert_eq!(cscene.pick(joint).map(|h| h.key), Some(Key::of("cap-b")), "later capsule wins at shared vertex");
    assert_eq!(cscene.pick(Point::new(seam.next_down(), 20.0)).map(|h| h.key), Some(Key::of("cap-b")));
}

#[test]
fn reach_span_extends_only_its_axis_and_later_mark_wins_on_overlap() {
    let fill = Color::hex(0x3d8bf0);
    let mut b = SceneBuilder::new();
    let row = b.slot(Key::of("row"), Transform::translate(0.0, 100.0));
    b.set_slot(row);
    b.own(Some((Key::of("first"), Reach::EXACT.span_y(0.0, 30.0))));
    b.rect(Key::of("r1"), Rect::new(20.0, 10.0, 60.0, 20.0), &RectStyle::fill(fill).radius(3.0));
    b.own(Some((Key::of("second"), Reach::EXACT.span_y(0.0, 30.0))));
    b.rect(Key::of("r2"), Rect::new(50.0, 10.0, 90.0, 20.0), &RectStyle::fill(fill).radius(3.0));
    b.own(Some((Key::of("horiz"), Reach::EXACT.span_x(120.0, 180.0))));
    b.rect(Key::of("r3"), Rect::new(140.0, 10.0, 160.0, 20.0), &RectStyle::fill(fill));
    b.own(Some((Key::of("bad-span"), Reach::EXACT.span_y(f32::NAN, 30.0))));
    b.rect(Key::of("r4"), Rect::new(200.0, 10.0, 220.0, 20.0), &RectStyle::fill(fill));
    b.own(None);
    let mut scene = Scene::new();
    scene.reconcile_from(&mut b, Fades::NONE);

    let probes = [
        (Point::new(30.0, 102.0), Some(Key::of("first"))),
        (Point::new(30.0, 128.0), Some(Key::of("first"))),
        (Point::new(19.5, 115.0), None),
        (Point::new(30.0, 99.5), None),
        (Point::new(30.0, 130.5), None),
        (Point::new(55.0, 102.0), Some(Key::of("second"))),
        (Point::new(55.0, 128.0), Some(Key::of("second"))),
        (Point::new(125.0, 115.0), Some(Key::of("horiz"))),
        (Point::new(175.0, 115.0), Some(Key::of("horiz"))),
        (Point::new(150.0, 105.0), None),
        (Point::new(210.0, 105.0), None),
        (Point::new(210.0, 115.0), Some(Key::of("bad-span"))),
    ];
    for (p, want) in probes {
        assert_eq!(scene.pick(p), scene.pick_linear_oracle(p), "binned pick matches oracle at {p:?}");
        assert_eq!(scene.hit(p), want, "at {p:?}");
    }
    assert_eq!(scene.extent(Key::of("first")), Some(Rect::new(20.0, 100.0, 60.0, 130.0)));
    assert_eq!(scene.extent(Key::of("horiz")), Some(Rect::new(120.0, 110.0, 180.0, 120.0)));
    scene.set_transform(Key::of("row"), Transform::translate(0.0, 200.0));
    assert_eq!(scene.hit(Point::new(30.0, 202.0)), Some(Key::of("first")), "span follows the slot transform");
    assert_eq!(scene.hit(Point::new(30.0, 102.0)), None);
    assert_eq!(scene.extent(Key::of("first")), Some(Rect::new(20.0, 200.0, 60.0, 230.0)));
}

#[test]
fn a_repaint_names_only_marks_whose_ink_changed_and_reads_their_bounds_through_slots_and_clips() {
    let (fill, line, other, probe) = (Color::hex(0x3d8bf0), Color::hex(0xe0e4ea), Color::hex(0x101214), Color::hex(0x01fea7));
    let build = |selected: Color| {
        let mut b = SceneBuilder::new();
        let s = b.slot(Key::of("moved"), Transform::translate(30.0, 40.0));
        b.set_slot(s);
        b.rect(Key::of("framed"), Rect::new(0.0, 0.0, 20.0, 10.0), &RectStyle::fill(selected).radius(4.0).stroke(1.0, line));
        b.set_slot(SlotId::NONE);
        let clip = b.clip(Rect::new(0.0, 0.0, 15.0, 100.0));
        b.set_clip(clip);
        b.rect(Key::of("cut"), Rect::new(10.0, 0.0, 30.0, 10.0), &RectStyle::fill(other).stroke(1.0, selected));
        b.set_clip(ClipId::WIDGET);
        b.rect(Key::of("twin"), Rect::new(0.0, 60.0, 10.0, 70.0), &RectStyle::fill(fill));
        let mut scene = Scene::new();
        scene.reconcile(b.finish(), Fades::NONE);
        scene
    };
    let (live, probed) = (build(fill), build(probe));
    let used = repainted(&live.painted(), &probed.painted());
    let mut wanted = vec![Key::of("framed"), Key::of("cut")];
    wanted.sort_unstable_by_key(|key| key.0);
    assert_eq!(used, wanted, "a mark painting the probed colour as fill or stroke is a use; one that only shares its value is not");
    assert_eq!(live.painted_bounds(Key::of("framed")), Some((Rect::new(30.0, 40.0, 50.0, 50.0), 4.0)), "bounds follow the slot's move and carry the corner radius");
    assert_eq!(live.painted_bounds(Key::of("cut")).map(|(rect, _)| rect), Some(Rect::new(10.0, 0.0, 15.0, 10.0)), "bounds stop at the clip");
    assert_eq!(live.painted_bounds(Key::of("absent")), None);
}

#[test]
fn semantics_epoch_and_full_patch_track_structure_not_fraction() {
    let mut b = SceneBuilder::new();
    let row = b.slot(Key::of("row"), Transform::IDENTITY);
    b.set_slot(row);
    b.rect(Key::of("r"), Rect::new(0.0, 0.0, 20.0, 10.0), &RectStyle::fill(Color::hex(0x3d8bf0)));
    b.art(Key::of("flag"), Rect::new(0.0, 0.0, 16.0, 10.0), ArtId(7), 1.0, Color::hex(0xffffff));
    let mut scene = Scene::new();
    scene.reconcile_from(&mut b, Fades::NONE);
    let epoch = scene.semantics_epoch();
    let pick_before = scene.pick_epoch();
    scene.set_fraction(0.5);
    assert_eq!(scene.semantics_epoch(), epoch, "advancing animation fraction does not invalidate accessibility semantics");
    assert!(scene.pick_epoch() >= pick_before);

    scene.set_transform(Key::of("row"), Transform::translate(0.0, 24.0));
    assert_ne!(scene.semantics_epoch(), epoch, "moving a slot invalidates accessibility geometry");

    let mut presented = Presented::default();
    presented.apply(&scene.patch());
    assert!(scene.patch().is_empty(), "incremental patch is empty after drain");

    let mut reattached = Presented::default();
    reattached.apply(&scene.full_patch());
    assert_eq!(reattached.draw_list(), presented.draw_list(), "full_patch reproduces the entire live scene for a new renderer");

    let mut b2 = SceneBuilder::new();
    b2.rect(Key::of("r"), Rect::new(0.0, 0.0, 20.0, 10.0), &RectStyle::fill(Color::hex(0x3d8bf0)));
    scene.reconcile_from(&mut b2, Fades::NONE);
    let _ = scene.patch();
    let full = scene.full_patch();
    assert!(full.records.iter().all(|rec| rec.kind != crate::record::kind::ART), "freed art records are cleared before full_patch upload");

    let mut restored = Presented::default();
    restored.apply(&full);
    let mut b3 = SceneBuilder::new();
    let row = b3.slot(Key::of("row"), Transform::translate(0.0, 24.0));
    b3.set_slot(row);
    b3.rect(Key::of("r"), Rect::new(0.0, 0.0, 20.0, 10.0), &RectStyle::fill(Color::hex(0x3d8bf0)));
    b3.art(Key::of("flag"), Rect::new(0.0, 0.0, 16.0, 10.0), ArtId(7), 1.0, Color::hex(0xffffff));
    scene.reconcile_from(&mut b3, Fades::NONE);
    restored.apply(&scene.patch());
    assert_eq!(restored.draw_list(), presented.draw_list(), "a returning mark reusing a cleared free slot uploads and renders on the restored renderer");
}

#[test]
fn unchanged_frame_and_riding_slot_scroll_rebuild_zero_records() {
    let header_stamp = Stamp::fresh();
    let rows_stamp = Stamp::fresh();
    let series_stamps: Vec<Stamp> = (0..16).map(|_| Stamp::fresh()).collect();
    let draw = |b: &mut SceneBuilder, pan_x: f32| {
        if !b.group(Key::of("header"), header_stamp) {
            b.rect(Key::of("hdr-bg"), Rect::new(0.0, 0.0, 600.0, 32.0), &RectStyle::fill(Color::hex(0x1f242c)));
            b.end_group();
        }
        if !b.group(Key::of("rows"), rows_stamp) {
            for row in 0..64u32 {
                let y = 40.0 + row as f32 * 18.0;
                b.rect(Key::of(("row-bar", row)), Rect::new(12.0, y, 220.0 + (row % 16) as f32 * 8.0, y + 12.0), &RectStyle::fill(Color::hex(0x3d8bf0)));
            }
            b.end_group();
        }
        let window_key = Key::of("chart-window");
        let _window = b.slot(window_key, Transform::translate(pan_x, 0.0));
        for (s, &stamp) in series_stamps.iter().enumerate() {
            let slot = b.ride(Key::of(("series", s as u32)), window_key, Transform::IDENTITY);
            b.set_slot(slot);
            if !b.group(Key::of(("chart-series", s as u32)), stamp) {
                let y = 60.0 + s as f32 * 8.0;
                b.rect(Key::of(("line", s as u32)), Rect::new(0.0, y, 400.0, y + 2.0), &RectStyle::fill(Color::hex(0xe0794a)));
                b.end_group();
            }
        }
        b.set_slot(SlotId::NONE);
    };

    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    draw(&mut b, 0.0);
    scene.reconcile_from(&mut b, Fades::NONE);
    let initial = scene.last_reconcile();
    assert_eq!(initial.records_built, 81, "initial build creates 1 header + 64 rows + 16 chart marks: {initial:?}");
    assert_eq!(initial.groups, 18, "initial build tracks header + rows + 16 series groups: {initial:?}");
    let _ = scene.patch();

    draw(&mut b, 0.0);
    scene.reconcile_from(&mut b, Fades::NONE);
    let quiet = scene.last_reconcile();
    let quiet_patch = scene.patch();
    assert_eq!(quiet.records_built, 0, "unchanged frame rebuilds zero records: {quiet:?}");
    assert_eq!(quiet.marks_built, 0, "unchanged frame builds zero marks: {quiet:?}");
    assert_eq!(quiet.groups_kept, 18, "every group is kept on an unchanged frame: {quiet:?}");
    assert!(!quiet.restructured, "unchanged frame does not restructure: {quiet:?}");
    assert!(quiet_patch.is_empty(), "unchanged frame emits an empty GPU patch: {quiet_patch:?}");

    draw(&mut b, -14.5);
    scene.reconcile_from(&mut b, Fades::NONE);
    let panned = scene.last_reconcile();
    let pan_patch = scene.patch();
    assert_eq!(panned.records_built, 0, "riding-slot scroll rebuilds zero records: {panned:?}");
    assert_eq!(panned.marks_built, 0, "riding-slot scroll builds zero marks: {panned:?}");
    assert!(pan_patch.records.is_empty(), "riding-slot scroll uploads zero record bytes");
    assert!(pan_patch.order.is_empty(), "riding-slot scroll uploads zero order entries");
    assert_eq!(pan_patch.slots.len(), 1, "riding-slot scroll updates only the shared parent slot");
}
