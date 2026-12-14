use scene_style::TypeRole;

use crate::ctx::Ctx;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Primary,
    Secondary,
    Tertiary,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub min: f32,
    pub desired: f32,
    pub max: f32,
    pub priority: Priority,
    pub grow: bool,
}

pub const NEAR_SAMPLES: usize = 8;

pub fn longest_indices(lengths: &mut [(usize, usize)], sample: usize) -> &[(usize, usize)] {
    let cap = sample.saturating_mul(NEAR_SAMPLES).min(lengths.len());
    if sample == 0 || cap == 0 {
        return &[];
    }
    let order = |a: &(usize, usize), b: &(usize, usize)| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0));
    if cap < lengths.len() {
        lengths.select_nth_unstable_by(cap - 1, order);
    }
    let head = &mut lengths[..cap];
    head.sort_unstable_by(order);
    let longest = head[0].1;
    let near = longest - longest / 4;
    let keep = head.iter().enumerate().take_while(|&(at, &(_, len))| at < sample || len >= near).count();
    &lengths[..keep]
}

pub fn sample_widest<'a, I>(items: I, sample: usize, role: TypeRole, cx: &Ctx<'_>) -> f32
where
    I: IntoIterator<Item = &'a str>,
{
    let list: Vec<&'a str> = items.into_iter().collect();
    let style = cx.ty(role);
    sample_widest_with(&list, sample, |s| s.len(), |s| cx.text.width(s, &style))
}

pub fn sample_widest_with<T>(
    items: &[T],
    sample: usize,
    mut key_len: impl FnMut(&T) -> usize,
    mut measure: impl FnMut(&T) -> f32,
) -> f32 {
    let mut lengths: Vec<(usize, usize)> = items.iter().enumerate().map(|(i, item)| (i, key_len(item))).collect();
    let mut widest = 0.0f32;
    for &(i, _) in longest_indices(&mut lengths, sample) {
        widest = widest.max(measure(&items[i]));
    }
    widest
}

pub fn label_beside(room: f32, wanted: f32, keep: f32) -> f32 {
    wanted.max(0.0).ceil().min((room - keep).max(0.0)).floor()
}

