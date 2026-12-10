use scene_style::{TableStyle, TypeRole};
use widget_core::Ctx;
use widget_core::fit::longest_indices;
use widget_core::format::widest_sample;
use widget_core::value::Text;
use widget_core::TextValue;

use crate::cells::day_of;
use crate::choices::Choices;
use crate::model::{BarsMode, FlagList, HeadGroup, Kind, Narrow, NarrowMode, Ranks, TableCell, TableModel, Width};

#[derive(Clone, Debug, PartialEq)]
pub struct Col {
    pub column: usize,
    pub x: f32,
    pub width: f32,
    pub lead: f32,
    pub trail: f32,
    pub end: bool,
    pub bars: bool,
    pub pinned: bool,
    pub country_who: bool,
    pub names: bool,
    pub set: bool,
    pub compact: bool,
}

impl Col {
    pub fn inner(&self, pad: f32) -> (f32, f32) {
        (self.x + self.lead + pad, self.x + self.width - self.trail - pad)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fit {
    pub cols: Vec<Col>,
    pub rank_w: f32,
    pub markers: bool,
    pub content: f32,
    pub pinned_w: f32,
    pub hidden: Vec<usize>,
    pub squeezed: bool,
    pub terse: bool,
    pub natural: f32,
}

pub(crate) fn country_tag<'m>(model: &'m TableModel, row: usize, who: &crate::model::Who) -> Option<&'m str> {
    let tag = model.rows.info(row).country.as_deref()?;
    who.art.as_ref().is_some_and(|art| &*art.short == tag).then_some(tag)
}

fn who_art(model: &TableModel, st: &TableStyle) -> f32 {
    if model.spec().media { st.media_art_w } else { st.flag_w }
}

pub fn rank_right(cx: &Ctx<'_>) -> f32 {
    cx.space(scene_style::SpaceRole::Xs) + cx.styles.ranked_row.rank_width
}

pub fn rank_width(model: &TableModel, choices: &Choices, cx: &Ctx<'_>) -> (f32, bool) {
    let (st, slots) = (&cx.styles.table, &cx.styles.ranked_row);
    let width = rank_right(cx) + slots.rank_cue_width + slots.flag_gap - st.row_margin_x - st.cell_pad_x;
    match choices.ranks(model) {
        Ranks::Off => (0.0, false),
        Ranks::On => (width, false),
        Ranks::Markers => (width, true),
    }
}

fn sampled_text_width(model: &TableModel, column: usize, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let sample = cx.styles.frame.label_sample_count as usize;
    let n = model.rows.len();
    if n == 0 || sample == 0 {
        return 0.0;
    }
    let mut lengths = Vec::with_capacity(n);
    for i in 0..n {
        let len = match model.rows.cell(i, column) {
            TableCell::Text(tv, note) => tv.text().map_or(0, |t| t.as_str().len()) + note.as_ref().map_or(0, |t| t.as_str().len()),
            TableCell::Who(w) => (w.name.text().map_or(0, |t| t.as_str().len()) + w.note.as_ref().map_or(0, |t| t.as_str().len())).max(w.sub.as_ref().and_then(TextValue::text).map_or(0, |t| t.as_str().len())),
            TableCell::Status(s) => s.word.text().map_or(0, |t| t.as_str().len()),
            TableCell::Hour(v) => usize::from(v.measured().is_some()),
            _ => 0,
        };
        if len > 0 {
            lengths.push((i, len));
        }
    }
    let name = cx.ty(st.name_font);
    let figure = cx.ty(st.figure_font);
    let mut widest = 0.0f32;
    for &(i, _) in longest_indices(&mut lengths, sample) {
        let w = match model.rows.cell(i, column) {
            TableCell::Text(tv, note) => {
                let main = tv.text().map(Text::as_str).map_or(0.0, |s| cx.text.width(s, &name));
                let sub = note.as_ref().map_or(0.0, |s| st.bar_gap + cx.text.width(s.as_str(), &cx.ty(st.note_font)));
                main + sub
            }
            TableCell::Who(w) => {
                let main = w.name.text().map(Text::as_str).map_or(0.0, |s| cx.text.width(s, &name));
                let note = w.note.as_ref().map_or(0.0, |s| st.bar_gap + cx.text.width(s.as_str(), &cx.ty(st.note_font)));
                let under = w.sub.as_ref().and_then(TextValue::text).map_or(0.0, |s| cx.text.width(s.as_str(), &cx.ty(st.sub_font)));
                (main + note).max(under)
            }
            TableCell::Status(s) => s.word.text().map(Text::as_str).map_or(0.0, |s| cx.text.width(s, &name)),
            TableCell::Hour(v) => day_of(v).map_or(0.0, |d| cx.text.width(&d, &figure)),
            _ => 0.0,
        };
        widest = widest.max(w);
    }
    widest
}

