use std::f32::consts::{FRAC_PI_2, PI};
use std::hash::Hash;

use scene_marks::{Color, Glass, GlassSource, Key, LensGlass, LensId, Node, Point, Rect, RectStyle, Role, Shadow, ShapedText, Through};
use scene_style::{FrameStyle, GlassSurface, GlassTier, LensFaceRole, Mode, RadiusRole, TypeRole};

use crate::art::{Art, art};
use crate::ctx::{Ctx, baseline, mix};
use crate::date::{Chip, date_parts, format_chip, format_date_range, format_day, format_hour_of_day};
use crate::icons::{self, Icon};
use crate::out::{Out, Pulse};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrameControl {
    Grip,
    Icon,
    Title,
    Measure,
    Country,
    ViewMenu,
    Time,
    Back,
    Menu,
    Crumb(u8),
    Total,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drill {
    pub title: Option<String>,
    pub suffix: String,
    pub parent: Option<String>,
    pub path: Vec<String>,
}

pub const BACK_TO: &str = "Back To";

impl Drill {
    pub fn title(&self, frame: &str) -> String {
        format!("{}{}", self.title.as_deref().unwrap_or(frame), self.suffix)
    }

    pub fn back(&self, frame: &str) -> String {
        format!("{BACK_TO} {}", self.parent.as_deref().unwrap_or(frame))
    }

    pub fn path(&self, frame: &str) -> String {
        std::iter::once(frame).chain(self.path.iter().map(String::as_str)).collect::<Vec<_>>().join(" \u{203a} ")
    }
}

pub fn crumbs<T: Hash + Clone>(out: &mut Out<T>, drill: &Drill, frame_title: &str, rect: Rect, hover: Option<FrameControl>, cx: &Ctx<'_>) {
    crumbs_with(out, drill, frame_title, None, rect, hover, cx);
}

pub fn crumbs_with<T: Hash + Clone>(out: &mut Out<T>, drill: &Drill, frame_title: &str, share: Option<&str>, rect: Rect, hover: Option<FrameControl>, cx: &Ctx<'_>) {
    let f = &cx.styles.frame;
    let font = f.crumb_font;
    let sep = " \u{203a} ";
    let sep_w = cx.text.width(sep, &cx.ty(font));
    let tiny = rect.width() < cx.styles.breakdown.compressed_min;
    let last_name = drill.path.last().map(|n| match share {
        Some(s) => format!("{n} \u{b7} {s}"),
        None => n.clone(),
    });
    let names: Vec<&str> = std::iter::once(frame_title)
        .filter(|_| !tiny)
        .chain(drill.path.iter().take(drill.path.len().saturating_sub(1)).map(String::as_str))
        .chain(last_name.as_deref())
        .collect();
    let skipped = usize::from(tiny);
    let last = names.len().saturating_sub(1);
    let mut x = rect.x0;
    for (n, name) in names.iter().enumerate() {
        if n > 0 {
            let s = cx.shape(sep, font, None);
            out.b.text(Key::of(("frame", "crumb sep", n)), Point::new(x.round(), baseline(rect.y0, rect.height(), &s)), &s, cx.ink(f.crumb_quiet_ink));
            x += sep_w;
        }
        let t = cx.shape(name, font, Some((rect.x1 - x).max(0.0)));
        let w = t.width;
        let control = FrameControl::Crumb(u8::try_from(n + skipped).unwrap_or(u8::MAX));
        let ink = if n == last { f.crumb_quiet_ink } else if hover == Some(control) { f.title_ink } else { f.crumb_ink };
        out.b.text(Key::of(("frame", "crumb", n)), Point::new(x.round(), baseline(rect.y0, rect.height(), &t)), &t, cx.ink(ink));
        if n < last {
            let r = Rect::new(x, rect.y0, x + w, rect.y1);
            out.hit_frame(control, r);
            out.node(Node::new(Key::of(("hit", crate::out::Target::<T>::Frame(control))), Role::Button, r).name(format!("{} {name}", BACK_TO)));
        }
        x += w;
        if x >= rect.x1 {
            break;
        }
    }
}

pub const TOTAL: &str = "Total";
const TOTAL_NOT_RECORDED: &str = "Not Recorded";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Total {
    pub value: crate::Value,
    pub format: crate::Format,
    pub unit: Option<std::sync::Arc<str>>,
    pub out: Option<crate::Value>,
}

pub const IN: &str = "In";
pub const OUT: &str = "Out";

impl crate::model::Codec for Total {
    fn encode(&self, w: &mut crate::model::Writer) {
        self.value.encode(w);
        self.format.encode(w);
        w.opt(&self.unit, |w, u| w.str(u));
        w.opt(&self.out, |w, v| v.encode(w));
    }

    fn decode(r: &mut crate::model::Reader<'_>) -> Result<Self, crate::model::CodecError> {
        Ok(Total { value: crate::Value::decode(r)?, format: crate::Format::decode(r)?, unit: r.opt(crate::model::Reader::str)?, out: r.opt(crate::Value::decode)? })
    }
}

fn lower_of(v: &crate::Value) -> Option<&str> {
    match v {
        crate::Value::Partial { reason, .. } | crate::Value::NotRecorded(reason) => Some(reason.as_str()),
        _ => None,
    }
}

impl Total {
    pub fn words(&self, compact: bool, tiny: bool) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        if !tiny {
            out.push((TOTAL.to_owned(), false));
        }
        match &self.out {
            None => {
                if !self.figure(&self.value, compact, &mut out) {
                    return out;
                }
            }
            Some(sent) => {
                out.push((IN.to_owned(), false));
                self.figure(&self.value, compact, &mut out);
                out.push(("\u{b7}".to_owned(), false));
                out.push((OUT.to_owned(), false));
                self.figure(sent, compact, &mut out);
            }
        }
        out.extend(self.unit.as_deref().map(|u| (u.to_owned(), false)));
        out
    }

    fn figure(&self, v: &crate::Value, compact: bool, out: &mut Vec<(String, bool)>) -> bool {
        if v.measured().is_none() {
            out.push((TOTAL_NOT_RECORDED.to_owned(), false));
            return false;
        }
        let format = if self.out.is_some() { crate::fact::to_magnitude(v, &self.format) } else { self.format.clone() };
        let full = crate::fact::printed(v, &format);
        let drawn = match v.measured().and_then(|f| crate::format::format_compact(f, &format).ok()) {
            Some(c) if compact && c.compacted && !full.look.is_missing() => c.text,
            _ => full.drawn,
        };
        let at_least = matches!(v, crate::Value::Partial { bound: crate::Bound::AtLeast, .. });
        out.push((if at_least { format!("\u{2265} {drawn}") } else { drawn }, true));
        true
    }

    pub fn lower(&self) -> Option<&str> {
        lower_of(&self.value).or_else(|| self.out.as_ref().and_then(lower_of))
    }
}

