use std::f32::consts::{FRAC_PI_2, PI};
use std::hash::Hash;

use scene_marks::{Color, GlassSource, Key, Node, Point, RadialStyle, Reach, Rect, RectStyle, Role, ShapedText};
use scene_style::{FrameStyle, GlassSurface, PanelStyle, RadiusRole, TypeRole};
use widget_core::art::{self, art};
use widget_core::ctx::{Ctx, baseline, mix};
use widget_core::frame::{
    CountryChip, Exported, Form, FrameContent, FrameControl, FrameImpl, FrameLayout, Lights, Look, Mark, Placed, READING, TimeChip, shown_title,
};
use widget_core::icons::{self, Icon};
use widget_core::out::{Out, Pulse, Target};
use widget_core::paint::hover_still;
use widget_core::states;

pub fn install() {
    widget_core::frame::register(FrameImpl {
        layout,
        marks: marks_erased,
        lights,
        ring: key_ring,
        tag: art_tag,
        foot_word,
        rail: scroll_rail,
    });
}

fn scroll_rail(key: Key, (track, thumb): (Rect, Rect), cx: &Ctx<'_>, out: &mut Out<()>) {
    let f = &cx.styles.frame;
    let radius = f32::midpoint(f.rail_width, 0.0);
    let (rail, mark) = (cx.ink(f.rail_track), cx.ink(f.rail_mark));
    out.b.rect(key.child("track"), track, &RectStyle::fill(rail).radius(radius));
    out.b.rect(key.child("thumb"), thumb, &RectStyle::fill(mark).radius(radius));
}

fn foot_word(key: Key, at: Point, text: &ShapedText, cx: &Ctx<'_>, out: &mut Out<()>) {
    out.b.text(key, at, text, cx.ink(cx.styles.frame.foot_ink));
}

fn art_tag(key: Key, rect: Rect, tag: &str, cx: &Ctx<'_>, out: &mut Out<()>) {
    let st = &cx.styles.missing;
    let text = cx.shape(tag, st.tag_font, None);
    if text.width <= rect.width() + st.gap {
        let x = (rect.x0 + f32::midpoint(rect.width(), -text.width)).round();
        out.b.text(key, Point::new(x, baseline(rect.y0, rect.height(), &text)), &text, cx.ink(st.tag_ink));
    }
}

fn key_ring(l: &FrameLayout, stop: widget_core::frame::KeyStop, at: Option<Rect>, cx: &Ctx<'_>, out: &mut Out<()>) {
    use widget_core::frame::KeyStop;
    let chip = cx.radius(RadiusRole::Chip);
    let (rect, radius, inset) = match stop {
        KeyStop::Panel => (Rect::new(0.0, 0.0, l.width, l.height), cx.radius(cx.styles.frame.panel_radius), true),
        KeyStop::Control(FrameControl::Back) => match l.back_rect() {
            Some(rect) if l.back_disc.is_some() => (rect, f32::midpoint(rect.height(), 0.0), true),
            Some(rect) => (rect, chip, false),
            None => return,
        },
        KeyStop::Control(control) => match l.measure.iter().chain(&l.controls).find(|placed| placed.control == control) {
            Some(placed) => (placed.rect, chip, false),
            None => return,
        },
        KeyStop::Body(_) => match at {
            Some(rect) => (rect, chip, false),
            None => return,
        },
    };
    let paint = scene_controls::paint::Paint { c: &cx.styles.chrome, tokens: cx.tokens, scale: 1.0, opacity: 1.0 };
    scene_controls::paint::ring(&mut out.b, &paint, Key::of(("frame", "key focus")), rect, radius, inset);
}

fn marks_erased(content: &FrameContent, l: &FrameLayout, hover: Option<FrameControl>, lit: bool, reduced: bool, cx: &Ctx<'_>, out: &mut Out<()>) {
    marks(content, l, hover, lit, reduced, cx, out);
}

fn lights(content: &FrameContent, l: &FrameLayout, lights: Lights, cx: &Ctx<'_>, out: &mut Out<()>) {
    if content.pane || content.exported.is_some() {
        return;
    }
    let f = &cx.styles.frame;
    let chip = scene_controls::chip::widget(cx.tokens, f).radius;
    if lights.lit {
        let key = Key::of(("frame", "lit edge"));
        hover_still(out, key, cx);
        let edge = RectStyle::fill(Color::TRANSPARENT).radius(cx.radius(f.panel_radius)).stroke(cx.hairline(), cx.ink(f.panel_lit_edge));
        out.b.rect(key, Rect::new(0.0, 0.0, l.width, l.height), &edge);
    }
    let controls = || l.measure.iter().chain(&l.controls).map(|placed| (placed.control, placed.rect));
    let used = controls().filter(|(control, _)| changing(content, l, *control).is_some()).map(|(control, rect)| (control, rect, true));
    let pointed = l.grip.map(|rect| (FrameControl::Grip, rect)).into_iter().chain(controls()).filter(|(control, _)| lights.hover == Some(*control) && changing(content, l, *control).is_none()).map(|(control, rect)| (control, rect, lights.pressed));
    for (control, rect, pressed) in used.chain(pointed) {
        let still = control == FrameControl::Time && content.time.is_some_and(TimeChip::is_static);
        if !still {
            let key = Key::of(("frame", "lit", control));
            hover_still(out, key, cx);
            let band = match (control, pressed) {
                (_, true) => f.menu_press_band,
                (FrameControl::Grip, false) => f.grip_hover_band,
                _ => f.menu_hover_band,
            };
            out.b.rect(key, rect, &RectStyle::fill(cx.ink(band)).radius(chip.min(f32::midpoint(rect.height().min(rect.width()), 0.0))));
        }
    }
    out.b.set_slot(scene_marks::SlotId::NONE);
}

fn changing<'a>(content: &'a FrameContent, l: &FrameLayout, control: FrameControl) -> Option<&'a str> {
    let placed = |control: FrameControl| l.measure.iter().chain(&l.controls).any(|placed| placed.control == control);
    content.changing.iter().find(|changing| changing.control == control || control == FrameControl::Menu && !placed(changing.control)).map(|changing| &*changing.text)
}