fn flag_names_width(model: &TableModel, column: usize, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let sample = cx.styles.frame.label_sample_count as usize;
    let alone = |i: usize| match model.rows.cell(i, column) {
        TableCell::Flags(FlagList::Listed(items, _)) if items.len() == 1 => items[0].name.text(),
        _ => None,
    };
    let mut lengths: Vec<(usize, usize)> = (0..model.rows.len()).filter_map(|i| alone(i).map(|t| (i, t.as_str().len()))).filter(|(_, n)| *n > 0).collect();
    let name = cx.ty(st.name_font);
    let widest = longest_indices(&mut lengths, sample).iter().filter_map(|&(i, _)| alone(i)).map(|t| cx.text.width(t.as_str(), &name)).fold(0.0, f32::max);
    if widest > 0.0 { st.flag_w + st.flag_gap + widest } else { 0.0 }
}

fn widest_drawn(model: &TableModel, column: usize, drawn: Option<&[usize]>, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let figure = cx.ty(st.figure_font);
    let rows: Vec<usize> = drawn.map_or_else(|| (0..model.rows.len()).collect(), <[usize]>::to_vec);
    let widest = rows
        .iter()
        .filter_map(|&row| crate::facts::compose(model, row, column, None).item(crate::facts::Field::Value).map(|item| cx.text.width(&item.text().drawn, &figure)))
        .fold(0.0, f32::max);
    (widest + st.cell_pad_x + st.cell_pad_x).ceil()
}

fn drawn_sample(model: &TableModel, column: usize, largest: usize) -> Option<String> {
    let format = &model.columns()[column].format;
    let mut values: Vec<widget_core::Fixed> = (0..model.rows.len())
        .filter_map(|row| model.rows.cell(row, column).figure())
        .flat_map(|f| [f.value.measured(), f.of.as_ref().and_then(widget_core::Value::measured)])
        .flatten()
        .collect();
    let magnitude = |v: &widget_core::Fixed| v.approx_f64().abs();
    if values.len() > largest && largest > 0 {
        values.select_nth_unstable_by(largest - 1, |a, b| magnitude(b).total_cmp(&magnitude(a)));
        values.truncate(largest);
    }
    values.iter().filter_map(|&v| widget_core::format::format_shown(v, format).ok()).max_by_key(|text| text.chars().count())
}

pub(crate) fn head_label<'a>(model: &'a TableModel, column: usize, room: f32, cx: &Ctx<'_>) -> &'a str {
    let label = &*model.columns()[column].label;
    match model.look(column).short.as_deref() {
        Some(short) if cx.text.width(label, &cx.ty(cx.styles.table.head_font)) > room => short,
        _ => label,
    }
}

fn compact_width(model: &TableModel, column: usize, sorted: Option<usize>, drawn: Option<&[usize]>, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let role = if sorted == Some(column) { TypeRole::FigureStrong } else { st.figure_font };
    let figure = cx.ty(role);
    let format = &model.columns()[column].format;
    let rows: Vec<usize> = drawn.map_or_else(|| (0..model.rows.len()).collect(), <[usize]>::to_vec);
    let widest = rows
        .iter()
        .filter_map(|&row| {
            let facts = crate::facts::compose(model, row, column, None);
            let item = facts.item(crate::facts::Field::Value)?;
            let shortest = item.value().and_then(widget_core::Value::measured).and_then(|v| widget_core::format::shorter_forms(v, format).pop());
            Some(cx.text.width(shortest.as_deref().unwrap_or(&item.text().drawn), &figure))
        })
        .fold(0.0, f32::max);
    let look = model.look(column);
    let label = look.short.as_deref().unwrap_or(&model.columns()[column].label);
    let arrow = if sorted == Some(column) { st.sort_arrow_width } else { 0.0 };
    let head = cx.text.width(label, &cx.ty(st.head_font)) + arrow;
    (widest.max(head) + st.cell_pad_x + st.cell_pad_x).ceil()
}

