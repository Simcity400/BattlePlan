use scene_style::{TableStyle, TypeRole};
use widget_core::Ctx;
use widget_core::ctx::Texts;
use widget_core::format::{Format, Shared, format_shared, format_shown, set_forms, shared_form, widest_sample};
use widget_core::missing::BLANK_VALUE;
use widget_core::value::Text;
use widget_core::{Fixed, TextValue, Value};

use crate::cells::{ARROW, day_of};
use crate::choices::Choices;
use crate::model::{BarsMode, FlagList, HeadGroup, Icons, Kind, Media, Narrow, NarrowMode, Ranks, TableCell, TableModel, Width};

#[derive(Clone, Debug, PartialEq)]
pub struct Col {
    pub column: usize,
    pub x: f32,
    pub width: f32,
    pub lead: f32,
    pub trail: f32,
    pub bars: bool,
    pub pinned: bool,
    pub country_who: bool,
    pub names: bool,
    pub pad: f32,
    pub set: bool,
    pub compact: bool,
    pub form: Shared,
    pub slot: f32,
    pub reach: f32,
    pub notes: f32,
    pub span: f32,
    pub least: std::sync::Arc<widget_core::hash::HashMap<usize, usize>>,
}

impl Col {
    pub fn artwork(&self, model: &TableModel, st: &TableStyle) -> (f32, f32, f32) {
        let height = if model.spec().media.is_some() { st.media_art_h } else { st.flag_h };
        let width = if model.spec().media.is_some() && self.pad < st.cell_pad_x { height } else { who_art(model, st) };
        (width, height, st.flag_gap)
    }

    pub fn inner(&self) -> (f32, f32) {
        (self.x + self.lead + self.pad, self.x + self.width - self.trail - self.pad)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fit {
    pub cols: Vec<Col>,
    pub stacked_log: bool,
    pub rank_w: f32,
    pub rank_folded: bool,
    pub markers: bool,
    pub content: f32,
    pub pinned_w: f32,
    pub hidden: Vec<usize>,
    pub idle: Vec<usize>,
    pub folded: Vec<usize>,
    pub squeezed: bool,
    pub name_cut: f32,
    pub more_folded: bool,
    pub buttons_over: bool,
    pub natural: f32,
    pub room: f32,
}

pub(crate) fn country_tag<'m>(model: &'m TableModel, row: usize, who: &crate::model::Who) -> Option<&'m str> {
    let tag = model.rows.info(row).country.as_deref()?;
    who.art.as_ref().is_some_and(|art| &*art.short == tag).then_some(tag)
}

fn pictured(model: &TableModel, column: usize, placed: &[usize]) -> bool {
    model.look(column).kind == Kind::Who && placed.iter().any(|&i| matches!(model.rows.cell(i, column), TableCell::Who(w) if w.art.as_ref().is_some_and(|a| model.illustrated(column) || !a.is_flag())))
}

pub(crate) fn flags_alone(model: &TableModel, column: usize, sorted: Option<usize>, lanes: f32, cx: &Ctx<'_>) -> f32 {
    natural_with(&Measures::new(model, sorted, &[], Names::default(), cx), column, false, Measure::AtRest, lanes)
}

fn who_art(model: &TableModel, st: &TableStyle) -> f32 {
    match model.spec().media {
        None => st.flag_w,
        Some(Media::Standard) => st.media_art_w,
        Some(Media::Landscape { .. }) => st.feed_art_compressed_w,
    }
}

fn total_name(model: &TableModel, column: usize, cx: &Ctx<'_>) -> f32 {
    let font = cx.ty(TypeRole::BodyStrong);
    let bare = (0..model.rows.len()).filter(|&row| model.rows.info(row).total && matches!(model.rows.cell(row, column), TableCell::Who(w) if w.art.is_none()));
    bare.filter_map(|row| cell_name(model, row, column)).map(|name| cx.text.width(name, &font)).fold(0.0, f32::max).min(cx.styles.table.text_width).ceil()
}

fn who_lead(model: &TableModel, column: usize, st: &TableStyle) -> f32 {
    let mut dot = false;
    for row in 0..model.rows.len() {
        if let TableCell::Who(w) = model.rows.cell(row, column) {
            if w.art.is_some() {
                return who_art(model, st) + st.flag_gap;
            }
            dot |= w.paint.is_some();
        }
    }
    if dot { st.status_dot + st.flag_gap } else { 0.0 }
}

pub(crate) fn rank_right(cx: &Ctx<'_>) -> f32 {
    cx.space(scene_style::SpaceRole::Xs) + cx.styles.ranked_row.rank_width
}

pub fn rank_width(model: &TableModel, choices: &Choices, cx: &Ctx<'_>) -> (f32, bool) {
    let (st, slots) = (&cx.styles.table, &cx.styles.ranked_row);
    let width = rank_right(cx) + slots.rank_cue_width + slots.flag_gap - st.row_margin_x - st.cell_pad_x;
    match choices.ranks(model) {
        Ranks::Off => (0.0, false),
        Ranks::On => (width, false),
        Ranks::Markers => (width, true),
    }
}

const SMALL: usize = 1 << u8::BITS;

struct Tally {
    small: [u32; SMALL],
    others: widget_core::hash::HashMap<Fixed, u32>,
}

impl Default for Tally {
    fn default() -> Self {
        Self { small: [0; SMALL], others: Default::default() }
    }
}

impl Tally {
    fn add(&mut self, value: Fixed) {
        match u8::try_from(value.units()) {
            Ok(small) if value.scale() == 0 => self.small[usize::from(small)] += 1,
            _ => *self.others.entry(value).or_default() += 1,
        }
    }

    fn each(&self) -> impl Iterator<Item = (Fixed, u32)> + '_ {
        let small = self.small.iter().zip(0_i128..).filter(|(count, _)| **count > 0).map(|(&count, at)| (Fixed::integer(at), count));
        small.chain(self.others.iter().map(|(&value, &count)| (value, count)))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Named {
    main: Option<Text>,
    note: Option<Text>,
    under: Option<Text>,
}

impl Named {
    fn parts(cell: &TableCell) -> [Option<&Text>; 3] {
        match cell {
            TableCell::Text(text, note) => [text.text(), note.as_ref(), None],
            TableCell::Who(who) => [who.name.text(), who.note.as_ref(), who.sub.as_ref().and_then(TextValue::text)],
            TableCell::Status(status) => [status.word.text(), None, None],
            _ => [None; 3],
        }
    }

    fn of(cell: &TableCell) -> Self {
        let [main, note, under] = Self::parts(cell).map(Option::<&Text>::cloned);
        Self { main, note, under }
    }

    fn says(&self, cell: &TableCell) -> bool {
        Self::parts(cell) == [self.main.as_ref(), self.note.as_ref(), self.under.as_ref()]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Words {
    Whole,
    Placed,
    Name,
    Least,
    First,
    Plain,
}

#[derive(Clone, Debug, Default)]
struct NameColumn {
    read: bool,
    kind: Option<Kind>,
    cells: Vec<Named>,
    widths: Vec<(Words, f32)>,
}

#[derive(Clone, Debug, Default)]
pub struct Names {
    placed: Vec<usize>,
    logged: bool,
    columns: Vec<NameColumn>,
}

fn distinct<'t>(texts: impl Iterator<Item = &'t Text>) -> impl Iterator<Item = &'t str> {
    let mut seen: widget_core::hash::HashSet<*const u8> = Default::default();
    texts.map(Text::as_str).filter(move |text| seen.insert(text.as_ptr()))
}

fn widest_whole<'t>(cells: impl Iterator<Item = &'t Named> + Clone, noted: impl Fn(&Text) -> (f32, f32), cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let name = cx.ty(st.name_font);
    let bare = cells.clone().filter(|cell| cell.note.is_none()).filter_map(|cell| cell.main.as_ref());
    let under = cells.clone().filter_map(|cell| cell.under.as_ref());
    let beside = cells.filter_map(|cell| {
        let (gap, width) = noted(cell.note.as_ref()?);
        Some(cell.main.as_ref().map_or(0.0, |main| cx.text.width(main.as_str(), &name)) + (gap + width))
    });
    beside.fold(cx.text.widest(distinct(bare), &name).max(cx.text.widest(distinct(under), &cx.ty(st.sub_font))), f32::max)
}

fn widest_words<'t>(words: impl Iterator<Item = (&'t str, bool)>, cx: &Ctx<'_>) -> f32 {
    let mut texts = Texts::default();
    for (word, cut) in words {
        texts.push(&[word, if cut { "\u{2026}" } else { "" }]);
    }
    cx.text.widest(texts.each(), &cx.ty(cx.styles.table.name_font))
}

fn measured_words(words: Words, kind: Kind, (cells, placed, logged): (&[Named], &[usize], bool), cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let note = cx.ty(st.note_font);
    let noted = |text: &Text| match kind {
        Kind::Who => (st.bar_gap, cx.text.width(text.as_str(), &note)),
        _ => (0.0, cx.text.width(&format!(" \u{b7} {}", text.as_str()), &note)),
    };
    let named = || placed.iter().filter_map(|&row| cells[row].main.as_ref()).map(Text::as_str);
    match words {
        Words::Whole => widest_whole(cells.iter(), noted, cx),
        Words::Placed => widest_whole(placed.iter().map(|&row| &cells[row]), noted, cx),
        Words::Name => widest_words(named().map(|name| (name, false)), cx),
        Words::First => widest_words(named().map(first_word), cx),
        Words::Plain => widest_words(named().map(plain_word), cx),
        Words::Least if logged => widest_words(named().map(first_word), cx),
        Words::Least => {
            let ends = widget_core::ctx::unique_ends(named());
            let least = named().zip(ends).map(|(name, end)| match first_word(name) {
                (first, _) if end > first.len() => (&name[..end], end < name.len()),
                first => first,
            });
            widest_words(least, cx)
        }
    }
}

pub(crate) fn short_day(hour: i32) -> Option<String> {
    let date = widget_core::date::game_date(hour)?;
    Some(format!("{} {} {}", date.day, widget_core::date::short_month(date.month), widget_core::date::short_year(date.year)))
}

#[derive(Default)]
struct Dates {
    day: Option<u8>,
    months: Vec<(u8, i32)>,
    other: f32,
}

fn dates(model: &TableModel, column: usize, cx: &Ctx<'_>) -> Dates {
    let label = cx.ty(TypeRole::Label);
    let (mut days, mut months, mut other, mut last): (Vec<u8>, Vec<(u8, i32)>, f32, Option<i32>) = (Vec::new(), Vec::new(), 0.0, None);
    for row in 0..model.rows.len() {
        let TableCell::Hour(value) = model.rows.cell(row, column) else { continue };
        let Some(hour) = value.measured().and_then(|f| i32::try_from(f.trunc()).ok()) else { continue };
        if last.replace(hour) == Some(hour) {
            continue;
        }
        match widget_core::date::game_date(hour) {
            Some(date) => {
                if !days.contains(&date.day) {
                    days.push(date.day);
                }
                if !months.contains(&(date.month, date.year)) {
                    months.push((date.month, date.year));
                }
            }
            None => other = other.max(day_of(value).map_or(0.0, |day| cx.text.width(&day, &label))),
        }
    }
    let day = days.into_iter().map(|day| (cx.text.width(&day.to_string(), &label), day)).max_by(|(a, _), (b, _)| a.total_cmp(b)).map(|(_, day)| day);
    Dates { day, months, other }
}