fn turning_mark<T: Hash + Clone>(out: &mut Out<T>, cx: &Ctx<'_>, key: Key, within: Rect, reduced: bool) {
    let f = &cx.styles.frame;
    let outer = f32::midpoint(f.spinner_size.min(within.height()), 0.0);
    let turn = if reduced { 0.0 } else { widget_core::pose::seconds(f.spinner_turn_ms) };
    out.b.turning_arc(key.child("spinner"), within.centre(), (outer - f.spinner_stroke, outer), PI + FRAC_PI_2, turn, cx.ink(f.spinner_mark));
}

fn chip_chevron<T: Hash + Clone>(out: &mut Out<T>, cx: &Ctx<'_>, m: &scene_controls::chip::Metrics, key: Key, (left, centre_y): (f32, f32), turning: Option<bool>) {
    let rect = Rect::from_size(left, (centre_y - f32::midpoint(m.chevron, 0.0)).round(), m.chevron, m.chevron);
    if let Some(reduced) = turning {
        turning_mark(out, cx, key, rect, reduced);
        return;
    }
    icons::draw(out, key.child("chevron"), rect, Icon::ChevronDown, cx.ink(m.chevron_ink));
}

fn time_date(t: &TimeChip, form: Form) -> Option<(String, i32)> {
    match (form, t.unwrapped()) {
        (Form::Full, TimeChip::Reading { hour, .. }) if widget_core::date::date_parts(hour).is_some() => Some((format!("{READING} \u{b7} "), hour)),
        _ => None,
    }
}

fn time_text(t: &TimeChip, window: Option<&str>, form: Form) -> String {
    match (form, t.unwrapped(), window) {
        (Form::Icon, ..) => String::new(),
        (Form::Compact, ..) => t.compact_label(),
        (_, TimeChip::Live { .. }, Some(window)) => window.to_owned(),
        (Form::Full, ..) => t.label(),
    }
}


fn country_icon(c: &CountryChip) -> Option<Icon> {
    c.art.as_ref().and_then(|a| Icon::from_handle(&a.handle))
}

fn country_art_size(c: &CountryChip, form: Form, cx: &Ctx<'_>) -> Option<(f32, f32)> {
    let f = &cx.styles.frame;
    let chip_slot = scene_controls::chip::widget(cx.tokens, f);
    if country_icon(c).is_some() {
        Some((chip_slot.glyph, chip_slot.glyph))
    } else if c.art.as_ref().is_some_and(|a| form == Form::Full || !widget_core::art::missing(a, cx)) {
        Some(chip_slot.flag)
    } else {
        None
    }
}

fn mark_size(mark: Mark, f: &FrameStyle) -> f32 {
    match mark {
        Mark::Dot => f.live_dot_size,
        Mark::Glyph(_) => f.time_icon_size,
        Mark::LiveClock => f.time_icon_size + f32::midpoint(f.live_dot_size, 0.0),
        Mark::Spinner => f.spinner_size,
        Mark::None => 0.0,
    }
}

fn mark_slot(t: &TimeChip, busy: bool, form: Form, f: &FrameStyle) -> f32 {
    let rest = mark_size(t.mark_in(false, form), f);
    if busy && rest > 0.0 { rest } else { mark_size(t.mark_in(busy, form), f) }
}

struct Measure<'a, 'b> {
    cx: &'a Ctx<'b>,
}

impl Measure<'_, '_> {
    fn w(&self, text: &str, role: TypeRole) -> f32 {
        self.cx.text.width(text, &self.cx.ty(role))
    }

    fn country(&self, c: &CountryChip, form: Form) -> f32 {
        let f = &self.cx.styles.frame;
        let chip_slot = scene_controls::chip::widget(self.cx.tokens, f);
        let art = country_art_size(c, form, self.cx).or_else(|| (form == Form::Icon).then_some((chip_slot.glyph, chip_slot.glyph)));
        if form != Form::Full && let Some((aw, _)) = art {
            return match c.shown.or(c.count) {
                Some(n) => (f.country_pad_left + aw + f.country_gap + self.w(&n.to_string(), chip_slot.font) + f.country_chevron_gap + chip_slot.chevron + f.country_compact_pad_right).ceil(),
                None => (f.country_pad_left + aw + f.country_pad_left).max(f.menu_width).ceil(),
            };
        }
        let pad_l = if art.is_some() { f.country_pad_left } else { chip_slot.pad_left };
        let art_w = art.map_or(0.0, |(w, _)| w + f.country_gap);
        (pad_l + art_w + self.w(&c.label, chip_slot.font) + f.country_chevron_gap + chip_slot.chevron + f.country_pad_right).ceil()
    }

    fn view_menu(&self, label: &str, form: Form) -> f32 {
        let f = &self.cx.styles.frame;
        let chip_slot = scene_controls::chip::widget(self.cx.tokens, f);
        if form == Form::Icon {
            return f.menu_width;
        }
        (chip_slot.pad_left + self.w(label, chip_slot.font) + chip_slot.gap + chip_slot.chevron + chip_slot.pad_right).ceil()
    }

    fn measure_chrome(&self) -> f32 {
        let f = &self.cx.styles.frame;
        let chip_slot = scene_controls::chip::widget(self.cx.tokens, f);
        f.measure_pad_x + f.measure_gap + chip_slot.chevron + f.measure_pad_x
    }

    fn measure(&self, label: &str, stage: &Stage, content: &FrameContent) -> f32 {
        let f = &self.cx.styles.frame;
        let chip = scene_controls::chip::widget(self.cx.tokens, f);
        let inner = match stage.view {
            Form::Icon if content.measure_flag.is_some() => return (f.measure_pad_x + f.chip_flag_w + f.measure_pad_x).ceil(),
            Form::Icon => return f.menu_width,
            _ if content.measure_flag.is_some() => f.chip_flag_w + f.country_gap + self.w(label, chip.font),
            _ if content.back.is_some() && stage.kind >= DropStage::Compact => f.drilled_measure_width.min(self.w(label, chip.font)),
            _ => self.w(label, chip.font),
        };
        (self.measure_chrome() + inner).ceil()
    }