fn desired_content(model: &TableModel, column: usize, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let look = model.look(column);
    let name = cx.ty(st.name_font);
    let hinted = look.widest.iter().map(|s| cx.text.width(s, &name)).fold(0.0, f32::max);
    let sampled = sampled_text_width(model, column, cx);
    let raw = hinted.max(sampled);
    match look.kind {
        Kind::Who if raw > 0.0 => who_art(model, st) + st.flag_gap + raw,
        Kind::Status if raw > 0.0 => st.status_dot + st.status_gap + raw,
        _ => raw,
    }
}

#[cfg(test)]
pub fn natural(model: &TableModel, column: usize, sorted: Option<usize>, cx: &Ctx<'_>) -> f32 {
    natural_with(model, column, sorted, true, false, cx)
}

fn natural_with(model: &TableModel, column: usize, sorted: Option<usize>, named: bool, drawn: bool, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let look = model.look(column);
    let col = &model.columns()[column];
    let pad2 = st.cell_pad_x + st.cell_pad_x;
    let figure = cx.ty(st.figure_font);
    let head = if model.spec().head {
        let label_w = cx.text.width(&col.label, &cx.ty(st.head_font));
        let unit_w = crate::layout::head_unit(&col.label, look.unit.as_deref()).map_or(0.0, |u| cx.text.width(u, &cx.ty(TypeRole::Label)));
        let arrow = if look.sortable && look.kind.sortable() { st.sort_arrow_width } else { 0.0 };
        label_w.max(unit_w) + arrow + pad2
    } else {
        0.0
    };
    let widest = |fallback: &str| -> f32 {
        if look.widest.is_empty() {
            cx.text.width(fallback, &figure)
        } else {
            look.widest.iter().map(|s| cx.text.width(s, &figure)).fold(0.0, f32::max)
        }
    };
    let names = || -> Option<f32> {
        let name = cx.ty(st.name_font);
        let hinted = look.widest.iter().map(|s| cx.text.width(s, &name)).fold(0.0, f32::max);
        let sampled = sampled_text_width(model, column, cx);
        let w = hinted.max(sampled);
        (w > 0.0).then_some(w)
    };
    let sample = drawn.then(|| drawn_sample(model, column, st.figure_sample_count as usize)).flatten().unwrap_or_else(|| widest_sample(&col.format));
    let content = match look.kind {
        Kind::Figure => widest(&sample),
        Kind::OutOf => {
            let w = widest(&sample);
            w + w + cx.text.width(" / ", &figure)
        }
        Kind::Track => widest(&sample) + st.track_width + st.bar_gap,
        Kind::Share => st.share_figure_slot + if sorted == Some(column) { st.share_track_width + st.bar_gap } else { 0.0 },
        Kind::TwoWay => widest(&sample) + st.two_way_slot + st.bar_gap,
        Kind::Shaded => widest(&sample) + st.bar_gap,
        Kind::Skill => (st.skill_width - pad2).max(widest(&sample) + st.icon_size + st.icon_gap),
        Kind::Text => match names() {
            Some(w) => w.clamp((st.slim_width - pad2).max(0.0), st.text_max_width - pad2),
            None => st.text_min_width - pad2,
        },
        Kind::Who if !named => who_art(model, st),
        Kind::Who => match names() {
            Some(w) => (who_art(model, st) + st.flag_gap + w).clamp((st.slim_width - pad2).max(0.0), st.text_max_width - pad2),
            None => st.text_min_width - pad2,
        },
        Kind::Flags if named => flag_names_width(model, column, cx).clamp((st.slim_width - pad2).max(0.0), st.text_max_width - pad2),
        Kind::Flags => st.slim_width - pad2,
        Kind::Icons => st.text_width - pad2,
        Kind::Date => {
            let measured = sampled_text_width(model, column, cx);
            if measured > 0.0 {
                measured.clamp((st.date_min_width - pad2).max(0.0), st.date_width - pad2)
            } else {
                st.date_width - pad2
            }
        }
        Kind::WinRate => st.win_rate_width - pad2,
        Kind::Status => match names() {
            Some(w) => (st.status_dot + st.status_gap + w).clamp((st.slim_width - pad2).max(0.0), st.text_max_width - pad2),
            None => st.status_width - pad2,
        },
        Kind::Action => st.action_width - pad2,
        Kind::Mark => st.mark_width - pad2,
        Kind::Pair => {
            let labels = match &look.head {
                Some(HeadGroup::Pair(a, b)) => cx.text.width(a, &cx.ty(st.head_font)).max(cx.text.width(b, &cx.ty(st.head_font))),
                _ => 0.0,
            };
            let w = labels.max(widest(&sample));
            w + w + st.bar_gap
        }
    };
    let floor = match look.width {
        Width::Auto | Width::Cut => 0.0,
        Width::Slim => st.slim_width,
        Width::Text => st.text_width,
        Width::Wide => st.wide_width,
    };
    (content + pad2).max(head).max(floor).ceil()
}