fn dates_width(held: &Dates, short: bool, cx: &Ctx<'_>) -> f32 {
    let Some(day) = held.day else { return held.other };
    let mut texts = Texts::default();
    for &(month, year) in &held.months {
        let year = if short { widget_core::date::short_year(year) } else { year.to_string() };
        texts.push(&[&format!("{day} {} {year}", widget_core::date::short_month(month))]);
    }
    cx.text.widest(texts.each(), &cx.ty(TypeRole::Label)).max(held.other)
}

fn first_word(name: &str) -> (&str, bool) {
    let word = widget_core::ctx::first_word(name);
    (word, word.len() < name.len())
}

fn plain_word(name: &str) -> (&str, bool) {
    widget_core::ctx::first_end(name).map_or((name, false), |end| (&name[..end], true))
}

fn cell_name(model: &TableModel, row: usize, column: usize) -> Option<&str> {
    match model.rows.cell(row, column) {
        TableCell::Text(tv, _) => tv.text().map(|t| t.as_str()),
        TableCell::Who(w) => w.name.text().map(|t| t.as_str()),
        TableCell::Status(s) => s.word.text().map(|t| t.as_str()),
        _ => None,
    }
}

fn shortest_named_width(model: &TableModel, column: usize, placed: &[usize], cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let named: Vec<&str> = placed.iter().filter_map(|&row| cell_name(model, row, column)).filter(|s| !s.is_empty()).collect();
    if named.is_empty() {
        return 0.0;
    }
    let ends = widget_core::ctx::unique_ends(named.iter().copied());
    let sample_cap = (cx.styles.frame.label_sample_count as usize).max(1);
    let mut candidates: Vec<(usize, &str, usize)> = named
        .iter()
        .copied()
        .zip(ends)
        .filter(|&(name, end)| end > 0 && !name.is_empty())
        .map(|(name, end)| {
            let cut = end < name.len();
            let prefix = if cut { &name[..end] } else { name };
            (prefix.chars().count() + usize::from(cut), name, end)
        })
        .collect();
    if candidates.len() > sample_cap {
        candidates.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)).then_with(|| a.2.cmp(&b.2)));
        candidates.dedup_by(|a, b| a.2 == b.2 && a.1.get(..a.2) == b.1.get(..b.2) && (a.2 < a.1.len()) == (b.2 < b.1.len()));
        candidates.truncate(sample_cap);
    }
    let least = candidates
        .into_iter()
        .map(|(_, name, end)| cx.least_width(name, end, st.name_font))
        .filter(|&w| w > 0.0)
        .fold(f32::INFINITY, f32::min);
    if !least.is_finite() {
        return 0.0;
    }
    (who_art(model, st) + st.flag_gap + least + st.cell_pad_x + st.cell_pad_x).ceil()
}

fn least_name(m: &Measures<'_, '_>, column: usize, words: Words) -> f32 {
    let (model, st) = (m.model, &m.cx.styles.table);
    let widest = m.words(column, words);
    if widest <= 0.0 {
        return 0.0;
    }
    let lead = match model.look(column).kind {
        Kind::Who => m.lead(column),
        Kind::Status => st.status_dot + st.status_gap,
        _ => 0.0,
    };
    (lead + widest + st.cell_pad_x + st.cell_pad_x).ceil()
}

pub(crate) fn subject_widths(label: &str, subject: &crate::model::Subject, cx: &Ctx<'_>) -> (f32, f32) {
    let st = &cx.styles.table;
    let name = cx.text.width(label, &cx.ty(st.subject_name_font));
    let mark = subject.mark.as_ref().map_or(0.0, |m| cx.text.width(m, &cx.ty(st.subject_mark_font)) + st.flag_gap);
    let flag = subject.flag.as_ref().map_or(0.0, |_| st.flag_w);
    let sub = subject.sub.as_ref().map_or(0.0, |s| cx.text.width(s, &cx.ty(st.subject_sub_font)));
    let line = mark + flag + f32::midpoint(st.flag_gap, 0.0) + sub;
    (name, line)
}

fn subject_want(model: &TableModel, column: usize, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let Some(subject) = &model.look(column).subject else { return 0.0 };
    let (name, line) = subject_widths(&model.columns()[column].label, subject, cx);
    let details = (0..model.rows.len()).any(|r| matches!(model.rows.cell(r, column), TableCell::Text(..)));
    let content = if details { st.text_max_width } else { st.subject_art_w };
    (name.max(line).max(content) + st.cell_pad_x + st.cell_pad_x).ceil()
}

fn whole_head(model: &TableModel, column: usize, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    if !model.spec().head {
        return 0.0;
    }
    let (look, label) = (model.look(column), &model.columns()[column].label);
    let label_w = cx.text.width(&crate::layout::head_unit(label, look.unit.as_deref()).map_or_else(|| label.to_string(), |unit| format!("{label} ({unit})")), &cx.ty(st.head_font));
    let arrow = if (look.sortable && look.kind.sortable()) || crate::order::sortable(model.spec(), column) { st.sort_arrow_width } else { 0.0 };
    label_w + arrow + st.cell_pad_x + st.cell_pad_x
}

fn icon_head(model: &TableModel, column: usize, cx: &Ctx<'_>) -> f32 {
    let width = whole_head(model, column, cx);
    let look = model.look(column);
    if width > 0.0 && look.kind == Kind::Figure && look.icon.is_some() {
        width + cx.styles.table.icon_size + cx.styles.table.icon_gap
    } else {
        width
    }
}

fn whole_names_width(m: &Measures<'_, '_>, column: usize, named: bool, lanes: f32) -> f32 {
    let (model, cx) = (m.model, m.cx);
    let st = &cx.styles.table;
    let names = m.words(column, if m.placed.len() == model.rows.len() { Words::Whole } else { Words::Placed });
    let content = match model.look(column).kind {
        Kind::Who if !named => who_art(model, st),
        Kind::Who if names > 0.0 => who_lead(model, column, st) + names,
        Kind::Status if names > 0.0 => st.status_dot + st.status_gap + names,
        _ => names,
    };
    (content + lanes + st.cell_pad_x + st.cell_pad_x).max(st.slim_width).max(whole_head(model, column, cx)).ceil()
}

fn icons_width(model: &TableModel, column: usize, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let count = cx.ty(TypeRole::Micro);
    (0..model.rows.len())
        .filter_map(|i| match model.rows.cell(i, column) {
            TableCell::Icons(Icons::Listed(icons, _)) if !icons.is_empty() => Some(icons.iter().map(|icon| st.icon_size + st.icon_gap + icon.count.map_or(0.0, |c| cx.text.width(&format!("\u{d7}{c}"), &count))).sum::<f32>() - st.icon_gap),
            _ => None,
        })
        .fold(st.icon_size, f32::max)
}

fn flags_width(model: &TableModel, column: usize, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let most = (0..model.rows.len())
        .filter_map(|i| match model.rows.cell(i, column) {
            TableCell::Flags(FlagList::Listed(items, _)) => Some(items.len()),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    if most == 0 {
        return 0.0;
    }
    let led = model.look(column).led && most > 1;
    let arrow = if led { cx.text.width(ARROW, &cx.ty(st.note_font)) + st.flags_gap } else { 0.0 };
    most as f32 * (st.flag_w + st.flags_gap) - st.flags_gap + arrow
}

fn flag_names_width(model: &TableModel, column: usize, several: bool, cx: &Ctx<'_>) -> f32 {
    let (led, st) = (model.look(column).led, &cx.styles.table);
    let lists = (0..model.rows.len()).filter_map(|i| match model.rows.cell(i, column) {
        TableCell::Flags(FlagList::Listed(items, _)) => Some(items),
        _ => None,
    });
    let lone = lists.clone().filter_map(|items| if let [who] = &items[..] { Some(who) } else { None });
    let widest = cx.text.widest(distinct(lone.clone().filter_map(|who| who.name.text())), &cx.ty(st.name_font));
    let lone = if lone.clone().next().is_some() { st.flag_w + st.flag_gap + widest } else { 0.0 };
    let many = lists.filter(|items| several && items.len() > 1).map(|items| named_flags_width(items.iter().map(|w| w.name.text().map_or("", |t| t.as_str())), led, cx));
    many.fold(lone, f32::max)
}

pub(crate) fn named_flags_width<'a>(names: impl ExactSizeIterator<Item = &'a str>, led: bool, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let n = names.len();
    if n == 0 {
        return 0.0;
    }
    let name = cx.ty(st.name_font);
    let each: f32 = names.map(|t| st.flag_w + st.flag_gap + cx.text.width(t, &name)).sum();
    let arrow = if led && n > 1 { cx.text.width(crate::cells::ARROW, &cx.ty(st.note_font)) + st.flags_gap } else { 0.0 };
    each + (n - 1) as f32 * st.cell_pad_x + arrow
}

fn column_values(model: &TableModel, column: usize) -> impl Iterator<Item = Fixed> + '_ {
    let own = move |row: &usize| model.rows.cell(*row, column).figure().is_some_and(|f| f.format.is_some());
    (0..model.rows.len()).filter(move |row| !own(row)).flat_map(move |row| model.rows.cell(row, column).shown_values().filter_map(Value::measured))
}

fn own_form(model: &TableModel, (row, column): (usize, usize), format: &Format) -> Shared {
    let same = |f: &&crate::model::FigureCell| f.format.as_ref() == Some(format);
    let across = (0..model.columns().len()).filter_map(|c| model.rows.cell(row, c).figure()).filter(same);
    let lone = across.clone().nth(1).is_none();
    let decimals = !matches!(format, Format::Date | Format::ClockSeconds | Format::Integer);
    let down = (lone && decimals).then(|| (0..model.rows.len()).filter_map(move |r| model.rows.cell(r, column).figure()).filter(same)).into_iter().flatten();
    let values: Vec<Fixed> = across
        .chain(down)
        .flat_map(|f| [f.value.measured(), f.of.as_ref().and_then(Value::measured)])
        .flatten()
        .collect();
    set_forms(&values, format).first().copied().unwrap_or_else(|| shared_form(format, false))
}

pub(crate) fn drawn(model: &TableModel, (row, column): (usize, usize), text: &widget_core::format::Formatted, value: Option<&Value>, form: &Shared) -> String {
    match model.rows.cell(row, column).figure().and_then(|f| f.format.as_ref()) {
        Some(own) => printed(text, value, own, &own_form(model, (row, column), own)),
        None => printed(text, value, &model.columns()[column].format, form),
    }
}

pub(crate) fn progress(model: &TableModel, column: usize) -> bool {
    let look = model.look(column);
    look.kind == Kind::Figure && look.bars && model.columns()[column].format == Format::Progress
}

pub(crate) fn column_form(model: &TableModel, column: usize, compact: bool) -> Shared {
    shared_form(&model.columns()[column].format, compact)
}

