use std::sync::Arc;

use app_base::access::Node;
use app_details::details::research::{
    ARTWORK_NOTE, CLOSE, Data, Effects, HEADER, Held, Hit, Laid, LoadState, RATE_DECIMALS, key, meet, progress_fraction, progress_text,
};
use app_details::details::reading::Missing;
use app_details::missing::{BUSY, DASH, NOT_RECORDED, RECORDING_GAP};
use game_model::doctrines::{DoctrineTrackDetail, StepStatus, format_mastery_fixed5};
use game_model::research::{
    EstimateSource, GrantKind, ModifierBreakdown, ResearchGrant, SlotDetail, TextState, format_days_fixed5, format_fixed5,
    format_percent_fixed5, format_signed_percent_fixed5,
};
use scene_marks::{Color, Key, Point, Rect, RectStyle, SceneBuilder, TextMeasure};
use scene_style::{ColourRole, RadiusRole, SpaceRole, StrokeRole, Tokens, TypeRole, TypeStyle};
use widget_data::ArtAtlas;

use crate::parts::half;

fn wrap_lines(raw: &str, style: &TypeStyle, max_w: f32, text: &dyn TextMeasure) -> Vec<String> {
    let mut out = Vec::new();
    let limit = max_w.max(style.size);
    for paragraph in raw.split('\n') {
        let trimmed = paragraph.trim_end();
        if trimmed.is_empty() {
            if !out.is_empty() {
                out.push(String::new());
            }
            continue;
        }
        let mut current = String::new();
        for word in trimmed.split_whitespace() {
            let candidate = if current.is_empty() { word.to_owned() } else { format!("{current} {word}") };
            if text.shape(&candidate, style, None).width <= limit || current.is_empty() {
                current = candidate;
            } else {
                out.push(current);
                current = word.to_owned();
            }
        }
        if !current.is_empty() {
            out.push(current);
        }
    }
    if out.is_empty() && !raw.trim().is_empty() {
        out.push(raw.trim().to_owned());
    }
    out
}

struct Composer<'a> {
    b: &'a mut SceneBuilder,
    tokens: &'a Tokens,
    text: &'a dyn TextMeasure,
    art: &'a dyn ArtAtlas,
    nodes: &'a mut Vec<Node>,
    body: Rect,
    left: f32,
    width: f32,
    y: f32,
    seq: u64,
    links: Vec<(Rect, usize)>,
    wants: Vec<(Arc<str>, scene_marks::ArtSize)>,
}

impl<'a> Composer<'a> {
    fn ink(&self, role: ColourRole) -> Color {
        self.tokens.colour(role).into()
    }

    fn next_key(&mut self, tag: &'static str) -> Key {
        self.seq += 1;
        Key::of((tag, self.seq))
    }

    fn visible(&self, y0: f32, y1: f32) -> bool {
        y1 > self.body.y0 && y0 < self.body.y1
    }

    fn gap(&mut self, role: SpaceRole) {
        self.y += self.tokens.space.get(role);
    }

    fn divider(&mut self) {
        let hair = self.tokens.stroke.get(StrokeRole::Hairline).max(1.0);
        let y0 = self.y;
        let y1 = y0 + hair;
        if self.visible(y0, y1) {
            let k = self.next_key("res div");
            self.b.rect(k, Rect::new(self.left, y0, self.left + self.width, y1), &RectStyle::fill(self.ink(ColourRole::Hairline)));
        }
        self.y = y1 + self.tokens.space.get(SpaceRole::Sm);
    }

    fn section(&mut self, heading: &str) {
        self.gap(SpaceRole::Sm);
        self.divider();
        let style = self.tokens.type_scale.get(TypeRole::LabelStrong);
        let h = style.line_height;
        let y0 = self.y;
        let y1 = y0 + h;
        let k = self.next_key("res sec");
        if self.visible(y0, y1) {
            let shaped = self.text.shape(heading, &style, Some(self.width));
            self.b.text(k, Point::new(self.left, widget_core::ctx::baseline(y0, h, &shaped)), &shaped, self.ink(ColourRole::TextSecondary));
        }
        self.nodes.push(Node {
            key: k,
            parent: None,
            role: egui::accesskit::Role::Heading,
            actionable: false,
            name: heading.to_owned(),
            value: None,
            bounds: Rect::new(self.left, y0, self.left + self.width, y1),
        });
        self.y = y1 + self.tokens.space.get(SpaceRole::Xs);
    }