fn tree_lanes(model: &TableModel, st: &TableStyle) -> f32 {
    let rows = model.rows();
    let mut deepest = 0u32;
    for row in 0..rows.len() {
        let info = rows.info(row);
        let mut depth = 1u32;
        let mut parent = info.parent.as_ref().and_then(|key| rows.position(key));
        while let Some(at) = parent.filter(|_| depth as usize <= rows.len()) {
            depth += 1;
            parent = rows.info(at).parent.as_ref().and_then(|key| rows.position(key));
        }
        if info.branch || depth > 1 {
            deepest = deepest.max(depth);
        }
    }
    st.tree_indent * deepest as f32
}

pub fn draws_bar(model: &TableModel, choices: &Choices, column: usize, sorted: Option<usize>) -> bool {
    let look = model.look(column);
    match choices.bars(model) {
        BarsMode::Off => false,
        BarsMode::Sorted => look.bars && sorted == Some(column),
        BarsMode::All => look.bars,
    }
}

pub fn fit(model: &TableModel, (width, (full, terse)): (f32, (f32, f32)), sorted: Option<usize>, drawn: Option<&[usize]>, choices: &Choices, cx: &Ctx<'_>) -> Fit {
    let base = fit_in(model, width, sorted, drawn, choices, cx);
    if base.hidden.is_empty() || !model.spec().head {
        return base;
    }
    let named = fit_in(model, (width - full).max(0.0), sorted, drawn, choices, cx);
    let pad2 = cx.styles.table.cell_pad_x + cx.styles.table.cell_pad_x;
    let inner = |c: &Col| c.width - c.lead - c.trail;
    let starved = named.cols.iter().any(|c| {
        let look = model.look(c.column);
        let was = base.cols.iter().find(|b| b.column == c.column).map_or(0.0, inner);
        let want = (desired_content(model, c.column, cx) + pad2).ceil();
        look.kind.text_like() && (want.min(was) - inner(c)).round() > 0.0
    });
    if named.hidden.len() == base.hidden.len() && (base.squeezed || !named.squeezed) && !starved {
        return named;
    }
    Fit { terse: true, ..fit_in(model, (width - terse).max(0.0), sorted, drawn, choices, cx) }
}