    fn time_label(&self, t: &TimeChip, label: &str, form: Form) -> f32 {
        let f = &self.cx.styles.frame;
        match time_date(t, form) {
            Some((lead, hour)) => self.w(&lead, f.time_font) + states::slotted_date(hour, true, f.time_font, self.cx, None).width,
            None => self.w(label, f.time_font),
        }
    }

    fn time(&self, t: &TimeChip, window: Option<&str>, form: Form, busy: bool) -> f32 {
        let f = &self.cx.styles.frame;
        let chip_slot = scene_controls::chip::widget(self.cx.tokens, f);
        let label = time_text(t, window, form);
        if t.is_static() {
            if form != Form::Full && label.is_empty() {
                return chip_slot.height;
            }
            let mut parts: Vec<f32> = Vec::new();
            let ms = mark_slot(t, busy, form, f);
            if ms > 0.0 {
                parts.push(ms);
            }
            if !label.is_empty() {
                parts.push(self.time_label(t, &label, form));
            }
            let gaps = parts.len().saturating_sub(1) as f32 * f.time_gap;
            return (f.time_gap + parts.iter().sum::<f32>() + gaps + f.time_gap).ceil();
        }
        if label.is_empty() {
            return f.menu_width;
        }
        let mut parts: Vec<f32> = Vec::new();
        let ms = mark_slot(t, busy, form, f);
        if ms > 0.0 {
            parts.push(ms);
        }
        parts.push(self.time_label(t, &label, form));
        parts.push(chip_slot.chevron);
        let gaps = parts.len().saturating_sub(1) as f32 * f.time_gap;
        (f.time_pad_left + parts.iter().sum::<f32>() + gaps + f.time_pad_right).ceil()
    }
}

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DropStage {
    Full = 0,
    NoSummary,
    Compact,
    Tight,
    ViewIcon,
    Icons,
}

#[derive(Clone, Copy)]
struct Stage {
    kind: DropStage,
    summary: bool,
    country: Form,
    time: Form,
    view: Form,
}

const FULL: Stage = Stage { kind: DropStage::Full, summary: true, country: Form::Full, time: Form::Full, view: Form::Full };

pub fn layout(content: &FrameContent, width: f32, height: f32, show_summary: bool, cx: &Ctx<'_>) -> FrameLayout {
    if let Some(shown) = content.exported.or(content.pane.then_some(Exported { title: true, country: false })) {
        return exported_layout(content, shown, width, height, cx);
    }
    let f = &cx.styles.frame;
    let narrow = width < f.fold_time_width && (content.time.is_some() || expand_of(content).is_some());
    let base = if narrow { FrameContent { time: None, expand: None, ..content.clone() } } else { content.clone() };
    let whole = shown_title(content);
    let short = content.short.as_deref().filter(|s| !s.is_empty() && *s != whole && content.back.is_none());
    let mut last = None;
    for title in std::iter::once(whole.as_str()).chain(short) {
        let title_w = cx.text.width(title, &cx.ty(f.title_font));
        for (at, shown) in folds(&base).into_iter().enumerate() {
            if let Some(st) = stage(&shown, width, show_summary, title_w, at > 0, cx) {
                return folded(laid(&shown, (title, title != whole), st, width, height, show_summary, cx), content, &shown);
            }
            last = Some((title, shown));
        }
    }
    let (title, shown) = last.expect("a header always has its own content to lay out");
    let st = ladder(width, shown.back.is_some(), false, cx).last().copied().unwrap_or(FULL);
    folded(laid(&shown, (title, title != whole), st, width, height, show_summary, cx), content, &shown)
}

fn folds(content: &FrameContent) -> Vec<FrameContent> {
    let steps: [(bool, fn(&mut FrameContent)); 5] = [
        (content.measure.is_some(), |c| c.measure = None),
        (content.views.as_ref().is_some_and(|v| v.choices.len() > 1), |c| c.views = None),
        (content.icon.is_some() && content.back.is_none(), |c| c.icon = None),
        (content.time.is_some(), |c| c.time = None),
        (content.country.is_some(), |c| c.country = None),
    ];
    let mut shown = content.clone();
    let mut out = vec![shown.clone()];
    for (applies, fold) in steps {
        if applies {
            fold(&mut shown);
            out.push(shown.clone());
        }
    }
    out
}

fn folded(mut l: FrameLayout, content: &FrameContent, shown: &FrameContent) -> FrameLayout {
    let views = |c: &FrameContent| c.views.as_ref().is_some_and(|v| v.choices.len() > 1);
    let gone = [
        (views(content) && !views(shown), FrameControl::ViewMenu),
        (content.time.is_some() && shown.time.is_none(), FrameControl::Time),
        (expand_of(content).is_some() && expand_of(shown).is_none(), FrameControl::Expand),
        (content.country.is_some() && shown.country.is_none(), FrameControl::Country),
        (content.measure.is_some() && shown.measure.is_none(), FrameControl::Measure),
    ];
    l.folded = gone.into_iter().filter_map(|(gone, control)| gone.then_some(control)).collect();
    l
}

fn country_form(c: &CountryChip, form: Form) -> Form {
    let top = country_icon(c).is_some() && c.shown.or(c.count).is_some();
    if top && form == Form::Full { Form::Compact } else { form }
}

fn time_form(content: &FrameContent, form: Form) -> Form {
    let live = content.time.is_some_and(|t| matches!(t.unwrapped(), TimeChip::Live { .. }));
    if live && content.window.is_none() { Form::Icon } else { form }
}

fn expand_of(content: &FrameContent) -> Option<widget_core::Expand> {
    content.expand.filter(|_| !content.editing && content.exported.is_none())
}

fn ladder(width: f32, drilled: bool, live_compact: bool, cx: &Ctx<'_>) -> Vec<Stage> {
    let f = &cx.styles.frame;
    let live_time = if live_compact { Form::Compact } else { Form::Full };
    let no_summary = Stage { kind: DropStage::NoSummary, summary: false, time: live_time, ..FULL };
    let compact = Stage { kind: DropStage::Compact, country: Form::Compact, ..no_summary };
    let tight = Stage { kind: DropStage::Tight, time: Form::Compact, ..compact };
    let view_icon = Stage { kind: DropStage::ViewIcon, view: Form::Icon, ..tight };
    let icons = Stage { kind: DropStage::Icons, country: Form::Icon, time: Form::Icon, ..view_icon };
    let floor = if width < f.compact_width {
        DropStage::Icons
    } else if drilled && width < f.drilled_flag_width {
        DropStage::Compact
    } else {
        DropStage::Full
    };
    [FULL, no_summary, compact, tight, view_icon, icons].into_iter().filter(|s| s.kind >= floor).collect()
}