    fn wrapped(&mut self, raw: &str, role: TypeRole, colour: Color, indent_px: f32) {
        let style = self.tokens.type_scale.get(role);
        let max_w = (self.width - indent_px).max(style.size);
        let lines = wrap_lines(raw, &style, max_w, self.text);
        let start_y = self.y;
        let first_key = self.next_key("res para");
        for line in &lines {
            let y0 = self.y;
            let y1 = y0 + style.line_height;
            if !line.is_empty() && self.visible(y0, y1) {
                let shaped = self.text.shape(line, &style, Some(max_w));
                let k = self.next_key("res line");
                self.b.text(k, Point::new(self.left + indent_px, widget_core::ctx::baseline(y0, style.line_height, &shaped)), &shaped, colour);
            }
            self.y = y1;
        }
        if self.y > start_y {
            self.nodes.push(Node {
                key: first_key,
                parent: None,
                role: egui::accesskit::Role::Label,
                actionable: false,
                name: raw.to_owned(),
                value: None,
                bounds: Rect::new(self.left + indent_px, start_y, self.left + self.width, self.y),
            });
            self.gap(SpaceRole::Hair);
        }
    }

    fn missing(&mut self) {
        self.boxed(NOT_RECORDED);
    }

    fn boxed(&mut self, why: &str) {
        let pad = self.tokens.space.get(SpaceRole::Sm);
        let style = self.tokens.type_scale.get(TypeRole::Label);
        let inner_w = (self.width - pad - pad).max(style.size);
        let lines = wrap_lines(why, &style, inner_w, self.text);
        let box_h = pad + pad + style.line_height * (lines.len().max(1) as f32);
        let y0 = self.y;
        let y1 = y0 + box_h;
        let k = self.next_key("res miss box");
        if self.visible(y0, y1) {
            let rect = Rect::new(self.left, y0, self.left + self.width, y1);
            let hair = self.tokens.stroke.get(StrokeRole::Hairline).max(1.0);
            self.b.rect(
                k,
                rect,
                &RectStyle::fill(self.ink(ColourRole::MissingFill))
                    .radius(self.tokens.radius.get(RadiusRole::Control))
                    .stroke(hair, self.ink(ColourRole::Hairline)),
            );
            let mut ly = y0 + pad;
            let miss_ink = self.ink(ColourRole::Missing);
            for line in &lines {
                let shaped = self.text.shape(line, &style, Some(inner_w));
                let lk = self.next_key("res miss line");
                self.b.text(lk, Point::new(self.left + pad, widget_core::ctx::baseline(ly, style.line_height, &shaped)), &shaped, miss_ink);
                ly += style.line_height;
            }
        }
        self.nodes.push(Node {
            key: k,
            parent: None,
            role: egui::accesskit::Role::Label,
            actionable: false,
            name: why.to_owned(),
            value: None,
            bounds: Rect::new(self.left, y0, self.left + self.width, y1),
        });
        self.y = y1 + self.tokens.space.get(SpaceRole::Xs);
    }

    fn kv_row(&mut self, label: &str, value: &str, value_colour: Color, note: Option<&str>, indent_px: f32) {
        let label_style = self.tokens.type_scale.get(TypeRole::Body);
        let val_style = self.tokens.type_scale.get(TypeRole::Data);
        let note_style = self.tokens.type_scale.get(TypeRole::Label);
        let gap = self.tokens.space.get(SpaceRole::Sm);
        let row_h = label_style.line_height.max(val_style.line_height);
        let y0 = self.y;
        let y1 = y0 + row_h;
        let val_shaped = self.text.shape(value, &val_style, None);
        let label_w = (self.width - indent_px - val_shaped.width - gap).max(label_style.size);
        let k = self.next_key("res kv");
        if self.visible(y0, y1) {
            let label_shaped = self.text.shape(label, &label_style, Some(label_w));
            self.b.text(k, Point::new(self.left + indent_px, widget_core::ctx::baseline(y0, row_h, &label_shaped)), &label_shaped, self.ink(ColourRole::TextSecondary));
            let vk = self.next_key("res kv val");
            self.b.text(vk, Point::new(self.left + self.width - val_shaped.width, widget_core::ctx::baseline(y0, row_h, &val_shaped)), &val_shaped, value_colour);
        }
        let mut total_y1 = y1;
        if let Some(note_text) = note {
            let note_w = (self.width - indent_px).max(note_style.size);
            let lines = wrap_lines(note_text, &note_style, note_w, self.text);
            let mut ny = y1;
            let quiet = self.ink(ColourRole::TextTertiary);
            for line in &lines {
                let ny1 = ny + note_style.line_height;
                if self.visible(ny, ny1) {
                    let shaped = self.text.shape(line, &note_style, Some(note_w));
                    let nk = self.next_key("res kv note");
                    self.b.text(nk, Point::new(self.left + indent_px, widget_core::ctx::baseline(ny, note_style.line_height, &shaped)), &shaped, quiet);
                }
                ny = ny1;
            }
            total_y1 = ny;
        }
        let spoken = match note {
            Some(n) => format!("{value} ({n})"),
            None => value.to_owned(),
        };
        self.nodes.push(Node {
            key: k,
            parent: None,
            role: egui::accesskit::Role::ListItem,
            actionable: false,
            name: label.to_owned(),
            value: Some(spoken),
            bounds: Rect::new(self.left + indent_px, y0, self.left + self.width, total_y1),
        });
        self.y = total_y1 + self.tokens.space.get(SpaceRole::Hair);
    }