fn fit_in(model: &TableModel, width: f32, sorted: Option<usize>, drawn: Option<&[usize]>, choices: &Choices, cx: &Ctx<'_>) -> Fit {
    let st = &cx.styles.table;
    let (rank_w, markers) = rank_width(model, choices, cx);
    let candidates = choices.visible(model);
    let identity = candidates.first().copied();
    let tree = candidates.iter().copied().find(|&c| model.look(c).kind != Kind::Mark);
    let lanes = tree_lanes(model, st);
    let names = |c: usize| choices.names(model, c);
    let set = |c: usize| choices.width(&model.columns()[c].key).map(|w| cx.tokens.scale.px(w));
    let widths: Vec<(usize, f32)> = candidates
        .iter()
        .map(|&c| {
            let fitted = natural_with(model, c, sorted, names(c), false, cx) + if Some(c) == tree { lanes } else { 0.0 };
            let w = match set(c) {
                Some(w) if model.look(c).kind == Kind::Figure => w.max(fitted).max(widest_drawn(model, c, drawn, cx)),
                Some(w) if model.look(c).kind.numeric() => w.max(fitted),
                Some(w) => w,
                None => fitted,
            };
            (c, w)
        })
        .collect();
    let edges = st.row_margin_x + st.row_margin_x;
    let total = |list: &[(usize, f32)]| rank_w + edges + list.iter().map(|(_, w)| w).sum::<f32>();
    let pad2 = st.cell_pad_x + st.cell_pad_x;
    let wish = rank_w + edges + widths.iter().map(|&(c, w)| {
        let l = model.look(c);
        if l.grow && l.kind.text_like() && set(c).is_none() { w.max((desired_content(model, c, cx) + pad2).ceil()) } else { w }
    }).sum::<f32>();
    let floor = rank_w + edges + widths.iter().map(|&(c, w)| if model.look(c).width == Width::Cut && set(c).is_none() { w.min(st.text_width) } else { w }).sum::<f32>();
    let natural = if wish <= width { wish } else { floor };
    let mut shown = widths;
    if total(&shown) > width && model.spec().narrow == NarrowMode::Hide {
        for (c, w) in &mut shown {
            if model.look(*c).kind.numeric() && set(*c).is_none() {
                *w = w.min(natural_with(model, *c, sorted, names(*c), true, cx));
            }
        }
    }
    let mut compacted = Vec::new();
    if total(&shown) > width && model.spec().narrow == NarrowMode::Hide {
        let mut figures: Vec<usize> = (0..shown.len()).filter(|&i| model.look(shown[i].0).kind == Kind::Figure && set(shown[i].0).is_none()).collect();
        figures.sort_by_key(|&i| (Some(shown[i].0) == sorted, std::cmp::Reverse(model.look(shown[i].0).priority), i));
        for i in figures {
            if total(&shown) <= width {
                break;
            }
            let (c, w) = &mut shown[i];
            *w = w.min(compact_width(model, *c, sorted, drawn, cx));
            compacted.push(*c);
        }
    }
    let mut squeezed = false;
    if model.spec().narrow == NarrowMode::Hide {
        for i in 0..shown.len() {
            let over = total(&shown) - width;
            let (c, w) = &mut shown[i];
            if over <= 0.0 {
                break;
            }
            if model.look(*c).width == Width::Cut && set(*c).is_none() {
                let cut = (*w - over).max(st.text_width.min(*w));
                squeezed |= cut < *w;
                *w = cut;
            }
        }
    }
    let mut hidden = Vec::new();
    if model.spec().narrow == NarrowMode::Hide {
        while total(&shown) > width {
            let victim = shown
                .iter()
                .enumerate()
                .filter(|(_, (c, _))| {
                    let l = model.look(*c);
                    l.hideable && !l.pinned && Some(*c) != sorted && Some(*c) != identity
                })
                .max_by(|(ia, (a, _)), (ib, (b, _))| {
                    let (la, lb) = (model.look(*a), model.look(*b));
                    (la.narrow == Narrow::Hide).cmp(&(lb.narrow == Narrow::Hide)).then(la.priority.cmp(&lb.priority)).then(ia.cmp(ib))
                })
                .map(|(i, _)| i);
            let Some(i) = victim else { break };
            hidden.push(shown.remove(i).0);
        }
    }
    let mut sized: Vec<(usize, f32)> = shown;
    let over = total(&sized) - width;
    if over > 0.0 && model.spec().narrow == NarrowMode::Hide {
        let st_min = st.slim_width;
        let give: f32 = sized.iter().filter(|(c, _)| model.look(*c).kind.text_like() && set(*c).is_none()).map(|(_, w)| (w - st_min).max(0.0)).sum();
        if give > 0.0 {
            squeezed = true;
            let ratio = (over / give).min(1.0);
            for (c, w) in &mut sized {
                if model.look(*c).kind.text_like() && set(*c).is_none() {
                    *w -= ((*w - st_min).max(0.0) * ratio).ceil();
                }
            }
        }
    }
    let raw = total(&sized);
    let mut spare = (width - raw).max(0.0);
    if spare > 0.0 && !sized.is_empty() {
        let pad2 = st.cell_pad_x + st.cell_pad_x;
        let unmet: Vec<f32> = sized
            .iter()
            .map(|&(c, w)| {
                let l = model.look(c);
                if l.grow && l.kind.text_like() && set(c).is_none() {
                    let want = desired_content(model, c, cx);
                    if want > 0.0 { ((want + pad2).ceil() - w).max(0.0) } else { 0.0 }
                } else {
                    0.0
                }
            })
            .collect();
        let need_sum: f32 = unmet.iter().sum();
        if need_sum > 0.0 {
            let give = spare.min(need_sum);
            let mut given = 0.0;
            let mut last = None;
            for (i, (_, w)) in sized.iter_mut().enumerate() {
                if unmet[i] > 0.0 {
                    let add = (give * unmet[i] / need_sum).floor();
                    *w += add;
                    given += add;
                    last = Some(i);
                }
            }
            if let Some(i) = last {
                sized[i].1 += give - given;
            }
            spare -= give;
        }
    }
    if spare > 0.0 && !sized.is_empty() {
        let weight = |c: usize, w: f32| if model.look(c).grow && set(c).is_none() { w } else { 0.0 };
        let sum: f32 = sized.iter().map(|&(c, w)| weight(c, w)).sum();
        if sum <= 0.0 {
            if let Some(last) = sized.last_mut() {
                last.1 += spare.min(st.grow_max_width);
            }
        } else {
            let mut given = 0.0;
            let mut last = None;
            let mut capped = false;
            for (i, (c, w)) in sized.iter_mut().enumerate() {
                let wt = weight(*c, *w);
                if wt > 0.0 {
                    let share = (spare * wt / sum).floor();
                    let add = share.min(st.grow_max_width);
                    capped |= add < share;
                    *w += add;
                    given += add;
                    last = Some(i);
                }
            }
            if let (Some(i), false) = (last, capped) {
                sized[i].1 += spare - given;
            }
        }
    }
    let n = sized.len();
    let scrolls = total(&sized) > width;
    let room = width;
    let mut x = rank_w;
    let mut pinned_w = rank_w;
    let mut pinning = true;
    let shown_who = sized.iter().filter(|&&(c, _)| model.look(c).kind == Kind::Who).map(|&(c, _)| c).min();
    let mut cols = Vec::with_capacity(n);
    for (i, (c, w)) in sized.into_iter().enumerate() {
        let lead = if i == 0 { st.row_margin_x } else { 0.0 };
        let trail = if i + 1 == n { st.row_margin_x } else { 0.0 };
        let look = model.look(c);
        let width = w + lead + trail;
        let reach = !scrolls || x + width + st.slim_width <= room;
        let pinned = pinning && (look.pinned || i == 0) && reach;
        if (!look.pinned && i > 0) || !reach {
            pinning = false;
        }
        if pinned {
            pinned_w = x + width;
        }
        let country_who = shown_who == Some(c);
        cols.push(Col { column: c, x, width, lead, trail, end: look.kind.numeric(), bars: draws_bar(model, choices, c, sorted) && look.kind == Kind::Figure, pinned, country_who, names: names(c), set: set(c).is_some(), compact: compacted.contains(&c) });
        x += width;
    }
    Fit { cols, rank_w, markers, content: x, pinned_w, hidden, squeezed, terse: false, natural }
}
