use std::sync::Arc;

use scene_marks::Rect;
use scene_style::UpgradesStyle;
use widget_core::list::{ListState, Rows};
use widget_core::{Ctx, Value};
use widget_models::upgrades::{Branch, Held, Tree, Upgrade, UpgradesModel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Wide,
    Standard,
    Compact,
}

impl Size {
    pub fn of(width: f32, st: &UpgradesStyle) -> Size {
        if width >= st.wide_min {
            Size::Wide
        } else if width >= st.standard_min {
            Size::Standard
        } else {
            Size::Compact
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dims {
    pub medallion: f32,
    pub row: f32,
    pub floor: f32,
    pub label: f32,
    pub flag: (f32, f32),
    pub lead: f32,
    pub ring_offset: f32,
    pub ring_stroke: f32,
}

impl Dims {
    pub fn of(size: Size, st: &UpgradesStyle) -> Dims {
        match size {
            Size::Wide => Dims { medallion: st.medallion_wide, row: st.row_wide, floor: st.row_wide_floor, label: st.label_wide, flag: (st.flag_wide_w, st.flag_wide_h), lead: st.lead_wide_height, ring_offset: st.ring_offset, ring_stroke: st.ring_stroke },
            Size::Standard => Dims { medallion: st.medallion_standard, row: st.row_standard, floor: st.row_standard_floor, label: st.label_standard, flag: (st.flag_w, st.flag_h), lead: st.lead_height, ring_offset: st.ring_offset, ring_stroke: st.ring_stroke },
            Size::Compact => Dims { medallion: st.medallion_compact, row: st.row_compact, floor: st.row_compact_floor, label: st.label_compact, flag: (st.flag_compact_w, st.flag_compact_h), lead: st.lead_compact_height, ring_offset: st.ring_compact_offset, ring_stroke: st.ring_compact_stroke },
        }
    }

    pub fn ring(&self, st: &UpgradesStyle) -> f32 {
        st.ring_reach_ratio * self.medallion + self.ring_offset
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum UpgradesTarget {
    Lead,
    Latest,
    Branch(Arc<str>),
    Upgrade(Arc<str>, Arc<str>),
}

impl UpgradesTarget {
    pub fn id(&self) -> String {
        match self {
            UpgradesTarget::Lead => "lead".to_owned(),
            UpgradesTarget::Latest => "latest".to_owned(),
            UpgradesTarget::Branch(b) => format!("branch:{b}"),
            UpgradesTarget::Upgrade(b, u) => format!("upgrade:{b}/{u}"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpgradesState {
    pub list: ListState<UpgradesTarget>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub upgrade: usize,
    pub art: Rect,
    pub name: (f32, f32),
    pub hit: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub branch: usize,
    pub top: f32,
    pub height: f32,
    pub label: Rect,
    pub tally: Option<Rect>,
    pub slots: Vec<Slot>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Latest {
    pub branch: usize,
    pub upgrade: usize,
    pub level: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UpgradesLayout {
    pub body: Rect,
    pub size: Size,
    pub dims: Dims,
    pub x: (f32, f32),
    pub lead: Rect,
    pub section: Rect,
    pub rows: Vec<Row>,
    pub refusal: Option<Rect>,
    pub extent: f32,
    pub scroll: f32,
    pub latest: Option<Latest>,
    pub next: Option<f32>,
    pub order: Vec<(UpgradesTarget, (f32, f32), String)>,
}

impl UpgradesLayout {
    pub fn offset(&self) -> f32 {
        self.body.y0 - self.scroll
    }

    pub fn placed(&self, rect: Rect) -> Rect {
        rect.translate(0.0, self.offset())
    }

    pub fn slot(&self, branch: &str, upgrade: &str, model: &UpgradesModel) -> Option<(&Row, &Slot)> {
        let branches = model.tree.0.branches.as_ref().ok()?;
        let b = branches.iter().position(|x| &*x.key == branch)?;
        let u = branches[b].upgrades.iter().position(|x| &*x.key == upgrade)?;
        let row = self.rows.iter().find(|r| r.branch == b)?;
        Some((row, row.slots.iter().find(|s| s.upgrade == u)?))
    }

}

impl Rows<UpgradesTarget> for UpgradesLayout {
    fn len(&self) -> usize {
        self.order.len()
    }

    fn target(&self, index: usize) -> UpgradesTarget {
        self.order[index].0.clone()
    }

    fn position(&self, target: &UpgradesTarget) -> Option<usize> {
        self.order.iter().position(|(t, ..)| t == target)
    }

    fn span(&self, index: usize) -> (f32, f32) {
        self.order[index].1
    }

    fn name(&self, index: usize) -> &str {
        &self.order[index].2
    }

    fn viewport(&self) -> f32 {
        self.body.height()
    }

    fn extent(&self) -> f32 {
        self.extent
    }
}

pub fn latest(tree: &Tree) -> Option<Latest> {
    let branches = tree.branches.as_ref().ok()?;
    let mut best: Option<(i128, Latest)> = None;
    for (b, branch) in branches.iter().enumerate() {
        for (u, upgrade) in branch.upgrades.iter().enumerate() {
            let Held::Levels(levels) = &upgrade.held else { continue };
            for (level, reached) in levels.iter().enumerate() {
                let Some(hour) = reached.measured().map(widget_core::Fixed::trunc) else { continue };
                if best.is_none_or(|(at, _)| hour >= at) {
                    best = Some((hour, Latest { branch: b, upgrade: u, level }));
                }
            }
        }
    }
    best.map(|(_, latest)| latest)
}

pub fn working(tree: &Tree) -> Option<(&Branch, &Upgrade)> {
    tree.branches.as_ref().ok()?.iter().find_map(|b| b.upgrades.iter().find(|u| u.work.is_some()).map(|u| (b, u)))
}

fn text(value: &widget_core::TextValue) -> String {
    value.text().map(|t| t.as_str().to_owned()).unwrap_or_default()
}

pub fn layout(model: &UpgradesModel, next: Option<&UpgradesModel>, state: &UpgradesState, body: Rect, cx: &Ctx<'_>) -> UpgradesLayout {
    let st = &cx.styles.upgrades;
    let tree = &model.tree.0;
    let size = Size::of(body.width(), st);
    let d = Dims::of(size, st);
    let x = (body.x0 + st.pad_x, (body.x1 - st.pad_x).max(body.x0 + st.pad_x));
    let lead = Rect::new(x.0, 0.0, x.1, d.lead);
    let section = Rect::new(x.0, d.lead + st.section_top, x.1, d.lead + st.section_top + st.section_height);
    let top = section.y1;
    let mut order = vec![(UpgradesTarget::Lead, (lead.y0, lead.height()), text(&tree.lead.name))];
    let latest = latest(tree);
    if size == Size::Wide && latest.is_some() {
        order.push((UpgradesTarget::Latest, (lead.y0, lead.height()), "Latest Upgrade".to_owned()));
    }
    let mut rows = Vec::new();
    let (refusal, extent) = match &tree.branches {
        Err(_) => (Some(Rect::new(x.0, top, x.1, top + d.row)), top + d.row),
        Ok(branches) => {
            let n = branches.len();
            let room = (body.height() - top).max(0.0);
            let height = if n == 0 { 0.0 } else { (room / n as f32).clamp(d.floor, d.row) };
            let widest = branches.iter().map(|b| b.upgrades.len()).max().unwrap_or(0).max(1);
            let tally = (size == Size::Standard).then_some(st.tally_width);
            let x0 = x.0 + d.label + st.label_gap;
            let x1 = tally.map_or(x.1, |w| x.1 - w - st.tally_gap);
            let pitch = match size {
                Size::Wide => ((x1 - x0) / widest as f32).max(d.medallion + st.name_gap + st.name_min),
                Size::Standard | Size::Compact => (d.medallion + st.slot_gap).min((x1 - x0) / widest as f32).max(d.medallion + st.pip_gap),
            };
            for (b, branch) in branches.iter().enumerate() {
                let row_top = top + b as f32 * height;
                let below = st.pip_drop + st.pip;
                let centre = row_top + f32::midpoint(height - below, 0.0);
                let slots = (0..branch.upgrades.len())
                    .map(|u| {
                        let left = x0 + u as f32 * pitch;
                        let art = Rect::new(left, centre - f32::midpoint(d.medallion, 0.0), left + d.medallion, centre + f32::midpoint(d.medallion, 0.0));
                        let name = if size == Size::Wide { (art.x1 + st.name_gap, (left + pitch - st.slot_gap).max(art.x1 + st.name_gap)) } else { (art.x1, art.x1) };
                        let hit = match size {
                            Size::Wide => Rect::new(left, row_top, left + pitch - f32::midpoint(st.slot_gap, 0.0), row_top + height),
                            Size::Standard | Size::Compact => Rect::new(left - f32::midpoint(pitch - d.medallion, 0.0), row_top, left + d.medallion + f32::midpoint(pitch - d.medallion, 0.0), row_top + height),
                        };
                        Slot { upgrade: u, art, name, hit }
                    })
                    .collect::<Vec<_>>();
                let row = Row { branch: b, top: row_top, height, label: Rect::new(x.0, row_top, x.0 + d.label, row_top + height), tally: tally.map(|w| Rect::new(x.1 - w, row_top, x.1, row_top + height)), slots };
                order.push((UpgradesTarget::Branch(branch.key.clone()), (row_top, height), text(&branch.name)));
                for upgrade in &branch.upgrades {
                    order.push((UpgradesTarget::Upgrade(branch.key.clone(), upgrade.key.clone()), (row_top, height), text(&upgrade.name)));
                }
                rows.push(row);
            }
            (None, top + n as f32 * height)
        }
    };
    let next = working(tree).and_then(|(b, u)| {
        let after = next?;
        let (nb, nu) = working(&after.tree.0)?;
        let (now, then) = (u.work.as_ref()?, nu.work.as_ref()?);
        (nb.key == b.key && nu.key == u.key && now.level == then.level).then(|| then.fraction()).flatten()
    });
    let mut l = UpgradesLayout { body, size, dims: d, x, lead, section, rows, refusal, extent, scroll: 0.0, latest, next, order };
    let scroll = widget_core::list::track(&l).clamp(state.list.scroll.at());
    l.scroll = scroll;
    l
}

pub fn held_value(upgrade: &Upgrade) -> Value {
    match &upgrade.held {
        Held::Levels(levels) => Value::known(widget_core::Fixed::integer(levels.len() as i128)),
        Held::NotRecorded(why) => Value::NotRecorded(why.clone()),
    }
}
