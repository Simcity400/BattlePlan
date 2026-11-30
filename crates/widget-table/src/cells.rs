use scene_marks::{Color, Point, Rect, ShapedText, Tween};
use scene_style::{ColourRole, RadiusRole, TypeRole};
use widget_core::ctx::{Ctx, baseline};
use widget_core::date::format_date_time;
use widget_core::format::{FormatOptions, format_text};
use widget_core::model::Paint;
use widget_core::{Art, Format, Formatted, Look, TextValue, Value, format_value};

use crate::fit::Col;
use crate::layout::{Mark, Spoken};
use crate::model::{Figure, FlagList, Icons, Kind, Mark as MarkCell, StockForm, StatusMark, TableCell, TableModel, Tone};
use crate::order;

pub fn hours_per_day() -> i32 {
    game_model::calendar::HOURS_PER_DAY
}

pub fn formatted(v: &Value, format: &Format) -> Formatted {
    format_value(v, format, &FormatOptions::default()).unwrap_or_else(|_| {
        let text = v.measured().map_or_else(String::new, |f| f.to_string());
        Formatted { look: Look::Figure, drawn: text.clone(), exact: text.clone(), spoken: text, reason: None }
    })
}

pub fn name_of(t: &TextValue) -> Formatted {
    format_text(t, &FormatOptions { figure: Some("Name"), ..FormatOptions::default() })
}

pub fn text_of(t: &TextValue) -> Formatted {
    format_text(t, &FormatOptions::default())
}

pub fn date_of(v: &Value) -> Formatted {
    match v.measured().and_then(|f| i32::try_from(f.trunc()).ok()) {
        Some(h) => {
            let text = format_date_time(h);
            let look = if v.reason().is_some() { Look::Partial } else { Look::Figure };
            let spoken = match v.reason() {
                Some(r) => format!("{text}, partial: {r}"),
                None => text.clone(),
            };
            Formatted { look, drawn: text.clone(), exact: text, spoken, reason: v.reason().cloned() }
        }
        None => formatted(v, &Format::Integer),
    }
}

pub fn day_of(v: &Value) -> Option<String> {
    v.measured().and_then(|f| i32::try_from(f.trunc()).ok()).map(widget_core::date::format_day)
}

pub fn signed(f: &Formatted, v: &Value) -> String {
    match v.measured() {
        Some(m) if !m.is_negative() && !m.is_zero() && !f.drawn.starts_with('+') => format!("+{}", f.drawn),
        Some(m) if m.is_zero() => format!("\u{b1}{}", f.drawn),
        _ => f.drawn.clone(),
    }
}

pub struct CellCx<'a, 'b> {
    pub prints: &'a std::cell::RefCell<order::Prints>,
    pub model: &'a TableModel,
    pub row: usize,
    pub next: Option<(&'a TableModel, usize, usize)>,
    pub column: usize,
    pub col: &'a Col,
    pub x0: f32,
    pub x1: f32,
    pub cell_x0: f32,
    pub cell_x1: f32,
    pub height: f32,
    pub indent: f32,
    pub muted: bool,
    pub strong: bool,
    pub show_date: bool,
    pub hover: bool,
    pub sorted: bool,
    pub cx: &'a Ctx<'b>,
    pub marks: Vec<Mark>,
    pub hits: Vec<(crate::layout::TableTarget, Rect)>,
}

impl CellCx<'_, '_> {
    fn print(&self, make: impl FnOnce() -> Formatted) -> std::sync::Arc<Formatted> {
        self.prints.borrow_mut().get(self.row, self.column, self.model.columns().len(), make)
    }

    fn mid(&self) -> f32 {
        f32::midpoint(self.height, 0.0)
    }

    fn ink(&self, role: ColourRole) -> Color {
        self.cx.ink(role)
    }

    fn primary(&self) -> Color {
        if self.muted { self.ink(ColourRole::TextSecondary) } else { self.ink(ColourRole::TextPrimary) }
    }

    fn room(&self) -> f32 {
        (self.x1 - self.x0 - self.indent).max(0.0)
    }

    fn text_at(&mut self, x: f32, text: ShapedText, ink: Color) -> f32 {
        let w = text.width;
        let y = baseline(0.0, self.height, &text);
        self.marks.push(Mark::Text { origin: Point::new(x.round(), y), text, ink });
        w
    }

    fn shape(&self, s: &str, role: TypeRole, max: Option<f32>) -> ShapedText {
        self.cx.shape(s, role, max)
    }

