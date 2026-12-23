use std::hash::Hash;
use std::sync::Arc;

use scene_marks::{ClipId, Key, Node, Point, Rect, Role};
use scene_style::{ColourRole, TypeRole};

use crate::body::{Action, PickRow, Set};
use crate::ctx::baseline;
use crate::{Ctx, Icon, Input, Intent, ListEvent, ListRules, ListState, Out, Rows, Tooltip, art, frame, icons, paint};

#[derive(Default)]
pub(crate) struct Picker {
    pub list: ListState<Set>,
    pub tip: Option<Tooltip>,
    rows: Arc<[PickRow]>,
    area: Rect,
    pitch: f32,
}

impl Rows<Set> for Picker {
    fn len(&self) -> usize {
        self.rows.len()
    }

    fn target(&self, index: usize) -> Set {
        self.rows[index].pick.set.clone()
    }

    fn position(&self, target: &Set) -> Option<usize> {
        self.rows.iter().position(|row| &row.pick.set == target)
    }

    fn span(&self, index: usize) -> (f32, f32) {
        (index as f32 * self.pitch, self.pitch)
    }

    fn name(&self, index: usize) -> &str {
        &self.rows[index].pick.label
    }

    fn viewport(&self) -> f32 {
        self.area.height()
    }

    fn extent(&self) -> f32 {
        self.len() as f32 * self.pitch
    }
}

impl Picker {
    pub fn wheels(&self, at: Point) -> bool {
        self.area.contains(at) && self.extent() > self.viewport()
    }

    pub fn input(&mut self, input: Input<Set>, cx: &Ctx<'_>) -> Vec<Intent> {
        let (state, events) = self.list.reduce(&input, self, &ListRules::of(cx));
        self.list = state;
        events.into_iter().filter_map(|event| {
            let ListEvent::Activate(key) = event else { return None };
            let row = &self.rows[self.position(&key)?];
            Some(Intent::State(Action::Pick(row.pick.clone())))
        }).collect()
    }

    pub fn marks<T: Hash + Clone>(&mut self, rows: &Arc<[PickRow]>, body: Rect, cx: &Ctx<'_>, out: &mut Out<T>) {
        let st = &cx.styles.card;
        self.rows = Arc::clone(rows);
        self.pitch = st.item_tall_height.max(cx.ty(TypeRole::BodyStrong).line_height + cx.ty(st.sub_font).line_height);
        self.area = body.centred(body.width().min(st.row_max_width), body.height().min(self.extent()));
        self.list = self.list.settled(self);
        self.tip = None;
        if self.area.is_empty() {
            return;
        }
        let scroll = self.list.scroll.at().round();
        let first = (scroll / self.pitch).floor() as usize;
        let end = ((scroll + self.viewport()) / self.pitch).ceil() as usize;
        let clip = out.b.clip(self.area);
        out.b.set_clip(clip);
        for i in first..end.min(self.len()) {
            let y = self.area.y0 + self.span(i).0 - scroll;
            let rect = self.area.with_y(y, y + self.pitch);
            let row = &self.rows[i];
            let key = Key::of(("choice", &row.pick.set));
            let action = Action::Pick(row.pick.clone());
            let lit = out.lit.as_ref().filter(|lit| lit.action == action);
            let focused = self.list.keyboard && self.list.focus.as_ref() == Some(&row.pick.set);
            let hovered = lit.is_some();
            if hovered || focused {
                let body = Key::of("body");
                let slot = out.b.select_slot(body);
                paint::hover_band(out, key.child("lit"), (body, slot), rect, st.hover_band, cx);
                out.still();
            }
            if focused {
                paint::focus_ring(out, key.child("focus"), rect.inset(cx.hairline()), cx);
            }
            let hit = rect.with_y(rect.y0.max(self.area.y0), rect.y1.min(self.area.y1));
            if draw_row(row, key, rect, cx, out) && (hovered || focused) {
                self.tip = Some(Tooltip::new(row.pick.label.to_string(), None, Vec::new(), hit).sub(Some(row.detail.to_string())));
            }
            if i + 1 < self.len() {
                let ends = (Point::new(rect.x0 + st.gap, rect.y1), Point::new(rect.x1 - st.gap, rect.y1));
                out.b.line(key.child("rule"), ends, cx.hairline(), cx.ink(st.item_divider));
            }
            let target = out.hit_action(action, hit);
            out.node(Node::new(target, Role::Button, hit).name(row.pick.label.to_string()).value(&*row.detail, &*row.detail));
        }
        out.b.set_clip(ClipId::WIDGET);
        frame::row_rail(Key::of("choices rail"), self.area, scroll, self, cx, out);
        out.still();
    }
}

fn draw_row<T: Hash + Clone>(row: &PickRow, key: Key, rect: Rect, cx: &Ctx<'_>, out: &mut Out<T>) -> bool {
    let st = &cx.styles.card;
    let mut x = rect.x0 + st.gap;
    let mid = rect.centre().y;
    let cue = rect.x1 - st.gap - st.chevron_size;
    if cue - x > st.title_min + st.item_flag_w + st.gap {
        let flags = row.flags.iter().flatten();
        let height = flags.clone().count() as f32 * st.item_flag_h;
        let mut y = (mid - f32::midpoint(height, 0.0)).round();
        for (index, flag) in flags.enumerate() {
            art::flag(out, key.child(("flag", index)), Rect::from_size(x, y, st.item_flag_w, st.item_flag_h), flag, cx);
            y += st.item_flag_h + cx.hairline();
        }
        if height > 0.0 {
            x += st.item_flag_w + st.gap;
        }
    }
    let width = (cue - st.gap - x).max(0.0);
    let title = cx.shape(&row.pick.label, TypeRole::BodyStrong, Some(width));
    let detail = cx.shape(&row.detail, st.sub_font, Some(width));
    let h = cx.ty(TypeRole::BodyStrong).line_height;
    let sub = cx.ty(st.sub_font).line_height;
    let y = (mid - f32::midpoint(h, sub)).round();
    out.b.text(key.child("name"), Point::new(x, baseline(y, h, &title)), &title, cx.ink(st.title_ink));
    let ink = if row.active { ColourRole::AccentInk } else { st.sub_ink };
    out.b.text(key.child("detail"), Point::new(x, baseline(y + h, sub, &detail)), &detail, cx.ink(ink));
    let arrow = rect.with_x(cue, cue + st.chevron_size).centred(st.chevron_size, st.chevron_size);
    icons::draw(out, key.child("arrow"), arrow, Icon::ChevronRight, cx.ink(st.chevron_ink));
    title.truncated || detail.truncated
}