pub fn allocate(available: f32, slots: &[Slot]) -> Vec<f32> {
    if slots.is_empty() {
        return Vec::new();
    }
    let avail = available.max(0.0);
    let mut maxs = Vec::with_capacity(slots.len());
    let mut targets = Vec::with_capacity(slots.len());
    let mut out = Vec::with_capacity(slots.len());
    for s in slots {
        let max = s.max.max(0.0);
        let min = s.min.max(0.0).min(max);
        let target = s.desired.max(0.0).min(max);
        maxs.push(max);
        targets.push(target);
        out.push(min.min(target));
    }

    let sum: f32 = out.iter().sum();
    if sum > avail {
        let mut excess = sum - avail;
        for tier in [Priority::Tertiary, Priority::Secondary, Priority::Primary] {
            if excess <= 0.0 {
                break;
            }
            let tier_sum: f32 = slots
                .iter()
                .enumerate()
                .filter(|(_, s)| s.priority == tier)
                .map(|(i, _)| out[i])
                .sum();
            if tier_sum <= 0.0 {
                continue;
            }
            let take = excess.min(tier_sum);
            let keep_ratio = (1.0 - take / tier_sum).max(0.0);
            for (i, s) in slots.iter().enumerate() {
                if s.priority == tier {
                    out[i] *= keep_ratio;
                }
            }
            excess -= take;
        }
        return out;
    }

    let mut spare = avail - sum;
    for tier in [Priority::Primary, Priority::Secondary, Priority::Tertiary] {
        if spare <= 0.0 {
            break;
        }
        let tier_need: f32 = slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.priority == tier)
            .map(|(i, _)| (targets[i] - out[i]).max(0.0))
            .sum();
        if tier_need <= 0.0 {
            continue;
        }
        let give = spare.min(tier_need);
        let ratio = give / tier_need;
        for (i, s) in slots.iter().enumerate() {
            if s.priority == tier {
                let need = (targets[i] - out[i]).max(0.0);
                out[i] += need * ratio;
            }
        }
        spare -= give;
    }

    for tier in [Priority::Primary, Priority::Secondary, Priority::Tertiary] {
        if spare <= 0.0 {
            break;
        }
        let cap_sum: f32 = slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.priority == tier && s.grow)
            .map(|(i, _)| (maxs[i] - out[i]).max(0.0))
            .sum();
        if cap_sum <= 0.0 {
            continue;
        }
        let give = spare.min(cap_sum);
        let ratio = give / cap_sum;
        for (i, s) in slots.iter().enumerate() {
            if s.priority == tier && s.grow {
                let cap = (maxs[i] - out[i]).max(0.0);
                out[i] += cap * ratio;
            }
        }
        spare -= give;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::MonoMeasure;
    use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};

    fn glyph_text(shaped: &scene_marks::ShapedText) -> String {
        shaped.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()
    }

    #[test]
    fn a_name_beside_a_flag_shows_at_least_its_shortest_prefix_unique_in_its_set_or_every_flag_stands_alone() {
        use crate::ctx::{FlagSet, unique_ends};
        let (tokens, styles, text) = (Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), FamilyStyles::at(Scale::ONE), MonoMeasure { em: 0.55 });
        let cx = Ctx::new(&tokens, &styles, &text, 0);
        let name = "Nationalist Spain";
        let width = |s: &str| cx.text.width(s, &cx.ty(TypeRole::Body));
        let whole = width(name);
        let cut = width("Nationalist\u{2026}");
        let ends = unique_ends(["United Kingdom", "United States", "Soviet Union", "Nationalist Spain", "Soviet Union"]);
        assert_eq!(ends, ["United Kingdom".len(), "United States".len(), "Soviet".len(), "Nationalist".len(), "Soviet".len()], "each name's least is its shortest whole-word prefix no other name of the set shares; a name twice in a set is one name");
        assert_eq!(unique_ends(["Spain", "Spain Republic"]), ["Spain".len(), "Spain Republic".len()], "a name another one begins with keeps itself whole, and so does the longer one");
        let set = cx.flag_set([("Vessin", whole), (name, whole)], TypeRole::Body);
        assert_eq!(set, FlagSet::Named, "a set whose every name fits shows them all");
        assert_eq!(cx.fit_beside(name, TypeRole::Body, whole, true, set).map(|t| glyph_text(&t)).as_deref(), Some(name), "a name that fits is drawn whole beside its flag");
        let set = cx.flag_set([("Vessin", cut), (name, cut)], TypeRole::Body);
        assert_eq!(set, FlagSet::Named, "a name too long to show whole still shows while its unique prefix fits");
        assert_eq!(cx.fit_beside(name, TypeRole::Body, cut, true, set).map(|t| glyph_text(&t)).as_deref(), Some("Nationalist\u{2026}"), "cut after that whole word, with the ellipsis");
        assert_eq!(cx.flag_set([("Nationalist China", cut), (name, cut)], TypeRole::Body), FlagSet::Bare, "a prefix two names of the set share tells neither apart, so every flag stands alone");
        assert_eq!(cx.flag_set([("Nationalist China", whole), (name, whole)], TypeRole::Body), FlagSet::Named, "until each can show the word that tells it apart");
        let set = cx.flag_set([("Vessin", cut - 1.0), (name, cut - 1.0)], TypeRole::Body);
        assert_eq!(set, FlagSet::Bare, "one prefix a point too long shows every flag alone, so no row looks missing");
        assert!(cx.fit_name("Vessin", TypeRole::Body, cut - 1.0, true, set).glyphs.is_empty(), "and the short name goes with it");
        assert_eq!(cx.fit_beside(name, TypeRole::Body, width("Nationalist\u{2026}"), false, set).map(|t| glyph_text(&t)).as_deref(), Some("Nationalist\u{2026}"), "a name with no flag beside it shortens after a whole word whatever the set");
        let unnamed = cx.naming(false);
        assert_eq!(unnamed.flag_set([("Vessin", whole), (name, whole)], TypeRole::Body), FlagSet::Bare, "with country names off every flag stands alone, however much room there is");
        assert_eq!(unnamed.fit_beside(name, TypeRole::Body, whole, true, FlagSet::Named), None);
        assert_eq!(unnamed.fit_beside(name, TypeRole::Body, whole, false, FlagSet::Bare).map(|t| glyph_text(&t)).as_deref(), Some(name), "a name with no flag is the row's only name, so it stays");
        assert!(cx.wrap_beside("Vessin Marrowfen", TypeRole::Body, width("Marrowfen"), 2, true, FlagSet::Bare).is_empty(), "a set of flags alone wraps no name");
        assert_eq!(cx.wrap_beside("Vessin Marrowfen", TypeRole::Body, width("Marrowfen"), 2, true, FlagSet::Named).len(), 2, "a named set wraps a name onto the lines its row has");
        let short = |name: &str, room: &str| cx.fit_words(name, TypeRole::Body, cx.text.width(room, &cx.ty(TypeRole::Body))).map(|t| glyph_text(&t));
        let header = cx.fit_whole("Counter-Intelligence", TypeRole::Body, width("Counter\u{2026}"));
        assert!(header.truncated, "a header shortened at a word boundary needs its full label on hover");
        let hidden = cx.fit_whole("Counter-Intelligence", TypeRole::Body, width("Count"));
        assert!(hidden.truncated && hidden.glyphs.is_empty(), "a label too narrow for its first word still needs its full name on hover");
        assert_eq!(short("Vessin-Marrowfen Harbour", "Vessin-Marrow"), Some("Vessin\u{2026}".to_owned()), "a hyphen ends a word, so a joined name shortens after its first part");
        assert_eq!(short("6 Brigada de Vessin", "6 Brigada de"), Some("6 Brigada\u{2026}".to_owned()), "a name keeps a word that begins with a letter, never its number alone");
        assert_eq!(short("6 Brigada de Vessin", "6 Briga"), Some("6\u{2026}".to_owned()), "a name too narrow for its first lettered word keeps its first word rather than nothing");
        assert_eq!(short("60ya 'Vessinskaya' Lancers", "60ya 'Vessinskaya' L"), Some("60ya 'Vessinskaya'\u{2026}".to_owned()), "a quoted word is a lettered word");
        assert_eq!(short("1st Vessin Lancers", "1st Vessin La"), Some("1st Vessin\u{2026}".to_owned()));
        assert_eq!(short("Vessin 1.0% \u{b7} Marrowfen 98%", "Vessin 1.0% \u{b7} Marr"), Some("Vessin 1.0%\u{2026}".to_owned()), "a figure keeps its unit when the words after it are cut");
        assert_eq!(short("Rifles & Field Guns", "Rifles & Fie"), Some("Rifles\u{2026}".to_owned()), "a cut never ends on a joining sign");
        assert_eq!(short("Disband ... the Guard", "Disband ... the"), Some("Disband\u{2026}".to_owned()), "nor on an ellipsis of its own");
    }

    #[test]
    fn a_part_not_recorded_is_one_quiet_pill_that_wraps_fits_and_shortens_whole() {
        use scene_style::{ColourRole, SpaceRole};
        let (tokens, styles, text) = (Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), FamilyStyles::at(Scale::ONE), MonoMeasure { em: 0.55 });
        let cx = Ctx::new(&tokens, &styles, &text, 0);
        let style = cx.ty(TypeRole::Body);
        let plain = |s: &str| scene_marks::TextMeasure::width(&text, s, &style);
        let pad = cx.space(SpaceRole::Xs);
        let pilled = |t: &scene_marks::ShapedText| t.pills.iter().map(|p| t.glyphs[p.first as usize..p.end as usize].iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()).collect::<Vec<_>>();

        let elect = cx.text.shape("Elect \u{2039}text\u{203a}", &style, None);
        assert_eq!(glyph_text(&elect), "Elect Text", "the part is drawn as its kind in label case, with no angle quotes");
        assert_eq!(pilled(&elect), ["Text"], "and the kind is one pill");
        let pill = elect.pills[0];
        assert_eq!((pill.ink, pill.plate), (cx.ink(ColourRole::Missing), cx.ink(ColourRole::MissingFill)), "in the dash's ink on the hatch's ground");
        assert!((elect.width - (plain("Elect Text") + 2.0 * pad)).abs() < 0.01, "the pill's plate adds its padding to the line");
        assert!((cx.text.width("Elect \u{2039}text\u{203a}", &style) - elect.width).abs() < 0.01, "measuring agrees with drawing");
        assert!(cx.text.shape("Elect \u{2039}motto\u{203a}", &style, None).pills.is_empty(), "an angle-quoted word of no known kind stays text");

        let name = "Eliminate \u{2039}name\u{203a} Guerrillas";
        let shown = |room: f32| cx.fit_words(name, TypeRole::Body, room).map(|t| (glyph_text(&t), pilled(&t)));
        let whole = cx.text.width(name, &style);
        assert_eq!(shown(whole), Some(("Eliminate Name Guerrillas".to_owned(), vec!["Name".to_owned()])), "a text that fits keeps its pill");
        let to_pill = cx.text.width("Eliminate \u{2039}name\u{203a}\u{2026}", &style);
        assert_eq!(shown(to_pill), Some(("Eliminate Name\u{2026}".to_owned(), vec!["Name".to_owned()])), "a shortened text keeps the whole pill before its ellipsis");
        assert_eq!(shown(to_pill - 1.0), Some(("Eliminate\u{2026}".to_owned(), Vec::new())), "a pill with no room is left out whole and the text ends in the ellipsis");

        let cut = cx.fit_label(name, TypeRole::Body, plain("Eliminate Na\u{2026}") + pad);
        assert!(cut.truncated && cut.pills.is_empty() && glyph_text(&cut) == "Eliminate \u{2026}", "a cut by letters never ends inside a pill: {:?}", glyph_text(&cut));

        let lines = cx.wrap_clamped("\u{2039}adjective\u{203a} Exile Leader Offers Service", TypeRole::Body, plain("Adjective Exile") + 2.0 * pad + 0.5, 3);
        let drawn: Vec<(String, Vec<String>)> = lines.iter().map(|l| (glyph_text(l), pilled(l))).collect();
        assert_eq!(drawn[0], ("Adjective Exile".to_owned(), vec!["Adjective".to_owned()]), "a wrapped line holds the pill whole: {drawn:?}");
        assert!(drawn[1..].iter().all(|(_, p)| p.is_empty()), "and no other line holds part of it: {drawn:?}");
        let set = cx.flag_set([(name, whole)], TypeRole::Body);
        assert_eq!(set, crate::ctx::FlagSet::Named, "a pill is part of a whole name beside a flag");
    }

    #[test]
    fn wrapped_text_keeps_each_of_its_lines_apart() {
        let (tokens, styles, text) = (Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), FamilyStyles::at(Scale::ONE), MonoMeasure { em: 0.55 });
        let cx = Ctx::new(&tokens, &styles, &text, 0);
        let note = "Played time was not recorded before 16 Oct 1940\nA share of the spending counted only part of the month";
        let lines: Vec<String> = cx.wrap_clamped(note, TypeRole::Label, 2000.0, usize::MAX).iter().map(glyph_text).collect();
        assert_eq!(lines, note.lines().collect::<Vec<_>>(), "two reasons stay on two lines even where one line has room for both");
        let narrow: Vec<String> = cx.wrap_clamped(note, TypeRole::Label, 200.0, usize::MAX).iter().map(glyph_text).collect();
        assert!(narrow.iter().all(|l| !(l.contains("1940") && l.contains("share"))), "a wrapped line never runs one reason into the next: {narrow:?}");
    }

    #[test]
    fn name_slot_takes_spare_width_before_other_slots() {
        let slots = [
            Slot { min: 100.0, desired: 210.0, max: 260.0, priority: Priority::Primary, grow: false },
            Slot { min: 56.0, desired: 62.0, max: 150.0, priority: Priority::Secondary, grow: false },
            Slot { min: 64.0, desired: 76.0, max: 107.0, priority: Priority::Secondary, grow: false },
        ];
        let widths = allocate(360.0, &slots);
        assert!((widths[0] - 210.0).abs() < 0.01, "primary name slot should receive its full desired width, got {:?}", widths);
        assert!(widths[1] >= 61.9 && widths[2] >= 75.9, "secondary slots should still fit when room remains: {:?}", widths);
    }

    #[test]
    fn tight_budget_trims_secondary_before_primary() {
        let slots = [
            Slot { min: 100.0, desired: 220.0, max: 260.0, priority: Priority::Primary, grow: false },
            Slot { min: 56.0, desired: 100.0, max: 150.0, priority: Priority::Secondary, grow: false },
            Slot { min: 64.0, desired: 100.0, max: 107.0, priority: Priority::Secondary, grow: false },
        ];
        let widths = allocate(160.0, &slots);
        assert!((widths[0] - 100.0).abs() < 0.01, "primary min should be protected while secondary has slack: {:?}", widths);
        let sum: f32 = widths.iter().sum();
        assert!(sum <= 160.01, "allocation must not exceed available budget: sum={sum}");
    }

    #[test]
    fn grow_slot_absorbs_remaining_spare() {
        let slots = [
            Slot { min: 72.0, desired: 130.0, max: 180.0, priority: Priority::Primary, grow: false },
            Slot { min: 30.0, desired: 30.0, max: 400.0, priority: Priority::Secondary, grow: true },
            Slot { min: 20.0, desired: 24.0, max: 76.0, priority: Priority::Primary, grow: false },
        ];
        let widths = allocate(340.0, &slots);
        assert!((widths[0] - 130.0).abs() < 0.01);
        assert!((widths[2] - 24.0).abs() < 0.01);
        assert!((widths[1] - 186.0).abs() < 0.01);
    }

    #[test]
    fn fit_label_shortens_at_end_with_single_ellipsis_and_keeps_beginning() {
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        let text = MonoMeasure { em: 0.6 };
        let cx = Ctx::new(&tokens, &styles, &text, 0);
        let full = "Charter of the Syldavian Alpine Customs Union";
        let max_w = 120.0;
        let shaped = cx.fit_label(full, TypeRole::Body, max_w);
        assert!(shaped.truncated);
        assert!(shaped.width <= max_w + 0.01);
        let rendered = glyph_text(&shaped);
        assert!(rendered.ends_with('\u{2026}'), "expected trailing ellipsis, got {rendered:?}");
        assert_eq!(rendered.matches('\u{2026}').count(), 1);
        let prefix = rendered.trim_end_matches('\u{2026}');
        assert!(!prefix.is_empty(), "must keep beginning of label, got {rendered:?}");
        assert!(full.starts_with(prefix), "prefix {prefix:?} must match start of {full:?}");
    }

    #[test]
    fn wrap_clamped_wraps_onto_two_lines_and_ellipsizes_overflow_after_a_whole_word() {
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        let text = MonoMeasure { em: 0.6 };
        let cx = Ctx::new(&tokens, &styles, &text, 0);
        let full = "Member of the World Trade Organization Beyond Second Line";
        let max_w = 120.0;
        let lines = cx.wrap_clamped(full, TypeRole::Body, max_w, 2);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].width <= max_w + 0.01);
        assert!(lines[1].width <= max_w + 0.01);
        let (first, second) = (glyph_text(&lines[0]), glyph_text(&lines[1]));
        assert!(!first.contains('\u{2026}') && full.starts_with(&format!("{first} ")), "the first line is whole words: {first:?}");
        assert!(second.ends_with('\u{2026}'), "second line should end with ellipsis: {second:?}");
        assert_eq!(second.matches('\u{2026}').count(), 1);
        let kept = second.trim_end_matches('\u{2026}');
        assert!(full.contains(&format!("{kept} ")), "the second line is cut after a whole word, never inside one: {second:?}");
        let narrow = cx.wrap_clamped("Organization", TypeRole::Body, 30.0, 2);
        assert!(narrow.is_empty(), "a word that cannot show whole is left to the hover, not cut: {:?}", narrow.iter().map(glyph_text).collect::<Vec<_>>());
    }

    #[test]
    fn a_name_a_little_shorter_in_bytes_but_wider_in_ink_is_measured_too() {
        let names = ["Military Factory", "Naval Dockyard", "Fort"];
        let ink = |name: &&str| name.chars().map(|c| if matches!(c, 'i' | 'l' | 't' | 'y' | 'r') { 4.0 } else { 9.0 }).sum::<f32>();
        let widest = sample_widest_with(&names, 1, |name| name.len(), ink);
        assert_eq!(widest, ink(&"Naval Dockyard"), "the column is as wide as its widest drawn name, not its longest spelling");
        let mut lengths = vec![(0, 40), (1, 10), (2, 30)];
        assert_eq!(longest_indices(&mut lengths, 1), [(0, 40), (2, 30)], "a name within a quarter of the longest is measured; a far shorter one is not, so the sample stays small");
        let mut unnamed: Vec<(usize, usize)> = (0..20).map(|i| (i, if i == 7 { usize::MAX } else { 12 })).collect();
        assert_eq!(longest_indices(&mut unnamed, 1), [(7, usize::MAX)], "a row given the longest possible length never overflows the comparison");
    }

    #[test]
    fn sample_widest_handles_fifteen_hundred_fifty_char_names() {
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        let text = MonoMeasure { em: 0.6 };
        let cx = Ctx::new(&tokens, &styles, &text, 0);
        let names: Vec<String> = (0..1500)
            .map(|i| if i == 1499 { "A".repeat(50) } else { format!("Country {i}") })
            .collect();
        let widest = sample_widest(names.iter().map(String::as_str), 16, TypeRole::Body, &cx);
        let expected = cx.text.width(&"A".repeat(50), &cx.ty(TypeRole::Body));
        assert!((widest - expected).abs() < 0.01);
    }
}