    fn figure_font(&self) -> TypeRole {
        if self.strong { TypeRole::BodyStrong } else { self.cx.styles.table.figure_font }
    }

    fn right_text(&mut self, right: f32, s: &str, role: TypeRole, ink: Color, room: f32) -> f32 {
        let t = self.shape(s, role, Some(room.max(0.0)));
        let x = right - t.width;
        self.text_at(x, t, ink);
        x
    }

    fn left_text(&mut self, left: f32, s: &str, role: TypeRole, ink: Color, room: f32) -> f32 {
        let t = self.shape(s, role, Some(room.max(0.0)));
        left + self.text_at(left, t, ink)
    }

    fn hatch_chip(&mut self, end: bool, left: f32, right: f32) -> Rect {
        let st = &self.cx.styles.table;
        let w = st.missing_chip_w.min((right - left).max(0.0));
        let h = st.missing_chip_h.min(self.height);
        let x = if end { right - w } else { left };
        let r = Rect::from_size(x, (self.mid() - f32::midpoint(h, 0.0)).round(), w, h);
        self.marks.push(Mark::Hatch { rect: r });
        let dash = self.shape(widget_core::format::NOT_APPLICABLE_LABEL, st.missing_font, None);
        let dx = r.centre().x - f32::midpoint(dash.width, 0.0);
        let ink = self.ink(st.missing_ink);
        self.text_at(dx, dash, ink);
        r
    }

    fn missing(&mut self, f: &Formatted, end: bool, left: f32, right: f32) {
        match f.look {
            Look::NotApplicable => {
                let ink = self.ink(ColourRole::TextTertiary);
                if end {
                    self.right_text(right, &f.drawn, self.cx.styles.table.figure_font, ink, right - left);
                } else {
                    self.left_text(left, &f.drawn, self.cx.styles.table.figure_font, ink, right - left);
                }
            }
            Look::Pending => {
                let fr = &self.cx.styles.frame;
                let w = fr.skeleton_figure_width.min((right - left).max(0.0));
                let x = if end { right - w } else { left };
                let r = Rect::from_size(x, (self.mid() - f32::midpoint(fr.skeleton_bar_height, 0.0)).round(), w, fr.skeleton_bar_height);
                self.marks.push(Mark::Fill { rect: Tween::from(r), colour: self.ink(ColourRole::FillControlHover), radius: self.cx.radius(RadiusRole::Mark) });
            }
            _ => {
                self.hatch_chip(end, left, right);
            }
        }
    }

    fn partial_tab(&mut self, f: &Formatted, right: f32) {
        if !matches!(f.look, Look::Partial | Look::AtLeast) {
            return;
        }
        let st = &self.cx.styles.table;
        let r = Rect::from_size(right + st.split_gap, (self.mid() - f32::midpoint(st.partial_tab_h, 0.0)).round(), st.partial_tab_w, st.partial_tab_h);
        self.marks.push(Mark::Hatch { rect: r });
    }

    fn figure(&mut self, f: &Formatted, text: &str, right: f32, room: f32) -> f32 {
        let (role, ink) = (self.figure_font(), self.primary());
        self.figure_in(f, text, right, room, role, ink)
    }

    fn figure_in(&mut self, f: &Formatted, text: &str, right: f32, room: f32, role: TypeRole, ink: Color) -> f32 {
        let lead = if f.look == Look::AtLeast { "\u{2265} " } else { "" };
        let x = self.right_text(right, text, role, ink, room);
        if !lead.is_empty() {
            let ink = self.ink(ColourRole::TextTertiary);
            let t = self.shape(lead, role, None);
            let lw = t.width;
            self.text_at(x - lw, t, ink);
            self.partial_tab(f, right);
            return x - lw;
        }
        self.partial_tab(f, right);
        x
    }

    fn fraction(f: &Figure, cell: &TableCell, model: &TableModel, column: usize) -> Option<f32> {
        if let Some(b) = &f.bar {
            return b.measured().map(|x| (x.approx_f64() as f32).clamp(0.0, 1.0));
        }
        let v = order::magnitude(model.look(column).kind, cell)?;
        let max = order::maximum(model, column)?;
        Some((v / max) as f32).map(|x| x.clamp(0.0, 1.0))
    }

    fn now(&self, f: &Figure, cell: &TableCell) -> Option<f32> {
        Self::fraction(f, cell, self.model, self.column)
    }

