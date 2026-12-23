use std::sync::Arc;

use scene_marks::TextMeasure;
use scene_style::{ChromeStyle, ColourRole, SpaceRole, TypeRole};
use taffy::prelude::{auto, length, zero};
use taffy::{AlignItems, Size, Style};
use widget_core::tooltip::{Listed, PAIR, Pair, Pattern, Swatch};
use widget_core::{Art, TipRow, TipValue, Tone, Tooltip};

use super::{Kit, tone_ink};
use crate::menu::build::{Menu, column, fixed, grow, pad, row};
use crate::menu::{Kind, Lines};

const COUNTED: &str = " \u{d7}";

type Measure<'a> = &'a dyn Fn(&str, TypeRole) -> f32;
type Text = Arc<dyn TextMeasure + Send + Sync>;

struct Face {
    text: String,
    role: TypeRole,
    ink: ColourRole,
    art: Option<Art>,
    count: Option<String>,
}

struct Line {
    face: Face,
    hour: Option<String>,
    label: f32,
    word: f32,
    value: f32,
    width: f32,
}

pub(super) struct Card {
    c: ChromeStyle,
    text: Text,
    room: f32,
    tip: Tooltip,
    title: String,
    subtitles: Vec<String>,
    dated: Option<(String, Option<String>)>,
    rows: Vec<TipRow>,
    said: Vec<String>,
    key: f32,
    names: f32,
    figures: f32,
    compared: [f32; 2],
    head: f32,
    most: f32,
    lines: Vec<Line>,
}

fn spaced(widths: &[f32], gap: f32) -> f32 {
    widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32
}

fn fit_list(list: &Listed, room: f32, width: impl Fn(&str) -> f32) -> Option<String> {
    if list.items.len() <= 1 || width(&list.words()) <= room {
        return None;
    }
    let kept = |keep: usize| list.clone().capped(keep).words();
    (1..list.items.len()).rev().map(kept).find(|said| width(said) <= room).or_else(|| Some(kept(1)))
}

fn nothing(figure: &str) -> bool {
    figure.contains('0') && !figure.contains(|digit: char| digit.is_ascii_digit() && digit != '0')
}

fn solid(swatch: Swatch) -> bool {
    matches!(swatch, Swatch::Paint(_, Pattern::Solid) | Swatch::Legend(_, Pattern::Solid))
}

fn paired(row: &TipRow) -> Option<(&Art, &str, &Art, &str)> {
    let (from, to) = (row.art.as_ref()?, row.pair_art.as_ref()?);
    let Pair { from: a, to: b } = match &row.value {
        TipValue::Pair(pair) => pair,
        _ => row.pair.as_ref()?,
    };
    Some((from, a, to, b))
}

impl Card {
    pub(super) fn new(kit: &Kit, text: Text, tip: &Tooltip, rows: Vec<TipRow>, room: f32) -> Self {
        let c = &kit.c;
        let measure: Measure<'_> = &|said, role| text.width(said, &kit.tokens.type_scale.get(role)).ceil();
        let (title, sub, hour_line) = tip.heading();
        let title = if tip.title_seen { String::new() } else { title };
        let dated = tip.hour.filter(|&hour| (title.is_empty() && sub.is_none() && hour_line.is_some()) || title == widget_core::date::format_date_time(hour));
        let dated = dated.map(|hour| (widget_core::date::format_day(hour), widget_core::date::format_hour_of_day(hour)));
        let subtitles = if dated.is_some() { Vec::new() } else { sub.into_iter().chain(hour_line).collect() };
        let key = if rows.iter().filter_map(|row| row.swatch).all(solid) { c.tooltip_key_width } else { c.tooltip_swatch_size };
        let mut card = Self { c: *c, text: Arc::clone(&text), room, tip: tip.clone(), title, subtitles, dated, rows, said: Vec::new(), key, names: 0.0, figures: 0.0, compared: [0.0; 2], head: 0.0, most: 0.0, lines: Vec::new() };
        card.head = card.head_width(measure);
        let pairs = card.rows.iter().filter_map(paired).map(|(_, a, _, b)| card.pair_width(a, b, c.tooltip_value_font, measure)).fold(0.0, f32::max);
        card.most = (c.tooltip_max_width - c.tooltip_pad_x - c.tooltip_pad_x).max(pairs).max(card.head).min(room - c.tooltip_pad_x - c.tooltip_pad_x).max(0.0);
        card.said = card.rows.iter().map(|row| match &row.value {
            TipValue::List(list) => fit_list(list, card.most - card.lead(row), |said| measure(said, c.tooltip_value_font)).unwrap_or_else(|| row.value.printed().0),
            value => crate::details::layout::value_text(value).0,
        }).collect();
        card.names = card.rows.iter().filter(|row| row.swatch.is_some() || row.label_icon.is_some()).map(|row| card.lead(row)).fold(0.0, f32::max);
        for row in &card.rows {
            match &row.value {
                TipValue::WithCount { figure, .. } => card.figures = card.figures.max(measure(figure, c.tooltip_value_font)),
                TipValue::Comparison { heads, values, .. } => {
                    for (at, width) in card.compared.iter_mut().enumerate() {
                        *width = width.max(measure(&heads[at], TypeRole::Label)).max(measure(&values[at], c.tooltip_value_font));
                    }
                }
                _ => {}
            }
        }
        card.lines = (0..card.rows.len()).map(|at| card.measured(at, measure)).collect();
        card
    }