fn stage(content: &FrameContent, width: f32, show_summary: bool, title_w: f32, folding: bool, cx: &Ctx<'_>) -> Option<Stage> {
    let f = &cx.styles.frame;
    let m = Measure { cx };
    let has_views = content.views.as_ref().is_some_and(|v| v.choices.len() > 1);
    let has_summary = show_summary && content.summary.as_deref().is_some_and(|s| !s.is_empty());
    let live_compact = content.time.is_some_and(|t| matches!(t.unwrapped(), TimeChip::Live { .. } | TimeChip::Reading { spinner: true, .. }));
    let drilled = content.back.is_some();
    let grip_w = if content.editing { f.grip_width } else { 0.0 };
    let has_icon = (f.show_icon && content.icon.is_some()) || drilled;
    let icon_w = if has_icon { f.icon_size } else { 0.0 };
    let summary_w = content.summary.as_deref().filter(|_| has_summary).map_or(0.0, |s| m.w(s, f.summary_font));
    let country_w = |form: Form| content.country.as_ref().map_or(0.0, |c| m.country(c, country_form(c, form)));
    let view_w = |form: Form| content.views.as_ref().filter(|_| has_views).map_or(0.0, |v| m.view_menu(v.choices.get(usize::from(v.current)).map_or("", String::as_str), form));
    let time_w = |form: Form| content.time.as_ref().map_or(0.0, |t| m.time(t, content.window.as_deref(), time_form(content, form), content.time_busy()));
    let expand = expand_of(content);
    let expand_w = if expand.is_some() { f.menu_width } else { 0.0 };
    let fits = |s: &Stage| {
        let tight = s.kind >= DropStage::Tight;
        let (pads, gap, control_gap) = if tight { (f.tight_pad_left + f.tight_pad_right, f.tight_gap, f.tight_control_gap) } else { (f.header_pad_left + f.header_pad_right, f.title_gap, f.control_gap) };
        let right_count = usize::from(content.country.is_some()) + usize::from(has_views) + usize::from(content.time.is_some()) + usize::from(expand.is_some()) + 1;
        let leading = (usize::from(content.editing) + usize::from(has_icon)) as f32 * gap;
        let controls_gaps = right_count.saturating_sub(1) as f32 * control_gap;
        let summary = if s.summary && has_summary { gap + summary_w } else { 0.0 };
        let measure = content.measure.as_deref().map_or(0.0, |label| m.measure(label, s, content) + control_gap);
        let used = grip_w + icon_w + f.menu_width + expand_w + leading + gap + controls_gaps + summary + title_w + measure + view_w(s.view) + country_w(s.country) + time_w(s.time);
        used <= (width - pads).max(0.0) + f.fit_slack
    };
    let forms = ladder(width, drilled, live_compact, cx);
    let narrowest = forms.last().copied();
    if folding {
        return narrowest.filter(fits);
    }
    forms.into_iter().filter(|s| s.kind != DropStage::NoSummary || has_summary).find(fits)
}

fn laid(content: &FrameContent, (shown, short): (&str, bool), st: Stage, width: f32, height: f32, show_summary: bool, cx: &Ctx<'_>) -> FrameLayout {
    let f = &cx.styles.frame;
    let chip_slot = scene_controls::chip::widget(cx.tokens, f);
    let m = Measure { cx };
    let header = Rect::new(0.0, 0.0, width, f.header_height);
    let drilled = content.back.is_some();
    let has_icon = (f.show_icon && content.icon.is_some()) || drilled;
    let has_views = content.views.as_ref().is_some_and(|v| v.choices.len() > 1);
    let expand = expand_of(content);

    let tight = st.kind >= DropStage::Tight;
    let pad_left = if tight { f.tight_pad_left } else { f.header_pad_left };
    let pad_right = if tight { f.tight_pad_right } else { f.header_pad_right };
    let header_gap = if tight { f.tight_gap } else { f.title_gap };
    let control_gap = if tight { f.tight_control_gap } else { f.control_gap };

    let mut left = pad_left;
    let grip = content.editing.then(|| {
        let r = Rect::from_size(left, (header.centre().y - f32::midpoint(f.grip_height, 0.0)).round(), f.grip_width, f.grip_height).round();
        left = r.x1 + header_gap;
        r
    });
    let slot = has_icon.then(|| {
        let r = Rect::from_size(left, (header.centre().y - f32::midpoint(f.icon_size, 0.0)).round(), f.icon_size, f.icon_size).round();
        left = r.x1 + header_gap;
        r
    });
    let icon = slot.filter(|_| !drilled && content.icon.is_some());
    let back = slot.filter(|_| drilled).map(|r| r.centred(f.back_size, f.back_size).round());

    let country_item = content.country.as_ref().map(|c| (FrameControl::Country, m.country(c, country_form(c, st.country))));
    let view_item = content.views.as_ref().filter(|_| has_views).map(|v| (FrameControl::ViewMenu, m.view_menu(v.choices.get(usize::from(v.current)).map_or("", String::as_str), st.view)));
    let time_item = content.time.as_ref().map(|t| (FrameControl::Time, m.time(t, content.window.as_deref(), time_form(content, st.time), content.time_busy())));
    let ordered = match f.controls_order {
        scene_style::FrameControlsOrder::CountryViewTime => [country_item, view_item, time_item],
        scene_style::FrameControlsOrder::ViewCountryTime => [view_item, country_item, time_item],
        scene_style::FrameControlsOrder::TimeViewCountry => [time_item, view_item, country_item],
    };
    let mut placed_widths: Vec<(FrameControl, f32)> = ordered.into_iter().flatten().collect();
    if expand.is_some() {
        placed_widths.push((FrameControl::Expand, f.menu_width));
    }
    placed_widths.push((FrameControl::Menu, f.menu_width));

    let chip_top = (header.centre().y - f32::midpoint(chip_slot.height, 0.0)).round();
    let menu_top = (header.centre().y - f32::midpoint(f.menu_height, 0.0)).round();
    let mut x = width - pad_right;
    let mut controls = Vec::new();
    for (control, w) in placed_widths.iter().rev() {
        let rect = if matches!(control, FrameControl::Menu | FrameControl::Expand) {
            Rect::new(x - w, menu_top, x, menu_top + f.menu_height)
        } else {
            Rect::new(x - w, chip_top, x, chip_top + chip_slot.height)
        };
        x = rect.x0 - control_gap;
        controls.push(place(content, *control, rect, &st, cx));
    }
    controls.reverse();
    let measure = content.measure.as_deref().map(|label| {
        let w = m.measure(label, &st, content);
        let rect = Rect::from_size(x - w, chip_top, w, chip_slot.height).round();
        x = rect.x0 - control_gap;
        let flag = content.measure_flag.as_ref().map(|_| {
            let y = (rect.centre().y - f32::midpoint(f.chip_flag_h, 0.0)).round();
            Rect::from_size(rect.x0 + f.measure_pad_x, y, f.chip_flag_w, f.chip_flag_h)
        });
        let (text, glyph) = if st.view == Form::Icon && flag.is_some() {
            (None, None)
        } else if st.view == Form::Icon {
            (None, Some((rect.centred(chip_slot.glyph, chip_slot.glyph).round(), Icon::Layers)))
        } else {
            let space = w - m.measure_chrome() - flag.map_or(0.0, |r| r.width() + f.country_gap);
            (Some(cx.shape(label, chip_slot.font, Some(space.max(0.0) + f.fit_slack))), None)
        };
        let look = Look::Chip { text, flag, chevron: true, mark: None, glyph, date: None };
        Placed { control: FrameControl::Measure, rect, hit: hit_of(rect, f.hit_target, f.header_height), look, name: format!("{}: measure, {label}", content.title), label: None }
    });
    let controls_left = x + control_gap - header_gap;
    let mut title = cx.fit_whole(shown, f.title_font, (controls_left - left).max(0.0) + f.fit_slack);
    title.truncated |= short;
    let cursor = left + title.width;
    let summary = content.summary.as_deref().filter(|s| show_summary && st.summary && !s.is_empty()).and_then(|s| {
        let rest = controls_left - cursor - header_gap;
        (rest > f.icon_size).then(|| {
            let t = cx.shape(s, f.summary_font, Some(rest));
            (cursor + header_gap, t)
        })
    });
    let body = Rect::new(f.body_pad_x, f.header_height + f.body_pad_top, width - f.body_pad_x, height - f.body_pad_bottom);
    FrameLayout {
        width,
        height,
        stage: st.kind as u8,
        body,
        grip,
        icon,
        back,
        back_disc: None,
        title: Some((left, title)),
        measure,
        summary,
        controls,
        folded: Vec::new(),
    }
}