    fn later(&self, f: &Figure, now: Option<f32>) -> Option<f32> {
        let Some((nm, nr, nc)) = self.next else { return now };
        let cell = nm.rows.cell(nr, nc);
        let Some(nf) = cell.figure() else { return now };
        let explicit = f.bar.is_some() && nf.bar.is_some();
        if !explicit && !(order::scale(self.model, self.column).complete && order::scale(nm, nc).complete) {
            return now;
        }
        Self::fraction(nf, cell, nm, nc).or(now)
    }

    fn tone(&self, tone: Tone) -> Color {
        match tone {
            Tone::Plain => self.primary(),
            Tone::Secondary => self.ink(ColourRole::TextSecondary),
            Tone::Muted | Tone::Grey => self.ink(ColourRole::TextTertiary),
            Tone::Accent => self.ink(ColourRole::AccentInk),
            Tone::Positive => self.ink(ColourRole::TextPositive),
            Tone::Negative => self.ink(ColourRole::TextNegative),
            Tone::Warning => self.ink(ColourRole::TextWarning),
        }
    }

    fn fill_tone(&self, tone: Tone) -> Color {
        match tone {
            Tone::Negative => self.ink(ColourRole::Negative),
            Tone::Grey | Tone::Muted => self.ink(ColourRole::TextTertiary),
            Tone::Positive => self.ink(ColourRole::Positive),
            _ => self.ink(ColourRole::Accent),
        }
    }

    fn art(&mut self, x: f32, w: f32, h: f32, art: &Art) -> f32 {
        let r = Rect::from_size(x.round(), (self.mid() - f32::midpoint(h, 0.0)).round(), w, h);
        let radius = self.cx.radius(RadiusRole::Mark).min(f32::midpoint(h, 0.0));
        self.marks.push(Mark::Art { rect: r, art: art.clone(), radius });
        w
    }

    fn track(&mut self, left: f32, width: f32, from: f32, to: f32, colour: Color) {
        let st = &self.cx.styles.table;
        let h = st.track_height;
        let y = (self.mid() - f32::midpoint(h, 0.0)).round();
        let radius = f32::midpoint(h, 0.0);
        self.marks.push(Mark::Fill { rect: Tween::from(Rect::from_size(left, y, width, h)), colour: self.ink(ColourRole::BarTrack), radius });
        let r = |f: f32| Rect::from_size(left, y, width * f, h);
        self.marks.push(Mark::Fill { rect: Tween::new(r(from), r(to)), colour, radius });
    }