pub(crate) fn printed(text: &widget_core::format::Formatted, value: Option<&Value>, format: &Format, form: &Shared) -> String {
    match reshaped(text, value, format) {
        Some(v) => format_shared(v, format, form).unwrap_or_else(|_| text.drawn.clone()),
        None => text.drawn.clone(),
    }
}

fn reshaped(text: &widget_core::format::Formatted, value: Option<&Value>, format: &Format) -> Option<Fixed> {
    let plain = |v: &Fixed| !text.look.is_missing() && widget_core::format::format_shown(*v, format).is_ok_and(|shown| shown == text.drawn);
    value.and_then(Value::measured).filter(plain)
}

pub(crate) fn compared(model: &TableModel, column: usize) -> std::ops::Range<usize> {
    let (columns, look) = (model.columns(), |c: usize| model.look(c));
    let unit = |c: usize| look(c).unit.clone().filter(|u| !u.trim().is_empty());
    let figures = |c: usize| matches!(look(c).kind, Kind::Figure | Kind::TwoWay);
    let alike = |a: usize, b: usize| figures(a) && figures(b) && columns[a].format == columns[b].format && unit(a).is_some() && unit(a) == unit(b);
    let mut range = column..column + 1;
    while range.start > 0 && alike(range.start - 1, column) {
        range.start -= 1;
    }
    while range.end < columns.len() && alike(range.end, column) {
        range.end += 1;
    }
    range
}

fn whole_form(m: &Measures<'_, '_>, column: usize) -> Shared {
    m.ladder(column).first().copied().unwrap_or_else(|| column_form(m.model, column, false))
}

fn set_form(m: &Measures<'_, '_>, column: usize, compact: bool) -> Shared {
    let forms = m.ladder(column);
    let at = if compact { forms.iter().position(Shared::compacted).unwrap_or(0) } else { 0 };
    forms.get(at).copied().unwrap_or_else(|| column_form(m.model, column, compact))
}

fn ladder(m: &Measures<'_, '_>, column: usize) -> Vec<Shared> {
    let values: Vec<Fixed> = compared(m.model, column).flat_map(|c| m.values(c).each().map(|(value, _)| value).collect::<Vec<_>>()).collect();
    set_forms(&values, &m.model.columns()[column].format)
}

fn fitted_form(m: &Measures<'_, '_>, column: usize, (room, compact): (f32, bool), was: Option<Shared>) -> Shared {
    let (model, cx) = (m.model, m.cx);
    let widest = |form: &Shared| m.widest_figure(column, form, m.sorted == Some(column), false);
    let forms = m.ladder(column);
    let first = match forms.iter().position(Shared::compacted).filter(|_| compact) {
        Some(short) if widest(&forms[0]) > widest(&forms[short]) + cx.styles.frame.fit_slack => short,
        _ => 0,
    };
    let fitting = |margin: f32, upto: usize| (first..upto).find(|&k| widest(&forms[k]) + margin <= room);
    let fits = fitting(0.0, forms.len()).unwrap_or(forms.len() - 1);
    if fits > first && forms[fits].compacted() && compared(model, column).len() == 1 {
        let adaptive = column_form(model, column, true);
        if widest(&adaptive) <= room {
            return adaptive;
        }
    }
    let held = was.and_then(|w| forms.iter().position(|f| *f == w)).filter(|&k| k > fits && k >= first);
    let digit = cx.text.width("0", &cx.ty(figure_font(m.sorted == Some(column), cx)));
    forms[held.map_or(fits, |k| fitting(digit, k).unwrap_or(k))]
}

fn one_form_per_comparison(m: &Measures<'_, '_>, cols: &mut [Col]) {
    let model = m.model;
    for at in 0..cols.len() {
        let group = compared(model, cols[at].column);
        if group.len() <= 1 || !matches!(model.look(cols[at].column).kind, Kind::Figure | Kind::TwoWay) {
            continue;
        }
        let forms = m.ladder(cols[at].column);
        let place = |form: &Shared| forms.iter().position(|f| f == form).unwrap_or(0);
        let Some(shared) = cols.iter().filter(|c| group.contains(&c.column)).map(|c| c.form).max_by_key(|f| place(f)) else { continue };
        let col = &mut cols[at];
        if col.form != shared {
            col.form = shared;
            col.compact |= shared.compacted();
            if col.bars || model.look(col.column).kind == Kind::TwoWay {
                col.slot = m.figure_slot(col.column, &shared, m.sorted == Some(col.column));
            }
        }
    }
}

fn figure_font(strong: bool, cx: &Ctx<'_>) -> TypeRole {
    if strong { TypeRole::FigureStrong } else { cx.styles.table.figure_font }
}

#[derive(Default)]
struct Readings {
    figures: Tally,
    drawn: Texts,
    worded: Texts,
}

fn readings(model: &TableModel, column: usize, placed: &[usize]) -> Readings {
    let format = &model.columns()[column].format;
    let prints = !matches!(format, Format::Share | Format::Date);
    let signs = matches!(model.look(column).kind, Kind::TwoWay | Kind::Shaded) && !matches!(format, Format::Number(number) if number.signed);
    let mut out = Readings::default();
    for &row in placed {
        let cell = model.rows.cell(row, column);
        let own = cell.figure().and_then(|f| f.format.as_ref());
        if let (TableCell::Figure(figure), None, true) = (cell, own, prints) {
            match (&figure.value, figure.value.measured()) {
                (Value::NotApplicable(_), _) if BLANK_VALUE.is_empty() => continue,
                (Value::Known(_) | Value::Zero, Some(value)) if !signs || value.is_negative() || value.is_zero() => {
                    out.figures.add(value);
                    continue;
                }
                _ => {}
            }
        }
        let facts = crate::facts::compose(model, row, column, None);
        let Some(item) = facts.item(crate::facts::Field::Value) else { continue };
        if let Some(own) = own {
            out.drawn.push(&[&printed(item.text(), item.value(), own, &own_form(model, (row, column), own))]);
        } else if let Some(value) = reshaped(item.text(), item.value(), format) {
            out.figures.add(value);
        } else if matches!(cell, TableCell::Text(..)) {
            out.worded.push(&[&item.text().drawn]);
        } else {
            out.drawn.push(&[&item.text().drawn]);
        }
    }
    out
}

fn fraction_slot(m: &Measures<'_, '_>, column: usize) -> f32 {
    use crate::facts::Field;
    let (model, cx) = (m.model, m.cx);
    let font = cx.ty(figure_font(m.sorted == Some(column), cx));
    let width = |text: &str| cx.text.width(text, &font);
    let form = whole_form(m, column);
    m.placed.iter().filter_map(|&row| {
        let facts = crate::facts::compose(model, row, column, None);
        let item = facts.item(Field::Value)?;
        let value = width(&drawn(model, (row, column), item.text(), item.value(), &form));
        let tail = facts.item(Field::Of).map_or(0.0, |of| width("/") + width(&of.text().drawn));
        Some(value + tail)
    }).fold(0.0, f32::max).ceil()
}

fn own_figures(m: &Measures<'_, '_>, column: usize) -> f32 {
    let (model, cx) = (m.model, m.cx);
    let font = cx.ty(figure_font(m.sorted == Some(column), cx));
    m.placed.iter().filter_map(|&row| {
        let own = model.rows.cell(row, column).figure()?.format.as_ref()?;
        let facts = crate::facts::compose(model, row, column, None);
        let item = facts.item(crate::facts::Field::Value)?;
        Some(cx.text.width(&printed(item.text(), item.value(), own, &own_form(model, (row, column), own)), &font))
    }).fold(0.0, f32::max)
}

fn widest_note(model: &TableModel, column: usize, placed: &[usize], cx: &Ctx<'_>) -> f32 {
    let mut texts = Texts::default();
    for note in placed.iter().filter_map(|&row| model.rows.cell(row, column).figure()?.note.as_ref()) {
        texts.push(&[" ", note.as_str()]);
    }
    cx.text.widest(texts.each(), &cx.ty(cx.styles.table.note_font)).ceil()
}

fn drawn_sample(m: &Measures<'_, '_>, column: usize, largest: usize) -> Option<String> {
    let (cx, format, form) = (m.cx, &m.model.columns()[column].format, whole_form(m, column));
    let magnitude = |v: &Fixed| v.approx_f64().abs();
    let mut ranked: Vec<(f64, Fixed, usize)> = m.values(column).each().map(|(value, count)| (magnitude(&value), value, count as usize)).collect();
    let mut certain = true;
    if largest > 0 && ranked.iter().map(|(_, _, count)| count).sum::<usize>() > largest {
        ranked.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let (mut kept, mut end) = (0, 0);
        while kept < largest {
            let level = ranked[end..].partition_point(|(size, ..)| size.total_cmp(&ranked[end].0).is_eq());
            kept += ranked[end..end + level].iter().map(|(_, _, count)| count).sum::<usize>();
            certain = level == 1 || kept <= largest;
            end += level;
        }
        ranked.truncate(end);
    }
    let figure = cx.ty(cx.styles.table.figure_font);
    let texts: Vec<String> = ranked.iter().filter_map(|&(_, value, _)| format_shared(value, format, &form).ok()).collect();
    let longest = texts.iter().map(|text| text.chars().count()).max()?;
    let mut longest = texts.into_iter().filter(|text| text.chars().count() == longest);
    let first = longest.next()?;
    let width = cx.text.width(&first, &figure);
    if certain && longest.all(|text| cx.text.width(&text, &figure) == width) {
        return Some(first);
    }
    let mut values: Vec<Fixed> = column_values(m.model, column).collect();
    if values.len() > largest && largest > 0 {
        values.select_nth_unstable_by(largest - 1, |a, b| magnitude(b).total_cmp(&magnitude(a)));
        values.truncate(largest);
    }
    values.iter().filter_map(|&v| format_shared(v, format, &form).ok()).max_by_key(|text| text.chars().count())
}