    fn link_row(&mut self, kind: &str, title: &str, at: usize, focused: bool, indent_px: f32) {
        let start = self.y;
        let colour = self.ink(ColourRole::Accent);
        self.kv_row(kind, title, colour, None, indent_px);
        let rect = Rect::new(self.left + indent_px, start, self.left + self.width, self.y);
        if focused && self.visible(rect.y0, rect.y1) {
            let ring = self.tokens.stroke.get(StrokeRole::Focus);
            let k = self.next_key("res link focus");
            self.b.rect(k, rect, &RectStyle::fill(Color::TRANSPARENT).stroke(ring, self.ink(ColourRole::FocusRing)));
        }
        if let Some(node) = self.nodes.last_mut() {
            node.key = key(Hit::Link(at));
            node.role = egui::accesskit::Role::Link;
            node.actionable = true;
        }
        self.links.push((rect, at));
    }

    fn progress_bar(&mut self, fraction: Option<f32>, ticks: &[f32]) {
        let bar_h = self.tokens.space.get(SpaceRole::Sm);
        let r = self.tokens.radius.get(RadiusRole::Mark);
        let y0 = self.y;
        let y1 = y0 + bar_h;
        if self.visible(y0, y1) {
            let track = Rect::new(self.left, y0, self.left + self.width, y1);
            let tk = self.next_key("res track");
            self.b.rect(tk, track, &RectStyle::fill(self.ink(ColourRole::BarTrack)).radius(r));
            if let Some(frac) = fraction {
                let clamped = frac.clamp(0.0, 1.0);
                if clamped > 0.0 {
                    let fk = self.next_key("res fill");
                    self.b.rect(
                        fk,
                        Rect::new(self.left, y0, self.left + self.width * clamped, y1),
                        &RectStyle::fill(self.ink(ColourRole::Accent)).radius(r),
                    );
                }
            }
            let tick_w = self.tokens.stroke.get(StrokeRole::Hairline).max(1.0);
            let tick_col = self.ink(ColourRole::TextPrimary);
            for &t in ticks {
                if t > 0.0 && t < 1.0 {
                    let x = self.left + self.width * t;
                    let mk = self.next_key("res tick");
                    self.b.rect(mk, Rect::new(x, y0, x + tick_w, y1), &RectStyle::fill(tick_col));
                }
            }
        }
        self.y = y1 + self.tokens.space.get(SpaceRole::Sm);
    }

    fn hero(&mut self, art_handle: Option<&str>, short_label: &str, heading: &str, subtitle: &str, meta_lines: &[String]) {
        let tile = self.tokens.space.get(SpaceRole::Xxxl) + self.tokens.space.get(SpaceRole::Lg);
        let gap = self.tokens.space.get(SpaceRole::Md);
        let title_style = self.tokens.type_scale.get(TypeRole::Title);
        let sub_style = self.tokens.type_scale.get(TypeRole::Label);
        let text_left = self.left + tile + gap;
        let text_w = (self.width - tile - gap).max(title_style.size);
        let y0 = self.y;

        let art_rect = Rect::new(self.left, y0, self.left + tile, y0 + tile);
        let size = widget_data::art::pixels(art_rect);
        let art_rect = widget_data::art::snapped(art_rect);
        let found = art_handle.and_then(|handle| self.art.sprite(handle, size));
        if let (None, Some(handle)) = (found, art_handle) {
            self.wants.push((Arc::from(handle), size));
        }
        let sprite = found.filter(|&id| !self.art.placeholder(id));
        if self.visible(art_rect.y0, art_rect.y1) {
            let rad = self.tokens.radius.get(RadiusRole::Control);
            let hair = self.tokens.stroke.get(StrokeRole::Hairline).max(1.0);
            let bg_k = self.next_key("res art bg");
            self.b.rect(bg_k, art_rect, &RectStyle::fill(self.ink(ColourRole::FillControl)).radius(rad).stroke(hair, self.ink(ColourRole::GlassEdge)));
            if let Some(sprite_id) = sprite {
                let ak = self.next_key("res art img");
                let opaque = Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX);
                self.b.art(ak, art_rect, sprite_id, rad, opaque);
            } else {
                let ph_style = self.tokens.type_scale.get(TypeRole::Micro);
                let shaped = self.text.shape(short_label, &ph_style, None);
                let pk = self.next_key("res art ph");
                if shaped.width <= tile {
                    self.b.text(
                        pk,
                        Point::new(art_rect.x0 + half(tile - shaped.width), widget_core::ctx::baseline(art_rect.y0, tile, &shaped)),
                        &shaped,
                        self.ink(ColourRole::TextSecondary),
                    );
                }
            }
        }