pub fn total<T: Hash + Clone>(out: &mut Out<T>, total: &Total, rect: Rect, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.breakdown;
    let width = rect.width();
    let words = total.words(width < st.wide_min, width < st.compressed_min);
    let gap = st.dot_gap;
    let dot = total.lower().map_or(0.0, |_| st.dot_size + st.dot_gap);
    let shaped: Vec<(ShapedText, bool)> = words.iter().map(|(t, strong)| (cx.shape(t, if *strong { st.foot_figure_font } else { st.foot_font }, None), *strong)).collect();
    let w: f32 = shaped.iter().map(|(t, _)| t.width).sum::<f32>() + gap * shaped.len().saturating_sub(1) as f32;
    let start = (rect.x1 - dot - w).max(rect.x0);
    let mut x = start;
    for (n, (t, strong)) in shaped.into_iter().enumerate() {
        let ink = cx.ink(if strong { st.secondary_ink } else { st.tertiary_ink });
        let tw = t.width;
        out.b.text(Key::of(("frame", "total", n)), Point::new(x.round(), baseline(rect.y0, rect.height(), &t)), &t, ink);
        x += tw + gap;
    }
    let area = Rect::new(start, rect.y0, rect.x1, rect.y1);
    if total.lower().is_some() {
        let d = st.dot_size;
        let r = Rect::from_size((rect.x1 - d).round(), (rect.y0 + f32::midpoint(rect.height(), -d)).round(), d, d);
        out.b.rect(Key::of(("frame", "total", "dot")), r, &RectStyle::fill(cx.ink(st.warn_mark)).radius(d));
        out.hit_frame(FrameControl::Total, area);
    }
    let said = words.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(" ");
    out.node(Node::new(Key::of(("frame", "total", "said")), Role::Label, area).name(TOTAL.to_owned()).value(said.clone(), said));
    start
}

pub fn shown_title(content: &FrameContent) -> String {
    content.back.as_ref().map_or_else(|| content.title.clone(), |d| d.title(&content.title))
}