fn exported_layout(content: &FrameContent, shown: Exported, width: f32, height: f32, cx: &Ctx<'_>) -> FrameLayout {
    let f = &cx.styles.frame;
    let chip_slot = scene_controls::chip::widget(cx.tokens, f);
    let header = shown.title || shown.country;
    let top = if header { f.header_height + f.body_pad_top } else { f.body_pad_top };
    let body = Rect::new(f.body_pad_x, top, width - f.body_pad_x, height - f.body_pad_bottom);
    let mut out = FrameLayout { width, height, stage: 0, body, grip: None, icon: None, back: None, back_disc: None, title: None, measure: None, summary: None, controls: Vec::new(), folded: Vec::new() };
    if !header {
        return out;
    }
    let mid = f32::midpoint(f.header_height, 0.0);
    let mut left = f.header_pad_left;
    if content.icon.is_some() {
        let r = Rect::from_size(left, (mid - f32::midpoint(f.icon_size, 0.0)).round(), f.icon_size, f.icon_size).round();
        left = r.x1 + f.title_gap;
        out.icon = Some(r);
    }
    let mut right = width - f.header_pad_right;
    if shown.country
        && let Some(c) = &content.country
    {
        let text = cx.shape(&c.label, chip_slot.font, None);
        let flag = country_art_size(c, Form::Full, cx);
        let w = text.width + flag.map_or(0.0, |(fw, _)| fw + f.country_gap);
        let rect = Rect::new((right - w).round(), (mid - f32::midpoint(chip_slot.height, 0.0)).round(), right, (mid + f32::midpoint(chip_slot.height, 0.0)).round());
        let flag = flag.map(|(fw, fh)| Rect::from_size(rect.x0, (rect.centre().y - f32::midpoint(fh, 0.0)).round(), fw, fh));
        right = rect.x0 - f.title_gap;
        out.controls.push(Placed { control: FrameControl::Country, rect, hit: rect, name: c.label.clone(), look: Look::Chip { text: Some(text), flag, chevron: false, mark: None, glyph: None, date: None }, label: Some(c.label.clone()) });
    }
    if shown.title {
        let t = cx.shape(&shown_title(content), f.title_font, Some((right - left).max(0.0)));
        out.title = Some((left, t));
    }
    out
}

fn hit_of(rect: Rect, min: f32, header: f32) -> Rect {
    let w = rect.width().max(min);
    let h = rect.height().max(min).min(header);
    let c = rect.centre();
    Rect::from_size(c.x - f32::midpoint(w, 0.0), (c.y - f32::midpoint(h, 0.0)).max(0.0), w, h)
}