        let mut ty = y0;
        let title_lines = wrap_lines(heading, &title_style, text_w, self.text);
        let tk_first = self.next_key("res hero title");
        for line in &title_lines {
            let ty1 = ty + title_style.line_height;
            if self.visible(ty, ty1) {
                let shaped = self.text.shape(line, &title_style, Some(text_w));
                let lk = self.next_key("res hero tl");
                self.b.text(lk, Point::new(text_left, widget_core::ctx::baseline(ty, title_style.line_height, &shaped)), &shaped, self.ink(ColourRole::TextPrimary));
            }
            ty = ty1;
        }
        self.nodes.push(Node {
            key: tk_first,
            parent: None,
            role: egui::accesskit::Role::Heading,
            actionable: false,
            name: heading.to_owned(),
            value: (!subtitle.is_empty()).then(|| subtitle.to_owned()),
            bounds: Rect::new(text_left, y0, text_left + text_w, ty),
        });

        if !subtitle.is_empty() {
            for line in wrap_lines(subtitle, &sub_style, text_w, self.text) {
                let ty1 = ty + sub_style.line_height;
                if self.visible(ty, ty1) {
                    let shaped = self.text.shape(&line, &sub_style, Some(text_w));
                    let lk = self.next_key("res hero sub");
                    self.b.text(lk, Point::new(text_left, widget_core::ctx::baseline(ty, sub_style.line_height, &shaped)), &shaped, self.ink(ColourRole::TextSecondary));
                }
                ty = ty1;
            }
        }
        for meta in meta_lines {
            for line in wrap_lines(meta, &sub_style, text_w, self.text) {
                let ty1 = ty + sub_style.line_height;
                if self.visible(ty, ty1) {
                    let shaped = self.text.shape(&line, &sub_style, Some(text_w));
                    let lk = self.next_key("res hero meta");
                    self.b.text(lk, Point::new(text_left, widget_core::ctx::baseline(ty, sub_style.line_height, &shaped)), &shaped, self.ink(ColourRole::TextTertiary));
                }
                ty = ty1;
            }
        }
        if sprite.is_some() {
            let note_style = self.tokens.type_scale.get(TypeRole::Micro);
            let ty1 = ty + note_style.line_height;
            if self.visible(ty, ty1) {
                let shaped = self.text.shape(ARTWORK_NOTE, &note_style, Some(text_w));
                let nk = self.next_key("res hero artnote");
                self.b.text(nk, Point::new(text_left, widget_core::ctx::baseline(ty, note_style.line_height, &shaped)), &shaped, self.ink(ColourRole::TextTertiary));
            }
            ty = ty1;
        }
        self.y = ty.max(art_rect.y1) + self.tokens.space.get(SpaceRole::Sm);
    }
}

fn grant_kind_label(kind: GrantKind) -> &'static str {
    match kind {
        GrantKind::Speed => "Speed Bonus",
        GrantKind::Cost => "Cost Reduction",
    }
}

fn text_state_display(state: &TextState, fallback: &str) -> String {
    match state {
        TextState::Known(s) | TextState::Partial { text: s, .. } => s.clone(),
        TextState::NotRecorded(_) => fallback.to_owned(),
    }
}