    pub(super) fn says(&self, tip: &Tooltip, text: &Text, room: f32) -> bool {
        Arc::ptr_eq(&self.text, text) && self.room == room && self.tip == *tip
    }

    pub(super) fn printed(&self) -> Vec<(String, String)> {
        self.rows.iter().zip(&self.said).map(|(row, said)| (row.label.clone(), said.clone())).collect()
    }

    pub(super) fn headed(&self) -> bool {
        self.dated.is_some() || !self.title.trim().is_empty() || !self.subtitles.is_empty()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub(super) fn compact(&self) -> bool {
        match self.rows.len() {
            0 => self.dated.is_none() && self.subtitles.is_empty(),
            1 => !self.headed() && !self.tip.names_all,
            _ => false,
        }
    }

    fn single(&self) -> bool {
        self.rows.is_empty() && self.compact()
    }

    fn pictures(&self) -> impl Iterator<Item = &Art> + Clone {
        self.tip.art.iter().chain(&self.tip.pair_art).filter(|_| !self.tip.title_seen)
    }

    fn title_role(&self) -> TypeRole {
        if self.single() { TypeRole::Label } else { self.c.tooltip_title_font }
    }

    fn picture(&self, art: &Art) -> (f32, f32) {
        let c = &self.c;
        if self.pictures().count() > 1 || self.single() {
            (c.tooltip_row_flag_width, c.tooltip_row_flag_height)
        } else if art.is_flag() {
            (c.tooltip_flag_width, c.tooltip_flag_height)
        } else {
            (c.tooltip_head_art_size, c.tooltip_head_art_size)
        }
    }

    fn title_pair(&self) -> Option<(&Art, &str, &Art, &str)> {
        let pair = self.tip.pair.as_ref().filter(|_| !self.title.is_empty() && self.tip.keys.is_none())?;
        Some((self.tip.art.as_ref()?, &pair.from, self.tip.pair_art.as_ref()?, &pair.to))
    }

    fn pair_width(&self, a: &str, b: &str, role: TypeRole, measure: Measure<'_>) -> f32 {
        let c = &self.c;
        spaced(&[c.tooltip_row_flag_width, measure(a, role), measure(PAIR.trim(), role), c.tooltip_row_flag_width, measure(b, role)], c.tooltip_head_gap)
    }

    fn chord(&self) -> Option<app_state::keys::Chord> {
        self.tip.keys.as_deref().and_then(|text| text.parse().ok())
    }

    fn head_width(&self, measure: Measure<'_>) -> f32 {
        let c = &self.c;
        if let Some((day, time)) = &self.dated {
            return measure(day, c.tooltip_title_font) + time.as_ref().map_or(0.0, |time| c.tooltip_value_gap + measure(time, TypeRole::Label));
        }
        let title = match self.title_pair() {
            Some((_, a, _, b)) => self.pair_width(a, b, self.title_role(), measure),
            None => self.pictures().map(|art| self.picture(art).0 + c.tooltip_head_gap).sum::<f32>() + measure(&self.title, self.title_role()),
        };
        let art = if self.title_pair().is_some() { 0.0 } else { self.pictures().map(|art| self.picture(art).0 + c.tooltip_head_gap).sum() };
        let keyed = self.chord().map_or(0.0, |chord| {
            let caps = chrome_controls::metrics::keycap(c, chrome_controls::Density::Menu);
            let parts = chord.parts();
            c.tooltip_head_gap + parts.iter().map(|part| (measure(part, caps.font) + caps.pad_x + caps.pad_x).max(caps.min_width)).sum::<f32>() + caps.gap * parts.len().saturating_sub(1) as f32
        });
        self.subtitles.iter().map(|line| art + measure(line, TypeRole::Label)).fold(title + keyed, f32::max)
    }

    fn face(&self, at: usize) -> Face {
        let (c, row) = (&self.c, &self.rows[at]);
        let missing = crate::details::layout::value_text(&row.value).1;
        let text = self.said[at].clone();
        let art = row.art.clone().filter(|art| !text.is_empty() && (!art.is_flag() || matches!(row.value, TipValue::Text(_))));
        let (role, ink) = if self.rest(row) {
            (TypeRole::Label, c.overlay_quiet_ink)
        } else if missing || row.tone == Tone::Muted || text.contains(COUNTED) {
            (c.tooltip_font, if text.contains(COUNTED) { c.overlay_ink } else { c.overlay_quiet_ink })
        } else if self.faint(at) {
            (TypeRole::Data, c.overlay_quiet_ink)
        } else {
            (c.tooltip_value_font, tone_ink(c, row.tone))
        };
        match &row.value {
            TipValue::WithCount { count, figure } => Face { text: figure.clone(), role, ink, art, count: Some(count.clone()) },
            _ => Face { text, role, ink, art, count: None },
        }
    }

    fn rest(&self, row: &TipRow) -> bool {
        row.label.is_empty() && matches!(row.value, TipValue::List(_))
    }

    fn series(&self, row: &TipRow) -> bool {
        row.swatch.is_some() || row.label_icon.is_some()
    }

    fn faint(&self, at: usize) -> bool {
        let row = &self.rows[at];
        let figure = match &row.value {
            TipValue::WithCount { figure, .. } => figure,
            _ => &self.said[at],
        };
        row.swatch.is_some() && !row.strong && nothing(figure)
    }

    fn lead(&self, row: &TipRow) -> f32 {
        let c = &self.c;
        if paired(row).is_some() {
            return 0.0;
        }
        let flag = row.art.as_ref().is_some_and(|art| art.is_flag() && !matches!(row.value, TipValue::Text(ref said) if !said.is_empty()));
        [
            (row.indent && row.label_icon.is_none()).then_some(c.tooltip_swatch_size),
            row.swatch.map(|_| self.key),
            flag.then_some(c.tooltip_row_flag_width),
            row.label_icon.as_ref().map(|_| c.tooltip_art_width),
        ].into_iter().flatten().map(|width| width + c.tooltip_head_gap).sum()
    }

    fn start(&self, row: &TipRow) -> f32 {
        if self.rest(row) || row.swatch.is_some() { self.names } else { self.lead(row) }
    }

    fn label_role(&self, row: &TipRow) -> TypeRole {
        if row.strong { self.c.tooltip_title_font } else { self.c.tooltip_font }
    }

    fn face_width(&self, face: &Face, hour: Option<&str>, measure: Measure<'_>) -> f32 {
        let c = &self.c;
        let art = face.art.as_ref().map_or(0.0, |art| c.tooltip_head_gap + if art.is_flag() { c.tooltip_row_flag_width } else { c.tooltip_art_width });
        let said = match &face.count {
            Some(count) => measure(count, TypeRole::Label) + c.tooltip_head_gap + self.figures,
            None if face.text.is_empty() => 0.0,
            None => measure(&face.text, face.role),
        };
        (art + said).max(hour.map_or(0.0, |hour| measure(hour, TypeRole::Label)))
    }

    fn row_hour(&self, row: &TipRow) -> Option<String> {
        self.tip.row_hour(row).map(widget_core::date::format_date_time)
    }

    fn measured(&self, at: usize, measure: Measure<'_>) -> Line {
        let (row, face) = (&self.rows[at], self.face(at));
        let (hour, role) = (self.row_hour(row), self.label_role(row));
        let value = self.face_width(&face, hour.as_deref(), measure);
        let label = if row.label.is_empty() { 0.0 } else { measure(&row.label, role) };
        let word = row.label.split_whitespace().next().map_or(0.0, |word| measure(word, role));
        Line { width: self.row_width(row, (label, value), measure), face, hour, label, word, value }
    }

    fn row_width(&self, row: &TipRow, (label, value): (f32, f32), measure: Measure<'_>) -> f32 {
        let c = &self.c;
        let gapped = |width: f32| if width > 0.0 { c.tooltip_value_gap + width } else { 0.0 };
        if let Some((_, a, _, b)) = paired(row) {
            let pair = self.pair_width(a, b, c.tooltip_font, measure);
            return if matches!(row.value, TipValue::Pair(_)) { label + if label > 0.0 { gapped(pair) } else { pair } } else { pair + gapped(value) };
        }
        if let TipValue::Comparison { .. } = &row.value {
            return label + self.compared.iter().map(|&width| gapped(width)).sum::<f32>();
        }
        self.start(row) + label + if label > 0.0 { gapped(value) } else { value }
    }

    pub(super) fn width(&self) -> f32 {
        let c = &self.c;
        let rows = self.lines.iter().map(|line| line.width).fold(self.head, f32::max);
        rows.min(self.most).max(c.tooltip_min_width - c.tooltip_pad_x - c.tooltip_pad_x)
    }

    pub(super) fn draw(&self, m: &mut Menu<'_>, width: f32, room: f32) {
        let c = &self.c;
        if self.compact() {
            if self.rows.is_empty() { self.head(m, self.most) } else { self.line(m, 0, self.lines[0].width.min(self.most)) }
            return;
        }
        if self.rows.is_empty() {
            let at = m.add(Style { padding: pad(c.tooltip_pad_x, c.tooltip_pad_y), ..column(0.0) }, Kind::Box);
            m.inside(at, |m| self.head(m, self.most));
            return;
        }
        let whole = width + c.tooltip_pad_x + c.tooltip_pad_x;
        let across = |style: Style| Style { size: Size { width: length(whole), height: auto() }, ..style };
        if self.headed() {
            let at = m.add(across(Style { padding: pad(c.tooltip_pad_x, c.tooltip_head_pad_y), ..column(0.0) }), Kind::Box);
            m.inside(at, |m| self.head(m, width));
            self.rule(m, 0.0);
        }
        let columns = if self.tip.names_all {
            let gap = m.kit.space(SpaceRole::Md);
            let most = ((room + gap) / (whole + gap)).floor().max(1.0) as usize;
            self.rows.len().div_ceil(c.tooltip_rows_count.max(1) as usize).clamp(1, most)
        } else {
            1
        };
        let each = self.rows.len().div_ceil(columns).max(1);
        m.boxed(Style { align_items: AlignItems::FLEX_START, padding: pad(0.0, c.tooltip_mark_gap), ..row(0.0) }, |m| {
            for start in (0..self.rows.len()).step_by(each) {
                m.boxed(across(column(0.0)), |m| {
                    for at in start..(start + each).min(self.rows.len()) {
                        self.framed(m, at, at == start, width);
                    }
                });
            }
        });
    }

    fn rule(&self, m: &mut Menu<'_>, from: f32) {
        let style = Style {
            size: Size { width: auto(), height: length(self.c.control_stroke) },
            margin: taffy::Rect { left: length(from), right: if from > 0.0 { length(self.c.tooltip_pad_x) } else { zero() }, top: zero(), bottom: zero() },
            flex_shrink: 0.0,
            ..Default::default()
        };
        m.add(style, Kind::Rule);
    }

    fn compares(&self, at: usize) -> Option<&[String; 2]> {
        match &self.rows.get(at)?.value {
            TipValue::Comparison { heads, .. } => Some(heads),
            _ => None,
        }
    }

    fn framed(&self, m: &mut Menu<'_>, at: usize, first: bool, width: f32) {
        let (c, row) = (&self.c, &self.rows[at]);
        let compares = self.compares(at).filter(|heads| first || self.compares(at - 1) != Some(heads));
        if !first {
            let section = row.divider || compares.is_some();
            let names = if self.series(row) || self.rest(row) { self.names } else { 0.0 };
            self.rule(m, if section { 0.0 } else { c.tooltip_pad_x + names });
        }
        let sums = self.rows.get(at + 1).is_none_or(|next| next.divider) && at == 0;
        let inset = c.tooltip_mark_gap;
        let style = Style {
            padding: pad(c.tooltip_pad_x - inset, c.tooltip_row_pad_y),
            margin: taffy::Rect { left: length(inset), right: length(inset), top: zero(), bottom: zero() },
            ..column(0.0)
        };
        let radius = m.kit.tokens.radius.get(c.chip_radius);
        let at_band = m.add(style, if row.strong && !sums { Kind::Fill { role: c.row_hover_band, radius, opacity: 1.0 } } else { Kind::Box });
        m.inside(at_band, |m| {
            if let Some(heads) = compares {
                self.compared(m, "", heads, TypeRole::Label, [c.overlay_quiet_ink; 2]);
            }
            self.line(m, at, width);
        });
    }

    fn compared(&self, m: &mut Menu<'_>, label: &str, cells: &[String; 2], font: TypeRole, inks: [ColourRole; 2]) {
        let c = &self.c;
        m.row(c.tooltip_value_gap, |m| {
            m.boxed(grow(column(0.0)), |m| m.wrapped(label, c.tooltip_font, c.overlay_quiet_ink));
            for ((cell, width), ink) in cells.iter().zip(self.compared).zip(inks) {
                m.boxed(Style { size: Size { width: length(width), height: auto() }, flex_shrink: 0.0, align_items: AlignItems::FLEX_END, ..column(0.0) }, |m| m.text(cell, font, ink));
            }
        });
    }

    fn pair(&self, m: &mut Menu<'_>, (from, a, to, b): (&Art, &str, &Art, &str), role: TypeRole, ink: ColourRole) {
        let c = &self.c;
        m.row(c.tooltip_head_gap, |m| {
            m.flag(from.clone(), c.tooltip_row_flag_width, c.tooltip_row_flag_height);
            m.text(a, role, ink);
            m.text(PAIR.trim(), role, c.overlay_quiet_ink);
            m.flag(to.clone(), c.tooltip_row_flag_width, c.tooltip_row_flag_height);
            m.text(b, role, ink);
        });
    }

    fn value(&self, m: &mut Menu<'_>, face: &Face, hour: Option<&str>) {
        let c = &self.c;
        m.boxed(Style { flex_shrink: 0.0, align_items: AlignItems::FLEX_END, ..column(0.0) }, |m| {
            m.row(c.tooltip_head_gap, |m| {
                if let Some(art) = &face.art {
                    self.art(m, art);
                }
                if let Some(count) = &face.count {
                    m.text(count, TypeRole::Label, c.overlay_quiet_ink);
                    m.boxed(Style { size: Size { width: length(self.figures), height: auto() }, flex_shrink: 0.0, align_items: AlignItems::FLEX_END, ..column(0.0) }, |m| m.text(&face.text, face.role, face.ink));
                } else {
                    self.words(m, face, 1);
                }
            });
            if let Some(hour) = hour {
                m.text(hour, TypeRole::Label, c.overlay_quiet_ink);
            }
        });
    }

    fn words(&self, m: &mut Menu<'_>, face: &Face, most: usize) {
        if face.text.contains(COUNTED) {
            m.multiline(&face.text, face.role, face.ink, Lines::Counts(most, self.c.tooltip_accent_ink));
        } else if most == 1 {
            m.text(&face.text, face.role, face.ink);
        } else {
            m.lines(&face.text, face.role, face.ink, most);
        }
    }

    fn art(&self, m: &mut Menu<'_>, art: &Art) {
        let c = &self.c;
        if art.is_flag() {
            m.flag(art.clone(), c.tooltip_row_flag_width, c.tooltip_row_flag_height);
        } else {
            m.inline_art(art.clone(), c.tooltip_art_width, c.tooltip_art_height);
        }
    }

    fn line(&self, m: &mut Menu<'_>, at: usize, width: f32) {
        let (c, row_) = (&self.c, &self.rows[at]);
        let Line { face, hour, label, word, value, width: whole } = &self.lines[at];
        let role = self.label_role(row_);
        let ink = if row_.strong || (self.series(row_) && !self.faint(at)) { c.overlay_ink } else { c.overlay_quiet_ink };
        if let TipValue::Comparison { values, tones, .. } = &row_.value {
            return self.compared(m, &row_.label, values, c.tooltip_value_font, tones.map(|tone| tone_ink(c, tone)));
        }
        if let Some(pair) = paired(row_) {
            let valued = !matches!(row_.value, TipValue::Pair(_));
            if !valued && row_.label.is_empty() {
                return self.pair(m, pair, role, c.overlay_ink);
            }
            let beside = *whole <= width;
            let body = |m: &mut Menu<'_>| {
                if valued {
                    self.pair(m, pair, role, c.overlay_ink);
                } else {
                    m.text(&row_.label, role, ink);
                }
                if beside {
                    m.filler();
                }
                if !valued {
                    self.pair(m, pair, role, c.overlay_ink);
                } else if !face.text.is_empty() || hour.is_some() {
                    self.value(m, face, hour.as_deref());
                }
            };
            return if beside { m.row(c.tooltip_head_gap, body) } else { m.column(0.0, body) };
        }
        let (lead, start) = (self.lead(row_), self.start(row_));
        let room = (width - start).max(0.0);
        m.row(c.tooltip_head_gap, |m| {
            if row_.indent && row_.label_icon.is_none() {
                m.space_x(c.tooltip_swatch_size);
            }
            if let Some(sample) = row_.swatch {
                let height = if self.key < c.tooltip_swatch_size { c.tooltip_key_height } else { c.tooltip_swatch_size };
                m.add(fixed(self.key, height), Kind::Swatch { sample, radius: c.tooltip_swatch_radius });
            }
            if let Some(flag) = row_.art.as_ref().filter(|_| face.art.is_none()) {
                m.flag(flag.clone(), c.tooltip_row_flag_width, c.tooltip_row_flag_height);
            }
            if let Some(art) = &row_.label_icon {
                m.inline_art(art.clone(), c.tooltip_art_width, c.tooltip_art_height);
            }
            if start > lead {
                m.space_x(start - lead - c.tooltip_head_gap);
            }
            if *value <= 0.0 {
                m.boxed(grow(column(0.0)), |m| m.wrapped(&row_.label, role, ink));
            } else if row_.label.is_empty() {
                m.boxed(grow(column(0.0)), |m| self.words(m, face, c.tooltip_value_lines_count as usize));
            } else if label.min(word.max(room - c.tooltip_value_gap - value)) + c.tooltip_value_gap + value <= room {
                m.boxed(grow(column(0.0)), |m| m.wrapped(&row_.label, role, ink));
                m.space_x((c.tooltip_value_gap - c.tooltip_head_gap - c.tooltip_head_gap).max(0.0));
                self.value(m, face, hour.as_deref());
            } else {
                m.boxed(grow(column(0.0)), |m| {
                    m.wrapped(&row_.label, role, ink);
                    if face.count.is_some() {
                        return self.value(m, face, hour.as_deref());
                    }
                    self.words(m, face, c.tooltip_value_lines_count as usize);
                    if let Some(hour) = hour {
                        m.text(hour, TypeRole::Label, c.overlay_quiet_ink);
                    }
                });
            }
        });
    }

