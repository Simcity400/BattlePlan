use scene_marks::{Color, Part, Pill, PlacedGlyph, ShapedText, TextMeasure, holds_unrecorded, parts};

use widget_data::art::{ArtAtlas, NoArt};
use scene_style::{ColourRole, FamilyStyles, RadiusRole, SpaceRole, StrokeRole, Tokens, TypeFamily, TypeRole, TypeStyle};

#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    pub tokens: &'a Tokens,
    pub styles: &'a FamilyStyles,
    pub text: Measure<'a>,
    pub art: &'a dyn ArtAtlas,
    pub revision: u64,
    pub withheld: &'a [&'a str],
    pub header_measure: Option<&'a str>,
    pub footer: Option<&'a crate::frame::Foot>,
    pub country_history: Option<(&'a str, &'a str)>,
    pub collected: &'a [std::sync::Arc<str>],
    pub family: Option<TypeFamily>,
    pub names: bool,
}

pub const COLLECTED: char = '\u{1f}';

pub fn collected_key(into: &str, option: &str, key: &str) -> String {
    format!("{into}{COLLECTED}{option}{COLLECTED}{key}")
}

pub fn word_ends(text: &str) -> Vec<usize> {
    let mut ends: Vec<usize> = each_end(text).filter(|&end| lettered(text, end)).collect();
    ends.dedup();
    ends
}

fn lettered(text: &str, end: usize) -> bool {
    text[..end].split(|c: char| c.is_whitespace() || c == '-').any(|w| w.chars().find(|c| c.is_alphanumeric()).is_some_and(char::is_alphabetic))
}

pub fn first_end(text: &str) -> Option<usize> {
    each_end(text).next()
}

pub fn first_word(text: &str) -> &str {
    each_end(text).find(|&end| lettered(text, end)).map_or(text, |end| &text[..end])
}

fn push_word_ends(text: &str, out: &mut Vec<usize>) {
    out.clear();
    let mut prev = 0usize;
    let mut has_alpha = false;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() || c == '-' {
            if !has_alpha {
                has_alpha = text[prev..i].chars().find(|ch| ch.is_alphanumeric()).is_some_and(char::is_alphabetic);
            }
            if has_alpha {
                let end = text[..i].trim_end_matches(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ';' | ':' | '.' | '\u{2026}' | '\u{b7}' | '-' | '\u{2013}' | '\u{2014}' | '/' | '&' | '+' | '(')).len();
                if end > 0 && out.last().copied() != Some(end) && text[..end].split(|ch: char| ch.is_whitespace() || ch == '-').any(|w| w.chars().find(|ch| ch.is_alphanumeric()).is_some_and(char::is_alphabetic)) {
                    out.push(end);
                }
            }
            prev = i + c.len_utf8();
        }
    }
}

pub fn unique_ends<'t>(names: impl IntoIterator<Item = &'t str>) -> Vec<usize> {
    use foldhash::HashMapExt;
    let names: Vec<&str> = names.into_iter().collect();
    let doubled = names.len().saturating_add(names.len());
    let mut held: foldhash::HashMap<&str, u32> = foldhash::HashMap::with_capacity(doubled);
    let mut seen: foldhash::HashMap<&str, (usize, usize)> = foldhash::HashMap::with_capacity(names.len());
    let mut all_cuts: Vec<usize> = Vec::with_capacity(doubled);
    let mut scratch: Vec<usize> = Vec::new();
    for &name in &names {
        if seen.contains_key(name) {
            continue;
        }
        push_word_ends(name, &mut scratch);
        let start = all_cuts.len();
        for &end in &scratch {
            if end < name.len() {
                all_cuts.push(end);
                *held.entry(&name[..end]).or_default() += 1;
            }
        }
        all_cuts.push(name.len());
        *held.entry(name).or_default() += 1;
        seen.insert(name, (start, all_cuts.len()));
    }
    names
        .iter()
        .map(|&name| {
            if let Some(&(start, end)) = seen.get(name) {
                for &cut in &all_cuts[start..end] {
                    if held.get(&name[..cut]) == Some(&1) {
                        return cut;
                    }
                }
            }
            name.len()
        })
        .collect()
}