fn draw_slot(c: &mut Composer<'_>, detail: &SlotDetail, effects: &Effects, focus: Option<Hit>) {
    let primary = c.ink(ColourRole::TextPrimary);
    let secondary = c.ink(ColourRole::TextSecondary);
    let tertiary = c.ink(ColourRole::TextTertiary);
    let positive = c.ink(ColourRole::TextPositive);
    let negative = c.ink(ColourRole::TextNegative);
    let missing_ink = c.ink(ColourRole::Missing);
    let indent = c.tokens.space.get(SpaceRole::Xl);

    let heading = text_state_display(&detail.name, &format!("Slot {}", detail.slot_index + 1));
    let folder_part = detail.folder_name.as_ref().and_then(TextState::display_text);
    let subtitle = match folder_part {
        Some(f) => format!("{} · Slot {} · {f}", detail.holder_tag, detail.slot_index + 1),
        None => format!("{} · Slot {}", detail.holder_tag, detail.slot_index + 1),
    };
    let mut meta = vec![format!("As of {}", widget_data::date::format_date_time(detail.as_of_hour))];
    if detail.read_hour != detail.as_of_hour {
        meta.push(format!("Last sampled {}", widget_data::date::format_date_time(detail.read_hour)));
    }
    if let Some(started) = detail.started_after_hour {
        meta.push(format!("Started after {}", widget_data::date::format_date_time(started)));
    } else if let Some(first_obs) = detail.first_observed_hour {
        meta.push(format!("First observed {}", widget_data::date::format_date_time(first_obs)));
    }
    c.hero(detail.art_handle.as_deref(), &heading, &heading, &subtitle, &meta);

    c.section("Progress & Estimate");
    let frac = detail.progress_percent_thousandths.map(progress_fraction);
    c.progress_bar(frac, &[]);
    match detail.progress_percent_thousandths {
        Some(pct) => c.kv_row("Progress", &progress_text(pct), primary, None, 0.0),
        None => c.kv_row("Progress", DASH, missing_ink, None, 0.0),
    }
    match detail.remaining_days {
        Some(days) => {
            let label = if days == 1 { "1 day left".to_owned() } else { format!("{days} days left") };
            let source_note = detail.estimate_source.map(|src| match src {
                EstimateSource::Modifiers => "Computed from recorded speed modifiers",
                EstimateSource::FreshSpeed => "Computed from recorded slot research speed",
            });
            c.kv_row("Remaining", &label, primary, source_note, 0.0);
        }
        None => c.kv_row("Remaining", DASH, missing_ink, None, 0.0),
    }
    match detail.rate_raw {
        Some(rate) => c.kv_row("Daily Rate", &format!("{} / day", format_fixed5(rate, RATE_DECIMALS)), primary, None, 0.0),
        None => c.kv_row("Daily Rate", DASH, missing_ink, None, 0.0),
    }
    match detail.base_cost_raw {
        Some(cost) => c.kv_row("Base Cost", &format!("{} days", format_fixed5(cost, 1)), primary, None, 0.0),
        None => c.kv_row("Base Cost", DASH, missing_ink, None, 0.0),
    }
    match detail.saved_credit_raw {
        Some(credit) => {
            let detail_note = match (detail.banked_days_raw, detail.applied_days_raw) {
                (Some(banked), Some(applied)) if banked > 0 || applied > 0 => {
                    Some(format!("{} banked · {} applied", format_days_fixed5(banked), format_days_fixed5(applied)))
                }
                (Some(banked), None) if banked > 0 => Some(format!("{} banked", format_days_fixed5(banked))),
                _ => None,
            };
            c.kv_row("Saved Credit", &format_days_fixed5(credit), primary, detail_note.as_deref(), 0.0);
        }
        None => c.kv_row("Saved Credit", DASH, missing_ink, None, 0.0),
    }

    c.section("Speed Modifiers");
    match &detail.modifiers {
        Ok(mods) => draw_modifier_breakdown(c, mods, detail.penalty_raw, detail.ahead_days, detail.floored, primary, positive, negative, indent),
        Err(_) => c.missing(),
    }

    c.section("Applied Bonuses");
    match &detail.applied_bonuses {
        Ok(list) if list.is_empty() => c.wrapped("No research bonus is applied to this slot.", TypeRole::Label, secondary, 0.0),
        Ok(list) => {
            for bonus in list {
                let title = bonus.name.as_deref().or(bonus.token.as_deref()).unwrap_or("Research Bonus");
                let mut parts = Vec::new();
                if let Some(sp) = bonus.speed_bonus_raw {
                    parts.push(format!("{} speed", format_signed_percent_fixed5(sp)));
                }
                if let Some(ah) = bonus.ahead_reduction_years_raw {
                    parts.push(format!("-{} yr ahead", format_fixed5(ah, RATE_DECIMALS)));
                }
                if let Some(cr) = bonus.cost_reduction_raw {
                    parts.push(format!("-{} cost", format_percent_fixed5(cr)));
                }
                let summary = if parts.is_empty() { "Applied".to_owned() } else { parts.join(" · ") };
                c.kv_row(title, &summary, positive, None, 0.0);
            }
        }
        Err(_) => c.missing(),
    }

    c.section("Country Research Grants");
    if detail.grants.unavailable.is_some() {
        c.missing();
    } else if detail.grants.grants.is_empty() {
        c.wrapped("No country research grants recorded at this hour.", TypeRole::Label, secondary, 0.0);
    } else {
        for grant in &detail.grants.grants {
            draw_grant(c, grant, primary, positive, tertiary, indent);
        }
    }

    c.section("Technology Effects");
    match effects {
        Ok(shown) => draw_effects(c, shown, focus, primary, secondary),
        Err(_) => c.missing(),
    }
}

fn draw_effects(c: &mut Composer<'_>, shown: &app_details::details::projects::Shown, focus: Option<Hit>, primary: Color, secondary: Color) {
    let indent = c.tokens.space.get(SpaceRole::Md);
    for (at, row) in shown.rows.iter().enumerate() {
        if let Some(link) = shown.links.iter().position(|(row_at, _)| *row_at == at) {
            c.link_row(&row.label, &plain(&row.value), link, focus == Some(Hit::Link(link)), indent);
        } else if let widget_data::tooltip::TipValue::Partial { figure, .. } = &row.value {
            c.kv_row(&row.label, figure, secondary, None, indent);
        } else {
            c.wrapped(&row.label, TypeRole::Body, primary, indent);
        }
    }
}

fn plain(value: &widget_data::tooltip::TipValue) -> String {
    match value {
        widget_data::tooltip::TipValue::Text(text) | widget_data::tooltip::TipValue::Figure(text) => text.clone(),
        _ => DASH.to_owned(),
    }
}