    fn head(&self, m: &mut Menu<'_>, width: f32) {
        let c = &self.c;
        let role = self.title_role();
        if let Some((day, time)) = &self.dated {
            m.row(c.tooltip_value_gap, |m| {
                m.text(day, c.tooltip_title_font, c.overlay_ink);
                if let Some(time) = time {
                    m.filler();
                    m.text(time, TypeRole::Label, c.overlay_quiet_ink);
                }
            });
            return;
        }
        let under = |m: &mut Menu<'_>| {
            for line in &self.subtitles {
                m.wrapped(line, TypeRole::Label, c.overlay_quiet_ink);
            }
        };
        if let Some(pair) = self.title_pair() {
            self.pair(m, pair, role, c.overlay_ink);
            under(m);
            return;
        }
        let art: f32 = self.pictures().map(|art| self.picture(art).0 + c.tooltip_head_gap).sum();
        m.row(c.tooltip_head_gap, |m| {
            for art in self.pictures() {
                let (w, h) = self.picture(art);
                if art.is_flag() { m.flag(art.clone(), w, h) } else { m.inline_art(art.clone(), w, h) }
            }
            let named = (self.head - art).min((width - art).max(0.0));
            m.boxed(Style { size: Size { width: length(named), height: auto() }, ..column(0.0) }, |m| {
                if let Some(chord) = self.chord() {
                    m.row(c.tooltip_head_gap, |m| {
                        m.text(&self.title, role, c.overlay_ink);
                        m.keycaps(chord, chrome_controls::Density::Menu, &[]);
                    });
                } else if !self.title.is_empty() {
                    m.wrapped(&self.title, role, c.overlay_ink);
                }
                under(m);
            });
        });
    }
}