fn place(content: &FrameContent, control: FrameControl, rect: Rect, st: &Stage, cx: &Ctx<'_>) -> Placed {
    let f = &cx.styles.frame;
    let chip_slot = scene_controls::chip::widget(cx.tokens, f);
    let title = &content.title;
    let hit = hit_of(rect, f.hit_target, f.header_height);
    let centred_box = |x: f32, w: f32, h: f32| Rect::from_size(x, (rect.centre().y - f32::midpoint(h, 0.0)).round(), w, h);
    match control {
        FrameControl::ViewMenu => {
            let v = content.views.as_ref().expect("view switch");
            let current = v.choices.get(usize::from(v.current)).cloned().unwrap_or_default();
            let (text, glyph) = if st.view == Form::Icon {
                (None, Some((rect.centred(chip_slot.glyph, chip_slot.glyph).round(), v.icon)))
            } else {
                (Some(cx.shape(&current, chip_slot.font, None)), None)
            };
            let label = text.as_ref().map(|_| current.clone());
            Placed { control, rect, hit, name: format!("{}: {current}", v.label), look: Look::Chip { chevron: text.is_some(), text, flag: None, mark: None, glyph, date: None }, label }
        }
        FrameControl::Country => {
            let c = content.country.as_ref().expect("country chip");
            let form = country_form(c, st.country);
            let compact = form != Form::Full;
            let flag = country_art_size(c, form, cx).map(|(w, h)| centred_box(rect.x0 + f.country_pad_left, w, h));
            let glyph = (form == Form::Icon && flag.is_none()).then(|| (centred_box(rect.x0 + f.country_pad_left, chip_slot.glyph, chip_slot.glyph), Icon::Flag));
            let label = match (compact && (flag.is_some() || glyph.is_some()), c.shown.or(c.count)) {
                (false, _) => Some(c.label.clone()),
                (true, Some(n)) => Some(n.to_string()),
                (true, None) => None,
            };
            let text = label.as_deref().map(|label| cx.shape(label, chip_slot.font, None));
            Placed { control, rect, hit, name: format!("{title}: choose countries"), look: Look::Chip { chevron: text.is_some(), text, flag, mark: None, glyph, date: None }, label }
        }
        FrameControl::Time => {
            let t = content.time.expect("time chip");
            let form = time_form(content, st.time);
            let label = time_text(&t, content.window.as_deref(), form);
            let busy = content.time_busy();
            let size = mark_slot(&t, busy, form, f);
            let is_static = t.is_static();
            let mark = (size > 0.0).then(|| {
                let x = if label.is_empty() {
                    (rect.centre().x - f32::midpoint(size.min(f.time_icon_size), 0.0)).round()
                } else if is_static {
                    rect.x0 + f.time_gap
                } else {
                    rect.x0 + f.time_pad_left
                };
                let tall = if t.mark_in(busy, form) == Mark::LiveClock { f.time_icon_size } else { size };
                centred_box(x, size, tall)
            });
            let dated = time_date(&t, form);
            let text = (!label.is_empty()).then(|| cx.shape(dated.as_ref().map_or(label.as_str(), |(lead, _)| lead.as_str()), f.time_font, None));
            let date = dated.map(|(_, hour)| states::slotted_date(hour, true, f.time_font, cx, None));
            let name = if busy { format!("{title}: time, {}, {}", t.label(), READING.to_lowercase()) } else { format!("{title}: time, {}", t.label()) };
            Placed { control, rect, hit, name, look: Look::Chip { chevron: !is_static && text.is_some(), text, flag: None, mark, glyph: None, date }, label: None }
        }
        FrameControl::Menu => Placed { control, rect, hit, name: format!("Configure {title}"), look: Look::Menu, label: None },
        FrameControl::Expand => Placed { control, rect, hit, name: format!("{} {title}", expand_of(content).map_or(widget_core::frame::EXPAND, widget_core::Expand::label)), look: Look::Menu, label: None },
        FrameControl::Grip | FrameControl::Icon | FrameControl::Title | FrameControl::Measure | FrameControl::Back | FrameControl::Crumb(_) | FrameControl::Total | FrameControl::Scope => Placed { control, rect, hit, name: title.clone(), look: Look::Menu, label: None },
    }
}