    fn split(&mut self, left: f32, width: f32, y: f32, h: f32, segments: &[crate::model::Segment]) {
        let gap = self.cx.styles.table.split_gap;
        let mut x = left;
        let n = segments.len();
        for (k, s) in segments.iter().enumerate() {
            let share = (s.share.approx_f64() as f32).clamp(0.0, 1.0);
            let w = (width * share - if k + 1 < n { gap } else { 0.0 }).max(0.0);
            let r = Rect::from_size(x, y, w, h);
            if s.hatched {
                self.marks.push(Mark::Hatch { rect: r });
            } else {
                self.marks.push(Mark::Fill { rect: Tween::from(r), colour: s.paint.resolve(self.cx.tokens), radius: 0.0 });
            }
            x += width * share;
        }
    }
}

fn spoken(cc: &CellCx<'_, '_>, printed: String, spoken: String) -> Option<Spoken> {
    let label = cc.model.columns()[cc.column].label.to_string();
    Some(Spoken { column: cc.column, rect: Rect::default(), label, printed, spoken })
}

pub fn place(cc: &mut CellCx<'_, '_>) -> Option<Spoken> {
    let model = cc.model;
    let look = model.look(cc.column);
    let format = model.columns()[cc.column].format.clone();
    let cell = model.rows.cell(cc.row, cc.column);
    let st = &cc.cx.styles.table;
    let (left, right) = (cc.x0 + cc.indent, cc.x1);
    match (&cell, look.kind) {
        (TableCell::Blank, _) => spoken(cc, String::new(), String::new()),
        (TableCell::Figure(fig), kind) => {
            let f = cc.print(|| formatted(&fig.value, &format));
            let room = cc.room();
            if f.look.is_missing() {
                cc.missing(&f, cc.col.end, left, right);
                return spoken(cc, f.drawn.clone(), f.spoken.clone());
            }
            let sign = matches!(kind, Kind::TwoWay | Kind::Shaded);
            let text = if sign { signed(&f, &fig.value) } else { f.drawn.clone() };
            let mut printed = text.clone();
            let mut right_edge = right;
            if let Some(of) = &fig.of {
                let o = formatted(of, &format);
                let tail = format!(" / {}", o.drawn);
                let ink = cc.ink(ColourRole::TextSecondary);
                let t = cc.shape(&tail, cc.figure_font(), None);
                right_edge -= t.width;
                cc.text_at(right_edge, t, ink);
                printed = format!("{printed}{tail}");
            }
            if let Some(note) = &fig.note {
                let ink = cc.ink(ColourRole::TextSecondary);
                let t = cc.shape(&format!(" {}", note.as_str()), st.note_font, None);
                if t.width + st.bar_gap < room {
                    right_edge -= t.width;
                    cc.text_at(right_edge, t, ink);
                    printed = format!("{printed} {}", note.as_str());
                }
            }
            match kind {
                Kind::Track | Kind::Share => {
                    let now = cc.now(fig, cell);
                    let later = cc.later(fig, now);
                    let show_track = kind == Kind::Track || (cc.sorted && room >= st.share_figure_slot + st.share_track_width + st.bar_gap);
                    if show_track && let Some(n) = now {
                        let colour = match kind {
                            Kind::Share => fig.paint.map_or(cc.ink(ColourRole::DataMeasure), |p| p.resolve(cc.cx.tokens)),
                            _ => if fig.alert { cc.ink(ColourRole::Negative) } else { cc.fill_tone(look.tone) },
                        };
                        let tw = if kind == Kind::Share { st.share_track_width } else { st.track_width.min((room - st.bar_gap).max(0.0)) };
                        cc.track(left, tw, n, later.unwrap_or(n), colour);
                    }
                }
                Kind::TwoWay => {
                    if room >= st.two_way_slot + st.bar_gap {
                        let f_now = cc.now(fig, cell).unwrap_or(0.0) * fig.value.measured().map_or(0.0, |m| if m.is_negative() { -1.0 } else { 1.0 });
                        let half = f32::midpoint(st.two_way_slot, 0.0);
                        let centre = left + half;
                        let h = st.two_way_bar_height;
                        let y = (cc.mid() - f32::midpoint(h, 0.0)).round();
                        let grey = cc.ink(ColourRole::BarTrack);
                        cc.marks.push(Mark::Rule { rect: Rect::new(centre, y, centre + cc.cx.hairline(), y + h), role: ColourRole::Axis });
                        let r = |f: f32| if f >= 0.0 { Rect::new(centre, y, centre + half * f, y + h) } else { Rect::new(centre + half * f, y, centre, y + h) };
                        let ink = cc.ink(ColourRole::TextTertiary);
                        cc.marks.push(Mark::Fill { rect: Tween::from(r(f_now)), colour: if f_now == 0.0 { grey } else { ink }, radius: cc.cx.radius(RadiusRole::Mark) });
                    }
                }
                Kind::Shaded => {
                    if let Some(fr) = cc.now(fig, cell).filter(|x| *x > 0.0) {
                        let alpha = st.shaded_min_opacity + st.shaded_span_opacity * fr;
                        let positive = fig.value.measured().is_some_and(|m| !m.is_negative());
                        let colour = if positive { cc.ink(ColourRole::Accent) } else { cc.ink(ColourRole::Negative) };
                        let h = st.shaded_height.min(cc.height);
                        let r = Rect::new(cc.cell_x0 + f32::midpoint(st.cell_pad_x, 0.0), (cc.mid() - f32::midpoint(h, 0.0)).round(), cc.cell_x1 - f32::midpoint(st.cell_pad_x, 0.0), (cc.mid() + f32::midpoint(h, 0.0)).round());
                        cc.marks.push(Mark::Fill { rect: Tween::from(r), colour: colour.with_alpha(alpha), radius: cc.cx.radius(RadiusRole::Mark) });
                    }
                }
                Kind::Skill => {
                    if let Some(icon) = fig.art.as_ref().or(look.icon.as_ref()) {
                        let s = st.icon_size;
                        cc.art(left, s, s, icon);
                    }
                }
                _ => {}
            }
            if !fig.split.is_empty() && kind == Kind::Figure && room > st.track_width + st.bar_gap {
                let y = (cc.mid() - f32::midpoint(st.track_height, 0.0)).round();
                let split = fig.split.clone();
                cc.split(left, st.track_width, y, st.track_height, &split);
            }
            if let Some(prefix) = &fig.prefix {
                let ink = cc.ink(ColourRole::TextSecondary);
                let pre = prefix.as_str().to_owned();
                cc.left_text(left, &pre, st.note_font, ink, room);
            }
            if cc.col.bars
                && !cc.strong
                && let Some(m) = fig.value.measured()
            {
                let behind = st.behind_bar_height.get(cc.model.spec().density);
                if behind <= cc.height && !m.is_zero() {
                    let now = cc.now(fig, cell).unwrap_or(0.0);
                    let later = cc.later(fig, Some(now)).unwrap_or(now);
                    let y = (cc.mid() - f32::midpoint(behind, 0.0)).round();
                    let colour = fig.paint.or_else(|| row_paint(model, cc.row)).map_or(cc.ink(ColourRole::DataMeasure), |p| p.resolve(cc.cx.tokens)).with_alpha(st.behind_bar_opacity);
                    let anchor = right + f32::midpoint(st.cell_pad_x, 0.0);
                    let span = st.behind_bar_max_width.min((anchor - cc.cell_x0).max(0.0));
                    let r = |f: f32| Rect::new(anchor - span * f, y, anchor, y + behind);
                    cc.marks.push(Mark::Fill { rect: Tween::new(r(now), r(later)), colour, radius: cc.cx.radius(st.behind_bar_radius) });
                }
            }
            if !text.is_empty() {
                cc.figure(&f, &text, right_edge, room);
            }
            let spoken_text = if sign { format!("{}{}", if text.starts_with('+') { "+" } else { "" }, f.spoken) } else { f.spoken.clone() };
            let spoken_text = match &fig.of {
                Some(of) => format!("{spoken_text} of {}", formatted(of, &format).spoken),
                None => spoken_text,
            };
            spoken(cc, printed, spoken_text)
        }
        (TableCell::Text(t, note), _) => {
            let f = cc.print(|| text_of(t));
            if f.look.is_missing() {
                cc.missing(&f, false, left, right);
            } else {
                let ink = match look.tone {
                    Tone::Plain => cc.primary(),
                    other => cc.tone(other),
                };
                let role = if cc.strong { TypeRole::BodyStrong } else { st.name_font };
                let end = cc.left_text(left, &f.drawn, role, ink, cc.room());
                if let Some(n) = note {
                    let ink = cc.ink(ColourRole::TextSecondary);
                    let s = format!(" {}", n.as_str());
                    cc.left_text(end, &s, st.note_font, ink, right - end);
                }
            }
            spoken(cc, f.drawn.clone(), f.spoken.clone())
        }
        (TableCell::Who(w), _) => {
            let f = cc.print(|| name_of(&w.name));
            let mut x = left;
            if let Some(a) = &w.art {
                x += cc.art(x, st.flag_w, st.flag_h, a) + st.flag_gap;
            } else if look.kind == Kind::Who && cc.model.look(cc.column).kind == Kind::Who && w.paint.is_some() {
                let s = st.status_dot;
                let colour = w.paint.map_or(cc.ink(ColourRole::DataMeasure), |p| p.resolve(cc.cx.tokens));
                cc.marks.push(Mark::Fill { rect: Tween::from(Rect::from_size(x, (cc.mid() - f32::midpoint(s, 0.0)).round(), s, s)), colour, radius: f32::midpoint(s, 0.0) });
                x += s + st.flag_gap;
            }
            let ink = if f.look.is_missing() { cc.ink(ColourRole::TextSecondary) } else { cc.primary() };
            let role = if cc.strong { TypeRole::BodyStrong } else { st.name_font };
            let end = cc.left_text(x, &f.drawn, role, ink, right - x);
            if let Some(n) = &w.note {
                let ink = cc.ink(ColourRole::TextSecondary);
                let s = format!(" \u{b7} {}", n.as_str());
                cc.left_text(end, &s, st.note_font, ink, right - end);
            }
            spoken(cc, f.drawn.clone(), f.spoken.clone())
        }
        (TableCell::Flags(FlagList::Absent(v)), _) => {
            let f = formatted(v, &format);
            cc.missing(&f, false, left, right);
            spoken(cc, f.drawn.clone(), f.spoken.clone())
        }
        (TableCell::Flags(FlagList::Listed(list)), _) => {
            let step = st.flag_w + st.flags_gap;
            let fits = |k: usize| k as f32 * step - st.flags_gap <= right - left;
            let more = |k: usize| cc.shape(&format!("+{}", list.len() - k), st.note_font, None).width + st.flags_gap;
            let mut shown = list.len();
            while shown > 0 && !(fits(shown) && (shown == list.len() || shown as f32 * step + more(shown) <= right - left)) {
                shown -= 1;
            }
            let mut x = left;
            for w in list.iter().take(shown) {
                let art = w.art.clone().unwrap_or_else(|| Art::new("", w.name.text().map_or("?", |t| t.as_str()).chars().next().map(String::from).unwrap_or_default()));
                cc.art(x, st.flag_w, st.flag_h, &art);
                x += step;
            }
            if shown < list.len() {
                let label = format!("+{}", list.len() - shown);
                let ink = cc.ink(ColourRole::TextSecondary);
                cc.left_text(x, &label, st.note_font, ink, (right - x).max(0.0));
            }
            let names: Vec<String> = list.iter().map(|w| name_of(&w.name).spoken).collect();
            let s = names.join(", ");
            spoken(cc, s.clone(), s)
        }
        (TableCell::Icons(Icons::Missing(reason)), _) => {
            cc.hatch_chip(false, left, right);
            spoken(cc, widget_core::format::NOT_RECORDED_LABEL.to_owned(), format!("Not recorded: {reason}"))
        }
        (TableCell::Icons(Icons::Listed(list)), _) => {
            if list.is_empty() {
                let ink = cc.ink(ColourRole::TextTertiary);
                cc.left_text(left, widget_core::format::NOT_APPLICABLE_LABEL, st.figure_font, ink, right - left);
                return spoken(cc, "None".to_owned(), "None".to_owned());
            }
            let mut x = left;
            let mut names = Vec::new();
            for i in list.iter() {
                let count = i.count.filter(|c| *c > 1).map(|c| format!("\u{d7}{c}"));
                names.push(match &count {
                    Some(c) => format!("{} {c}", i.name.as_str()),
                    None => i.name.as_str().to_owned(),
                });
                if x + st.icon_size > right {
                    continue;
                }
                x += cc.art(x, st.icon_size, st.icon_size, &i.art);
                if let Some(c) = count {
                    let ink = cc.ink(ColourRole::TextSecondary);
                    x = cc.left_text(x, &c, TypeRole::Micro, ink, right - x);
                }
                x += st.icon_gap;
            }
            let s = names.join(", ");
            spoken(cc, s.clone(), s)
        }
        (TableCell::Hour(v), _) => {
            let f = date_of(v);
            if f.look.is_missing() {
                cc.missing(&f, cc.col.end, left, right);
            } else if cc.show_date {
                let ink = cc.ink(ColourRole::TextSecondary);
                let day = day_of(v).unwrap_or_else(|| f.drawn.clone());
                cc.left_text(left, &day, st.figure_font, ink, right - left);
            }
            let printed = if f.look.is_missing() { f.drawn } else { day_of(v).unwrap_or(f.drawn) };
            spoken(cc, printed, f.spoken)
        }
        (TableCell::WinRate(rate), _) => {
            let (won, lost) = (&rate.won, &rate.lost);
            let (fw, fl) = (formatted(won, &format), formatted(lost, &format));
            if fw.look.is_missing() || fl.look.is_missing() || fw.reason.is_some() || fl.reason.is_some() {
                let f = if fw.look.is_missing() || fw.reason.is_some() { &fw } else { &fl };
                cc.hatch_chip(true, left, right);
                return spoken(cc, f.drawn.clone(), f.spoken.clone());
            }
            let text = format!("{}\u{2013}{}", fw.drawn, fl.drawn);
            let role = cc.figure_font();
            let ink = cc.primary();
            let tx = cc.right_text(right, &text, role, ink, cc.room());
            let (w, l) = (won.measured().map_or(0.0, |x| x.approx_f64()), lost.measured().map_or(0.0, |x| x.approx_f64()));
            let tw = (tx - left - st.bar_gap).min(st.track_width);
            if w + l > 0.0 && tw > 0.0 {
                let share = (w / (w + l)) as f32;
                let y = (cc.mid() - f32::midpoint(st.track_height, 0.0)).round();
                let won_r = Rect::from_size(left, y, tw * share, st.track_height);
                let lost_r = Rect::new(left + tw * share, y, left + tw, y + st.track_height);
                cc.marks.push(Mark::Fill { rect: Tween::from(won_r), colour: cc.ink(ColourRole::Positive), radius: 0.0 });
                cc.marks.push(Mark::Fill { rect: Tween::from(lost_r), colour: cc.ink(ColourRole::Negative), radius: 0.0 });
            }
            spoken(cc, text, format!("{} won, {} lost", fw.spoken, fl.spoken))
        }
        (TableCell::Stock(s), Kind::Stock(form)) => {
            let (p, n, b) = (formatted(&s.produced, &format), formatted(&s.need, &format), formatted(&s.balance, &format));
            let short = s.balance.measured().is_some_and(|m| m.is_negative());
            let printed = format!("{} \u{2212} {} = {}", p.drawn, n.drawn, b.drawn);
            let spoken_text = format!("produced {}, needed {}, balance {}", p.spoken, n.spoken, b.spoken);
            match form {
                StockForm::Net => {
                    if b.look.is_missing() {
                        cc.missing(&b, true, left, right);
                    } else if !s.ai && let Some(share) = s.share {
                        let half = f32::midpoint(right - left, 0.0);
                        let centre = left + half;
                        let f = (share.approx_f64() as f32).clamp(-1.0, 1.0);
                        let h = st.two_way_bar_height;
                        let y = (cc.mid() - f32::midpoint(h, 0.0)).round();
                        let r = if f >= 0.0 { Rect::new(centre, y, centre + half * f, y + h) } else { Rect::new(centre + half * f, y, centre, y + h) };
                        let colour = if f < 0.0 { cc.ink(ColourRole::Negative) } else { cc.ink(ColourRole::Accent) };
                        cc.marks.push(Mark::Rule { rect: Rect::new(centre, y, centre + cc.cx.hairline(), y + h), role: ColourRole::Axis });
                        cc.marks.push(Mark::Fill { rect: Tween::from(r), colour, radius: cc.cx.radius(RadiusRole::Mark) });
                    }
                }
                StockForm::Sum => {
                    let parts = [
                        (&p, cc.primary()),
                        (&n, cc.primary()),
                        (&b, if short { cc.ink(ColourRole::TextNegative) } else { cc.primary() }),
                    ];
                    let slot = ((right - left) / parts.len() as f32).floor();
                    for (k, (f, ink)) in parts.into_iter().enumerate() {
                        if s.ai && k > 0 {
                            break;
                        }
                        let r = left + slot * (k as f32 + 1.0) - st.operator_slot;
                        if f.look.is_missing() {
                            cc.hatch_chip(true, r - slot + st.operator_slot, r);
                        } else {
                            let role = cc.figure_font();
                            cc.figure_in(f, &f.drawn, r, slot - st.operator_slot, role, ink);
                        }
                        let op = match k {
                            0 => Some("\u{2212}"),
                            1 => Some("="),
                            _ => None,
                        };
                        if let Some(op) = op
                            && !s.ai
                        {
                            let ink = cc.ink(ColourRole::TextSecondary);
                            let t = cc.shape(op, st.figure_font, None);
                            let ox = r + f32::midpoint(st.operator_slot, -t.width);
                            cc.text_at(ox, t, ink);
                        }
                    }
                }
                StockForm::Balance => {
                    let (shown, text) = if s.ai {
                        (&p, if p.look.is_missing() { "Production not recorded".to_owned() } else { format!("{} produced a day", p.drawn) })
                    } else if b.look.is_missing() {
                        (&b, "Balance not recorded".to_owned())
                    } else {
                        (&b, format!("{} a day", b.drawn))
                    };
                    let ink = if short { cc.ink(ColourRole::TextNegative) } else { cc.primary() };
                    cc.figure_in(shown, &text, right, right - left, TypeRole::BodyStrong, ink);
                }
            }
            spoken(cc, printed, spoken_text)
        }
        (TableCell::Status(s), _) => {
            let f = text_of(&s.word);
            if f.look.is_missing() {
                cc.missing(&f, false, left, right);
                return spoken(cc, f.drawn, f.spoken);
            }
            let colour = cc.fill_tone(s.tone);
            let d = st.status_dot;
            let r = Rect::from_size(left, (cc.mid() - f32::midpoint(d, 0.0)).round(), d, d);
            match s.mark {
                StatusMark::Dot | StatusMark::Fill => cc.marks.push(Mark::Fill { rect: Tween::from(r), colour, radius: f32::midpoint(d, 0.0) }),
                StatusMark::Outline => cc.marks.push(Mark::Ring { rect: r, colour, width: cc.cx.hairline() + cc.cx.hairline(), radius: f32::midpoint(d, 0.0) }),
            }
            let ink = cc.primary();
            cc.left_text(left + d + st.status_gap, &f.drawn, st.name_font, ink, right - left - d - st.status_gap);
            spoken(cc, f.drawn, f.spoken)
        }
        (TableCell::Action(label), _) => {
            let t = cc.shape(label.as_str(), TypeRole::Label, None);
            let w = (t.width + st.action_pad_x + st.action_pad_x).min((right - left).max(0.0));
            let h = st.action_height.min(cc.height);
            let r = Rect::from_size(right - w, (cc.mid() - f32::midpoint(h, 0.0)).round(), w, h);
            let fill = if cc.hover { ColourRole::FillControlHover } else { ColourRole::FillControl };
            cc.marks.push(Mark::Fill { rect: Tween::from(r), colour: cc.ink(fill), radius: cc.cx.radius(RadiusRole::Control) });
            let ink = cc.ink(ColourRole::TextPrimary);
            let tx = r.centre().x - f32::midpoint(t.width, 0.0);
            cc.text_at(tx, t, ink);
            let s = label.as_str().to_owned();
            spoken(cc, s.clone(), s)
        }
        (TableCell::Pair(pair), _) => {
            let (fa, fb) = (formatted(&pair.a, &format), formatted(&pair.b, &format));
            let mid = f32::midpoint(left, right);
            let gap = f32::midpoint(st.bar_gap, 0.0);
            let block = !pair.split.is_empty();
            for (f, l, r) in [(&fa, left, mid - gap), (&fb, mid + gap, right)] {
                if f.look.is_missing() {
                    cc.missing(f, true, l, r);
                } else {
                    cc.figure(f, &f.drawn, r, r - l);
                }
            }
            if block {
                let y = (cc.height - st.pair_bar_gap - st.pair_bar_height).round();
                let split = pair.split.clone();
                cc.split(left, right - left, y, st.pair_bar_height, &split);
            }
            let (la, lb) = match &look.head {
                Some(crate::model::HeadGroup::Pair(a, b)) => (a.to_string(), b.to_string()),
                _ => (String::new(), String::new()),
            };
            spoken(cc, format!("{la} {}, {lb} {}", fa.drawn, fb.drawn), format!("{la} {}, {lb} {}", fa.spoken, fb.spoken))
        }
        (TableCell::Mark(m), _) => {
            let s = st.mark_art.min(cc.height);
            let x = f32::midpoint(cc.cell_x0, cc.cell_x1) - f32::midpoint(s, 0.0);
            let (art, tile) = match m {
                MarkCell::Art(a) => (a.clone(), false),
                MarkCell::Tile(a) => (a.clone(), true),
                MarkCell::Glyph(g) => {
                    let (handle, short) = match g {
                        crate::model::Glyph::Helmet => ("glyph:helmet", "H"),
                        crate::model::Glyph::Place => ("glyph:place", "P"),
                        crate::model::Glyph::Loss => ("glyph:loss", "L"),
                        crate::model::Glyph::Transfer => ("glyph:transfer", "T"),
                    };
                    (Art::new(handle, short), false)
                }
            };
            if tile {
                let r = Rect::from_size(x.round(), (cc.mid() - f32::midpoint(s, 0.0)).round(), s, s);
                cc.marks.push(Mark::Fill { rect: Tween::from(r), colour: cc.ink(ColourRole::FillControl), radius: cc.cx.radius(RadiusRole::Control) });
            }
            let inner = if tile { st.glyph_size.min(s) } else { s };
            let ix = f32::midpoint(cc.cell_x0, cc.cell_x1) - f32::midpoint(inner, 0.0);
            cc.art(ix, inner, inner, &art);
            let name = art.short.to_string();
            spoken(cc, String::new(), name)
        }
        (TableCell::Info(_), _) | (TableCell::Stock(_), _) => None,
    }
}

pub fn row_paint(model: &TableModel, row: usize) -> Option<Paint> {
    (1..model.columns().len()).find_map(|c| match model.rows.cell(row, c) {
        TableCell::Who(w) => w.paint,
        _ => None,
    })
}
