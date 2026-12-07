use scene_marks::{Color, Key, Painted};
use scene_style::{ColourRole, Tokens};

use crate::chrome_host::Paint;

pub fn probing(tokens: &Tokens, paints: &[Paint]) -> Tokens {
    let roles: Vec<ColourRole> = paints.iter().filter_map(|paint| match paint {
        Paint::Role(role) => Some(*role),
        Paint::Series(_) => None,
    }).collect();
    let series: Vec<usize> = paints.iter().filter_map(|paint| match paint {
        Paint::Series(slot) => Some(*slot),
        Paint::Role(_) => None,
    }).collect();
    tokens.probing(&roles, &series)
}

pub fn used(live: &[Painted], probe: &[Painted]) -> Vec<Key> {
    scene_marks::repainted(live, probe)
}

pub fn merged(uses: impl IntoIterator<Item = crate::chrome_host::Use>) -> Vec<crate::chrome_host::Use> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for one in uses {
        let r = one.rect;
        if seen.insert([r.min.x, r.min.y, r.max.x, r.max.y].map(|v| v.round() as i64)) {
            out.push(one);
        }
    }
    out
}

pub fn candidates(tokens: &Tokens, inks: [u32; 2]) -> Vec<ColourRole> {
    let mut out = Vec::new();
    for ink in inks.into_iter().filter(|ink| Color(*ink).a() > 0) {
        for role in ColourRole::ALL {
            if Color::from(tokens.colour(role)).0 == ink && !out.contains(&role) {
                out.push(role);
            }
        }
    }
    out
}

pub fn resolve(candidates: &[ColourRole], mut repaints: impl FnMut(ColourRole) -> bool) -> Option<ColourRole> {
    match candidates {
        [] => None,
        [one] => Some(*one),
        many => many.iter().copied().find(|role| repaints(*role)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scene_marks::{Fades, Rect, RectStyle, Scene, SceneBuilder};
    use scene_style::{Mode, Scale, Theme};

    fn tokens() -> Tokens {
        Tokens::resolve(&Theme::built_in(Mode::Dark), Scale::new(1.0).expect("a unit scale"))
    }

    fn scene(tokens: &Tokens, marks: &[(&str, ColourRole)]) -> Scene {
        let mut b = SceneBuilder::new();
        for (at, (name, role)) in marks.iter().enumerate() {
            let top = at as f32 * 20.0;
            b.rect(Key::of(*name), Rect::new(0.0, top, 40.0, top + 10.0), &RectStyle::fill(tokens.colour(*role).into()));
        }
        let mut scene = Scene::new();
        scene.reconcile(b.finish(), Fades::NONE);
        scene
    }

    #[test]
    fn a_probe_keeps_marks_painted_with_the_role_and_not_marks_that_only_share_its_value() {
        let live = tokens();
        let twin = ColourRole::ALL.into_iter().find(|role| *role != ColourRole::Accent && live.colour(*role) == live.colour(ColourRole::Accent)).expect("a role resolving to the accent's value");
        let marks = [("accent", ColourRole::Accent), ("soft", ColourRole::AccentSoft), ("twin", twin)];
        let probed = probing(&live, &[Paint::Role(ColourRole::Accent)]);
        let keys = used(&scene(&live, &marks).painted(), &scene(&probed, &marks).painted());
        assert_eq!(keys, vec![Key::of("accent")], "only the mark drawn in Accent is a use; Accent Soft and {twin:?} are not");
        let both = probing(&live, &[Paint::Role(ColourRole::Accent), Paint::Role(twin)]);
        let mut keys = used(&scene(&live, &marks).painted(), &scene(&both, &marks).painted());
        keys.sort_unstable_by_key(|key| key.0);
        let mut wanted = vec![Key::of("accent"), Key::of("twin")];
        wanted.sort_unstable_by_key(|key| key.0);
        assert_eq!(keys, wanted, "probing two roles that share a value keeps the marks of both");
    }

    #[test]
    fn a_sentinel_already_in_the_theme_is_swapped_for_the_alternate() {
        let mut live = tokens();
        *live.colour.get_mut(ColourRole::Accent) = scene_style::Colour::opaque(scene_style::PROBE);
        let probed = probing(&live, &[Paint::Role(ColourRole::Accent)]);
        assert_eq!(probed.colour(ColourRole::Accent).srgb, scene_style::PROBE_ALTERNATE);
        assert_eq!(probed.colour(ColourRole::SurfaceCanvas), live.colour(ColourRole::SurfaceCanvas), "only the probed roles change; nothing is derived again");
    }

    #[test]
    fn inspect_takes_the_one_candidate_or_the_first_whose_swap_repaints_the_mark() {
        let live = tokens();
        let accent: Color = live.colour(ColourRole::Accent).into();
        let found = candidates(&live, [accent.0, 0]);
        assert!(found.len() >= 2 && found.contains(&ColourRole::Accent), "the accent's value matches more than one role: {found:?}");
        let mark = [("chip", ColourRole::FocusRing)];
        let painted = scene(&live, &mark).painted();
        let repaints = |role: ColourRole| !used(&painted, &scene(&probing(&live, &[Paint::Role(role)]), &mark).painted()).is_empty();
        assert_eq!(resolve(&found, repaints), Some(ColourRole::FocusRing), "the role whose swap changes the mark wins over the first match");
        assert_eq!(resolve(&[ColourRole::Positive], |_| false), Some(ColourRole::Positive), "a single candidate wins at once");
        assert_eq!(resolve(&[], |_| true), None);
    }
}