fn each_end(text: &str) -> impl Iterator<Item = usize> {
    let kept = |end: usize| text[..end].trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '.' | '\u{2026}' | '\u{b7}' | '-' | '\u{2013}' | '\u{2014}' | '/' | '&' | '+' | '(')).len();
    text.char_indices().filter(|&(_, c)| c.is_whitespace() || c == '-').map(move |(i, _)| kept(i)).filter(|&end| end > 0)
}

#[derive(Default)]
pub struct Texts {
    said: String,
    ends: Vec<usize>,
}

impl Texts {
    pub fn push(&mut self, parts: &[&str]) {
        self.said.extend(parts.iter().copied());
        self.ends.push(self.said.len());
    }

    pub fn each(&self) -> impl Iterator<Item = &str> {
        let mut from = 0;
        self.ends.iter().map(move |&end| &self.said[std::mem::replace(&mut from, end)..end])
    }
}

impl<'a> Ctx<'a> {
    pub fn new(tokens: &'a Tokens, styles: &'a FamilyStyles, text: &'a dyn TextMeasure, revision: u64) -> Self {
        Self { tokens, styles, text: Measure::new(text, tokens), art: &NoArt, revision, withheld: &[], header_measure: None, footer: None, country_history: None, collected: &[], family: None, names: true }
    }

    pub fn naming(self, names: bool) -> Self {
        Self { names, ..self }
    }

    pub fn in_family(self, family: TypeFamily) -> Self {
        Self { family: Some(family), ..self }
    }

    pub fn with_art(self, art: &'a dyn ArtAtlas) -> Self {
        Self { art, ..self }
    }