#[expect(clippy::too_many_arguments, reason = "renders the modifier breakdown with ahead penalty, floor flag and theme colours")]
fn draw_modifier_breakdown(
    c: &mut Composer<'_>,
    mods: &ModifierBreakdown,
    penalty_raw: Option<i64>,
    ahead_days: Option<i64>,
    floored: bool,
    primary: Color,
    positive: Color,
    negative: Color,
    indent: f32,
) {
    let total_col = if mods.total_bonus_raw > 0 {
        positive
    } else if mods.total_bonus_raw < 0 {
        negative
    } else {
        primary
    };
    c.kv_row("Total Speed Bonus", &format_signed_percent_fixed5(mods.total_bonus_raw), total_col, None, 0.0);
    let penalty = penalty_raw.unwrap_or(0);
    let days_ahead = ahead_days.unwrap_or(0);
    if penalty != 0 || days_ahead > 0 {
        let note = (days_ahead > 0).then(|| format!("{days_ahead} days ahead of year {}", mods.year));
        c.kv_row("Ahead-of-time Penalty", &format!("-{}", format_percent_fixed5(penalty.abs())), negative, note.as_deref(), 0.0);
    }
    for comp in &mods.components {
        let col = if comp.raw > 0 {
            positive
        } else if comp.raw < 0 {
            negative
        } else {
            primary
        };
        c.kv_row(comp.kind.label(), &format_signed_percent_fixed5(comp.raw), col, None, 0.0);
        for src in &comp.sources {
            let src_label = src.name.as_deref().or(src.token.as_deref()).unwrap_or("Source");
            let src_col = if src.raw > 0 {
                positive
            } else if src.raw < 0 {
                negative
            } else {
                primary
            };
            c.kv_row(src_label, &format_signed_percent_fixed5(src.raw), src_col, None, indent);
        }
    }
    let floor_note = floored.then_some("Effective speed is clamped to this floor");
    c.kv_row("Minimum Speed Floor", &format_percent_fixed5(mods.minimum_speed_raw), primary, floor_note, 0.0);
}

fn draw_grant(c: &mut Composer<'_>, grant: &ResearchGrant, primary: Color, positive: Color, tertiary: Color, indent: f32) {
    let name = grant.name.as_deref().unwrap_or(if grant.token.is_empty() { "Research Grant" } else { grant.token.as_str() });
    let mut parts = vec![grant_kind_label(grant.kind).to_owned()];
    if let Some(sp) = grant.speed_bonus_raw {
        parts.push(format_signed_percent_fixed5(sp));
    }
    if let Some(ah) = grant.ahead_reduction_raw {
        parts.push(format!("-{} yr", format_fixed5(ah, RATE_DECIMALS)));
    }
    if let Some(cr) = grant.cost_reduction_raw {
        parts.push(format!("-{} cost", format_percent_fixed5(cr)));
    }
    let uses_note = match grant.active_claims {
        Some(claims) if claims > 0 => format!("{} uses ({claims} active)", grant.uses),
        _ => format!("{} uses", grant.uses),
    };
    c.kv_row(name, &parts.join(" · "), if grant.speed_bonus_raw.is_some() { positive } else { primary }, Some(&uses_note), 0.0);
    if !grant.technologies.is_empty() {
        let names: Vec<&str> = grant.technologies.iter().map(|t| t.name.as_deref().unwrap_or(t.token.as_str())).collect();
        c.wrapped(&format!("Technologies: {}", names.join(", ")), TypeRole::Label, tertiary, indent);
    }
    if !grant.categories.is_empty() {
        let names: Vec<&str> = grant.categories.iter().map(|t| t.name.as_deref().unwrap_or(t.token.as_str())).collect();
        c.wrapped(&format!("Categories: {}", names.join(", ")), TypeRole::Label, tertiary, indent);
    }
}