pub(crate) fn head_label<'a>(model: &'a TableModel, column: usize, room: f32, cx: &Ctx<'_>) -> std::borrow::Cow<'a, str> {
    let label = &*model.columns()[column].label;
    let width = |text: &str| cx.text.width(text, &cx.ty(cx.styles.table.head_font));
    if let Some(unit) = crate::layout::head_unit(label, model.look(column).unit.as_deref()) {
        let with = format!("{label} ({unit})");
        if width(&with) <= room {
            return std::borrow::Cow::Owned(with);
        }
    }
    std::borrow::Cow::Borrowed(match model.look(column).short.as_deref() {
        Some(short) if width(label) > room => short,
        _ => label,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Measure {
    AtRest,
    Drawn,
    Unitless,
    Least,
}

fn unitless_head(model: &TableModel, column: usize, sorted: Option<usize>, cx: &Ctx<'_>) -> f32 {
    if model.spec().head { head_width(&model.columns()[column].label, sorted == Some(column), cx) } else { 0.0 }
}

fn head_width(label: &str, sorted: bool, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let arrow = if sorted { st.sort_arrow_width } else { 0.0 };
    cx.text.width(label, &cx.ty(st.head_font)) + arrow + st.cell_pad_x + st.cell_pad_x
}

fn least_head(model: &TableModel, column: usize, sorted: Option<usize>, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let look = model.look(column);
    if !model.spec().head || matches!(look.kind, Kind::Icons | Kind::Mark | Kind::Action) {
        return 0.0;
    }
    let least = |text: &str, font: &scene_style::TypeStyle| match first_word(text) {
        (word, true) => cx.text.width(&format!("{word}\u{2026}"), font),
        (word, false) => cx.text.width(word, font),
    };
    let label = &*model.columns()[column].label;
    let font = cx.ty(st.head_font);
    let named = cx.text.width(label, &font).min(least(look.short.as_deref().unwrap_or(label), &font));
    let arrow = if sorted == Some(column) { st.sort_arrow_width } else { 0.0 };
    (named + arrow + st.cell_pad_x + st.cell_pad_x).ceil()
}

fn shortens(m: &Measures<'_, '_>, column: usize) -> bool {
    let strong = m.sorted == Some(column);
    m.figure_slot(column, &whole_form(m, column), strong) > m.figure_slot(column, &column_form(m.model, column, true), strong)
}

fn compact_width(m: &Measures<'_, '_>, column: usize, measure: Measure) -> f32 {
    let (model, cx, sorted) = (m.model, m.cx, m.sorted);
    let st = &cx.styles.table;
    let widest = m.widest_figure(column, &column_form(model, column, true), sorted == Some(column), true);
    let head = match measure {
        Measure::AtRest | Measure::Drawn | Measure::Unitless => head_width(model.look(column).short.as_deref().unwrap_or(&model.columns()[column].label), sorted == Some(column), cx),
        Measure::Least => m.least_head(column),
    };
    (widest + st.cell_pad_x + st.cell_pad_x).max(head).ceil()
}

fn desired_content(m: &Measures<'_, '_>, column: usize) -> f32 {
    let (model, cx) = (m.model, m.cx);
    let st = &cx.styles.table;
    let look = model.look(column);
    let name = cx.ty(st.name_font);
    let hinted = look.widest.iter().map(|s| cx.text.width(s, &name)).fold(0.0, f32::max);
    let raw = hinted.max(m.widest_text(column));
    match look.kind {
        Kind::Who if raw > 0.0 => who_lead(model, column, st) + raw,
        Kind::Status if raw > 0.0 => st.status_dot + st.status_gap + raw,
        _ => raw,
    }
}

fn natural_with(m: &Measures<'_, '_>, column: usize, named: bool, measure: Measure, lanes: f32) -> f32 {
    let (model, cx, sorted) = (m.model, m.cx, m.sorted);
    let st = &cx.styles.table;
    let look = model.look(column);
    let col = &model.columns()[column];
    let pad2 = st.cell_pad_x + st.cell_pad_x;
    let figure = cx.ty(figure_font(sorted == Some(column), cx));
    let head = match measure {
        Measure::Least => m.least_head(column),
        Measure::AtRest => icon_head(model, column, cx),
        Measure::Drawn => whole_head(model, column, cx),
        Measure::Unitless => unitless_head(model, column, sorted, cx),
    };
    let widest = |fallback: &str| -> f32 {
        if look.widest.is_empty() {
            cx.text.width(fallback, &figure)
        } else {
            look.widest.iter().map(|s| cx.text.width(s, &figure)).fold(0.0, f32::max)
        }
    };
    let names = || -> Option<f32> {
        let name = cx.ty(st.name_font);
        let hinted = look.widest.iter().map(|s| cx.text.width(s, &name)).fold(0.0, f32::max);
        let w = hinted.max(m.widest_text(column));
        (w > 0.0).then_some(w)
    };
    let sample = (measure != Measure::AtRest).then(|| m.sample(column)).flatten().unwrap_or_else(|| widest_sample(&col.format));
    let content = match look.kind {
        Kind::Figure if measure == Measure::AtRest && (progress(model, column) || look.bars && (sorted == Some(column) || model.spec().bars == BarsMode::All)) => widest(&sample) + st.track_width + st.bar_gap,
        Kind::Figure => widest(&sample).max(m.own_figures(column)),
        Kind::OutOf => {
            let w = widest(&sample).max(cx.text.width(crate::facts::inapplicable(look), &figure));
            w + w + cx.text.width(" / ", &figure)
        }
        Kind::Track => widest(&sample) + st.track_width + st.bar_gap,
        Kind::Share => st.share_figure_slot + if sorted == Some(column) && measure != Measure::Least { st.share_track_width + st.bar_gap } else { 0.0 },
        Kind::TwoWay if measure == Measure::Least => widest(&sample),
        Kind::TwoWay => widest(&sample) + st.two_way_slot + st.bar_gap,
        Kind::Shaded => widest(&sample) + st.bar_gap,
        Kind::Skill => (st.skill_width - pad2).max(widest(&sample) + st.icon_size + st.icon_gap),
        Kind::Text => match names() {
            Some(w) => w.clamp((st.slim_width - pad2).max(0.0), st.text_max_width - pad2),
            None => st.text_min_width - pad2,
        },
        Kind::Who if !named && measure == Measure::Least => who_art(model, st),
        Kind::Who if !named => who_art(model, st).max(m.total_name(column)),
        Kind::Who => match names() {
            Some(w) => (who_lead(model, column, st) + w).clamp((st.slim_width - pad2).max(0.0), st.text_max_width - pad2),
            None => st.text_min_width - pad2,
        },
        Kind::Flags => {
            let flags = flags_width(model, column, cx);
            let w = if named { flag_names_width(model, column, false, cx).max(flags) } else { flags };
            w.clamp((st.slim_width - pad2).max(0.0), st.text_max_width - pad2)
        }
        Kind::Icons => icons_width(model, column, cx).min(st.text_width - pad2),
        Kind::Date => {
            let measured = m.dates_width(column, false);
            if measured > 0.0 {
                measured.clamp((st.date_min_width - pad2).max(0.0), st.date_width - pad2)
            } else {
                st.date_width - pad2
            }
        }
        Kind::WinRate => st.win_rate_width - pad2,
        Kind::Status => match names() {
            Some(w) => (st.status_dot + st.status_gap + w).clamp((st.slim_width - pad2).max(0.0), st.text_max_width - pad2),
            None => st.status_width - pad2,
        },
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
    let worded = !matches!(look.kind, Kind::Who | Kind::Flags | Kind::Icons | Kind::Action | Kind::WinRate);
    let content = if worded { content.max(cx.text.width(crate::facts::inapplicable(look), &figure)) } else { content };
    let floor = match look.width {
        Width::Auto | Width::Cut => 0.0,
        Width::Slim => st.slim_width,
        Width::Text => st.text_width,
        Width::Wide => st.wide_width,
    };
    (content + lanes + pad2).max(head).max(floor).ceil()
}

pub(crate) fn tree_column(model: &TableModel, columns: impl IntoIterator<Item = usize>) -> Option<usize> {
    let columns: Vec<usize> = columns.into_iter().collect();
    let first = columns.iter().position(|&c| model.look(c).kind != Kind::Mark)?;
    let named = model.spec().log.and_then(|_| columns[first + 1..].iter().position(|&c| matches!(model.look(c).kind, Kind::Who | Kind::Text)));
    Some(named.map_or(first, |k| first + 1 + k))
}

pub(crate) fn treed(model: &TableModel, placed: &[usize]) -> bool {
    placed.iter().any(|&row| model.rows.info(row).branch || model.rows.info(row).parent.is_some())
}

pub(crate) fn tree_offset(model: &TableModel, row: usize, cx: &Ctx<'_>) -> f32 {
    let rows = model.rows();
    let mut parent = rows.info(row).parent.as_ref().and_then(|key| rows.position(key));
    let mut depth = 0;
    while let Some(at) = parent.filter(|_| depth < rows.len()) {
        parent = rows.info(at).parent.as_ref().and_then(|key| rows.position(key));
        depth += 1;
    }
    depth as f32 * cx.styles.table.tree_indent
}

fn tree_lanes(model: &TableModel, (placed, shown): (&[usize], &[usize]), column: Option<usize>, cx: &Ctx<'_>) -> f32 {
    let Some(_) = column.filter(|_| treed(model, placed)) else { return 0.0 };
    let lane = cx.styles.table.tree_indent;
    let mut beside: Option<&widget_core::model::RowKey> = None;
    let mut widest = lane;
    for &row in shown {
        let parent = model.rows.info(row).parent.as_ref();
        if parent.is_some() && parent != beside {
            widest = widest.max(tree_offset(model, row, cx) + lane);
        }
        beside = parent;
    }
    widest
}

fn give_way(sized: &mut [(usize, f32)], least: &[Option<f32>], over: f32) -> bool {
    let room = |w: f32, least: f32| (w - least).max(0.0);
    let give: f32 = sized.iter().zip(least).filter_map(|((_, w), l)| l.map(|l| room(*w, l))).sum();
    if over <= 0.0 || give <= 0.0 {
        return false;
    }
    let ratio = (over / give).min(1.0);
    let mut shrunk = false;
    for ((_, w), l) in sized.iter_mut().zip(least) {
        if let Some(l) = *l {
            let cut = (room(*w, l) * ratio).ceil().min(room(*w, l));
            shrunk |= cut > 0.0;
            *w -= cut;
        }
    }
    shrunk
}

pub(crate) fn draws_bar(model: &TableModel, choices: &Choices, column: usize, sorted: Option<usize>) -> bool {
    let look = model.look(column);
    match choices.bars(model) {
        BarsMode::Off => false,
        BarsMode::Sorted => look.bars && sorted == Some(column),
        BarsMode::All => look.bars,
    }
}

pub type Held = std::collections::BTreeMap<std::sync::Arc<str>, Shared>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Heads {
    Whole,
    ShortUnsorted,
    Short,
}

type Memo<K, V> = std::cell::RefCell<Vec<Vec<(K, V)>>>;

fn memo<K: PartialEq, V: Clone>(held: &Memo<K, V>, column: usize, key: K, measure: impl FnOnce() -> V) -> V {
    if let Some((_, found)) = held.borrow().get(column).and_then(|column| column.iter().find(|(k, _)| *k == key)) {
        return found.clone();
    }
    let found = measure();
    let mut held = held.borrow_mut();
    if held.len() <= column {
        held.resize_with(column + 1, Vec::new);
    }
    held[column].push((key, found.clone()));
    found
}

struct Measures<'a, 'b> {
    model: &'a TableModel,
    cx: &'a Ctx<'b>,
    sorted: Option<usize>,
    placed: &'a [usize],
    natural: Memo<(bool, Measure, u32), f32>,
    desired: Memo<(), f32>,
    flag_names: Memo<bool, f32>,
    whole_names: Memo<(bool, u32), f32>,
    names: std::cell::RefCell<Names>,
    compact: Memo<Measure, f32>,
    values: Memo<(), std::rc::Rc<Tally>>,
    ladders: Memo<(), std::rc::Rc<[Shared]>>,
    readings: Memo<(), std::rc::Rc<Readings>>,
    figures: Memo<(Shared, bool, bool), f32>,
    leads: Memo<(), f32>,
    totals: Memo<(), f32>,
    flagged: Memo<(), bool>,
    lined: Memo<(), bool>,
    samples: Memo<(), Option<String>>,
    heads: Memo<(), f32>,
    days: Memo<(), std::rc::Rc<Dates>>,
    dates: Memo<bool, f32>,
    notes: Memo<(), f32>,
    owns: Memo<(), f32>,
    rooms: Memo<Room, f32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Room {
    Cues,
    Actions,
    Tree,
}

impl<'a, 'b> Measures<'a, 'b> {
    fn new(model: &'a TableModel, sorted: Option<usize>, placed: &'a [usize], mut names: Names, cx: &'a Ctx<'b>) -> Self {
        let (rows, logged) = (model.rows.len(), model.spec().log.is_some());
        let every = |placed: &[usize], rows: usize| placed.len() == rows;
        for column in &mut names.columns {
            let same = names.logged == logged && (names.placed == placed || every(&names.placed, column.cells.len()) && every(placed, rows));
            column.read = false;
            column.widths.retain(|(words, _)| same || *words == Words::Whole);
        }
        names.columns.resize_with(model.columns().len(), NameColumn::default);
        names.logged = logged;
        names.placed.clear();
        names.placed.extend_from_slice(placed);
        Self {
            model,
            cx,
            sorted,
            placed,
            natural: Memo::default(),
            desired: Memo::default(),
            flag_names: Memo::default(),
            whole_names: Memo::default(),
            names: std::cell::RefCell::new(names),
            compact: Memo::default(),
            values: Memo::default(),
            ladders: Memo::default(),
            readings: Memo::default(),
            figures: Memo::default(),
            leads: Memo::default(),
            totals: Memo::default(),
            flagged: Memo::default(),
            lined: Memo::default(),
            samples: Memo::default(),
            heads: Memo::default(),
            days: Memo::default(),
            dates: Memo::default(),
            notes: Memo::default(),
            owns: Memo::default(),
            rooms: Memo::default(),
        }
    }

    fn natural_with(&self, c: usize, named: bool, measure: Measure, lane: f32) -> f32 {
        memo(&self.natural, c, (named, measure, lane.to_bits()), || natural_with(self, c, named, measure, lane))
    }

    fn desired_content(&self, c: usize) -> f32 {
        memo(&self.desired, c, (), || desired_content(self, c))
    }

    fn flag_names_width(&self, c: usize, several: bool) -> f32 {
        memo(&self.flag_names, c, several, || flag_names_width(self.model, c, several, self.cx))
    }

    fn whole_names_width(&self, c: usize, named: bool, lane: f32) -> f32 {
        memo(&self.whole_names, c, (named, lane.to_bits()), || whole_names_width(self, c, named, lane))
    }

    fn least_name_width(&self, c: usize) -> f32 {
        least_name(self, c, Words::Least)
    }

    fn words(&self, c: usize, words: Words) -> f32 {
        let rows = &self.model.rows;
        let mut names = self.names.borrow_mut();
        let names = &mut *names;
        let column = &mut names.columns[c];
        let kind = self.model.look(c).kind;
        if !std::mem::replace(&mut column.read, true) && !(column.kind.replace(kind) == Some(kind) && column.cells.len() == rows.len() && column.cells.iter().enumerate().all(|(row, held)| held.says(rows.cell(row, c)))) {
            column.cells.clear();
            column.cells.extend((0..rows.len()).map(|row| Named::of(rows.cell(row, c))));
            column.widths.clear();
        }
        if let Some(&(_, width)) = column.widths.iter().find(|(held, _)| *held == words) {
            return width;
        }
        let width = measured_words(words, kind, (&column.cells, self.placed, names.logged), self.cx);
        column.widths.push((words, width));
        width
    }

    fn name_width(&self, c: usize) -> f32 {
        least_name(self, c, Words::Name)
    }

    fn compact_width(&self, c: usize, measure: Measure) -> f32 {
        memo(&self.compact, c, measure, || compact_width(self, c, measure))
    }

    fn values(&self, c: usize) -> std::rc::Rc<Tally> {
        memo(&self.values, c, (), || {
            let mut tally = Tally::default();
            column_values(self.model, c).for_each(|value| tally.add(value));
            tally.into()
        })
    }

    fn ladder(&self, c: usize) -> std::rc::Rc<[Shared]> {
        memo(&self.ladders, c, (), || ladder(self, c).into())
    }

    fn widest_figure(&self, c: usize, form: &Shared, strong: bool, worded: bool) -> f32 {
        memo(&self.figures, c, (*form, strong, worded), || {
            let read = memo(&self.readings, c, (), || readings(self.model, c, self.placed).into());
            let format = &self.model.columns()[c].format;
            let mut figures = Texts::default();
            for (value, _) in read.figures.each() {
                if let Ok(text) = format_shared(value, format, form).or_else(|_| format_shown(value, format)) {
                    figures.push(&[&text]);
                }
            }
            let words = worded.then(|| read.worded.each()).into_iter().flatten();
            self.cx.text.widest(figures.each().chain(read.drawn.each()).chain(words), &self.cx.ty(figure_font(strong, self.cx)))
        })
    }

    fn figure_slot(&self, c: usize, form: &Shared, strong: bool) -> f32 {
        self.widest_figure(c, form, strong, false).ceil()
    }

    fn widest_placed(&self, c: usize) -> f32 {
        let st = &self.cx.styles.table;
        (self.figure_slot(c, &whole_form(self, c), false) + st.cell_pad_x + st.cell_pad_x).ceil()
    }

    fn widest_text(&self, c: usize) -> f32 {
        self.words(c, Words::Whole)
    }

    fn sample(&self, c: usize) -> Option<String> {
        memo(&self.samples, c, (), || drawn_sample(self, c, self.cx.styles.table.figure_sample_count as usize))
    }

    fn least_head(&self, c: usize) -> f32 {
        memo(&self.heads, c, (), || least_head(self.model, c, self.sorted, self.cx))
    }

    fn dates_width(&self, c: usize, short: bool) -> f32 {
        memo(&self.dates, c, short, || {
            let held = memo(&self.days, c, (), || std::rc::Rc::new(dates(self.model, c, self.cx)));
            dates_width(&held, short, self.cx)
        })
    }

    fn starved(&self, c: usize, width: f32) -> f32 {
        let st = &self.cx.styles.table;
        let lined = memo(&self.lined, c, (), || self.placed.iter().any(|&row| matches!(self.model.rows.cell(row, c), TableCell::Who(who) if who.sub.is_some())));
        let widest = self.words(c, Words::Name);
        let room = width - (self.name_width(c) - widest);
        let whole = !lined && widest <= room * st.name_lines_count as f32;
        let least = widest.min(if whole { f32::midpoint(st.identity_min_width, 0.0) } else { st.identity_min_width });
        (least - room).max(0.0)
    }

    fn word_width(&self, c: usize, plain: bool) -> f32 {
        least_name(self, c, if plain { Words::Plain } else { Words::First })
    }

    fn lead(&self, c: usize) -> f32 {
        memo(&self.leads, c, (), || who_lead(self.model, c, &self.cx.styles.table))
    }

    fn total_name(&self, c: usize) -> f32 {
        memo(&self.totals, c, (), || total_name(self.model, c, self.cx))
    }

    fn flagged(&self, c: usize) -> bool {
        memo(&self.flagged, c, (), || crate::layout::flagged_column(self.model, c, self.placed))
    }

    fn own_figures(&self, c: usize) -> f32 {
        memo(&self.owns, c, (), || own_figures(self, c))
    }

    fn widest_note(&self, c: usize) -> f32 {
        memo(&self.notes, c, (), || widest_note(self.model, c, self.placed, self.cx))
    }

    fn room(&self, room: Room, measure: impl FnOnce() -> f32) -> f32 {
        memo(&self.rooms, 0, room, measure)
    }
}

type Kept = (Vec<usize>, Vec<usize>, Vec<usize>);

pub fn fit(model: &TableModel, room: (f32, f32), sorted: Option<usize>, (placed, shown): (&[usize], &[usize]), (choices, held): (&Choices, &Held), names: &mut Names, cx: &Ctx<'_>) -> Fit {
    let measures = Measures::new(model, sorted, placed, std::mem::take(names), cx);
    let fit = fitted(&measures, room, shown, (choices, held));
    *names = measures.names.into_inner();
    fit
}

fn fitted(measures: &Measures<'_, '_>, room: (f32, f32), shown: &[usize], (choices, held): (&Choices, &Held)) -> Fit {
    let (model, cx, sorted) = (measures.model, measures.cx, measures.sorted);
    let columns = kept(model, choices);
    let mut hide = Vec::new();
    let st = &cx.styles.table;
    let mut best: Option<Fit> = None;
    loop {
        let fit = fit_heads(measures, &columns, room, shown, (choices, held), &hide);
        let over = fit.content > fit.room + cx.styles.frame.fit_slack;
        let readable = !over && fit.name_cut < st.column_min_width;
        if fit.stacked_log || model.spec().narrow != NarrowMode::Hide || (readable && best.is_none()) {
            return fit;
        }
        if !over && best.as_ref().is_none_or(|held| fit.name_cut + fit.name_cut <= held.name_cut) {
            if readable {
                return fit;
            }
            best = Some(fit.clone());
        }
        let least = !over && fit.cols.len() <= st.compact_min_columns_count as usize;
        let candidates = &columns.0;
        let identity = candidates.first().copied();
        let logged = logged_name(model, candidates);
        let victim = fit
            .cols
            .iter()
            .enumerate()
            .filter(|(_, c)| !least && Some(c.column) != identity && Some(c.column) != logged && Some(c.column) != sorted && !choices.kept(model, c.column) && choices.width(&model.columns()[c.column].key).is_none())
            .filter(|(_, c)| over || (model.look(c.column).hideable && !model.look(c.column).pinned))
            .max_by(|(ia, a), (ib, b)| hides_before(model, (a.column, *ia), (b.column, *ib)))
            .map(|(_, c)| c.column);
        let next: Vec<usize> = fit.hidden.iter().copied().chain(victim).filter(|c| !hide.contains(c)).collect();
        if victim.is_none() {
            return best.unwrap_or(fit);
        }
        hide.extend(next);
    }
}

fn fit_heads(m: &Measures<'_, '_>, columns: &Kept, room: (f32, f32), rows: &[usize], chosen: (&Choices, &Held), hide: &[usize]) -> Fit {
    let mut best = fit_with(m, columns, room, rows, chosen, hide, Heads::Whole);
    for heads in [Heads::ShortUnsorted, Heads::Short] {
        if best.name_cut <= 0.0 || best.stacked_log || !best.cols.iter().any(|c| m.model.look(c.column).short.is_some()) {
            break;
        }
        let next = fit_with(m, columns, room, rows, chosen, hide, heads);
        if next.name_cut < best.name_cut && next.hidden.len() <= best.hidden.len() {
            best = next;
        }
    }
    best
}

fn happened(model: &TableModel, column: usize) -> bool {
    let look = model.look(column);
    look.kind == Kind::Status || (model.spec().log.is_some() && !look.hideable && look.kind == Kind::Text)
}

fn worded(model: &TableModel, column: usize) -> bool {
    model.look(column).kind == Kind::Status
}

fn hides_before(model: &TableModel, (a, ia): (usize, usize), (b, ib): (usize, usize)) -> std::cmp::Ordering {
    let (la, lb) = (model.look(a), model.look(b));
    (!happened(model, a)).cmp(&!happened(model, b)).then(la.visibility.optional().cmp(&lb.visibility.optional())).then((la.narrow == Narrow::Hide).cmp(&(lb.narrow == Narrow::Hide))).then(la.priority.cmp(&lb.priority)).then(ia.cmp(&ib))
}

fn logged_name(model: &TableModel, candidates: &[usize]) -> Option<usize> {
    model.spec().log.and_then(|_| candidates.iter().skip(1).copied().find(|&c| matches!(model.look(c).kind, Kind::Who | Kind::Text)))
}

fn summary_columns(model: &TableModel, candidates: &[usize], sorted: Option<usize>, choices: &Choices) -> Option<[usize; 3]> {
    model.spec().log?;
    let date = *candidates.first()?;
    let name = logged_name(model, candidates)?;
    if model.look(date).kind != Kind::Date || choices.order_changed(model) {
        return None;
    }
    let outcome = candidates.iter().copied().find(|&c| c != name && !model.look(c).hideable && (happened(model, c) || model.look(c).kind == Kind::Flags))?;
    let cols = [date, name, outcome];
    let customized = candidates.iter().any(|&c| choices.width(&model.columns()[c].key).is_some() || (!cols.contains(&c) && (!model.look(c).hideable || choices.kept(model, c) || Some(c) == sorted)));
    (!customized).then_some(cols)
}

fn fit_with(m: &Measures<'_, '_>, columns: &Kept, (width, chip): (f32, f32), rows: &[usize], (choices, held): (&Choices, &Held), hide: &[usize], heads: Heads) -> Fit {
    let (model, cx, sorted) = (m.model, m.cx, m.sorted);
    let base = fit_in(m, columns, width, rows, (choices, held), hide, heads);
    if base.hidden.is_empty() || !model.spec().head || chip <= 0.0 {
        return base;
    }
    let st = &cx.styles.table;
    let beside_head = base.cols.last().filter(|c| !model.look(c.column).kind.numeric()).map_or(0.0, |c| {
        let arrow = if sorted == Some(c.column) { st.sort_arrow_width } else { 0.0 };
        let head = cx.text.width(&model.columns()[c.column].label, &cx.ty(st.head_font)) + arrow;
        c.width - c.lead - c.trail - c.pad - head - c.pad
    });
    let free = beside_head.max(0.0) + (base.room - base.content).max(0.0);
    if base.content <= base.room + cx.styles.frame.fit_slack && free + st.row_margin_x >= chip {
        return base;
    }
    if model.spec().log.is_some() {
        return Fit { more_folded: true, ..base };
    }
    fit_in(m, columns, (width - chip).max(0.0), rows, (choices, held), hide, heads)
}

pub(crate) fn kept(model: &TableModel, choices: &Choices) -> Kept {
    let mut idle = Vec::new();
    let mut folded = Vec::new();
    let kept = choices
        .visible(model)
        .into_iter()
        .filter(|&c| {
            if c == crate::model::INFO + 1 {
                return true;
            }
            if model.constant(c).is_some() && !choices.opened {
                idle.push(c);
                return false;
            }
            if !model.look(c).hideable {
                return true;
            }
            if model.idle(c) {
                idle.push(c);
                return false;
            }
            let Some(reasons) = model.unheld(c) else { return true };
            for reason in &reasons {
                widget_core::missing::met_as(&model.columns()[c].label, reason.as_str(), None, Some(model.hour));
            }
            folded.push(c);
            false
        })
        .collect();
    (kept, idle, folded)
}

fn fit_in(m: &Measures<'_, '_>, columns: &Kept, width: f32, rows: &[usize], (choices, held): (&Choices, &Held), hide: &[usize], heads: Heads) -> Fit {
    let (model, cx, sorted, placed) = (m.model, m.cx, m.sorted, m.placed);
    let st = &cx.styles.table;
    let (ranked, markers) = rank_width(model, choices, cx);
    let rank = std::cell::Cell::new(ranked);
    let (mut candidates, idle, folded) = columns.clone();
    let hide: Vec<usize> = hide.iter().copied().filter(|c| candidates.contains(c)).collect();
    candidates.retain(|c| !hide.contains(c));
    let identity = candidates.first().copied();
    let logged = logged_name(model, &candidates);
    let tree = tree_column(model, candidates.iter().copied()).map(|at| candidates[at]);
    let lanes = if tree.is_some() { m.room(Room::Tree, || tree_lanes(model, (placed, rows), tree, cx)) } else { 0.0 };
    let acting = crate::layout::acts_in(model, candidates.iter().copied());
    let buttons_over = acting.is_some() && width < cx.styles.frame.compact_width;
    let acts = match acting {
        Some(_) if buttons_over => m.room(Room::Cues, || crate::layout::cues_room(model, placed, cx)),
        Some(_) => m.room(Room::Actions, || crate::layout::actions_room(model, placed, cx)),
        None => 0.0,
    };
    let named = |c: usize| choices.names(model, c);
    let names = |c: usize| named(c) && model.look(c).kind != Kind::Flags;
    let lane = |c: usize| (if Some(c) == tree { lanes } else { 0.0 }) + if Some(c) == acting { acts } else { 0.0 };
    let set = |c: usize| choices.width(&model.columns()[c].key).map(|w| cx.tokens.scale.px(w));
    let pad2 = st.cell_pad_x + st.cell_pad_x;
    let widths: Vec<(usize, f32)> = candidates
        .iter()
        .map(|&c| {
            let fitted = m.natural_with(c, names(c), Measure::AtRest, lane(c));
            let w = match set(c) {
                Some(w) if model.look(c).kind == Kind::Figure => w.max(fitted).max(m.widest_placed(c)),
                Some(w) if model.look(c).kind.numeric() => w.max(fitted),
                Some(w) => {
                    let art = if model.look(c).kind == Kind::Who { who_art(model, st) + pad2 + lane(c) } else { 0.0 };
                    w.max(art).max(m.least_head(c))
                }
                None => fitted,
            };
            (c, w)
        })
        .collect();
    let edges = st.row_margin_x + st.row_margin_x;
    let total = |list: &[(usize, f32)]| rank.get() + edges + list.iter().map(|(_, w)| w).sum::<f32>();
    let wish = ranked + edges + widths.iter().map(|&(c, w)| {
        let l = model.look(c);
        if l.grow && l.kind.text_like() && set(c).is_none() {
            w.max((m.desired_content(c) + pad2).ceil())
        } else if l.kind == Kind::Flags && named(c) && set(c).is_none() {
            w.max((m.flag_names_width(c, choices.opened) + pad2).ceil())
        } else if l.subject.is_some() && set(c).is_none() {
            w.max(subject_want(model, c, cx))
        } else {
            w
        }
    }).sum::<f32>();
    let mut shown = widths;
    let summary = (width < cx.styles.frame.compact_width && !choices.opened).then(|| summary_columns(model, &candidates, sorted, choices)).flatten();
    if total(&shown) > width && model.spec().looks.iter().any(|l| l.subject.is_some() && (!choices.opened || !l.bars)) {
        let (minimum, with_bars): (Vec<_>, Vec<_>) = shown.iter().map(|&(c, _)| {
            let Some(subject) = model.look(c).subject.as_ref().filter(|_| set(c).is_none()) else { return (None, None) };
            let mark = subject.mark.as_ref().map_or(0.0, |s| cx.text.width(s, &cx.ty(st.subject_mark_font)) + st.flag_gap);
            let flag = subject.flag.as_ref().map_or(0.0, |_| st.flag_w);
            let value = m.widest_placed(c);
            let least = value.max(st.subject_art_w).max((mark + flag + pad2).ceil());
            let track = if model.look(c).bars { st.track_min_width } else { 0.0 };
            let bar = value + st.bar_gap + track + m.widest_note(c);
            (Some(least), Some(least.max(bar)))
        }).unzip();
        let over = total(&shown) - width;
        give_way(&mut shown, &with_bars, over);
        let over = total(&shown) - width;
        give_way(&mut shown, &minimum, over);
        let over = total(&shown) - width;
        if over > 0.0 && let Some((c, w)) = shown.first_mut() && model.look(*c).kind.text_like() && set(*c).is_none() {
            *w = (*w - over).max(st.slim_width.max(m.least_name_width(*c)));
        }
    }
    let shrinks = |c: usize| model.look(c).kind.text_like() && set(c).is_none();
    if total(&shown) > width && model.spec().narrow == NarrowMode::Hide {
        let whole: Vec<Option<f32>> = shown.iter().map(|&(c, _)| shrinks(c).then(|| m.whole_names_width(c, names(c), lane(c)))).collect();
        let over = total(&shown) - width;
        give_way(&mut shown, &whole, over);
        for (c, w) in &mut shown {
            if model.look(*c).kind.numeric() && set(*c).is_none() {
                *w = w.min(m.natural_with(*c, names(*c), Measure::Drawn, lane(*c)));
            }
        }
    }
    let mut compacted = Vec::new();
    if total(&shown) > width && model.spec().narrow == NarrowMode::Hide {
        let mut figures: Vec<usize> = (0..shown.len()).filter(|&i| model.look(shown[i].0).kind == Kind::Figure && set(shown[i].0).is_none()).collect();
        figures.sort_by_cached_key(|&i| (Some(shown[i].0) == sorted, shortens(m, shown[i].0), std::cmp::Reverse(model.look(shown[i].0).priority), i));
        for i in figures {
            if total(&shown) <= width {
                break;
            }
            let (c, w) = &mut shown[i];
            *w = w.min(m.compact_width(*c, Measure::Drawn));
            compacted.push(*c);
        }
    }
    let mut squeezed = false;
    if model.spec().narrow == NarrowMode::Hide {
        for i in 0..shown.len() {
            let over = total(&shown) - width;
            let (c, w) = &mut shown[i];
            if over <= 0.0 {
                break;
            }
            if model.look(*c).width == Width::Cut && set(*c).is_none() {
                let cut = (*w - over).max(st.text_width.min(*w));
                squeezed |= cut < *w;
                *w = cut;
            }
        }
    }
    let mut flags_only = Vec::new();
    let mut dated = Vec::new();
    let tight = model.spec().narrow == NarrowMode::Hide && model.spec().log.is_none()
        && !choices.opened && !choices.widths_set() && shown.len() + hide.len() >= st.compact_min_columns_count as usize && total(&shown) > width
        && !shown.iter().any(|&(c, _)| model.look(c).subject.is_some());
    if tight {
        for (c, w) in &mut shown {
            let look = model.look(*c);
            if choices.column(&model.columns()[*c].key).names == Some(true) {
                continue;
            }
            let head = m.least_head(*c);
            let minimum = match look.kind {
                Kind::Who if m.flagged(*c) => {
                    flags_only.push(*c);
                    who_art(model, st).max(m.total_name(*c)) + pad2 + lane(*c)
                }
                Kind::Who => {
                    let label = if Some(*c) == identity && lanes == 0.0 { st.identity_min_width + st.flag_gap } else { st.column_min_width };
                    who_lead(model, *c, st) + label + pad2 + lane(*c)
                }
                Kind::Flags => {
                    flags_only.push(*c);
                    flags_width(model, *c, cx) + pad2 + lane(*c)
                }
                Kind::Text if Some(*c) == identity => st.identity_min_width + pad2 + lane(*c),
                Kind::Text => m.word_width(*c, false).max(st.slim_width) + lane(*c),
                Kind::Mark => {
                    let label = look.short.as_deref().unwrap_or(&model.columns()[*c].label);
                    st.mark_width.max(cx.text.width(label, &cx.ty(st.head_font)) + pad2)
                }
                Kind::OutOf => fraction_slot(m, *c) + pad2,
                Kind::TwoWay => {
                    compacted.push(*c);
                    m.compact_width(*c, Measure::Drawn)
                }
                Kind::Track => m.figure_slot(*c, &whole_form(m, *c), sorted == Some(*c)) + pad2,
                Kind::Date => {
                    dated.push(*c);
                    m.dates_width(*c, true) + pad2
                }
                _ => continue,
            };
            *w = w.min(minimum.max(head).ceil());
        }
    }
    let pad = if tight { f32::midpoint(st.cell_pad_x, 0.0) } else { st.cell_pad_x };
    let inset = st.cell_pad_x - pad;
    let capacity = |n: usize| width + n.saturating_sub(1) as f32 * (inset + inset);
    let mut folding = Vec::new();
    if model.spec().narrow == NarrowMode::Hide {
        while total(&shown) > capacity(shown.len()) {
            let victim = shown
                .iter()
                .enumerate()
                .filter(|(_, (c, _))| {
                    let l = model.look(*c);
                    l.hideable && !choices.kept(model, *c) && !l.pinned && set(*c).is_none() && Some(*c) != sorted && Some(*c) != identity && Some(*c) != logged
                })
                .max_by(|(ia, (a, _)), (ib, (b, _))| hides_before(model, (*a, *ia), (*b, *ib)))
                .map(|(i, _)| i);
            let Some(i) = victim else { break };
            folding.push(shown.remove(i));
        }
        while let Some(&(c, w)) = folding.last() {
            let spare = capacity(shown.len() + 1) - total(&shown);
            let least = match model.look(c).kind {
                Kind::Text => w.min(st.text_min_width),
                Kind::Flags => w.min((flags_width(model, c, cx) + pad2).max(m.least_head(c)) + lane(c)),
                kind if kind.numeric() => w.min(m.natural_with(c, names(c), Measure::Unitless, lane(c))),
                _ => w,
            };
            if least > spare {
                break;
            }
            folding.pop();
            let after = candidates.iter().skip_while(|&&k| k != c).skip(1).find_map(|&k| shown.iter().position(|&(at, _)| at == k));
            shown.insert(after.unwrap_or(shown.len()), (c, w.min(spare)));
        }
    }
    let mut hidden: Vec<usize> = folding.into_iter().map(|(c, _)| c).chain(hide).collect();
    if hidden.is_empty() {
        flags_only.retain(|&c| model.look(c).kind == Kind::Who);
    }
    let room = width;
    let mut width = capacity(shown.len());
    for c in compacted.clone().into_iter().rev() {
        let Some(i) = shown.iter().position(|&(k, _)| k == c) else { continue };
        let whole = if model.look(c).kind == Kind::TwoWay {
            let value = m.figure_slot(c, &whole_form(m, c), sorted == Some(c));
            (value + pad2).max(m.least_head(c))
        } else {
            m.natural_with(c, names(c), Measure::Drawn, lane(c))
        };
        if total(&shown) - shown[i].1 + whole <= width {
            shown[i].1 = whole;
            compacted.retain(|&k| k != c);
        }
    }
    let mut sized: Vec<(usize, f32)> = shown;
    if let Some([date, name, outcome]) = summary {
        hidden = candidates.iter().copied().filter(|c| ![date, name, outcome].contains(c)).collect();
        let date_w = m.least_head(date);
        let outcome_w = m.least_head(outcome) + if model.look(outcome).kind == Kind::Flags { 0.0 } else { crate::layout::more_room(model, choices, cx) };
        let name_w = (width - edges - date_w - outcome_w).max(m.least_head(name));
        sized = vec![(date, date_w), (name, name_w), (outcome, outcome_w)];
    }
    if model.spec().narrow == NarrowMode::Hide && summary.is_none() {
        let country = crate::choices::country_column(model);
        let names_least: Vec<Option<f32>> = sized
            .iter()
            .map(|&(c, _)| {
                if worded(model, c) {
                    return shrinks(c).then(|| m.whole_names_width(c, true, lane(c)));
                }
                let named = names(c) || model.look(c).kind != Kind::Who;
                let name = if named { m.least_name_width(c) + lane(c) } else { 0.0 };
                shrinks(c).then_some(st.slim_width.max(name).max(m.least_head(c)))
            })
            .collect();
        let others: Vec<Option<f32>> = sized.iter().zip(&names_least).map(|(&(c, _), least)| least.filter(|_| Some(c) != identity)).collect();
        let unitless: Vec<Option<f32>> = sized
            .iter()
            .map(|&(c, _)| (model.look(c).kind.numeric() && set(c).is_none() && !compacted.contains(&c)).then(|| m.natural_with(c, names(c), Measure::Unitless, lane(c))))
            .collect();
        let over = total(&sized) - width;
        give_way(&mut sized, &unitless, over);
        let over = total(&sized) - width;
        squeezed |= give_way(&mut sized, &others, over);
        let over = total(&sized) - width;
        squeezed |= give_way(&mut sized, &names_least, over);
        let heads_least: Vec<Option<f32>> = sized
            .iter()
            .map(|&(c, _)| {
                if shrinks(c) || set(c).is_some() || Some(c) == sorted && model.look(c).kind == Kind::Figure {
                    None
                } else if compacted.contains(&c) {
                    Some(m.compact_width(c, Measure::Least))
                } else {
                    Some(m.natural_with(c, names(c), Measure::Least, lane(c)))
                }
            })
            .collect();
        let over = total(&sized) - width;
        squeezed |= give_way(&mut sized, &heads_least, over);
        if total(&sized) > width {
            rank.set(0.0);
        }
        while total(&sized) > width {
            let Some(at) = sized.iter().position(|&(c, _)| model.look(c).kind == Kind::Icons && set(c).is_none() && Some(c) != sorted) else { break };
            hidden.push(sized.remove(at).0);
            width = capacity(sized.len());
        }
        if model.spec().log.is_some() && total(&sized) > width {
            for (c, w) in sized.iter_mut().filter(|(c, _)| model.look(*c).kind == Kind::Date && set(*c).is_none()) {
                let short = (m.dates_width(*c, true) + lane(*c) + pad2).ceil().max(m.least_head(*c));
                if short < *w {
                    *w = short;
                    dated.push(*c);
                }
            }
        }
        if total(&sized) > width {
            let over = total(&sized) - width;
            let numbered: Vec<Option<f32>> = sized.iter().map(|&(c, _)| (shrinks(c) && names(c) && Some(c) != country && !worded(model, c)).then(|| st.slim_width.max(m.word_width(c, true) + lane(c)).max(m.least_head(c)))).collect();
            squeezed |= give_way(&mut sized, &numbered, over);
        }
        if total(&sized) > width {
            for (c, w) in &mut sized {
                if Some(*c) == country && names(*c) && set(*c).is_none() {
                    let flags = w.min(m.natural_with(*c, false, Measure::Least, lane(*c)));
                    squeezed |= flags < *w;
                    *w = flags;
                    flags_only.push(*c);
                }
            }
        }
        if !tight && total(&sized) > width {
            for (c, w) in sized.iter_mut().filter(|(c, _)| flags_only.contains(c)) {
                let art = (who_art(model, st) + st.cell_pad_x + st.cell_pad_x + lane(*c)).ceil();
                *w = w.min(art);
            }
        }
        if let Some(i) = logged.and_then(|l| sized.iter().position(|&(c, _)| c == l)).filter(|&i| total(&sized) > width && set(sized[i].0).is_none() && pictured(model, sized[i].0, placed)) {
            let c = sized[i].0;
            let floor = (who_art(model, st) + lane(c) + pad2).max(st.slim_width).max(m.least_head(c)).ceil();
            let cut = (sized[i].1 - floor).max(0.0).min(total(&sized) - width);
            sized[i].1 -= cut;
            squeezed |= cut > 0.0;
        }
        if model.spec().log.is_some() && total(&sized) > width {
            let words: Vec<Option<f32>> = sized.iter().map(|&(c, _)| worded(model, c).then(|| st.slim_width.max(m.least_name_width(c)).max(m.least_head(c)))).collect();
            let over = total(&sized) - width;
            squeezed |= give_way(&mut sized, &words, over);
        }
        for c in flags_only.clone().into_iter().filter(|&c| cx.names && names(c)) {
            let Some(i) = sized.iter().position(|&(k, _)| k == c) else { continue };
            let named = if hidden.is_empty() { shortest_named_width(model, c, placed, cx) + lane(c) } else { m.whole_names_width(c, true, lane(c)) };
            if total(&sized) - sized[i].1 + named <= width {
                sized[i].1 = sized[i].1.max(named);
                flags_only.retain(|&k| k != c);
            }
        }
    }
    if let [(name, _), (number, _)] = sized.as_slice()
        && matches!(model.look(*name).kind, Kind::Who | Kind::Text)
        && model.look(*number).subject.is_none()
        && (model.look(*number).kind == Kind::TwoWay || (model.look(*number).kind == Kind::Figure && (!model.look(*number).bars || total(&sized) > width || treed(model, placed))))
        && !flags_only.contains(name) && set(*name).is_none() && set(*number).is_none()
    {
        let value = m.figure_slot(*number, &whole_form(m, *number), sorted == Some(*number));
        let head = if tight { m.least_head(*number) } else { icon_head(model, *number, cx) };
        let number_w = (value + pad2).max(head).ceil();
        let name_w = (width - edges - rank.get() - number_w).max(st.slim_width + lane(*name));
        sized[0].1 = name_w;
        sized[1].1 = number_w;
    }
    let automatic = sized.iter().all(|&(c, _)| set(c).is_none());
    if let [(name, name_width), (owner, owner_width), (value, value_width)] = sized.as_mut_slice()
        && automatic
        && !flags_only.contains(owner) && model.look(*name).kind.text_like() && model.look(*owner).kind == Kind::Who && !model.look(*owner).hideable
        && model.look(*value).kind == Kind::Figure
        && placed.iter().any(|&row| matches!(model.rows.cell(row, *owner), TableCell::Who(w) if w.art.as_ref().is_some_and(|a| a.is_flag())))
    {
        let minimum = m.least_head(*owner).max(st.flag_w + pad2);
        let reading = m.widest_placed(*value).max(m.least_head(*value));
        let labels = width - rank.get() - edges - reading;
        let named_w = m.whole_names_width(*owner, true, lane(*owner));
        let balanced = f32::midpoint(labels, st.flag_w + st.flag_gap);
        let owner_w = if balanced >= minimum + st.slim_width { named_w.min(balanced).max(minimum) } else { minimum };
        let left = labels - owner_w;
        if left >= m.least_head(*name) {
            *name_width = left;
            *owner_width = owner_w;
            *value_width = reading;
        }
    }
    if let [(country, country_width), (amount, amount_width), (date, date_width)] = sized.as_mut_slice()
        && automatic
        && !flags_only.contains(country) && model.look(*country).kind == Kind::Who && model.look(*amount).kind == Kind::Figure
        && model.look(*date).kind == Kind::Date
    {
        let reading = m.widest_placed(*amount).max(m.least_head(*amount));
        let date_w = (m.dates_width(*date, true) + pad2).ceil().max(m.least_head(*date));
        let left = width - rank.get() - edges - reading - date_w;
        if left > *country_width {
            dated.push(*date);
            *country_width = left;
            *amount_width = reading;
            *date_width = date_w;
        }
    }
    if let [(label, _)] = sized.as_slice()
        && shrinks(*label) && matches!(model.look(*label).kind, Kind::Who | Kind::Text)
    {
        sized[0].1 = (width - edges - rank.get()).max(st.slim_width);
    }
    let grows = |c: usize| model.look(c).grow && set(c).is_none() && !flags_only.contains(&c);
    let wants_name = |c: usize| set(c).is_none() && !flags_only.contains(&c) && ((grows(c) && model.look(c).kind.text_like()) || (model.look(c).kind == Kind::Who && names(c)));
    if model.spec().narrow == NarrowMode::Hide && summary.is_none() {
        let wanted: f32 = sized.iter().filter(|&&(c, _)| wants_name(c)).map(|&(c, w)| (m.whole_names_width(c, true, lane(c)) - w).max(0.0)).sum();
        let over = wanted - (width - total(&sized)).max(0.0);
        let unitless: Vec<Option<f32>> = sized.iter().map(|&(c, _)| (model.look(c).kind.numeric() && set(c).is_none() && !compacted.contains(&c)).then(|| m.natural_with(c, names(c), Measure::Unitless, lane(c)))).collect();
        give_way(&mut sized, &unitless, over);
        if heads != Heads::Whole {
            let over = wanted - (width - total(&sized)).max(0.0);
            let short: Vec<Option<f32>> = sized
                .iter()
                .map(|&(c, _)| {
                    let gives = model.look(c).short.is_some() && model.look(c).kind.numeric() && set(c).is_none() && !compacted.contains(&c) && (sorted != Some(c) || heads == Heads::Short);
                    gives.then(|| m.natural_with(c, names(c), Measure::Least, lane(c)))
                })
                .collect();
            give_way(&mut sized, &short, over);
        }
    }
    let raw = total(&sized);
    let mut spare = (width - raw).max(0.0);
    let wide = widget_core::natural::wide(&cx.styles.frame, width);
    if spare > 0.0 && !sized.is_empty() {
        let pad2 = st.cell_pad_x + st.cell_pad_x;
        for (c, w) in &mut sized {
            if model.look(*c).kind == Kind::Flags && named(*c) && !flags_only.contains(c) && set(*c).is_none() {
                let one = m.flag_names_width(*c, false);
                let add = if one > 0.0 { ((one + pad2).ceil() - *w).clamp(0.0, spare) } else { 0.0 };
                *w += add;
                spare -= add;
            }
        }
        let unmet: Vec<f32> = sized
            .iter()
            .map(|&(c, w)| {
                let l = model.look(c);
                if grows(c) && l.kind.text_like() {
                    let want = m.desired_content(c);
                    if want > 0.0 { ((want + pad2).ceil() - w).max(0.0) } else { 0.0 }
                } else if l.kind == Kind::Flags && named(c) && !flags_only.contains(&c) && set(c).is_none() {
                    let want = m.flag_names_width(c, choices.opened);
                    if want > 0.0 { ((want + pad2).ceil() - w).max(0.0) } else { 0.0 }
                } else if l.kind == Kind::Who && names(c) && set(c).is_none() && !flags_only.contains(&c) {
                    (m.whole_names_width(c, true, lane(c)).ceil() - w).max(0.0)
                } else if wide && l.subject.is_some() && set(c).is_none() {
                    (subject_want(model, c, cx) - w).max(0.0)
                } else {
                    0.0
                }
            })
            .collect();
        let need_sum: f32 = unmet.iter().sum();
        if need_sum > 0.0 {
            let give = spare.min(need_sum);
            let mut given = 0.0;
            let mut last = None;
            for (i, (_, w)) in sized.iter_mut().enumerate() {
                if unmet[i] > 0.0 {
                    let add = (give * unmet[i] / need_sum).floor();
                    *w += add;
                    given += add;
                    last = Some(i);
                }
            }
            if let Some(i) = last {
                sized[i].1 += give - given;
            }
            spare -= give;
        }
    }
    let fills = |c: usize| {
        let split = model.spec().summary.is_some() && grows(c);
        let expanded = choices.opened && (model.look(c).subject.is_some() || draws_bar(model, choices, c, sorted) || progress(model, c));
        (split || expanded) && model.look(c).kind == Kind::Figure && set(c).is_none()
    };
    if spare > 0.0 && sized.iter().any(|&(c, _)| fills(c)) {
        let flexible: Vec<usize> = (0..sized.len()).filter(|&i| fills(sized[i].0)).collect();
        let even = ((flexible.iter().map(|&i| sized[i].1).sum::<f32>() + spare) / flexible.len() as f32).floor();
        for &i in &flexible {
            let add = (even - sized[i].1).clamp(0.0, spare);
            sized[i].1 += add;
            spare -= add;
        }
        if let Some(&i) = flexible.last() {
            sized[i].1 += spare;
        }
        spare = 0.0;
    }
    if spare > 0.0 && !sized.is_empty() && !wide {
        let weight = |c: usize, w: f32| if grows(c) && !model.look(c).kind.text_like() { w } else { 0.0 };
        let sum: f32 = sized.iter().map(|&(c, w)| weight(c, w)).sum();
        if sum > 0.0 {
            let mut given = 0.0;
            let mut last = None;
            let mut capped = false;
            for (i, (c, w)) in sized.iter_mut().enumerate() {
                let wt = weight(*c, *w);
                if wt > 0.0 {
                    let share = (spare * wt / sum).floor();
                    let add = share.min(st.grow_max_width);
                    capped |= add < share;
                    *w += add;
                    given += add;
                    last = Some(i);
                }
            }
            if let (Some(i), false) = (last, capped) {
                sized[i].1 += spare - given;
            }
        }
    }
    let name_cut = if model.spec().log.is_some() || choices.opened {
        0.0
    } else {
        let written = |c: usize| shrinks(c) && !flags_only.contains(&c) && match model.look(c).kind {
            Kind::Who => names(c),
            Kind::Text => true,
            _ => Some(c) == identity,
        };
        sized.iter().filter(|&&(c, _)| written(c)).map(|&(c, w)| if Some(c) == identity { ((m.name_width(c) + lane(c)).min(st.wide_width) - w).max(0.0) } else { m.starved(c, w - lane(c)) }).fold(0.0, f32::max)
    };
    let n = sized.len();
    let scrolls = total(&sized) > width;
    let rank_w = rank.get();
    let markers = markers && rank_w > 0.0;
    let mut x = rank_w;
    let mut pinned_w = rank_w;
    let mut pinning = true;
    let shown_who = sized.iter().filter(|&&(c, _)| model.look(c).kind == Kind::Who).map(|&(c, _)| c).min();
    let mut cols = Vec::with_capacity(n);
    for (i, (c, w)) in sized.into_iter().enumerate() {
        let lead = if i == 0 { st.row_margin_x + inset } else { 0.0 };
        let trail = if i + 1 == n { st.row_margin_x + inset } else { 0.0 };
        let look = model.look(c);
        let width = w - inset - inset + lead + trail;
        let reach = !scrolls || x + width + st.slim_width <= room;
        let pinned = summary.is_none() && pinning && (look.pinned || i == 0) && reach;
        if (!look.pinned && i > 0) || !reach {
            pinning = false;
        }
        if pinned {
            pinned_w = x + width;
        }
        let country_who = shown_who == Some(c);
        let was = held.get(&model.columns()[c].key).copied();
        let form = match look.kind {
            Kind::Figure | Kind::TwoWay => {
                let room = (width - lead - trail - pad - pad).max(0.0);
                fitted_form(m, c, (room, compacted.contains(&c)), was)
            }
            kind if kind.numeric() => set_form(m, c, compacted.contains(&c)),
            _ => column_form(model, c, compacted.contains(&c)),
        };
        let bars = draws_bar(model, choices, c, sorted) && look.kind == Kind::Figure;
        let slot = if look.kind == Kind::Share {
            st.share_figure_slot
        } else if model.spec().summary.is_some() && look.kind == Kind::Figure {
            m.figure_slot(c, &form, true)
        } else if bars || look.subject.is_some() || matches!(look.kind, Kind::TwoWay | Kind::Track | Kind::Skill) || progress(model, c) {
            m.figure_slot(c, &form, sorted == Some(c))
        } else {
            0.0
        };
        let reach = if choices.opened { f32::INFINITY } else { st.behind_bar_max_width };
        let notes = if bars && choices.opened { m.widest_note(c) } else { 0.0 };
        cols.push(Col { column: c, x, width, lead, trail, bars, pinned, country_who, names: named(c) && !flags_only.contains(&c), pad, set: set(c).is_some(), compact: compacted.contains(&c) || dated.contains(&c) || form.compacted(), form, slot, reach, notes, span: f32::INFINITY, least: Default::default() });
        x += width;
    }
    one_form_per_comparison(m, &mut cols);
    let usable = |c: &Col| {
        let (x0, x1) = c.inner();
        x1 - x0 - c.slot - c.notes - st.bar_gap
    };
    let common = cols.iter().filter(|c| c.bars && c.reach.is_infinite()).map(usable).fold(f32::INFINITY, f32::min).floor();
    for col in cols.iter_mut().filter(|c| c.bars && c.reach.is_infinite()) {
        col.span = common;
    }
    let resting: Vec<(usize, f32)> = cols.iter().filter(|c| c.bars && c.reach.is_finite()).map(|c| (c.column, usable(c) - m.widest_note(c.column))).filter(|&(c, room)| room >= st.track_min_width || model.look(c).subject.is_some()).collect();
    let common = resting.iter().map(|&(_, room)| room).fold(f32::INFINITY, f32::min).min(st.behind_bar_max_width).floor();
    for col in cols.iter_mut().filter(|c| resting.iter().any(|&(at, _)| at == c.column)) {
        col.span = common;
    }
    Fit { cols, stacked_log: summary.is_some(), rank_w, rank_folded: ranked > 0.0 && rank_w == 0.0, markers, content: x, pinned_w, hidden, idle, folded, squeezed, name_cut, more_folded: false, buttons_over, natural: wish, room }
}
