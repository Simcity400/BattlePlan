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
                    pad: [0.0; 3],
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
    b.hit(Key::of(("row", key)), Rect::new(0.0, 0.0, 100.0, 20.0));
    b.node(Node::new(Key::of(("row", key)), Role::Row, Rect::new(0.0, 0.0, 100.0, 20.0)).name(format!("row {key}")).value("1,204", "1204 divisions").hour(7));
    b.set_slot(SlotId::NONE);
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
    assert_eq!(p.order_len, Some(2));
    assert_eq!(shown.draw_list().len(), 2);
    assert!(scene.is_settled());
}

#[test]
fn an_entering_row_fades_in_and_a_returning_row_revives() {
    let mut scene = Scene::new();
    let mut shown = Presented::default();
    let mut a = SceneBuilder::new();
    row(&mut a, 0, 0.0);
    scene.reconcile(a.finish(), Fades::NONE);
    let _ = scene.patch();
    let mut b = SceneBuilder::new();
    row(&mut b, 0, 0.0);
    row(&mut b, 1, 20.0);
    scene.reconcile(b.finish(), Fades { enter: 0.25, exit: 0.25 });
    shown.apply(&scene.patch());
    assert_eq!(shown.draw_list()[1].1.opacity, 0.0);
    scene.advance(0.125);
    shown.apply(&scene.patch());
    assert!((shown.draw_list()[1].1.opacity - 0.5).abs() < 1e-6);
    let mut c = SceneBuilder::new();
    row(&mut c, 0, 0.0);
    scene.reconcile(c.finish(), Fades { enter: 0.25, exit: 0.25 });
    scene.advance(0.0625);
    let mut d = SceneBuilder::new();
    row(&mut d, 0, 0.0);
    row(&mut d, 1, 20.0);
    scene.reconcile(d.finish(), Fades { enter: 0.25, exit: 0.25 });
    scene.advance(0.0625);
    shown.apply(&scene.patch());
    assert_eq!(shown.draw_list().len(), 2);
    assert!((shown.draw_list()[1].1.opacity - 0.5).abs() < 1e-6);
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
    assert!(p.bytes() < 128, "{}", p.bytes());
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


fn grouped(b: &mut SceneBuilder, keep: &[bool], groups: &[(u8, Vec<i16>)], slot: SlotId) {
    b.set_slot(slot);
    for ((g, ys), &k) in groups.iter().zip(keep) {
        let key = Key::of(("group", *g));
        if k && b.keep(key) {
            continue;
        }
        b.group(key);
        for (i, y) in ys.iter().enumerate() {
            let x = i as f32;
            b.line(Key::default(), (Point::new(x, f32::from(*y)), Point::new(x + 1.0, f32::from(*y))), 1.5, Color::rgba(*g, 9, 9, 255));
        }
        b.end_group();
    }
}

proptest! {
    #[test]
    fn a_kept_group_presents_exactly_what_re_emitting_it_would(
        groups in proptest::collection::vec((0u8..12, proptest::collection::vec(any::<i16>(), 0..6)), 1..8),
        keep in proptest::collection::vec(any::<bool>(), 8),
        shift in any::<i16>(),
        drop_first in any::<bool>(),
    ) {
        let mut seen = std::collections::HashSet::new();
        let groups: Vec<_> = groups.into_iter().filter(|(g, _)| seen.insert(*g)).collect();
        let later: Vec<_> = if drop_first { groups[1..].to_vec() } else { groups.clone() };
        let frame = |scene: &Scene, keep: &[bool], gs: &[(u8, Vec<i16>)], held: bool| {
            let mut b = SceneBuilder::new();
            if held {
                b.holding(scene.held());
            }
            let slot = b.slot(Key::of("projection"), Transform::translate(f32::from(shift), 0.0));
            grouped(&mut b, keep, gs, slot);
            b.finish()
        };
        let mut a = Scene::new();
        let mut z = Scene::new();
        let (mut pa, mut pz) = (Presented::default(), Presented::default());
        a.reconcile(frame(&a, &keep, &groups, true), Fades::NONE);
        z.reconcile(frame(&z, &[false; 8], &groups, false), Fades::NONE);
        pa.apply(&a.patch());
        pz.apply(&z.patch());
        let kept = frame(&a, &keep, &later, true);
        a.reconcile(kept, Fades::NONE);
        z.reconcile(frame(&z, &[false; 8], &later, false), Fades::NONE);
        pa.apply(&a.patch());
        pz.apply(&z.patch());
        prop_assert_eq!(pa.draw_list(), pz.draw_list());
        prop_assert_eq!(a.held().len(), later.len());
    }
}
