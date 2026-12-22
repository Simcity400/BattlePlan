use scene_marks::{Key, Node, Point, Rect, RectStyle, Role};
use scene_style::{SpaceRole, TypeRole};
use widget_core::ctx::{Ctx, baseline};
use widget_core::date::format_date_range;
use widget_core::series::SeriesColours;
use widget_core::{Format, Out, Paint, Resolve};

use crate::cells::formatted;
use crate::layout::TableTarget;
use crate::model::{Summary, TableModel};

pub fn paints<'a>(summary: &'a Summary, cx: &Ctx<'_>) -> impl Iterator<Item = Paint> + 'a {
    let dealt = SeriesColours::new(cx.tokens).deal(summary.parts.iter().map(|part| (&part.label, part.paint)));
    summary.parts.iter().map(move |part| dealt.paint(&&part.label, part.paint).unwrap_or(part.paint))
}

pub fn height(model: &TableModel, body: Rect, cx: &Ctx<'_>) -> f32 {
    if model.spec().summary.is_none() || model.is_empty() {
        return 0.0;
    }
    let st = &cx.styles.table;
    let total = cx.ty(TypeRole::FigureHero).line_height;
    let legend = cx.ty(TypeRole::Label).line_height + cx.space(SpaceRole::Xxl);
    let full = total + cx.space(SpaceRole::Sm) + st.track_open_height + legend;
    let room = body.height() - st.column_head_height - st.child_row_height;
    if room >= full { full.ceil() } else if room >= total { total.ceil() } else { 0.0 }
}

pub fn draw(model: &TableModel, body: Rect, cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
    let Some(summary) = &model.spec().summary else { return };
    let height = height(model, body, cx);
    if height <= 0.0 {
        return;
    }
    let st = &cx.styles.table;
    let gap = cx.space(SpaceRole::Sm);
    let left = body.x0 + st.row_margin_x + st.cell_pad_x;
    let right = body.x1 - st.row_margin_x - st.cell_pad_x;
    let width = (right - left).max(0.0);
    let key = Key::of(("table", "summary"));
    let number = formatted(&summary.total, &Format::Integer).drawn;
    let dates = format_date_range(summary.first, summary.last);
    let title = format!("{number} {} · {dates}", summary.unit);
    let total = cx.fit_whole(&number, TypeRole::FigureHero, width);
    let line = cx.ty(TypeRole::FigureHero).line_height.ceil();
    let y = baseline(body.y0, line, &total);
    out.b.text(key.child("value"), Point::new(left, y), &total, cx.ink(st.primary_ink));
    let unit = cx.shape(&summary.unit, TypeRole::Body, None);
    let start = left + total.width + gap;
    if start + unit.width <= right {
        out.b.text(key.child("unit"), Point::new(start, y), &unit, cx.ink(st.secondary_ink));
    }
    let range = cx.shape(&dates, TypeRole::Label, None);
    if right - range.width > start + unit.width + gap {
        out.b.text(key.child("range"), Point::new(right - range.width, baseline(body.y0, line, &range)), &range, cx.ink(st.secondary_ink));
    }
    let mut description = title;
    let mut labels = Vec::new();
    let mut x = left;
    let track_y = body.y0 + line + gap;
    let full = height > line;
    for (i, (part, paint)) in summary.parts.iter().zip(paints(summary, cx)).enumerate() {
        let value = formatted(&part.value, &Format::Integer).drawn;
        let colour = paint.resolve(cx.tokens);
        let ratio = part.value.share(&summary.total).ok().and_then(|v| v.measured()).map(|r| r.to_f64());
        let label = format!("{} {value}", part.label);
        let detailed = match ratio {
            Some(r) if r > 0.0 => format!("{label}  {}", widget_core::format::format_tenth_percent(r)),
            _ => label.clone(),
        };
        description.push_str(&format!(" · {detailed}"));
        if full {
            let end = (x + width * ratio.unwrap_or_default() as f32).min(right);
            if end > x {
                let rect = Rect::new(x, track_y, end, track_y + st.track_open_height);
                out.b.rect(key.child(("bar", i)), rect, &RectStyle::fill(colour));
            }
            x = end;
            labels.push((colour, cx.shape(&label, TypeRole::Label, None), cx.shape(&detailed, TypeRole::Label, None)));
        }
    }
    out.node(Node::new(key, Role::Label, Rect::from_size(left, body.y0, width, height)).name(description).clocked());
    if labels.is_empty() {
        return;
    }
    let dot = st.track_open_height;
    let prefix = dot + cx.space(SpaceRole::Xs);
    let spaces = labels.len().saturating_sub(1) as f32;
    let desired: f32 = labels.iter().map(|(_, _, label)| prefix + label.width).sum();
    let extended = desired + spaces * gap <= width;
    let used: f32 = labels.iter().map(|(_, label, detail)| prefix + if extended { detail.width } else { label.width }).sum();
    if used + spaces * gap > width {
        return;
    }
    let top = track_y + st.track_open_height;
    let row = body.y0 + height - top;
    let mut x = left;
    for (i, (colour, short, detail)) in labels.iter().enumerate() {
        let label = if extended { detail } else { short };
        let swatch = Rect::from_size(x, (top + f32::midpoint(row - dot, 0.0)).round(), dot, dot);
        out.b.rect(key.child(("dot", i)), swatch, &RectStyle::fill(*colour).radius(cx.space(SpaceRole::Hair)));
        out.b.text(key.child(("label", i)), Point::new(x + prefix, baseline(top, row, label)), label, cx.ink(st.secondary_ink));
        x += prefix + label.width + (width - used) / spaces.max(1.0);
    }
}