fn draw_doctrine(c: &mut Composer<'_>, detail: &DoctrineTrackDetail) {
    let primary = c.ink(ColourRole::TextPrimary);
    let secondary = c.ink(ColourRole::TextSecondary);
    let positive = c.ink(ColourRole::TextPositive);
    let warning = c.ink(ColourRole::TextWarning);
    let accent = c.ink(ColourRole::AccentInk);
    let missing_ink = c.ink(ColourRole::Missing);

    let heading = match &detail.sub_name {
        Some(state) => text_state_display(state, DASH),
        None => DASH.to_owned(),
    };
    let mut ctx_parts = vec![detail.holder_tag.clone()];
    if let Some(f) = detail.folder_name.display_text() {
        ctx_parts.push(f.to_owned());
    }
    if let Some(g) = detail.grand_name.as_ref().and_then(TextState::display_text) {
        ctx_parts.push(g.to_owned());
    }
    if let Some(t) = detail.track_name.display_text() {
        ctx_parts.push(t.to_owned());
    }
    let meta = vec![format!("As of {}", widget_data::date::format_date_time(detail.as_of_hour))];
    c.hero(detail.art_handle.as_deref(), &heading, &heading, &ctx_parts.join(" · "), &meta);

    c.section("Mastery");
    let ceiling = detail.ceiling_fixed5.as_ref().ok().copied().flatten();
    let frac = match (&detail.mastery_fixed5, ceiling) {
        (Ok(m), Some(ceil)) if ceil > 0 => Some((*m as f32) / (ceil as f32)),
        _ => None,
    };
    let ticks: Vec<f32> = match (&detail.steps, ceiling) {
        (Ok(steps), Some(ceil)) if ceil > 0 => steps
            .iter()
            .filter_map(|s| s.cumulative_fixed5.as_ref().ok().copied().map(|at| (at as f32) / (ceil as f32)))
            .collect(),
        _ => Vec::new(),
    };
    c.progress_bar(frac, &ticks);

    match (&detail.mastery_fixed5, &detail.ceiling_fixed5) {
        (Ok(m), Ok(Some(ceil))) => c.kv_row("Mastery", &format!("{} / {}", format_mastery_fixed5(*m), format_mastery_fixed5(*ceil)), primary, None, 0.0),
        (Ok(m), Ok(None)) => c.kv_row("Mastery", &format_mastery_fixed5(*m), primary, None, 0.0),
        (Ok(m), Err(_)) => c.kv_row("Mastery", &format_mastery_fixed5(*m), primary, None, 0.0),
        (Err(_), _) => c.kv_row("Mastery", DASH, missing_ink, None, 0.0),
    }
    match (&detail.unlocked_count, &detail.steps) {
        (Ok(u), Ok(steps)) => c.kv_row("Unlocked Steps", &format!("{u} of {}", steps.len()), primary, None, 0.0),
        (Ok(u), Err(_)) => c.kv_row("Unlocked Steps", &u.to_string(), primary, None, 0.0),
        (Err(_), _) => c.kv_row("Unlocked Steps", DASH, missing_ink, None, 0.0),
    }
    match &detail.remaining_for_next_fixed5 {
        Ok(Some(rem)) => c.kv_row("Next step needs", &format!("{} more mastery", format_mastery_fixed5(*rem)), primary, None, 0.0),
        Ok(None) => c.kv_row("Next Step", "All steps unlocked", positive, None, 0.0),
        Err(_) => c.kv_row("Next Step", DASH, missing_ink, None, 0.0),
    }
    match &detail.effective_daily_fixed5 {
        Ok(eff) => {
            let sign = if *eff > 0 { "+" } else { "" };
            let col = if *eff > 0 { positive } else { primary };
            c.kv_row("Effective Daily Gain", &format!("{sign}{} / day", format_mastery_fixed5(*eff)), col, None, 0.0);
        }
        Err(_) => c.kv_row("Effective Daily Gain", DASH, missing_ink, None, 0.0),
    }
    match &detail.daily_fixed5 {
        Ok(daily) => {
            let sign = if *daily > 0 { "+" } else { "" };
            c.kv_row("Units’ Daily Gain", &format!("{sign}{} / day", format_mastery_fixed5(*daily)), primary, None, 0.0);
        }
        Err(_) => c.kv_row("Units’ Daily Gain", DASH, missing_ink, None, 0.0),
    }
    match &detail.bank_fixed5 {
        Ok(bank) => c.kv_row("Banked Mastery", &format_mastery_fixed5(*bank), primary, None, 0.0),
        Err(_) => c.kv_row("Banked Mastery", DASH, missing_ink, None, 0.0),
    }

    c.section("Mastery Steps");
    match &detail.steps {
        Err(_) => c.missing(),
        Ok(steps) => {
            for step in steps {
                let step_name = text_state_display(&step.name, DASH);
                let label = format!("Step {} · {step_name}", step.ordinal + 1);
                let (status_word, status_col) = match &step.status {
                    StepStatus::Unlocked => ("Unlocked", positive),
                    StepStatus::Next => ("Next", accent),
                    StepStatus::Locked => ("Locked", secondary),
                    StepStatus::Unknown(_) => (DASH, warning),
                };
                let threshold = step.cumulative_fixed5.as_ref().map_or_else(|_| DASH.to_owned(), |at| format_mastery_fixed5(*at));
                c.kv_row(&label, &format!("{status_word} · {threshold}"), status_col, None, 0.0);
            }
        }
    }
    c.section("Rewards");
    c.missing();
}

