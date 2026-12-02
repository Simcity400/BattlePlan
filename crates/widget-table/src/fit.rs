use scene_style::{TableStyle, TypeRole};
use widget_core::Ctx;
use widget_core::format::widest_sample;

use crate::model::{BarsMode, HeadGroup, Kind, Narrow, NarrowMode, Ranks, TableModel, Width};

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
}

pub fn rank_width(model: &TableModel, st: &TableStyle) -> (f32, bool) {
    match model.spec().ranks {
        Ranks::Off => (0.0, false),
        Ranks::On => (st.rank_width, false),
        Ranks::Markers => (st.rank_width + st.marker_width, true),
    }
}

pub fn natural(model: &TableModel, column: usize, sorted: Option<usize>, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let look = model.look(column);
    let col = &model.columns()[column];
    let pad2 = st.cell_pad_x + st.cell_pad_x;
    let figure = cx.ty(st.figure_font);
    let head = if model.spec().head {
        let label_w = cx.text.width(&col.label, &cx.ty(st.head_font));
        let unit_w = crate::layout::head_unit(&col.label, look.unit.as_deref()).map_or(0.0, |u| cx.text.width(u, &cx.ty(TypeRole::Label)));
        let arrow = if look.sortable && look.kind.sortable() { st.sort_arrow_width } else { 0.0 };
        let tab = if look.missing.is_some() || look.partial.is_some() { st.partial_tab_w + st.bar_gap } else { 0.0 };
        label_w.max(unit_w) + arrow + tab + pad2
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
    let names = || -> f32 {
        let name = cx.ty(st.name_font);
        let w = look.widest.iter().map(|s| cx.text.width(s, &name)).fold(0.0, f32::max);
        if w > 0.0 { w } else { st.text_min_width - pad2 }
    };
    let sample = widest_sample(&col.format);
    let content = match look.kind {
        Kind::Figure => widest(&sample),
        Kind::OutOf => {
            let w = widest(&sample);
            w + w + cx.text.width(" / ", &figure)
        }
        Kind::Track => widest(&sample) + st.track_width + st.bar_gap,
        Kind::Share => st.share_figure_slot + st.partial_tab_w + if sorted == Some(column) { st.share_track_width + st.bar_gap } else { 0.0 },
        Kind::TwoWay => widest(&sample) + st.two_way_slot + st.bar_gap,
        Kind::Shaded => widest(&sample) + st.bar_gap,
        Kind::Skill => (st.skill_width - pad2).max(widest(&sample) + st.icon_size + st.icon_gap),
        Kind::Text => names().clamp(st.text_min_width - pad2, st.text_max_width - pad2),
        Kind::Who => (st.flag_w + st.flag_gap + names()).clamp(st.text_min_width - pad2, st.text_max_width - pad2),
        Kind::Flags => st.slim_width - pad2,
        Kind::Icons => st.text_width - pad2,
        Kind::Date => st.date_width - pad2,
        Kind::WinRate => st.win_rate_width - pad2,
        Kind::Stock(_) => st.stock_width - pad2,
        Kind::Status => (st.status_width - pad2).max(st.status_dot + st.status_gap + names()),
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
        Width::Auto => 0.0,
        Width::Slim => st.slim_width,
        Width::Text => st.text_width,
        Width::Wide => st.wide_width,
    };
    (content + pad2).max(head).max(floor).ceil()
}

pub fn draws_bar(model: &TableModel, column: usize, sorted: Option<usize>) -> bool {
    let look = model.look(column);
    match model.spec().bars {
        BarsMode::Off => false,
        BarsMode::Sorted => look.bars && sorted == Some(column),
        BarsMode::All => look.bars,
    }
}

pub fn fit(model: &TableModel, width: f32, sorted: Option<usize>, cx: &Ctx<'_>) -> Fit {
    let st = &cx.styles.table;
    let (rank_w, markers) = rank_width(model, st);
    let candidates: Vec<usize> = (1..model.columns().len()).filter(|&c| !model.look(c).hidden).collect();
    let widths: Vec<(usize, f32)> = candidates.iter().map(|&c| (c, natural(model, c, sorted, cx))).collect();
    let edges = st.row_margin_x + st.row_margin_x;
    let total = |list: &[(usize, f32)]| rank_w + edges + list.iter().map(|(_, w)| w).sum::<f32>();
    let mut shown = widths;
    let mut hidden = Vec::new();
    if model.spec().narrow == NarrowMode::Hide {
        while total(&shown) > width {
            let victim = shown
                .iter()
                .enumerate()
                .filter(|(_, (c, _))| {
                    let l = model.look(*c);
                    l.hideable && !l.pinned && Some(*c) != sorted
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
        let give: f32 = sized.iter().filter(|(c, _)| model.look(*c).kind.text_like()).map(|(_, w)| (w - st_min).max(0.0)).sum();
        if give > 0.0 {
            let ratio = (over / give).min(1.0);
            for (c, w) in &mut sized {
                if model.look(*c).kind.text_like() {
                    *w -= ((*w - st_min).max(0.0) * ratio).ceil();
                }
            }
        }
    }
    let raw = total(&sized);
    let spare = (width - raw).max(0.0);
    if spare > 0.0 && !sized.is_empty() {
        let weight = |c: usize, w: f32| if model.look(c).grow { w } else { 0.0 };
        let sum: f32 = sized.iter().map(|&(c, w)| weight(c, w)).sum();
        if sum <= 0.0 {
            if let Some(last) = sized.last_mut() {
                last.1 += spare;
            }
        } else {
            let mut given = 0.0;
            let mut last = None;
            for (i, (c, w)) in sized.iter_mut().enumerate() {
                let wt = weight(*c, *w);
                if wt > 0.0 {
                    let add = (spare * wt / sum).floor();
                    *w += add;
                    given += add;
                    last = Some(i);
                }
            }
            if let Some(i) = last {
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
        cols.push(Col { column: c, x, width, lead, trail, end: look.kind.numeric(), bars: draws_bar(model, c, sorted) && look.kind == Kind::Figure, pinned });
        x += width;
    }
    Fit { cols, rank_w, markers, content: x, pinned_w, hidden }
}