#[derive(Clone, Debug, PartialEq)]
pub struct CountryChip {
    pub label: String,
    pub art: Option<Art>,
    pub count: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewSwitch {
    pub label: String,
    pub choices: Vec<String>,
    pub current: u16,
    pub icon: Icon,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StaticTime {
    Live { playing: bool },
    Campaign,
    Pinned { hour: Option<i32> },
    Range { span: Option<(i32, i32)> },
    Held { hour: i32 },
    Reading { hour: i32, spinner: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimeChip {
    Live { playing: bool },
    Campaign,
    Pinned { hour: Option<i32> },
    Range { span: Option<(i32, i32)> },
    Held { hour: i32 },
    Reading { hour: i32, spinner: bool },
    Static(StaticTime),
}

pub const LIVE: &str = "Live";
pub const WHOLE_CAMPAIGN: &str = "Whole campaign";
pub const PINNED: &str = "Pinned";
pub const DATE_RANGE: &str = "Date range";
pub const HELD: &str = "Held";
pub const READING: &str = "Reading";

impl TimeChip {
    pub fn as_static(self) -> Self {
        match self {
            TimeChip::Live { playing } => TimeChip::Static(StaticTime::Live { playing }),
            TimeChip::Campaign => TimeChip::Static(StaticTime::Campaign),
            TimeChip::Pinned { hour } => TimeChip::Static(StaticTime::Pinned { hour }),
            TimeChip::Range { span } => TimeChip::Static(StaticTime::Range { span }),
            TimeChip::Held { hour } => TimeChip::Static(StaticTime::Held { hour }),
            TimeChip::Reading { hour, spinner } => TimeChip::Static(StaticTime::Reading { hour, spinner }),
            TimeChip::Static(inner) => TimeChip::Static(inner),
        }
    }

    pub fn is_static(self) -> bool {
        matches!(self, TimeChip::Static(_))
    }

    pub fn unwrapped(self) -> Self {
        match self {
            TimeChip::Static(StaticTime::Live { playing }) => TimeChip::Live { playing },
            TimeChip::Static(StaticTime::Campaign) => TimeChip::Campaign,
            TimeChip::Static(StaticTime::Pinned { hour }) => TimeChip::Pinned { hour },
            TimeChip::Static(StaticTime::Range { span }) => TimeChip::Range { span },
            TimeChip::Static(StaticTime::Held { hour }) => TimeChip::Held { hour },
            TimeChip::Static(StaticTime::Reading { hour, spinner }) => TimeChip::Reading { hour, spinner },
            other => other,
        }
    }

    pub fn label(&self) -> String {
        match self.unwrapped() {
            TimeChip::Live { .. } => LIVE.to_owned(),
            TimeChip::Campaign => WHOLE_CAMPAIGN.to_owned(),
            TimeChip::Pinned { hour: Some(h) } => format!("{PINNED} · {}", format_day(h)),
            TimeChip::Pinned { hour: None } => PINNED.to_owned(),
            TimeChip::Range { span: Some((a, b)) } => format_date_range(a, b),
            TimeChip::Range { span: None } => DATE_RANGE.to_owned(),
            TimeChip::Held { hour } => format_chip(Chip::Held, hour),
            TimeChip::Reading { hour, .. } => format_chip(Chip::Reading, hour),
            TimeChip::Static(_) => unreachable!(),
        }
    }

    pub(crate) fn short(&self) -> String {
        match self.unwrapped() {
            TimeChip::Live { .. } | TimeChip::Reading { spinner: true, .. } => String::new(),
            TimeChip::Reading { spinner: false, .. } => READING.to_owned(),
            TimeChip::Campaign => WHOLE_CAMPAIGN.to_owned(),
            TimeChip::Pinned { .. } => PINNED.to_owned(),
            TimeChip::Range { .. } => DATE_RANGE.to_owned(),
            TimeChip::Held { hour } => match (date_parts(hour), format_hour_of_day(hour)) {
                (Some(date), Some(time)) => format!("{HELD} {} {time}", date.day_month),
                _ => self.shortest(),
            },
            TimeChip::Static(_) => unreachable!(),
        }
    }

    pub(crate) fn shortest(&self) -> String {
        match self.unwrapped() {
            TimeChip::Held { hour } => format_hour_of_day(hour).map_or_else(|| HELD.to_owned(), |time| format!("{HELD} {time}")),
            other => other.short(),
        }
    }

    fn compact_label(&self) -> String {
        match self.unwrapped() {
            TimeChip::Live { .. } | TimeChip::Campaign | TimeChip::Pinned { .. } | TimeChip::Range { .. } | TimeChip::Reading { spinner: true, .. } => String::new(),
            TimeChip::Reading { spinner: false, .. } => READING.to_owned(),
            TimeChip::Held { .. } => self.short(),
            TimeChip::Static(_) => unreachable!(),
        }
    }

    fn shown_mark(&self, busy: bool) -> Mark {
        if busy { Mark::Spinner } else { self.mark() }
    }

    fn mark_in(&self, busy: bool, form: Form) -> Mark {
        match self.shown_mark(busy) {
            Mark::None if form == Form::Icon => Mark::Clock,
            mark => mark,
        }
    }

    fn mark(&self) -> Mark {
        match self.unwrapped() {
            TimeChip::Live { .. } => Mark::Dot,
            TimeChip::Pinned { .. } => Mark::Ring,
            TimeChip::Campaign | TimeChip::Range { .. } | TimeChip::Held { .. } => Mark::Clock,
            TimeChip::Reading { spinner: true, .. } => Mark::Spinner,
            TimeChip::Reading { spinner: false, .. } => Mark::None,
            TimeChip::Static(_) => unreachable!(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    None,
    Dot,
    Ring,
    Clock,
    Spinner,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct FrameContent {
    pub title: String,
    pub icon: Option<Art>,
    pub summary: Option<String>,
    pub country: Option<CountryChip>,
    pub views: Option<ViewSwitch>,
    pub time: Option<TimeChip>,
    pub editing: bool,
    pub measure: Option<String>,
    pub busy: bool,
    pub window: Option<String>,
    pub back: Option<Drill>,
    pub exported: Option<Exported>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Exported {
    pub title: bool,
    pub country: bool,
}

pub const FOOT_PATH: &str = "foot path";
pub const FOOT_TOTAL: &str = "foot total";

fn time_date(t: &TimeChip, form: Form) -> Option<(String, i32)> {
    match (form, t.unwrapped()) {
        (Form::Full, TimeChip::Reading { hour, .. }) if crate::date::date_parts(hour).is_some() => Some((format!("{READING} \u{b7} "), hour)),
        _ => None,
    }
}

fn time_text(t: &TimeChip, window: Option<&str>, form: Form) -> String {
    match (form, t.unwrapped(), window) {
        (Form::Icon, ..) => String::new(),
        (Form::Compact, ..) => t.compact_label(),
        (Form::Full, TimeChip::Live { .. }, Some(window)) => format!("{LIVE} \u{b7} {window}"),
        (Form::Full, ..) => t.label(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    Chip { text: Option<ShapedText>, flag: Option<Rect>, chevron: bool, mark: Option<Rect>, glyph: Option<(Rect, Icon)>, date: Option<crate::states::SlottedDate> },
    Menu,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub control: FrameControl,
    pub rect: Rect,
    pub hit: Rect,
    pub look: Look,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameLayout {
    pub width: f32,
    pub height: f32,
    pub stage: u8,
    pub body: Rect,
    pub grip: Option<Rect>,
    pub icon: Option<Rect>,
    pub back: Option<Rect>,
    pub title: Option<(f32, ShapedText)>,
    pub measure: Option<Placed>,
    pub summary: Option<(f32, ShapedText)>,
    pub controls: Vec<Placed>,
    pub folded: Vec<FrameControl>,
}

fn country_icon(c: &CountryChip) -> Option<Icon> {
    c.art.as_ref().and_then(|a| Icon::from_handle(&a.handle))
}

fn country_art_size(c: &CountryChip, form: Form, cx: &Ctx<'_>) -> Option<(f32, f32)> {
    let f = &cx.styles.frame;
    if country_icon(c).is_some() {
        Some((f.chip_icon_size, f.chip_icon_size))
    } else if c.art.as_ref().is_some_and(|a| form == Form::Full || !crate::art::missing(a, cx)) {
        Some((f.chip_flag_w, f.chip_flag_h))
    } else {
        None
    }
}

fn mark_size(mark: Mark, f: &FrameStyle) -> f32 {
    match mark {
        Mark::Dot | Mark::Ring => f.live_dot_size,
        Mark::Clock => f.time_icon_size,
        Mark::Spinner => f.spinner_size,
        Mark::None => 0.0,
    }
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
        let art = country_art_size(c, form, self.cx).or_else(|| (form == Form::Icon).then_some((f.chip_icon_size, f.chip_icon_size)));
        if form != Form::Full && let Some((aw, _)) = art {
            let counted = c.count.map_or(f.country_compact_gap, |n| f.country_gap + self.w(&n.to_string(), TypeRole::Ui) + f.country_chevron_gap);
            return (f.country_pad_left + aw + counted + f.chevron_size + f.country_compact_pad_right).ceil();
        }
        let pad_l = if art.is_some() { f.country_pad_left } else { f.view_menu_pad_left };
        let art_w = art.map_or(0.0, |(w, _)| w + f.country_gap);
        (pad_l + art_w + self.w(&c.label, TypeRole::Ui) + f.country_chevron_gap + f.chevron_size + f.country_pad_right).ceil()
    }

    fn view_menu(&self, label: &str, form: Form) -> f32 {
        let f = &self.cx.styles.frame;
        let shown = if form == Form::Icon { f.chip_icon_size } else { self.w(label, TypeRole::Ui) };
        (f.view_menu_pad_left + shown + f.view_menu_gap + f.chevron_size + f.view_menu_pad_right).ceil()
    }

    fn measure_chrome(&self) -> f32 {
        let f = &self.cx.styles.frame;
        f.measure_pad_x + f.measure_gap + f.chevron_size + f.measure_pad_x
    }

    fn measure(&self, label: &str) -> f32 {
        (self.measure_chrome() + self.w(label, TypeRole::Ui)).ceil()
    }

    fn measure_icon(&self) -> f32 {
        (self.measure_chrome() + self.cx.styles.frame.chip_icon_size).ceil()
    }

    fn time_label(&self, t: &TimeChip, label: &str, form: Form) -> f32 {
        let f = &self.cx.styles.frame;
        match time_date(t, form) {
            Some((lead, hour)) => self.w(&lead, f.time_font) + crate::states::slotted_date(hour, true, f.time_font, self.cx, None).width,
            None => self.w(label, f.time_font),
        }
    }

    fn time(&self, t: &TimeChip, window: Option<&str>, form: Form, busy: bool) -> f32 {
        let f = &self.cx.styles.frame;
        let label = time_text(t, window, form);
        if t.is_static() {
            if form != Form::Full && label.is_empty() {
                return f.control_height;
            }
            let mut parts: Vec<f32> = Vec::new();
            let ms = mark_size(t.mark_in(busy, form), f);
            if ms > 0.0 {
                parts.push(ms);
            }
            if !label.is_empty() {
                parts.push(self.time_label(t, &label, form));
            }
            let gaps = parts.len().saturating_sub(1) as f32 * f.time_gap;
            return (f.time_gap + parts.iter().sum::<f32>() + gaps + f.time_gap).ceil();
        }
        let mut parts: Vec<f32> = Vec::new();
        let ms = mark_size(t.mark_in(busy, form), f);
        if ms > 0.0 {
            parts.push(ms);
        }
        if !label.is_empty() {
            parts.push(self.time_label(t, &label, form));
        }
        parts.push(f.chevron_size);
        let gaps = parts.len().saturating_sub(1) as f32 * f.time_gap;
        (f.time_pad_left + parts.iter().sum::<f32>() + gaps + f.time_pad_right).ceil()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Full,
    Compact,
    Icon,
}

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DropStage {
    Full = 0,
    NoSummary,
    Compact,
    Tight,
    MeasureIcon,
    ViewIcon,
    Icons,
    MeasureFolded,
    ViewFolded,
}

#[derive(Clone, Copy)]
struct Stage {
    kind: DropStage,
    summary: bool,
    country: Form,
    time: Form,
    view: Option<Form>,
    measure: Option<Form>,
}

pub fn layout(content: &FrameContent, width: f32, height: f32, show_summary: bool, cx: &Ctx<'_>) -> FrameLayout {
    if let Some(shown) = content.exported {
        return exported_layout(content, shown, width, height, cx);
    }
    if width < cx.styles.frame.fold_time_width && content.time.is_some() {
        let folded = FrameContent { time: None, icon: None, ..content.clone() };
        let mut l = laid(&folded, width, height, show_summary, cx);
        l.folded.push(FrameControl::Time);
        l.stage = TIME_FOLDED;
        return l;
    }
    laid(content, width, height, show_summary, cx)
}

pub const TIME_FOLDED: u8 = DropStage::ViewFolded as u8 + 1;

fn laid(content: &FrameContent, width: f32, height: f32, show_summary: bool, cx: &Ctx<'_>) -> FrameLayout {
    let f = &cx.styles.frame;
    let m = Measure { cx };
    let header = Rect::new(0.0, 0.0, width, f.header_height);

    let has_views = content.views.as_ref().is_some_and(|v| v.choices.len() > 1);
    let has_summary = show_summary && content.summary.as_deref().is_some_and(|s| !s.is_empty());
    let live_compact = content.time.is_some_and(|t| matches!(t.unwrapped(), TimeChip::Live { .. } | TimeChip::Reading { spinner: true, .. }));

    let drilled = content.back.is_some();
    let shown = shown_title(content);
    let grip_w = if content.editing { f.grip_width } else { 0.0 };
    let has_icon = content.icon.is_some() || drilled;
    let icon_w = if has_icon { f.icon_size } else { 0.0 };
    let title_w = m.w(&shown, f.title_font);
    let summary_w = content.summary.as_deref().filter(|_| has_summary).map_or(0.0, |s| m.w(s, f.summary_font));
    let country_w = |form: Form| content.country.as_ref().map_or(0.0, |c| m.country(c, form));
    let view_w = |form: Form| content.views.as_ref().filter(|_| has_views).map_or(0.0, |v| m.view_menu(v.choices.get(usize::from(v.current)).map_or("", String::as_str), form));
    let time_w = |form: Form| content.time.as_ref().map_or(0.0, |t| m.time(t, content.window.as_deref(), form, content.busy));
    let fits = |s: &Stage| {
        let tight = s.kind >= DropStage::Tight;
        let (pads, gap, control_gap) = if tight { (f.tight_pad_left + f.tight_pad_right, f.tight_gap, f.tight_control_gap) } else { (f.header_pad_left + f.header_pad_right, f.title_gap, f.control_gap) };
        let views = has_views && s.view.is_some();
        let right_count = usize::from(content.country.is_some()) + usize::from(views) + usize::from(content.time.is_some()) + 1;
        let leading = (usize::from(content.editing) + usize::from(has_icon)) as f32 * gap;
        let controls_gaps = right_count.saturating_sub(1) as f32 * control_gap;
        let summary = if s.summary && has_summary { gap + summary_w } else { 0.0 };
        let measure = match (content.measure.as_deref(), s.measure) {
            (Some(label), Some(Form::Full)) if drilled => (m.measure_chrome() + f.drilled_measure_width.min(m.w(label, TypeRole::Ui))).ceil() + gap,
            (Some(label), Some(Form::Full)) => m.measure(label) + gap,
            (Some(_), Some(Form::Compact | Form::Icon)) => m.measure_icon() + gap,
            _ => 0.0,
        };
        let view = s.view.map_or(0.0, view_w);
        let used = grip_w + icon_w + f.menu_width + leading + gap + controls_gaps + summary + title_w + measure + view + country_w(s.country) + time_w(s.time);
        used <= (width - pads).max(0.0)
    };

    let live_time = if live_compact { Form::Compact } else { Form::Full };
    let full = Stage { kind: DropStage::Full, summary: true, country: Form::Full, time: Form::Full, view: Some(Form::Full), measure: Some(Form::Full) };
    let no_summary = Stage { kind: DropStage::NoSummary, summary: false, time: live_time, ..full };
    let compact = Stage { kind: DropStage::Compact, country: Form::Compact, ..no_summary };
    let tight = Stage { kind: DropStage::Tight, time: Form::Compact, ..compact };
    let measure_icon = Stage { kind: DropStage::MeasureIcon, measure: Some(Form::Icon), ..tight };
    let view_icon = Stage { kind: DropStage::ViewIcon, view: Some(Form::Icon), ..measure_icon };
    let icons = Stage { kind: DropStage::Icons, country: Form::Icon, time: Form::Icon, ..view_icon };
    let measure_folded = Stage { kind: DropStage::MeasureFolded, measure: None, ..icons };
    let view_folded = Stage { kind: DropStage::ViewFolded, view: None, ..measure_folded };
    let floor = if width < f.compact_width {
        DropStage::Icons
    } else if drilled && width < f.drilled_flag_width {
        DropStage::Compact
    } else {
        DropStage::Full
    };
    let st = [full, no_summary, compact, tight, measure_icon, view_icon, icons, measure_folded, view_folded]
        .into_iter()
        .filter(|s| s.kind >= floor && (s.kind != DropStage::NoSummary || has_summary))
        .find(fits)
        .unwrap_or(view_folded);
    let has_views = has_views && st.view.is_some();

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

    let mut placed_widths = Vec::new();
    if let Some(c) = &content.country {
        placed_widths.push((FrameControl::Country, m.country(c, st.country)));
    }
    if has_views && let Some(form) = st.view {
        placed_widths.push((FrameControl::ViewMenu, view_w(form)));
    }
    if let Some(t) = &content.time {
        placed_widths.push((FrameControl::Time, m.time(t, content.window.as_deref(), st.time, content.busy)));
    }
    placed_widths.push((FrameControl::Menu, f.menu_width));

    let chip_top = (header.centre().y - f32::midpoint(f.control_height, 0.0)).round();
    let menu_top = (header.centre().y - f32::midpoint(f.menu_height, 0.0)).round();
    let mut x = width - pad_right;
    let mut controls = Vec::new();
    for (control, w) in placed_widths.iter().rev() {
        let rect = if *control == FrameControl::Menu {
            Rect::new(x - w, menu_top, x, menu_top + f.menu_height)
        } else {
            Rect::new(x - w, chip_top, x, chip_top + f.control_height)
        };
        x = rect.x0 - control_gap;
        controls.push(place(content, *control, rect, &st, cx));
    }
    controls.reverse();
    let controls_left = controls.first().map_or(width - pad_right, |p| p.rect.x0 - header_gap);

    let room = (controls_left - left).max(0.0);
    let measure_room = content.measure.as_deref().zip(st.measure).map(|(label, form)| match form {
        Form::Full if drilled && title_w + header_gap + m.measure(label) > room => (m.measure_chrome() + f.drilled_measure_width.min(m.w(label, TypeRole::Ui))).ceil(),
        Form::Full => m.measure(label),
        Form::Compact | Form::Icon => m.measure_icon(),
    });
    let title_room = measure_room.map_or(room, |w| (room - w - header_gap).max(0.0));
    let title = cx.shape(&shown, f.title_font, Some(title_room));
    let mut cursor = left + title.width;
    let measure = content.measure.as_deref().zip(measure_room).zip(st.measure).map(|((label, w), form)| {
        let rect = Rect::from_size(cursor + header_gap, (header.centre().y - f32::midpoint(f.control_height, 0.0)).round(), w, f.control_height).round();
        cursor = rect.x1;
        let look = match form {
            Form::Full => Look::Chip { text: Some(cx.shape(label, TypeRole::Ui, Some((w - m.measure_chrome()).max(0.0) + f.fit_slack))), flag: None, chevron: true, mark: None, glyph: None, date: None },
            Form::Compact | Form::Icon => {
                let glyph = Rect::from_size(rect.x0 + f.measure_pad_x, (rect.centre().y - f32::midpoint(f.chip_icon_size, 0.0)).round(), f.chip_icon_size, f.chip_icon_size);
                Look::Chip { text: None, flag: None, chevron: true, mark: None, glyph: Some((glyph, Icon::Sliders)), date: None }
            }
        };
        Placed { control: FrameControl::Measure, rect, hit: hit_of(rect, f.hit_target, f.header_height), look, name: format!("{}: measure, {label}", content.title) }
    });
    let folded: Vec<FrameControl> = [(content.measure.is_some() && st.measure.is_none(), FrameControl::Measure), (content.views.as_ref().is_some_and(|v| v.choices.len() > 1) && st.view.is_none(), FrameControl::ViewMenu)]
        .into_iter()
        .filter_map(|(folded, control)| folded.then_some(control))
        .collect();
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
        title: Some((left, title)),
        measure,
        summary,
        controls,
        folded,
    }
}

fn exported_layout(content: &FrameContent, shown: Exported, width: f32, height: f32, cx: &Ctx<'_>) -> FrameLayout {
    let f = &cx.styles.frame;
    let header = shown.title || shown.country;
    let top = if header { f.header_height + f.body_pad_top } else { f.body_pad_top };
    let body = Rect::new(f.body_pad_x, top, width - f.body_pad_x, height - f.body_pad_bottom);
    let mut out = FrameLayout { width, height, stage: 0, body, grip: None, icon: None, back: None, title: None, measure: None, summary: None, controls: Vec::new(), folded: Vec::new() };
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
        let text = cx.shape(&c.label, TypeRole::Ui, None);
        let flag = country_art_size(c, Form::Full, cx);
        let w = text.width + flag.map_or(0.0, |(fw, _)| fw + f.country_gap);
        let rect = Rect::new((right - w).round(), (mid - f32::midpoint(f.control_height, 0.0)).round(), right, (mid + f32::midpoint(f.control_height, 0.0)).round());
        let flag = flag.map(|(fw, fh)| Rect::from_size(rect.x0, (rect.centre().y - f32::midpoint(fh, 0.0)).round(), fw, fh));
        right = rect.x0 - f.title_gap;
        out.controls.push(Placed { control: FrameControl::Country, rect, hit: rect, name: c.label.clone(), look: Look::Chip { text: Some(text), flag, chevron: false, mark: None, glyph: None, date: None } });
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
    let title = &content.title;
    let hit = hit_of(rect, f.hit_target, f.header_height);
    let centred_box = |x: f32, w: f32, h: f32| Rect::from_size(x, (rect.centre().y - f32::midpoint(h, 0.0)).round(), w, h);
    match control {
        FrameControl::ViewMenu => {
            let v = content.views.as_ref().expect("view switch");
            let current = v.choices.get(usize::from(v.current)).cloned().unwrap_or_default();
            let (text, glyph) = if st.view == Some(Form::Icon) {
                (None, Some((centred_box(rect.x0 + f.view_menu_pad_left, f.chip_icon_size, f.chip_icon_size), v.icon)))
            } else {
                (Some(cx.shape(&current, TypeRole::Ui, None)), None)
            };
            Placed { control, rect, hit, name: format!("{}: {current}", v.label), look: Look::Chip { text, flag: None, chevron: true, mark: None, glyph, date: None } }
        }
        FrameControl::Country => {
            let c = content.country.as_ref().expect("country chip");
            let compact = st.country != Form::Full;
            let flag = country_art_size(c, st.country, cx).map(|(w, h)| centred_box(rect.x0 + f.country_pad_left, w, h));
            let glyph = (st.country == Form::Icon && flag.is_none()).then(|| (centred_box(rect.x0 + f.country_pad_left, f.chip_icon_size, f.chip_icon_size), Icon::Flag));
            let text = match (compact && (flag.is_some() || glyph.is_some()), c.count) {
                (false, _) => Some(cx.shape(&c.label, TypeRole::Ui, None)),
                (true, Some(n)) => Some(cx.shape(&n.to_string(), TypeRole::Ui, None)),
                (true, None) => None,
            };
            Placed { control, rect, hit, name: format!("{title}: choose countries"), look: Look::Chip { text, flag, chevron: true, mark: None, glyph, date: None } }
        }
        FrameControl::Time => {
            let t = content.time.expect("time chip");
            let label = time_text(&t, content.window.as_deref(), st.time);
            let size = mark_size(t.mark_in(content.busy, st.time), f);
            let is_static = t.is_static();
            let mark = (size > 0.0).then(|| {
                let x = if is_static && label.is_empty() {
                    (rect.centre().x - f32::midpoint(size, 0.0)).round()
                } else if is_static {
                    rect.x0 + f.time_gap
                } else {
                    rect.x0 + f.time_pad_left
                };
                centred_box(x, size, size)
            });
            let dated = time_date(&t, st.time);
            let text = (!label.is_empty()).then(|| cx.shape(dated.as_ref().map_or(label.as_str(), |(lead, _)| lead.as_str()), f.time_font, None));
            let date = dated.map(|(_, hour)| crate::states::slotted_date(hour, true, f.time_font, cx, None));
            let name = if content.busy { format!("{title}: time, {}, {}", t.label(), READING.to_lowercase()) } else { format!("{title}: time, {}", t.label()) };
            Placed { control, rect, hit, name, look: Look::Chip { text, flag: None, chevron: !is_static, mark, glyph: None, date } }
        }
        FrameControl::Menu => Placed { control, rect, hit, name: format!("Configure {title}"), look: Look::Menu },
        FrameControl::Grip | FrameControl::Icon | FrameControl::Title | FrameControl::Measure | FrameControl::Back | FrameControl::Crumb(_) | FrameControl::Total => Placed { control, rect, hit, name: title.clone(), look: Look::Menu },
    }
}

fn chip<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, radius: f32, lifted: bool, cx: &Ctx<'_>) {
    let f = &cx.styles.frame;
    let panel = cx.tokens.colour(f.panel_tint);
    match cx.tokens.mode {
        Mode::Light => {
            let g = &cx.tokens.lens;
            for (i, layer) in g.face(LensFaceRole::Plain).shadow.iter().enumerate() {
                out.b.shadow(key.child(("shadow", i)), rect, radius, &Shadow { dx: layer.x, dy: layer.y, blur: layer.blur, spread: layer.spread, color: layer.colour.into() });
            }
            let through = Through::frosted(cx.tokens.glass_saturation, 1.0).then(1.0, 1.0, panel.into()).then(g.frost.saturation, g.frost.brightness, Color::TRANSPARENT);
            let lift = if lifted { g.hover.lift } else { 1.0 };
            out.b.lens(
                key,
                rect,
                radius,
                &LensGlass { lens: LensId::face(LensFaceRole::Plain), flat_tint: g.flat.into(), frost: g.frost.blur, through, refracts: true, lift, fade: 0.0, source: GlassSource::Backdrop },
            );
        }
        Mode::Dark => {
            let fill = cx.tokens.colour(if lifted { f.chip_hover_band } else { f.chip_band });
            let flat = cx.tokens.glass(GlassTier::Flat, GlassSurface::Panel).tint;
            out.b.glass(
                key,
                rect,
                radius,
                &Glass {
                    tint: fill.over(panel).into(),
                    flat_tint: fill.over(flat).into(),
                    highlight: cx.ink(f.panel_highlight),
                    edge: cx.ink(f.panel_edge),
                    edge_width: cx.hairline(),
                    source: GlassSource::Backdrop,
                },
            );
        }
    }
}

pub fn marks<T: Hash + Clone>(content: &FrameContent, l: &FrameLayout, hover: Option<FrameControl>, _lit: bool, reduced: bool, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = &cx.styles.frame;
    let panel = Rect::new(0.0, 0.0, l.width, l.height);
    let full = cx.tokens.glass(GlassTier::Full, GlassSurface::Panel);
    let flat = cx.tokens.glass(GlassTier::Flat, GlassSurface::Panel);
    let radius = cx.radius(f.panel_radius);
    for (i, layer) in full.shadow.iter().enumerate() {
        out.b.shadow(
            Key::of(("frame", "shadow", i)),
            panel,
            radius,
            &Shadow { dx: layer.x, dy: layer.y, blur: layer.blur, spread: layer.spread, color: layer.colour.into() },
        );
    }
    out.b.glass(
        Key::of(("frame", "glass")),
        panel,
        radius,
        &Glass {
            tint: cx.tokens.colour(f.panel_tint).into(),
            flat_tint: flat.tint.into(),
            highlight: cx.ink(f.panel_highlight),
            edge: cx.ink(f.panel_edge),
            edge_width: full.edge_width,
            source: GlassSource::Backdrop,
        },
    );
    let root = Key::of(("frame", "region"));
    out.b.node(Node::new(root, Role::Region, panel).name(content.title.clone()));
    out.set_root(root);
    let bare = content.exported.is_some();
    if content.exported.is_none_or(|e| e.title || e.country) {
        out.b.rect(Key::of(("frame", "header", "rule")), Rect::new(0.0, f.header_height - cx.hairline(), l.width, f.header_height), &RectStyle::fill(cx.ink(f.header_rule)));
    }
    let header = (0.0, f.header_height);
    let chip_radius = cx.radius(RadiusRole::Chip);
    let node_of = |control: FrameControl| Key::of(("hit", crate::out::Target::<T>::Frame(control)));
    if let Some(g) = l.grip {
        let hovered = hover == Some(FrameControl::Grip);
        if hovered {
            out.b.rect(Key::of(("frame", "grip", "wash")), g, &RectStyle::fill(cx.ink(f.grip_hover_band)).radius(chip_radius));
        }
        let ink = if hovered { cx.ink(f.grip_hover_mark) } else { cx.ink(f.grip_mark) };
        icons::draw(out, Key::of(("frame", "grip")), g.centred(f.icon_size, f.icon_size), Icon::Grip, ink);
        out.hit_frame(FrameControl::Grip, hit_of(g, f.hit_target, f.header_height));
        out.node(Node::new(node_of(FrameControl::Grip), Role::Button, g).name(format!("Move {}", content.title)));
    }
    if let (Some(r), Some(a)) = (l.icon, &content.icon) {
        if let Some(icon) = Icon::from_handle(&a.handle) {
            let panel_bg: Color = flat.tint.into();
            let ink = mix(panel_bg, cx.ink(f.icon_mark), f.icon_opacity);
            icons::draw(out, Key::of(("frame", "icon")), r.centred(f.icon_glyph_size, f.icon_glyph_size), icon, ink);
        } else {
            art(out, Key::of(("frame", "icon")), r, a, cx.radius(RadiusRole::Mark), cx);
        }
        out.hit_frame(FrameControl::Icon, hit_of(r, f.hit_target, f.header_height));
        out.node(Node::new(node_of(FrameControl::Icon), Role::Image, r).name(content.title.clone()));
    }
    if let (Some(r), Some(d)) = (l.back, &content.back) {
        let hovered = hover == Some(FrameControl::Back);
        let plate = if hovered { f.back_hover_plate } else { f.back_plate };
        out.b.rect(Key::of(("frame", "back", "plate")), r, &RectStyle::fill(cx.ink(plate)).radius(cx.radius(RadiusRole::Chip).min(f32::midpoint(r.height(), 0.0))));
        icons::draw(out, Key::of(("frame", "back", "mark")), r.centred(f.chevron_size, f.chevron_size), Icon::ChevronLeft, cx.ink(if hovered { f.title_ink } else { f.back_mark }));
        out.hit_frame(FrameControl::Back, hit_of(r, f.hit_target, f.header_height));
        out.node(Node::new(node_of(FrameControl::Back), Role::Button, r).name(d.back(&content.title)));
    }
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
        && let Look::Chip { text, glyph, .. } = &p.look
    {
        let key = Key::of(("frame", p.control));
        let hovered = hover == Some(p.control);
        if hovered {
            let round = cx.radius(f.chip_radius).min(f32::midpoint(p.rect.height(), 0.0));
            out.b.rect(key.child("wash"), p.rect, &RectStyle::fill(cx.ink(f.menu_hover_band)).radius(round));
        }
        let ink = cx.ink(if hovered { f.title_ink } else { f.summary_ink });
        let x = p.rect.x0 + f.measure_pad_x;
        let shown = match (text, glyph) {
            (Some(t), _) => {
                out.b.text(key.child("text"), Point::new(x.round(), baseline(p.rect.y0, p.rect.height(), t)), t, ink);
                t.width
            }
            (None, Some((r, icon))) => {
                icons::draw(out, key.child("glyph"), *r, *icon, ink);
                r.width()
            }
            (None, None) => 0.0,
        };
        let ch = Rect::from_size(x + shown + f.measure_gap, (p.rect.centre().y - f32::midpoint(f.chevron_size, 0.0)).round(), f.chevron_size, f.chevron_size);
        icons::draw(out, key.child("chevron"), ch, Icon::ChevronDown, cx.ink(f.chevron_mark));
        out.hit_frame(p.control, p.hit);
        let label = content.measure.clone().unwrap_or_default();
        out.node(Node::new(node_of(p.control), Role::Button, p.rect).name(p.name.clone()).value(label.clone(), label));
    }
    if let (Some((x, t)), Some(text)) = (&l.summary, &content.summary) {
        out.b.text(Key::of(("frame", "summary")), Point::new(x.round(), baseline(header.0, header.1, t)), t, cx.ink(f.summary_ink));
        out.node(Node::new(Key::of(("frame", "summary")), Role::Label, Rect::new(*x, 0.0, x + t.width, f.header_height)).name(text.clone()));
    }
    for p in &l.controls {
        let key = Key::of(("frame", p.control));
        let hovered = hover == Some(p.control);
        match &p.look {
            Look::Chip { text, flag, chevron, mark, glyph, date } => {
                let is_static_time = p.control == FrameControl::Time && content.time.is_some_and(TimeChip::is_static);
                let held = p.control == FrameControl::Time && content.time.is_some_and(|t| matches!(t.unwrapped(), TimeChip::Held { .. }));
                if !is_static_time && !bare {
                    let pill_radius = cx.radius(f.chip_radius).min(f32::midpoint(p.rect.height(), 0.0));
                    chip(out, key, p.rect, pill_radius, hovered || held, cx);
                }
                let (pad_left, part_gap, chevron_gap) = match p.control {
                    FrameControl::Country if bare => (0.0, f.country_gap, 0.0),
                    FrameControl::Country => (
                        if flag.is_some() || glyph.is_some() { f.country_pad_left } else { f.view_menu_pad_left },
                        f.country_gap,
                        if text.is_some() { f.country_chevron_gap } else { f.country_compact_gap },
                    ),
                    FrameControl::ViewMenu => (f.view_menu_pad_left, f.view_menu_gap, f.view_menu_gap),
                    FrameControl::Time if is_static_time => (f.time_gap, f.time_gap, f.time_gap),
                    FrameControl::Time => (f.time_pad_left, f.time_gap, f.time_gap),
                    _ => (f.view_menu_pad_left, f.view_menu_gap, f.view_menu_gap),
                };
                let mut x = p.rect.x0 + pad_left;
                if let (Some(r), Some(c)) = (flag, &content.country)
                    && let Some(a) = &c.art
                {
                    if let Some(icon) = Icon::from_handle(&a.handle) {
                        icons::draw(out, key.child("icon"), *r, icon, cx.ink(f.time_mark));
                    } else {
                        art(out, key.child("flag"), *r, a, f.chip_flag_radius, cx);
                    }
                    x = r.x1 + if text.is_some() { part_gap } else { chevron_gap };
                }
                if let Some((r, icon)) = glyph {
                    let ink = if p.control == FrameControl::ViewMenu { f.view_menu_ink } else { f.time_mark };
                    icons::draw(out, key.child("glyph"), *r, *icon, cx.ink(ink));
                    x = r.x1 + if text.is_some() { part_gap } else { chevron_gap };
                }
                if let Some(r) = mark {
                    let form = if l.width < f.compact_width { Form::Icon } else { Form::Full };
                    match content.time.map(|t| t.mark_in(content.busy, form)) {
                        Some(Mark::Dot) => {
                            let dot_ink = cx.ink(if hovered && !is_static_time { f.live_hover_mark } else { f.live_mark });
                            if content.time.is_some_and(|t| matches!(t.unwrapped(), TimeChip::Live { playing: true })) {
                                let halo = r.inset(-f.live_pulse_inset);
                                out.pulse(Pulse {
                                    key: key.child("pulse"),
                                    low: 0.0,
                                    high: f.live_pulse_opacity,
                                    period: crate::pose::seconds(f.pulse_ms),
                                    phase: 0.0,
                                    only_playing: true,
                                });
                                out.b.rect(key.child("halo"), halo, &RectStyle::fill(dot_ink).radius(halo.width()));
                                out.still();
                            }
                            out.b.rect(key.child("dot"), *r, &RectStyle::fill(dot_ink).radius(r.width()));
                        }
                        Some(Mark::Ring) => {
                            out.b.rect(
                                key.child("ring"),
                                *r,
                                &RectStyle::fill(Color::TRANSPARENT).radius(r.width()).stroke(f.pinned_dot_stroke, cx.ink(f.time_mark)),
                            );
                        }
                        Some(Mark::Clock) => {
                            icons::draw(out, key.child("clock"), *r, Icon::Clock, cx.ink(f.time_mark));
                        }
                        Some(Mark::Spinner) => {
                            let c = r.centre();
                            let outer = f32::midpoint(r.width(), 0.0);
                            let turn = if reduced { 0.0 } else { crate::pose::seconds(f.spinner_turn_ms) };
                            out.b.turning_arc(key.child("spinner"), c, (outer - f.spinner_stroke, outer), PI + FRAC_PI_2, turn, cx.ink(f.spinner_mark));
                        }
                        _ => {}
                    }
                    x = r.x1 + if text.is_some() { part_gap } else { chevron_gap };
                }
                if let Some(t) = text {
                    let ink = match p.control {
                        FrameControl::ViewMenu => f.view_menu_ink,
                        FrameControl::Time if is_static_time => f.summary_ink,
                        _ if held => f.chip_held_ink,
                        _ => f.chip_ink,
                    };
                    out.b.text(key.child("text"), Point::new(x.round(), baseline(p.rect.y0, p.rect.height(), t)), t, cx.ink(ink));
                    x += t.width;
                    if let Some(d) = date {
                        for (i, (part, at)) in d.parts.iter().enumerate() {
                            out.b.text(key.child(("date", i)), Point::new((x + at).round(), baseline(p.rect.y0, p.rect.height(), part)), part, cx.ink(ink));
                        }
                        x += d.width;
                    }
                    x += chevron_gap;
                }
                if *chevron {
                    let ch = Rect::from_size(x, (p.rect.centre().y - f32::midpoint(f.chevron_size, 0.0)).round(), f.chevron_size, f.chevron_size);
                    icons::draw(out, key.child("chevron"), ch, Icon::ChevronDown, cx.ink(f.chevron_mark));
                }
            }
            Look::Menu => {
                if hovered {
                    let round = cx.radius(f.chip_radius).min(f32::midpoint(p.rect.height().min(p.rect.width()), 0.0));
                    out.b.rect(key.child("wash"), p.rect, &RectStyle::fill(cx.ink(f.menu_hover_band)).radius(round));
                }
                let ink = if hovered { f.menu_hover_mark } else { f.menu_mark };
                icons::draw(out, key, p.rect.centred(f.icon_size, f.icon_size), Icon::Settings, cx.ink(ink));
            }
        }
        let is_static_time = p.control == FrameControl::Time && content.time.is_some_and(TimeChip::is_static);
        if is_static_time {
            out.node(Node::new(node_of(p.control), Role::Label, p.rect).name(p.name.clone()));
        } else {
            out.hit_frame(p.control, p.hit);
            let mut node = Node::new(node_of(p.control), Role::Button, p.rect).name(p.name.clone());
            if let (FrameControl::Country, Some(c)) = (p.control, &content.country) {
                node = node.value(c.label.clone(), c.label.clone());
            }
            out.node(node);
        }
    }
}