pub fn marks<T: Hash + Clone>(content: &FrameContent, l: &FrameLayout, hover: Option<FrameControl>, lit: bool, reduced: bool, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = &cx.styles.frame;
    let chip_slot = scene_controls::chip::widget(cx.tokens, f);
    let panel = Rect::new(0.0, 0.0, l.width, l.height);
    let mut material = cx.tokens.material(GlassSurface::Panel);
    if !content.pane {
        material.radius = cx.radius(f.panel_radius);
        material.blur = f.panel_blur;
        material.tint = cx.tokens.colour(f.panel_tint);
        material.highlight = cx.tokens.colour(f.panel_highlight);
        material.edge = cx.tokens.colour(f.panel_edge);
        if cx.tokens.appearance.panels != PanelStyle::Glass {
            material.rim = 0.0;
            material.grain = 0.0;
        }
        out.b.glass_surface_on(Key::of(("frame", "glass")), panel, &material, GlassSource::Backdrop);
    }
    let root = Key::of(("frame", "region"));
    out.b.node(Node::new(root, Role::Region, panel).name(content.title.clone()));
    out.set_root(root);
    let bare = content.exported.is_some() || content.pane;
    if f.show_header_rule && content.exported.is_none_or(|e| e.title || e.country) {
        out.b.rect(Key::of(("frame", "header", "rule")), Rect::new(0.0, f.header_height - cx.hairline(), l.width, f.header_height), &RectStyle::fill(cx.ink(f.header_rule)));
    }
    let header = (0.0, f.header_height);
    let chip_radius = cx.radius(RadiusRole::Chip);
    let node_of = |control: FrameControl| Key::of(("hit", widget_core::out::Target::<T>::Frame(control)));
    if let Some(g) = l.grip {
        let hovered = hover == Some(FrameControl::Grip);
        let ink = if hovered { cx.ink(f.grip_hover_mark) } else { cx.ink(f.grip_mark) };
        icons::draw(out, Key::of(("frame", "grip")), g.centred(f.icon_size, f.icon_size), Icon::Grip, ink);
        out.hit_frame(FrameControl::Grip, hit_of(g, f.hit_target, f.header_height));
        out.node(Node::new(node_of(FrameControl::Grip), Role::Button, g).name(format!("Move {}", content.title)));
    }
    let icon = l.icon.or(l.back.filter(|_| l.back_disc.is_some() && f.show_icon));
    if let (Some(r), Some(a)) = (icon, &content.icon) {
        if let Some(icon) = Icon::from_handle(&a.handle) {
            let panel_bg: Color = material.flat_tint.into();
            let ink = content.icon_ink.unwrap_or_else(|| mix(panel_bg, cx.ink(f.icon_mark), f.icon_opacity));
            icons::draw(out, Key::of(("frame", "icon")), r.centred(f.icon_glyph_size, f.icon_glyph_size), icon, ink);
        } else {
            art(out, Key::of(("frame", "icon")), r, a, cx.radius(RadiusRole::Mark), cx);
        }
        out.hit_frame(FrameControl::Icon, hit_of(r, f.hit_target, f.header_height));
        out.node(Node::new(node_of(FrameControl::Icon), Role::Image, r).name(content.title.clone()));
    }
    if let (Some(r), Some(d)) = (l.back_rect(), &content.back) {
        let hovered = hover == Some(FrameControl::Back);
        let radius = f32::midpoint(r.height(), 0.0);
        if l.back_disc.is_some() {
            let fill = if hovered { cx.ink(f.back_hover_plate) } else { Color::TRANSPARENT };
            out.owned_target(Target::Frame(FrameControl::Back), Reach::EXACT, |out| {
                out.b.rect(Key::of(("frame", "back", "disc")), r, &RectStyle::fill(fill).radius(radius));
            });
        } else {
            let plate = if hovered { f.back_hover_plate } else { f.back_plate };
            out.b.rect(Key::of(("frame", "back", "plate")), r, &RectStyle::fill(cx.ink(plate)).radius(chip_radius.min(radius)));
            let ink = cx.ink(if hovered { f.title_ink } else { f.back_mark });
            icons::draw(out, Key::of(("frame", "back", "mark")), r.centred(f.chevron_size, f.chevron_size), Icon::ChevronLeft, ink);
            out.hit_frame(FrameControl::Back, hit_of(r, f.hit_target, f.header_height));
        }
        out.node(Node::new(node_of(FrameControl::Back), Role::Button, r).name(d.back(&content.title)));
    }
    let line = l.title.as_ref().map(|(_, t)| baseline(header.0, header.1, t));
    let on_line = |rect: Rect, t: &ShapedText| line.unwrap_or_else(|| baseline(rect.y0, rect.height(), t));
    if let Some((x, t)) = &l.title {
        let title_y = baseline(header.0, header.1, t);
        out.b.text(Key::of(("frame", "title")), Point::new(*x, title_y), t, cx.ink(f.title_ink));
        if t.truncated || content.back.is_some() {
            let r = Rect::new(*x, 0.0, x + t.width, f.header_height);
            out.hit_frame(FrameControl::Title, r);
            let name = content.back.as_ref().map_or_else(|| content.title.clone(), |d| d.path(&content.title));
            out.node(Node::new(node_of(FrameControl::Title), Role::Label, r).name(name));
        }
    }
    if let Some(p) = &l.measure
        && let Look::Chip { text, glyph, flag, .. } = &p.look
    {
        let key = Key::of(("frame", p.control));
        let changing = changing(content, l, p.control);
        let hovered = hover == Some(p.control) || changing.is_some();
        let turning = (content.busy && changing.is_some()).then_some(reduced);
        let ink = cx.ink(if hovered { f.title_ink } else { f.summary_ink });
        let mut x = p.rect.x0 + f.measure_pad_x;
        if let (Some(rect), Some(art)) = (flag, &content.measure_flag) {
            art::flag(out, key.child("flag"), *rect, art, cx);
            x = rect.x1 + if text.is_some() { f.country_gap } else { 0.0 };
        }
        let shown = match (text, glyph) {
            (Some(t), _) => {
                out.b.text(key.child("text"), Point::new(x.round(), on_line(p.rect, t)), t, ink);
                t.width
            }
            (None, Some((r, icon))) => {
                match turning {
                    Some(reduced) => turning_mark(out, cx, key, *r, reduced),
                    None => icons::draw(out, key.child("glyph"), *r, *icon, ink),
                }
                r.width()
            }
            (None, None) => 0.0,
        };
        if text.is_some() {
            chip_chevron(out, cx, &chip_slot, key, (x + shown + f.measure_gap, p.rect.centre().y), turning);
        }
        out.hit_frame(p.control, p.hit);
        let label = changing.map_or_else(|| content.measure.clone().unwrap_or_default(), str::to_owned);
        out.node(Node::new(node_of(p.control), Role::Button, p.rect).name(p.name.clone()).value(label.clone(), label));
    }
    if let (Some((x, t)), Some(text)) = (&l.summary, &content.summary) {
        out.b.text(Key::of(("frame", "summary")), Point::new(x.round(), line.unwrap_or_else(|| baseline(header.0, header.1, t))), t, cx.ink(f.summary_ink));
        out.node(Node::new(Key::of(("frame", "summary")), Role::Label, Rect::new(*x, 0.0, x + t.width, f.header_height)).name(text.clone()));
    }
    for p in &l.controls {
        let key = Key::of(("frame", p.control));
        let changing = changing(content, l, p.control);
        let hovered = hover == Some(p.control) || changing.is_some();
        let turning = (p.control != FrameControl::Time && content.busy && changing.is_some()).then_some(reduced);
        match &p.look {
            Look::Chip { text, flag, chevron, mark, glyph, date } => {
                let is_static_time = p.control == FrameControl::Time && content.time.is_some_and(TimeChip::is_static);
                let held = p.control == FrameControl::Time && content.time.is_some_and(|t| matches!(t.unwrapped(), TimeChip::Held { .. }));
                let lifted = hovered || held;
                if !is_static_time && !bare && scene_controls::chip::plated(&chip_slot, held) {
                    let paint = scene_controls::paint::Paint { c: &cx.styles.chrome, tokens: cx.tokens, scale: 1.0, opacity: 1.0 };
                    let kind = if chip_slot.resting_plate { scene_controls::Kind::Secondary } else { scene_controls::Kind::Quiet };
                    let live = scene_controls::paint::Live { hovered: held, ..Default::default() };
                    scene_controls::paint::button_face(&mut out.b, &paint, key, p.rect, chip_slot.radius.min(f32::midpoint(p.rect.height(), 0.0)), kind, live);
                }
                let (pad_left, part_gap, chevron_gap) = match p.control {
                    FrameControl::Country if bare => (0.0, f.country_gap, 0.0),
                    FrameControl::Country => (
                        if flag.is_some() || glyph.is_some() { f.country_pad_left } else { chip_slot.pad_left },
                        f.country_gap,
                        if text.is_some() { f.country_chevron_gap } else { f.country_compact_gap },
                    ),
                    FrameControl::ViewMenu => (chip_slot.pad_left, chip_slot.gap, chip_slot.gap),
                    FrameControl::Time if is_static_time => (f.time_gap, f.time_gap, f.time_gap),
                    FrameControl::Time => (f.time_pad_left, f.time_gap, f.time_gap),
                    _ => (chip_slot.pad_left, chip_slot.gap, chip_slot.gap),
                };
                let mut x = p.rect.x0 + pad_left;
                if let (Some(r), Some(c)) = (flag, &content.country)
                    && let Some(a) = &c.art
                {
                    if let (Some(reduced), None) = (turning, text) {
                        turning_mark(out, cx, key, *r, reduced);
                    } else if let Some(icon) = Icon::from_handle(&a.handle) {
                        icons::draw(out, key.child("icon"), *r, icon, cx.ink(f.time_mark));
                    } else if text.is_some() {
                        art::flag(out, key.child("flag"), *r, a, cx);
                    } else {
                        art::flag_alone(out, key.child("flag"), *r, a, cx);
                    }
                    x = r.x1 + if text.is_some() { part_gap } else { chevron_gap };
                }
                if let Some((r, icon)) = glyph {
                    let ink = if p.control == FrameControl::ViewMenu { scene_controls::chip::label_ink(&chip_slot, lifted, held) } else { f.time_mark };
                    match (turning, text) {
                        (Some(reduced), None) => turning_mark(out, cx, key, *r, reduced),
                        _ => icons::draw(out, key.child("glyph"), *r, *icon, cx.ink(ink)),
                    }
                    x = r.x1 + if text.is_some() { part_gap } else { chevron_gap };
                }
                if let Some(r) = mark {
                    let form = if text.is_none() { Form::Icon } else { Form::Full };
                    let mark = content.time.map(|t| t.mark_in(content.time_busy(), form));
                    if mark == Some(Mark::LiveClock) {
                        icons::draw(out, key.child("mark"), Rect::from_size(r.x0, r.y0, f.time_icon_size, f.time_icon_size), Icon::Clock, cx.ink(f.time_mark));
                    }
                    let playing = content.time.is_some_and(|t| matches!(t.unwrapped(), TimeChip::Live { playing: true }));
                    let dot = match mark {
                        Some(Mark::LiveClock) if playing => Some(Rect::from_size(r.x1 - f.live_dot_size, r.y0 - f.live_pulse_inset, f.live_dot_size, f.live_dot_size)),
                        Some(Mark::Dot) => Some(*r),
                        _ => None,
                    };
                    match mark {
                        Some(Mark::Dot | Mark::LiveClock) if let Some(r) = &dot => {
                            let dot_ink = cx.ink(if hovered && !is_static_time { f.live_hover_mark } else { f.live_mark });
                            if f.show_live_pulse && playing {
                                let halo = r.inset(-f.live_pulse_inset);
                                out.pulse(Pulse {
                                    key: key.child("pulse"),
                                    low: 0.0,
                                    high: f.live_pulse_opacity,
                                    period: widget_core::pose::seconds(f.pulse_ms),
                                    phase: 0.0,
                                    only_playing: true,
                                });
                                let half = f32::midpoint(0.0, 1.0);
                                let glow = RadialStyle::new(dot_ink, dot_ink.with_alpha(0.0), [half, half], halo.width() * half);
                                out.b.radial(key.child("halo"), halo, &glow);
                                out.still();
                            }
                            out.b.rect(key.child("dot"), *r, &RectStyle::fill(dot_ink).radius(r.width()));
                        }
                        Some(Mark::Glyph(icon)) => {
                            icons::draw(out, key.child("mark"), *r, icon, cx.ink(f.time_mark));
                        }
                        Some(Mark::Spinner) => turning_mark(out, cx, key, *r, reduced),
                        _ => {}
                    }
                    x = r.x1 + if text.is_some() { part_gap } else { chevron_gap };
                }
                if let Some(t) = text {
                    let ink = match p.control {
                        FrameControl::Time if is_static_time => f.summary_ink,
                        _ => scene_controls::chip::label_ink(&chip_slot, lifted, held),
                    };
                    out.b.text(key.child("text"), Point::new(x.round(), on_line(p.rect, t)), t, cx.ink(ink));
                    x += t.width;
                    if let Some(d) = date {
                        for (i, (part, at)) in d.parts.iter().enumerate() {
                            out.b.text(key.child(("date", i)), Point::new((x + at).round(), on_line(p.rect, part)), part, cx.ink(ink));
                        }
                        x += d.width;
                    }
                    x += chevron_gap;
                }
                if *chevron {
                    chip_chevron(out, cx, &chip_slot, key, (x, p.rect.centre().y), turning);
                }
            }
            Look::Menu => {
                let ink = match (hovered, lit) {
                    (true, _) => f.menu_hover_mark,
                    (false, true) => f.menu_lit_mark,
                    (false, false) => f.menu_mark,
                };
                let glyph = match (p.control, expand_of(content)) {
                    (FrameControl::Expand, Some(expand)) => expand.icon(),
                    _ => Icon::Sliders,
                };
                let rect = p.rect.centred(f.icon_size, f.icon_size);
                match turning {
                    Some(reduced) => turning_mark(out, cx, key, rect, reduced),
                    None => icons::draw(out, key, rect, glyph, cx.ink(ink)),
                }
            }
        }
        let is_static_time = p.control == FrameControl::Time && content.time.is_some_and(TimeChip::is_static);
        if is_static_time {
            out.node(Node::new(node_of(p.control), Role::Label, p.rect).name(p.name.clone()));
        } else {
            out.hit_frame(p.control, p.hit);
            let mut node = Node::new(node_of(p.control), Role::Button, p.rect).name(p.name.clone());
            if let (FrameControl::Country, Some(c)) = (p.control, &content.country) {
                node = node.value(c.label.clone(), c.spoken());
            }
            if let Some(label) = &p.label {
                node = node.label(label.clone());
            }
            if let Some(changing) = changing {
                node = node.value(changing.to_owned(), changing.to_owned());
            }
            out.node(node);
        }
    }
}