    pub fn withholding(self, withheld: &'a [&'a str]) -> Self {
        Self { withheld, ..self }
    }

    pub fn offers(&self, detail: &str) -> bool {
        !self.withheld.contains(&detail)
    }

    pub fn collecting(self, collected: &'a [std::sync::Arc<str>]) -> Self {
        Self { collected, ..self }
    }

    pub fn collects(&self, into: &str, option: &str, key: &str) -> bool {
        let wanted = collected_key(into, option, key);
        self.collected.iter().any(|held| **held == *wanted)
    }

    pub fn ink(&self, role: ColourRole) -> Color {
        colour(self.tokens, role)
    }

    pub fn ty(&self, role: TypeRole) -> TypeStyle {
        let style = self.tokens.type_scale.get(role);
        match self.family {
            Some(family) => style.in_family(family),
            None => style,
        }
    }

    pub fn shape(&self, text: &str, role: TypeRole, max_width: Option<f32>) -> ShapedText {
        let mut shaped = self.text.shape(text, &self.ty(role), max_width);
        if role == TypeRole::Rank {
            shaped.number = false;
        }
        shaped
    }

    pub fn fit_label(&self, text: &str, role: TypeRole, max_width: f32) -> ShapedText {
        let style = self.ty(role);
        if text.is_empty() || max_width <= 0.0 {
            return self.text.shape("", &style, Some(0.0));
        }
        self.text.shape(text, &style, Some(max_width))
    }

    pub fn fit_entire(&self, text: &str, role: TypeRole, max_width: f32) -> Option<ShapedText> {
        let shaped = self.text.shape(text, &self.ty(role), None);
        (!text.is_empty() && shaped.width <= max_width).then_some(shaped)
    }

    pub fn fit_joined(&self, text: &str, role: TypeRole, max_width: f32) -> ShapedText {
        use crate::legend_toggle::{JOINED, more_label};
        let names: Vec<&str> = text.split(JOINED).collect();
        let named = names.iter().all(|name| name.starts_with(char::is_alphabetic));
        self.fit_entire(text, role, max_width)
            .or_else(|| {
                let shorter = (1..names.len()).rev().filter(|_| named).find_map(|kept| self.fit_entire(&format!("{} {}", names[..kept].join(JOINED), more_label(names.len() - kept)), role, max_width))?;
                Some(ShapedText { truncated: true, ..shorter })
            })
            .unwrap_or_else(|| self.shape(text, role, Some(max_width)))
    }

    pub fn fit_words(&self, text: &str, role: TypeRole, max_width: f32) -> Option<ShapedText> {
        let style = self.ty(role);
        let whole = |s: &str| Some(self.text.shape(s, &style, None)).filter(|t| !s.is_empty() && t.width <= max_width);
        if let Some(t) = whole(text) {
            return Some(t);
        }
        let ends = word_ends(text);
        let fits = ends.partition_point(|&end| self.text.width(&format!("{}\u{2026}", &text[..end]), &style) <= max_width);
        let cut = |end: usize| {
            let label = whole(&format!("{}\u{2026}", &text[..end]))?;
            Some(ShapedText { truncated: true, number: false, ..label })
        };
        fits.checked_sub(1).and_then(|n| cut(ends[n])).or_else(|| first_end(text).filter(|&end| ends.first().is_none_or(|&e| end < e)).and_then(cut))
    }

    pub fn flag_set<'t>(&self, flagged: impl IntoIterator<Item = (&'t str, f32)>, role: TypeRole) -> FlagSet {
        self.flag_set_in(flagged.into_iter().map(|(name, room)| (name, role, room)))
    }

    pub fn flag_set_in<'t>(&self, flagged: impl IntoIterator<Item = (&'t str, TypeRole, f32)>) -> FlagSet {
        let flagged: Vec<(&str, TypeRole, f32)> = flagged.into_iter().collect();
        let least = unique_ends(flagged.iter().map(|&(name, ..)| name));
        FlagSet::all(self.names && flagged.iter().zip(least).all(|(&(name, role, room), end)| name.is_empty() || self.least_width(name, end, role) <= room))
    }

    pub fn least_width(&self, name: &str, end: usize, role: TypeRole) -> f32 {
        let style = self.ty(role);
        if end >= name.len() { self.text.width(name, &style) } else { self.text.width(&format!("{}\u{2026}", &name[..end]), &style) }
    }

    pub fn least_widths<'t>(&self, names: &[&'t str], role: TypeRole) -> Vec<f32> {
        names.iter().zip(unique_ends(names.iter().copied())).map(|(name, end)| self.least_width(name, end, role)).collect()
    }

    pub fn least_widest(&self, names: &[String], role: TypeRole) -> f32 {
        let mut least = Texts::default();
        for (name, end) in names.iter().zip(unique_ends(names.iter().map(String::as_str))) {
            least.push(&if end >= name.len() { [name, ""] } else { [&name[..end], "\u{2026}"] });
        }
        self.text.widest(least.each(), &self.ty(role))
    }

    pub fn fit_beside(&self, text: &str, role: TypeRole, max_width: f32, flag: bool, set: FlagSet) -> Option<ShapedText> {
        match (flag, set) {
            (false, _) => self.fit_words(text, role, max_width),
            (true, FlagSet::Bare) => None,
            (true, FlagSet::Named) => self.fit_words(text, role, max_width).filter(|_| self.names),
        }
    }

    pub fn fit_name(&self, text: &str, role: TypeRole, max_width: f32, flag: bool, set: FlagSet) -> ShapedText {
        self.fit_beside(text, role, max_width, flag, set).unwrap_or_else(|| self.text.shape("", &self.ty(role), Some(0.0)))
    }

    pub fn fit_whole(&self, text: &str, role: TypeRole, max_width: f32) -> ShapedText {
        self.fit_words(text, role, max_width).unwrap_or_else(|| ShapedText {
            truncated: !text.is_empty(),
            ..self.text.shape("", &self.ty(role), Some(0.0))
        })
    }

    pub fn wrap_clamped(&self, text: &str, role: TypeRole, max_width: f32, max_lines: usize) -> Vec<ShapedText> {
        if text.is_empty() || max_width <= 0.0 || max_lines == 0 {
            return Vec::new();
        }
        if max_lines == 1 {
            return self.fit_words(&text.split_whitespace().collect::<Vec<_>>().join(" "), role, max_width).into_iter().collect();
        }
        let paragraphs: Vec<&str> = text.lines().filter(|p| !p.trim().is_empty()).collect();
        if paragraphs.len() > 1 {
            let mut out = Vec::new();
            for (k, p) in paragraphs.iter().enumerate() {
                let left = max_lines - out.len();
                if left == 0 {
                    break;
                }
                let more = if left == 1 { paragraphs[k..].join(" ") } else { (*p).to_owned() };
                out.extend(self.wrap_clamped(&more, role, max_width, left));
                if left == 1 {
                    break;
                }
            }
            return out;
        }
        let style = self.ty(role);
        let mut lines = Vec::new();
        let mut current = String::new();
        let mut iter = text.split_whitespace();
        while let Some(word) = iter.next() {
            if lines.len() + 1 == max_lines {
                if !current.is_empty() {
                    current.push(' ');
                }
                current.push_str(word);
                for rest in iter {
                    current.push(' ');
                    current.push_str(rest);
                }
                break;
            }
            if current.is_empty() {
                current.push_str(word);
            } else {
                let mut candidate = String::with_capacity(current.len() + 1 + word.len());
                candidate.push_str(&current);
                candidate.push(' ');
                candidate.push_str(word);
                if self.text.width(&candidate, &style) > max_width {
                    lines.extend(self.fit_words(&current, role, max_width));
                    current.clear();
                    current.push_str(word);
                    if lines.len() + 1 == max_lines {
                        for rest in iter {
                            current.push(' ');
                            current.push_str(rest);
                        }
                        break;
                    }
                } else {
                    current = candidate;
                }
            }
        }
        if !current.is_empty() {
            lines.extend(self.fit_words(&current, role, max_width));
        }
        lines
    }

    pub fn space(&self, role: SpaceRole) -> f32 {
        spacing(self.tokens, role)
    }

    pub fn radius(&self, role: RadiusRole) -> f32 {
        rounding(self.tokens, role)
    }

    pub fn stroke(&self, role: StrokeRole) -> f32 {
        self.tokens.stroke.get(role)
    }

    pub fn hairline(&self) -> f32 {
        self.stroke(StrokeRole::Hairline)
    }

    fn wrap_lines(&self, text: &str, role: TypeRole, width: f32, most: usize) -> Vec<String> {
        let style = self.ty(role);
        if most <= 1 || self.text.width(text, &style) <= width {
            return Vec::new();
        }
        let words: Vec<&str> = text.split_whitespace().collect();
        let (mut lines, mut line, mut at) = (Vec::new(), String::new(), 0);
        while at < words.len() && lines.len() + 1 < most {
            let longer = if line.is_empty() { words[at].to_owned() } else { format!("{line} {}", words[at]) };
            if !line.is_empty() && self.text.width(&longer, &style) > width {
                lines.push(std::mem::take(&mut line));
            } else {
                line = longer;
                at += 1;
            }
        }
        let rest = std::iter::once(line.as_str()).chain(words[at..].iter().copied()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
        lines.push(rest);
        lines.retain(|l| !l.is_empty());
        lines
    }

    pub fn wrap_within(&self, text: &str, role: TypeRole, width: f32, most: usize) -> Vec<ShapedText> {
        let out: Vec<ShapedText> = self.wrap_lines(text, role, width, most).iter().filter_map(|l| self.fit_words(l, role, width)).collect();
        if out.len() <= 1 { Vec::new() } else { out }
    }

    pub fn wrap_beside(&self, text: &str, role: TypeRole, width: f32, most: usize, flag: bool, set: FlagSet) -> Vec<ShapedText> {
        if flag && set == FlagSet::Bare {
            return Vec::new();
        }
        self.wrap_within(text, role, width, most)
    }

    pub fn wrap(&self, text: &str, role: TypeRole, max_width: f32) -> Vec<ShapedText> {
        let style = self.ty(role);
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in text.split_whitespace() {
            let candidate = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if !line.is_empty() && self.text.width(&candidate, &style) > max_width {
                lines.push(self.text.shape(&line, &style, Some(max_width)));
                line = word.to_owned();
            } else {
                line = candidate;
            }
        }
        if !line.is_empty() {
            lines.push(self.text.shape(&line, &style, Some(max_width)));
        }
        lines
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PillLook {
    pub ink: Color,
    pub plate: Color,
    pub pad: f32,
    pub radius: f32,
}

impl PillLook {
    pub fn of(tokens: &Tokens) -> Self {
        Self {
            ink: colour(tokens, ColourRole::Missing),
            plate: colour(tokens, ColourRole::MissingFill),
            pad: spacing(tokens, SpaceRole::Xs),
            radius: rounding(tokens, RadiusRole::Chip),
        }
    }
}

fn colour(tokens: &Tokens, role: ColourRole) -> Color {
    tokens.colour(role).into()
}

fn spacing(tokens: &Tokens, role: SpaceRole) -> f32 {
    tokens.space.get(role)
}

fn rounding(tokens: &Tokens, role: RadiusRole) -> f32 {
    tokens.radius.get(role)
}

#[derive(Clone, Copy)]
pub struct Measure<'a> {
    inner: &'a dyn TextMeasure,
    pub look: PillLook,
}

impl<'a> Measure<'a> {
    pub fn new(inner: &'a dyn TextMeasure, tokens: &Tokens) -> Self {
        Self { inner, look: PillLook::of(tokens) }
    }

    pub fn with_look(inner: &'a dyn TextMeasure, look: PillLook) -> Self {
        Self { inner, look }
    }

    pub fn restyled(self, tokens: &Tokens) -> Self {
        Self { look: PillLook::of(tokens), ..self }
    }

    pub fn shape(&self, text: &str, style: &TypeStyle, max_width: Option<f32>) -> ShapedText {
        if !holds_unrecorded(text) {
            let mut shaped = self.inner.shape(text, style, max_width);
            shaped.number = style.tabular && !shaped.truncated && text.bytes().any(|c| c.is_ascii_digit());
            if shaped.number {
                shaped.enable_counter(text, self.inner, style);
            }
            return shaped;
        }
        let whole = self.lay(text, style);
        let Some(max) = max_width.filter(|&max| whole.width > max) else { return whole };
        let ends = scene_marks::cuts(text);
        let fits = ends.partition_point(|&end| self.width(&format!("{}\u{2026}", &text[..end]), style) <= max);
        match fits.checked_sub(1) {
            Some(n) => ShapedText { truncated: true, ..self.lay(&format!("{}\u{2026}", &text[..ends[n]]), style) },
            None => ShapedText { ascent: whole.ascent, descent: whole.descent, truncated: true, ..ShapedText::default() },
        }
    }

    pub fn width(&self, text: &str, style: &TypeStyle) -> f32 {
        if !holds_unrecorded(text) {
            return self.inner.width(text, style);
        }
        parts(text)
            .into_iter()
            .map(|part| match part {
                Part::Text(plain) => self.inner.width(plain, style),
                Part::Unrecorded(kind) => self.inner.width(kind.word(), style) + self.look.pad + self.look.pad,
            })
            .sum()
    }

    pub fn widest<'t>(&self, texts: impl IntoIterator<Item = &'t str>, style: &TypeStyle) -> f32 {
        let mut pilled: Vec<&str> = Vec::new();
        let widest = self.inner.widest(
            &mut texts.into_iter().filter(|&text| {
                let held = holds_unrecorded(text);
                if held {
                    pilled.push(text);
                }
                !held
            }),
            style,
        );
        pilled.into_iter().map(|text| self.width(text, style)).fold(widest, f32::max)
    }

    fn lay(&self, text: &str, style: &TypeStyle) -> ShapedText {
        let mut out = ShapedText::default();
        let mut pen = 0.0f32;
        for part in parts(text) {
            let (shaped, pad) = match part {
                Part::Text(plain) => (self.inner.shape(plain, style, None), 0.0),
                Part::Unrecorded(kind) => (self.inner.shape(kind.word(), style, None), self.look.pad),
            };
            out.ascent = out.ascent.max(shaped.ascent);
            out.descent = out.descent.max(shaped.descent);
            let first = out.glyphs.len();
            let dx = (pen + pad).round() as i32;
            out.glyphs.extend(shaped.glyphs.iter().map(|g| PlacedGlyph { x: g.x + dx, ..*g }));
            if let (true, Some(lead)) = (pad > 0.0, out.glyphs.get(first).map(|g| pen - g.x as f32)) {
                out.pills.push(Pill {
                    first: first as u32,
                    end: out.glyphs.len() as u32,
                    lead,
                    width: shaped.width + pad + pad,
                    radius: self.look.radius,
                    ink: self.look.ink,
                    plate: self.look.plate,
                });
            }
            pen += shaped.width + pad + pad;
        }
        let round = f32::midpoint(out.ascent + out.descent, 0.0);
        for pill in &mut out.pills {
            pill.radius = pill.radius.min(round);
        }
        out.width = pen;
        out
    }
}