pub fn lay(held: &Held, scroll: f32, size: (f32, f32), ppp: f32, tokens: &Tokens, text: &dyn TextMeasure, art: &dyn ArtAtlas) -> (scene_marks::Build, Laid) {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let (w, h) = size;
    let header = HEADER * ppp;
    let pad = tokens.space.get(SpaceRole::Md);
    let panel_r = tokens.radius.get(RadiusRole::Panel);
    let hair = tokens.stroke.get(StrokeRole::Hairline).max(1.0);
    let focus_w = tokens.stroke.get(StrokeRole::Focus);
    let scroll_w = tokens.space.get(SpaceRole::Xs);

    let mut b = SceneBuilder::new();
    let mut hits = Vec::new();
    let mut nodes = Vec::new();

    b.rect(
        Key::of("research panel"),
        Rect::new(0.0, 0.0, w, h),
        &RectStyle::fill(ink(ColourRole::GlassPanelFlat)).radius(panel_r).stroke(hair, ink(ColourRole::HairlineStrong)),
    );
    b.rect(
        Key::of("research header"),
        Rect::new(0.0, 0.0, w, header),
        &RectStyle::fill(ink(ColourRole::FillControl)).radius(panel_r),
    );
    let close = Rect::new(w - header, 0.0, w, header);
    let title_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let title_room = (close.x0 - pad - pad).max(0.0);
    let shaped_title = text.shape(&held.title, &title_style, Some(title_room));
    b.text(
        key(Hit::Title),
        Point::new(pad, widget_core::ctx::baseline(0.0, header, &shaped_title)),
        &shaped_title,
        ink(ColourRole::TextPrimary),
    );
    if held.focus == Some(Hit::Close) {
        b.rect(
            Key::of("research close focus"),
            close,
            &RectStyle::fill(ink(ColourRole::FillControlHover)).stroke(focus_w, ink(ColourRole::FocusRing)),
        );
    }
    let cross = text.shape("×", &title_style, None);
    b.text(
        key(Hit::Close),
        Point::new(close.x0 + half(close.width() - cross.width), widget_core::ctx::baseline(0.0, header, &cross)),
        &cross,
        ink(ColourRole::TextSecondary),
    );
    nodes.push(Node {
        key: key(Hit::Title),
        parent: None,
        role: egui::accesskit::Role::Label,
        actionable: false,
        name: held.title.clone(),
        value: None,
        bounds: Rect::new(0.0, 0.0, close.x0, header),
    });
    nodes.push(Node {
        key: key(Hit::Close),
        parent: None,
        role: egui::accesskit::Role::Button,
        actionable: true,
        name: CLOSE.to_owned(),
        value: None,
        bounds: close,
    });
    hits.push((Rect::new(0.0, 0.0, close.x0, header), Hit::Title));
    hits.push((close, Hit::Close));

    let body = Rect::new(0.0, header, w, (h - pad).max(header));
    hits.push((body, Hit::Body));
    let clip = b.clip(body);
    b.set_clip(clip);

    let start_y = body.y0 + pad - scroll;
    let inner_w = (w - pad - pad - scroll_w - tokens.space.get(SpaceRole::Xs)).max(0.0);
    let mut composer = Composer {
        b: &mut b,
        tokens,
        text,
        art,
        nodes: &mut nodes,
        body,
        left: pad,
        width: inner_w,
        y: start_y,
        seq: 0,
        links: Vec::new(),
        wants: Vec::new(),
    };

    match &held.data {
        LoadState::Wanted | LoadState::Asked => {
            composer.wrapped(BUSY, TypeRole::Body, ink(ColourRole::TextSecondary), 0.0);
        }
        LoadState::Failed(Missing::Gap { first, last }) => {
            composer.wrapped(&format!("{RECORDING_GAP} · {} – {}", widget_data::date::format_date_time(*first), widget_data::date::format_date_time(*last)), TypeRole::Body, ink(ColourRole::Missing), 0.0);
        }
        LoadState::Failed(Missing::Refused(_)) => composer.missing(),
        LoadState::Ready(Data::Slot(detail, effects)) => draw_slot(&mut composer, detail, effects, held.focus),
        LoadState::Ready(Data::Doctrine(detail)) => draw_doctrine(&mut composer, detail),
    }

    let links = std::mem::take(&mut composer.links);
    let wants = std::mem::take(&mut composer.wants);
    let content = (composer.y - start_y + pad + pad).max(0.0);
    for (rect, at) in links {
        if let Some(rect) = meet(rect, body) {
            hits.push((rect, Hit::Link(at)));
        }
    }
    let body_h = body.height();
    if content > body_h && body_h > 0.0 {
        let thumb_h = (body_h * (body_h / content)).max(tokens.space.get(SpaceRole::Xxl)).min(body_h);
        let max_scroll = (content - body_h).max(1.0);
        let ratio = (scroll / max_scroll).clamp(0.0, 1.0);
        let ty = body.y0 + ratio * (body_h - thumb_h);
        let tx = w - tokens.space.get(SpaceRole::Xs) - scroll_w;
        b.rect(
            Key::of("research scrollbar"),
            Rect::new(tx, ty, tx + scroll_w, ty + thumb_h),
            &RectStyle::fill(ink(ColourRole::HairlineStrong)).radius(tokens.radius.get(RadiusRole::Round)),
        );
    }

    b.set_clip(scene_marks::ClipId::WIDGET);
    (b.finish(), Laid { hits, nodes, body, content, wants })
}