pub struct Pilled(pub std::sync::Arc<dyn TextMeasure + Send + Sync>, pub PillLook);

impl TextMeasure for Pilled {
    fn shape(&self, text: &str, style: &TypeStyle, max_width: Option<f32>) -> ShapedText {
        Measure { inner: &*self.0, look: self.1 }.shape(text, style, max_width)
    }

    fn width(&self, text: &str, style: &TypeStyle) -> f32 {
        Measure { inner: &*self.0, look: self.1 }.width(text, style)
    }

    fn widest<'t>(&self, texts: &mut dyn Iterator<Item = &'t str>, style: &TypeStyle) -> f32 {
        Measure { inner: &*self.0, look: self.1 }.widest(texts, style)
    }
}

impl TextMeasure for Measure<'_> {
    fn shape(&self, text: &str, style: &TypeStyle, max_width: Option<f32>) -> ShapedText {
        Measure::shape(self, text, style, max_width)
    }

    fn width(&self, text: &str, style: &TypeStyle) -> f32 {
        Measure::width(self, text, style)
    }

    fn widest<'t>(&self, texts: &mut dyn Iterator<Item = &'t str>, style: &TypeStyle) -> f32 {
        Measure::widest(self, texts, style)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FlagSet {
    #[default]
    Named,
    Bare,
}

impl FlagSet {
    pub fn all(whole: bool) -> Self {
        if whole { FlagSet::Named } else { FlagSet::Bare }
    }

    pub fn named(self) -> bool {
        self == FlagSet::Named
    }
}

pub fn baseline(top: f32, height: f32, text: &ShapedText) -> f32 {
    (f32::midpoint(top, top + height) + f32::midpoint(text.ascent, -text.descent)).round()
}

pub fn shifted(mut text: ShapedText, dx: f32) -> ShapedText {
    let d = dx.round() as i32;
    for g in &mut text.glyphs {
        g.x += d;
    }
    text
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let ch = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color::rgba(ch(a.r(), b.r()), ch(a.g(), b.g()), ch(a.b(), b.b()), ch(a.a(), b.a()))
}

pub fn over(top: Color, under: Color) -> Color {
    mix(Color::rgba(under.r(), under.g(), under.b(), u8::MAX), Color::rgba(top.r(), top.g(), top.b(), u8::MAX), f32::from(top.a()) / f32::from(u8::MAX))
}

pub fn readable_on(fill: Color, light: Color, dark: Color) -> Color {
    let srgb = |c: Color| scene_style::Srgb8 { r: c.r(), g: c.g(), b: c.b() };
    let f = srgb(fill);
    let seen = |ink: Color| scene_style::contrast_ratio(srgb(over(ink, fill)), f);
    let on_light = seen(light);
    if on_light >= scene_style::text_floor() || on_light >= seen(dark) { light } else { dark }
}
