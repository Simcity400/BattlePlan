use scene_style::{ColourRole, Density};
use std::sync::Arc;
use widget_core::drill::{Into as Way, Sibling};
use widget_core::frame::Total;
use widget_core::model::{Darkness, Paint, RowKey};
use widget_core::tooltip::Tone as TipTone;
use widget_core::value::{Bound, Direction, Reason};
use widget_core::{Art, Drillable, Fixed, Format, Text, TextValue, Value};
use widget_models::table::build::{ColumnMut, TableBuilder};
use widget_models::table::model::{Extras, LogLook, Media, Restates, Visibility, WinRate};
use widget_models::table::{
    BarsMode, Choices, Col, Detail, Feed, Figure, FigureCell, FlagList, Fold, HeadGroup, Icon, Icons, Kind, Look, MarkCell, Narrow, NarrowMode, Order, Ranks, RowInfo, Segment, Status, StatusMark, Store, Subject, TableCell, TableModel, TableSpec, TipFigure,
    TipLine, Tone, Who, Width, kind,
};

#[derive(Default)]
pub struct Given(pub Vec<u64>);
impl Given {
    pub fn n(&mut self, x: u64) {
        self.0.push(x);
    }
    pub fn int(&mut self, x: i32) {
        self.0.push(i64::from(x) as u64);
    }
    pub fn yes(&mut self, x: bool) {
        self.0.push(u64::from(x));
    }
    pub fn real(&mut self, x: f32) {
        self.0.push(u64::from(x.to_bits()));
    }
    pub fn text(&mut self, x: &str) {
        self.n(x.len() as u64);
        for part in x.as_bytes().chunks(8) {
            let mut word = [0; 8];
            word[..part.len()].copy_from_slice(part);
            self.n(u64::from_le_bytes(word));
        }
    }
    pub fn maybe<T>(&mut self, x: Option<&T>, put: impl FnOnce(&mut Self, &T)) {
        self.yes(x.is_some());
        if let Some(own) = x {
            put(self, own);
        }
    }
    pub fn maybe_text(&mut self, x: Option<&str>) {
        self.yes(x.is_some());
        if let Some(own) = x {
            self.text(own);
        }
    }
    pub fn many<T>(&mut self, all: &[T], mut put: impl FnMut(&mut Self, &T)) {
        self.n(all.len() as u64);
        for own in all {
            put(self, own);
        }
    }
    fn reason(&mut self, x: &Reason) {
        self.text(x.as_str());
    }
    pub fn value(&mut self, x: &Value) {
        let (kind, figure, reason) = match x {
            Value::Known(_) | Value::Zero => (0, x.measured(), None),
            Value::Partial { value, reason, bound } => (if *bound == Bound::Partial { 1 } else { 2 }, Some(*value), Some(reason)),
            Value::NotRecorded(reason) => (3, None, Some(reason)),
            Value::NotApplicable(reason) => (4, None, Some(reason)),
            Value::Pending(reason) => (5, None, Some(reason)),
        };
        self.n(kind);
        if let Some(own) = figure {
            self.text(&own.to_string());
        }
        if let Some(own) = reason {
            self.reason(own);
        }
    }
    pub fn words(&mut self, x: &TextValue) {
        let (kind, text, reason) = match x {
            TextValue::Known(text) => (0, Some(text), None),
            TextValue::Partial { text, reason, bound } => (if *bound == Bound::Partial { 1 } else { 2 }, Some(text), Some(reason)),
            TextValue::NotRecorded(reason) => (3, None, Some(reason)),
            TextValue::NotApplicable(reason) => (4, None, Some(reason)),
            TextValue::Pending(reason) => (5, None, Some(reason)),
        };
        self.n(kind);
        if let Some(own) = text {
            self.text(own.as_str());
        }
        if let Some(own) = reason {
            self.reason(own);
        }
    }
    fn said(&mut self, x: Option<&Text>) {
        self.maybe_text(x.map(Text::as_str));
    }
    fn format(&mut self, x: &Format) {
        match x {
            Format::Integer => self.n(0),
            Format::Decimal1 => self.n(1),
            Format::Percent2 => self.n(2),
            Format::Progress => self.n(3),
            Format::RecordedPercent(places) => {
                self.n(4);
                self.n(u64::from(*places));
            }
            Format::Share => self.n(5),
            Format::WholePercent => self.n(6),
            Format::Amount => self.n(7),
            Format::Width => self.n(8),
            Format::ClockSeconds => self.n(9),
            Format::Date => self.n(10),
            Format::Number(own) => {
                self.n(11);
                self.n(u64::from(own.decimals));
                self.yes(own.fixed);
                self.yes(own.signed);
                self.n(own.percent as u64);
                self.maybe_text(own.unit.as_deref());
            }
        }
    }
    fn art(&mut self, x: &Art) {
        self.text(&x.handle);
        self.text(&x.short);
    }
    fn paint(&mut self, x: &Paint) {
        match x {
            Paint::Recorded(colour) => {
                self.n(0);
                self.n(u64::from(colour.0));
            }
            Paint::Series(slot) => {
                self.n(1);
                self.n(u64::from(*slot));
            }
            Paint::Role(role) => {
                self.n(2);
                self.n(ColourRole::ALL.iter().position(|own| own == role).unwrap() as u64);
            }
            _ => panic!("a paint without a role"),
        }
    }
    fn who(&mut self, x: &Who) {
        self.words(&x.name);
        self.maybe(x.paint.as_ref(), Self::paint);
        self.maybe(x.art.as_ref(), Self::art);
        self.said(x.note.as_ref());
        self.maybe(x.sub.as_ref(), Self::words);
    }
    fn tone(&mut self, x: Tone) {
        self.n([Tone::Plain, Tone::Secondary, Tone::Muted, Tone::Accent, Tone::Positive, Tone::Negative, Tone::Warning, Tone::Grey].iter().position(|own| *own == x).unwrap() as u64);
    }
    fn tip(&mut self, x: &TipLine) {
        self.text(&x.label);
        self.maybe(x.art.as_ref(), Self::art);
        match &x.figure {
            _ if is_table_hour(x) => self.n(2),
            TipFigure::Value(value, format) => {
                self.n(0);
                self.value(value);
                self.format(format);
            }
            TipFigure::Text(text) => {
                self.n(1);
                self.words(text);
            }
        }
        self.n([TipTone::Default, TipTone::Accent, TipTone::Warning, TipTone::Positive, TipTone::Negative, TipTone::Muted].iter().position(|own| *own == x.tone).unwrap() as u64);
        self.yes(x.indent);
        self.yes(x.divider);
        self.yes(x.strong);
        match &x.restates {
            None => self.n(0),
            Some(Restates::Column(key)) => {
                self.n(1);
                self.text(key);
            }
            Some(Restates::Note(key)) => {
                self.n(2);
                self.text(key);
            }
            Some(Restates::Sub) => self.n(3),
        }
    }
    fn segment(&mut self, x: &Segment) {
        self.text(&x.share.to_string());
        self.paint(&x.paint);
        self.yes(x.hatched);
    }
    fn detail(&mut self, x: &Detail) {
        self.text(&x.detail);
        self.text(&x.name);
        self.text(&x.subject);
    }
    fn extras(&mut self, x: &Extras) {
        self.maybe(x.of.as_ref(), Self::value);
        self.maybe(x.bar.as_ref(), Self::value);
        self.maybe(x.sort.as_ref(), Self::value);
        self.maybe(x.paint.as_ref(), Self::paint);
        self.said(x.note.as_ref());
        self.said(x.prefix.as_ref());
        self.maybe(x.art.as_ref(), Self::art);
        self.many(&x.split, Self::segment);
        self.many(&x.tips, Self::tip);
        self.maybe_text(x.tip_label.as_deref());
        self.yes(x.alert);
        self.yes(x.strong);
        self.tone(x.note_tone);
        self.maybe(x.mark.as_ref(), |to, tone| to.tone(*tone));
        self.maybe(x.band.as_ref(), |to, band| {
            to.n(band.part as u64);
            to.yes(band.label);
        });
        self.maybe(x.format.as_ref(), Self::format);
    }
    fn cell(&mut self, x: &TableCell) {
        match x {
            TableCell::Info(_) => panic!("the info of a row is no cell"),
            TableCell::Blank => self.n(0),
            TableCell::Figure(own) => {
                self.n(1);
                self.value(&own.value);
                self.extras(own);
            }
            TableCell::Text(text, note) => {
                self.n(2);
                self.words(text);
                self.said(note.as_ref());
            }
            TableCell::Who(who) => {
                self.n(3);
                self.who(who);
            }
            TableCell::Flags(FlagList::Listed(all, partial)) => {
                self.n(4);
                self.many(all, Self::who);
                self.maybe(partial.as_ref(), Self::reason);
            }
            TableCell::Icons(Icons::Listed(all, partial)) => {
                self.n(5);
                self.many(all, |to, icon| {
                    to.art(&icon.art);
                    to.text(icon.name.as_str());
                    to.maybe(icon.count.as_ref(), |to, count| to.n(u64::from(*count)));
                    to.maybe(icon.detail.as_ref(), Self::words);
                });
                self.maybe(partial.as_ref(), Self::reason);
            }
            TableCell::Flags(FlagList::Absent(why)) | TableCell::Icons(Icons::Absent(why)) => {
                self.n(6);
                self.value(why);
            }
            TableCell::Hour(hour) => {
                self.n(7);
                self.value(hour);
            }
            TableCell::WinRate(rate) => {
                self.n(8);
                self.value(&rate.won);
                self.value(&rate.lost);
            }
            TableCell::Status(status) => {
                self.n(9);
                self.words(&status.word);
                self.n([StatusMark::Dot, StatusMark::Outline, StatusMark::Fill, StatusMark::Half, StatusMark::Cross, StatusMark::Dash, StatusMark::Won, StatusMark::Lost].iter().position(|own| *own == status.mark).unwrap() as u64);
                self.tone(status.tone);
            }
            TableCell::Action(words) => {
                self.n(10);
                self.text(words.as_str());
            }
            TableCell::Pair(pair) => {
                self.n(11);
                self.value(&pair.a);
                self.value(&pair.b);
                self.many(&pair.split, Self::segment);
            }
            TableCell::Mark(mark) => {
                self.n(12);
                match mark {
                    MarkCell::Art(art) => {
                        self.n(0);
                        self.art(art);
                    }
                    MarkCell::Tile(art) => {
                        self.n(1);
                        self.art(art);
                    }
                    MarkCell::Glyph(glyph) => {
                        self.n(2);
                        self.n(*glyph as u64);
                    }
                }
            }
        }
    }
    fn info(&mut self, x: &RowInfo) {
        self.words(&x.name);
        self.maybe_text(x.parent.as_ref().map(RowKey::as_str));
        for on in [x.branch, x.open, x.total, x.muted, x.live] {
            self.yes(on);
        }
        self.maybe(x.group.as_ref(), |to, at| to.n(u64::from(*at)));
        self.maybe(x.pane.as_ref(), |to, at| to.n(u64::from(*at)));
        self.maybe(x.hour.as_ref(), |to, hour| to.int(*hour));
        self.maybe(x.reveal.as_ref(), |to, hour| to.int(*hour));
        self.maybe(x.detail.as_ref(), Self::detail);
        self.maybe_text(x.country.as_deref());
        self.maybe_text(x.tip_title.as_deref());
        self.maybe_text(x.tip_note.as_deref());
        self.many(&x.tips, Self::tip);
        self.yes(x.band.is_some());
        if let Some(names) = &x.band {
            self.many(names, |to, name| to.text(name));
        }
        self.maybe(x.collect.as_ref(), |to, own| {
            to.text(&own.into);
            to.text(&own.option);
        });
        match x.fold {
            None => self.n(0),
            Some(Fold::More(shown)) => {
                self.n(1);
                self.n(u64::from(shown));
            }
            Some(Fold::Fewer) => self.n(2),
        }
    }
    fn subject(&mut self, x: &Subject) {
        self.maybe(x.art.as_ref(), Self::art);
        self.maybe(x.flag.as_ref(), Self::art);
        self.maybe_text(x.sub.as_deref());
        self.maybe_text(x.short.as_deref());
        self.maybe_text(x.mark.as_deref());
        self.maybe(x.detail.as_ref(), Self::detail);
    }
    fn column(&mut self, x: &RawColumn) {
        self.text(&x.key);
        self.text(&x.label);
        self.format(&x.format);
        let look = &x.look;
        self.n(KINDS.iter().position(|own| *own == look.kind).unwrap() as u64);
        self.n(u64::from(look.priority));
        for on in [look.pinned, look.hideable, look.sortable, look.bars, look.led, look.balance, look.grow, look.names, look.trim_art] {
            self.yes(on);
        }
        self.n([Visibility::Default, Visibility::Expanded, Visibility::Manual, Visibility::Hidden].iter().position(|own| *own == look.visibility).unwrap() as u64);
        self.maybe_text(look.short.as_deref());
        self.many(&look.widest, |to, text| to.text(text));
        self.maybe_text(look.unit.as_deref());
        self.tone(look.tone);
        match &look.head {
            None => self.n(0),
            Some(HeadGroup::ShortOver) => self.n(1),
            Some(HeadGroup::Pair(a, b)) => {
                self.n(2);
                self.text(a);
                self.text(b);
            }
            Some(HeadGroup::Parts(parts)) => {
                self.n(3);
                self.many(parts, |to, part| {
                    to.text(&part.label);
                    to.maybe_text(part.operator.as_deref());
                    to.maybe(part.missing.as_ref(), Self::reason);
                });
            }
        }
        self.n([Narrow::Keep, Narrow::Hide, Narrow::Primary, Narrow::Total].iter().position(|own| *own == look.narrow).unwrap() as u64);
        self.n([Width::Auto, Width::Slim, Width::Text, Width::Wide, Width::Cut].iter().position(|own| *own == look.width).unwrap() as u64);
        self.maybe(look.icon.as_ref(), Self::art);
        self.maybe(look.missing.as_ref(), Self::reason);
        self.maybe(look.partial.as_ref(), Self::reason);
        self.maybe(look.sort_by.as_ref(), |to, at| to.n(u64::from(*at) - 1));
        self.maybe(look.subject.as_ref(), Self::subject);
        self.maybe_text(look.inapplicable.as_deref());
        self.maybe(x.absent.as_ref(), Self::value);
    }
    fn way(&mut self, x: &Way) {
        self.many(&x.ids, |to, id| to.text(id));
        self.text(&x.name);
        self.text(&x.title);
        self.maybe(x.view.as_ref(), |to, own: &Sibling| {
            to.text(&own.view);
            to.maybe(own.hour.as_ref(), |to, hour| to.int(*hour));
        });
    }
    fn direction(&mut self, x: Direction) {
        self.yes(x == Direction::Descending);
    }
    fn spec(&mut self, x: &TableSpec) {
        self.maybe(x.sort.as_ref(), |to, (at, direction)| {
            to.n(u64::from(*at) - 1);
            to.direction(*direction);
        });
        self.n([Order::Sorted, Order::Product, Order::ProductTies, Order::Stored].iter().position(|own| *own == x.order).unwrap() as u64);
        self.n([Ranks::Off, Ranks::On, Ranks::Markers].iter().position(|own| *own == x.ranks).unwrap() as u64);
        self.density(x.density);
        self.bars(x.bars);
        self.yes(x.narrow == NarrowMode::Scroll);
        match x.media {
            None => self.n(0),
            Some(Media::Standard) => self.n(1),
            Some(Media::Landscape { column }) => {
                self.n(2);
                self.n(column as u64 - 1);
            }
        }
        self.yes(x.head);
        self.maybe(x.top.as_ref(), |to, top| to.n(u64::from(*top)));
        self.many(&x.groups, |to, own| {
            to.text(&own.key);
            to.words(&own.label);
            to.n(own.order as u64);
            to.maybe(own.art.as_ref(), Self::art);
        });
        self.many(&x.panes, |to, own| {
            to.text(&own.key);
            to.words(&own.title);
            to.maybe(own.art.as_ref(), Self::art);
        });
        self.maybe(x.log.as_ref(), |to, log: &LogLook| {
            to.yes(log.by_date);
            to.n(match log.feed {
                None => 0,
                Some(Feed::Day) => 1,
                Some(Feed::Cards) => 2,
            });
        });
        self.many(&x.gaps, |to, own| {
            to.int(own.first);
            to.int(own.last);
            to.n([Darkness::Gap, Darkness::Blind, Darkness::Varies, Darkness::Load].iter().position(|kind| *kind == own.kind).unwrap() as u64);
            to.reason(&own.reason);
        });
        self.maybe_text(x.followed.as_ref().map(RowKey::as_str));
        self.yes(x.emphasis);
        self.many(&x.warnings, |to, own| to.text(own));
        self.maybe(x.empty.as_ref(), |to, own| {
            to.text(&own.message);
            to.yes(own.unavailable);
            to.maybe_text(own.unfiltered.as_deref());
        });
        self.maybe(x.refused.as_ref(), |to, own| to.text(own));
        for own in [&x.end_note, &x.title, &x.foot_unit, &x.picks] {
            self.maybe_text(own.as_deref());
        }
        self.maybe(x.summary.as_ref(), |to, own| {
            to.int(own.first);
            to.int(own.last);
            to.text(&own.unit);
            to.value(&own.total);
            to.many(&own.parts, |to, part| {
                to.text(&part.label);
                to.paint(&part.paint);
                to.value(&part.value);
            });
        });
        self.maybe(x.paged.as_ref(), |to, own| {
            to.n(own.newer);
            to.n(own.older);
        });
        self.maybe(x.noun.as_ref(), |to, (one, many)| {
            to.text(one);
            to.text(many);
        });
        self.maybe(x.drill.as_ref(), |to, own: &Drillable| {
            to.many(&own.parts, |to, (key, way)| {
                to.text(key);
                to.way(way);
            });
            to.maybe_text(own.share.as_deref());
        });
        self.maybe(x.total.as_ref(), |to, own: &Total| {
            to.value(&own.value);
            to.format(&own.format);
            to.maybe_text(own.unit.as_deref());
            to.maybe(own.out.as_ref(), Self::value);
        });
        self.maybe(x.stored.as_ref(), |to, own| {
            to.text(&own.option);
            to.text(&own.reverse);
            to.yes(own.reversed);
            to.many(&own.columns, |to, (key, choice)| {
                to.text(key);
                to.text(choice);
            });
        });
    }
    pub fn density(&mut self, x: Density) {
        self.n([Density::Compact, Density::Normal, Density::Comfortable].iter().position(|own| *own == x).unwrap() as u64);
    }
    pub fn bars(&mut self, x: BarsMode) {
        self.n([BarsMode::Off, BarsMode::Sorted, BarsMode::All].iter().position(|own| *own == x).unwrap() as u64);
    }
    pub fn table(&mut self, x: &RawTable) {
        self.int(x.hour);
        match x.log {
            None => self.n(0),
            Some(None) => self.n(1),
            Some(Some(tail)) => {
                self.n(2);
                self.n(u64::from(tail));
            }
        }
        self.spec(&x.spec);
        self.many(&x.columns, Self::column);
        self.many(&x.rows, |to, row| {
            to.text(&row.key);
            to.yes(row.named);
            to.info(&row.info);
            to.many(&row.cells, |to, cell| to.maybe(cell.as_ref(), Self::cell));
        });
    }
    pub fn choices(&mut self, x: &Choices) {
        self.maybe(x.density.as_ref(), |to, own| to.density(*own));
        self.maybe(x.bars.as_ref(), |to, own| to.bars(*own));
        self.maybe(x.rank.as_ref(), |to, own| to.yes(*own));
        self.many(&x.order, |to, key| to.text(key));
        let columns: Vec<_> = x.columns.iter().collect();
        self.many(&columns, |to, (key, own)| {
            to.text(key);
            to.maybe(own.shown.as_ref(), |to, on| to.yes(*on));
            to.maybe(own.names.as_ref(), |to, on| to.yes(*on));
            to.maybe(own.width.as_ref(), |to, width| to.n(u64::from(*width)));
        });
        self.maybe(x.inherited.density.as_ref(), |to, own| to.density(*own));
        self.maybe(x.inherited.bars.as_ref(), |to, own| to.bars(*own));
        self.maybe(x.inherited.rank.as_ref(), |to, own| to.yes(*own));
    }
}

pub const KINDS: [Kind; 17] = [
    Kind::Figure, Kind::OutOf, Kind::Track, Kind::Share, Kind::TwoWay, Kind::Shaded, Kind::Skill, Kind::Text, Kind::Who, Kind::Flags, Kind::Icons, Kind::Date, Kind::WinRate, Kind::Status, Kind::Action, Kind::Pair, Kind::Mark,
];

#[derive(Clone, Debug)]
pub struct RawColumn {
    pub key: Arc<str>,
    pub label: Arc<str>,
    pub format: Format,
    pub look: Look,
    pub absent: Option<Value>,
}
#[derive(Clone, Debug)]
pub struct RawRow {
    pub key: String,
    pub named: bool,
    pub info: RowInfo,
    pub cells: Vec<Option<TableCell>>,
}
#[derive(Clone, Debug)]
pub struct RawTable {
    pub hour: i32,
    pub log: Option<Option<u32>>,
    pub spec: TableSpec,
    pub columns: Vec<RawColumn>,
    pub rows: Vec<RawRow>,
}

/// In the hover cards of made-up tables these words stand for the hour of the table itself. A view of the Rust app writes that hour into the line whenever it
/// makes the table (native-economy, "Totals At"); in Blood the line says only that it is the table's hour.
pub const TABLE_HOUR: &str = "Kriegsmarine High Seas Fleet";
fn is_table_hour(line: &TipLine) -> bool {
    matches!(&line.figure, TipFigure::Text(TextValue::Known(words)) if words.as_str() == TABLE_HOUR)
}
/// The lines with the hour written out, if one of them says it.
fn with_hour(lines: &[TipLine], hour: i32) -> Option<Arc<[TipLine]>> {
    lines.iter().any(is_table_hour).then(|| {
        let words = known(&widget_data::date::format_date_time(hour));
        lines.iter().map(|line| if is_table_hour(line) { TipLine { figure: TipFigure::Text(words.clone()), ..line.clone() } } else { line.clone() }).collect()
    })
}

#[derive(Clone, Copy)]
enum AnyCol {
    Figure(Col<kind::Figure>),
    Text(Col<kind::Text>),
    Who(Col<kind::Who>),
    Flags(Col<kind::Flags>),
    Icons(Col<kind::Icons>),
    Date(Col<kind::Date>),
    WinRate(Col<kind::WinRate>),
    Status(Col<kind::Status>),
    Action(Col<kind::Action>),
    Pair(Col<kind::Pair>),
    Mark(Col<kind::Mark>),
}
fn declared<K>(own: ColumnMut<'_, K>, column: &RawColumn) -> Col<K> {
    let own = match &column.absent {
        Some(value) => own.absent_as(value.clone()),
        None => own,
    };
    let own = match &column.look.partial {
        Some(reason) => own.partial(reason.clone()),
        None => own,
    };
    match &column.look.missing {
        Some(reason) => own.not_recorded(reason.clone()).id(),
        None => own.id(),
    }
}

impl RawTable {
    pub fn has_progress(&self) -> bool {
        self.columns.iter().any(|own| own.look.kind == Kind::Figure && own.look.bars && own.format == Format::Progress)
    }
    pub fn of(model: &TableModel) -> RawTable {
        let absent = |cell: &TableCell| match cell {
            TableCell::Flags(FlagList::Absent(why)) | TableCell::Icons(Icons::Absent(why)) if !matches!(why, Value::NotRecorded(_)) => Some(why.clone()),
            _ => None,
        };
        let rows = (0..model.len())
            .map(|at| RawRow { key: model.rows().key(at).as_str().to_owned(), named: true, info: model.rows().info(at).clone(), cells: model.rows().cells(at)[1..].iter().map(|cell| absent(cell).is_none().then(|| cell.clone())).collect() })
            .collect();
        let standing = |at: usize| (0..model.len()).find_map(|row| absent(model.rows().cell(row, at)));
        let columns = model.columns().iter().enumerate().skip(1).map(|(at, own)| RawColumn { key: own.key.clone(), label: own.label.clone(), format: own.format.clone(), look: model.look(at).clone(), absent: standing(at) }).collect();
        RawTable { hour: model.hour(), log: matches!(model.rows(), Store::Tail(_)).then_some(None), spec: model.spec().clone(), columns, rows }
    }
    /// Whether a line of a hover card says the table's hour: then the Rust app makes the table anew for every hour.
    pub fn says_hour(&self) -> bool {
        self.rows.iter().any(|row| row.info.tips.iter().any(is_table_hour) || row.cells.iter().flatten().any(|cell| matches!(cell, TableCell::Figure(own) if own.tips.iter().any(is_table_hour))))
    }
    pub fn build(&self) -> Result<TableModel, String> {
        let mut own = self.clone();
        for row in &mut own.rows {
            if let Some(tips) = with_hour(&row.info.tips, self.hour) {
                row.info.tips = tips;
            }
            for cell in row.cells.iter_mut().flatten() {
                if let TableCell::Figure(figure) = cell
                    && let Some(tips) = with_hour(&figure.tips, self.hour)
                {
                    *figure = Figure { tips, ..figure_of(figure) }.into();
                }
            }
        }
        own.built()
    }
    fn built(&self) -> Result<TableModel, String> {
        let mut b = match self.log {
            None => TableBuilder::new(self.hour),
            Some(tail) => TableBuilder::log(self.hour, tail),
        };
        let columns: Vec<AnyCol> = self
            .columns
            .iter()
            .map(|c| match c.look.kind {
                Kind::Text => AnyCol::Text(declared(b.text(&c.key, &c.label), c)),
                Kind::Who => AnyCol::Who(declared(b.who(&c.key, &c.label), c)),
                Kind::Flags => AnyCol::Flags(declared(b.flags(&c.key, &c.label), c)),
                Kind::Icons => AnyCol::Icons(declared(b.icons(&c.key, &c.label), c)),
                Kind::Date => AnyCol::Date(declared(b.date(&c.key, &c.label), c)),
                Kind::WinRate => AnyCol::WinRate(declared(b.win_rate(&c.key, &c.label), c)),
                Kind::Status => AnyCol::Status(declared(b.status(&c.key, &c.label), c)),
                Kind::Action => AnyCol::Action(declared(b.action(&c.key, &c.label), c)),
                Kind::Pair => AnyCol::Pair(declared(b.pair(&c.key, &c.label, c.format.clone(), ("", "")), c)),
                Kind::Mark => AnyCol::Mark(declared(b.mark(&c.key, &c.label), c)),
                kind => AnyCol::Figure(declared(b.figure_as(&c.key, &c.label, c.format.clone(), kind), c)),
            })
            .collect();
        b.spec = TableSpec { looks: b.spec.looks.clone(), media: self.spec.media.or(b.spec.media), ..self.spec.clone() };
        for (at, own) in self.columns.iter().enumerate() {
            b.looks[at + 1] = own.look.clone();
        }
        for row in &self.rows {
            let mut direct = Vec::new();
            let mut to = b.row(&row.key);
            if row.named {
                to = to.name(row.info.name.clone());
            }
            for (at, (cell, column)) in row.cells.iter().zip(&columns).enumerate() {
                let Some(cell) = cell else { continue };
                to = match (cell, *column) {
                    (TableCell::Blank, AnyCol::Action(at)) => to.blank(at),
                    (TableCell::Blank, AnyCol::Mark(at)) => to.blank(at),
                    (TableCell::Blank, AnyCol::Figure(at)) => to.blank(at),
                    (TableCell::Blank, AnyCol::Text(at)) => to.blank(at),
                    (TableCell::Blank, AnyCol::Who(at)) => to.blank(at),
                    (TableCell::Figure(own), AnyCol::Figure(at)) => to.figure(at, figure_of(own)),
                    (TableCell::Text(own, None), AnyCol::Figure(at)) => to.subject_text(at, own.clone()),
                    (TableCell::Text(own, None), AnyCol::Text(at)) => to.text(at, own.clone()),
                    (TableCell::Who(own), AnyCol::Who(at)) => to.who(at, (**own).clone()),
                    (TableCell::Flags(FlagList::Listed(all, _)), AnyCol::Flags(at)) => to.flags(at, all.to_vec()),
                    (TableCell::Flags(FlagList::Absent(Value::NotRecorded(why))), AnyCol::Flags(at)) => to.flags_missing(at, why.clone()),
                    (TableCell::Icons(Icons::Listed(all, _)), AnyCol::Icons(at)) => to.icons(at, all.to_vec()),
                    (TableCell::Icons(Icons::Absent(Value::NotRecorded(why))), AnyCol::Icons(at)) => to.icons_missing(at, why.clone()),
                    (TableCell::Hour(own), AnyCol::Date(at)) => to.date(at, own.clone()),
                    (TableCell::WinRate(own), AnyCol::WinRate(at)) => to.win_rate(at, own.won.clone(), own.lost.clone()),
                    (TableCell::Status(own), AnyCol::Status(at)) => to.status(at, (**own).clone()),
                    (TableCell::Action(own), AnyCol::Action(at)) => to.action(at, own.as_str()),
                    (TableCell::Pair(own), AnyCol::Pair(at)) => to.pair(at, own.a.clone(), own.b.clone(), own.split.to_vec()),
                    (TableCell::Mark(own), AnyCol::Mark(at)) => to.mark(at, own.clone()),
                    _ => {
                        direct.push((at + 1, cell.clone()));
                        to
                    }
                };
            }
            let _ = to;
            let held = b.rows.last_mut().unwrap();
            for (at, cell) in direct {
                held.cells[at] = Some(cell);
            }
            let name = held.info.name.clone();
            *held.info = RowInfo { name, ..row.info.clone() };
        }
        Ok(b.build().map_err(|e| e.to_string())?.into_model())
    }
}
pub fn figure_of(own: &FigureCell) -> Figure {
    Figure {
        value: own.value.clone(),
        of: own.of.clone(),
        bar: own.bar.clone(),
        sort: own.sort.clone(),
        paint: own.paint,
        note: own.note.clone(),
        prefix: own.prefix.clone(),
        art: own.art.clone(),
        split: own.split.clone(),
        tips: own.tips.clone(),
        tip_label: own.tip_label.clone(),
        alert: own.alert,
        strong: own.strong,
        note_tone: own.note_tone,
        mark: own.mark,
        band: own.band,
        format: own.format.clone(),
    }
}
pub fn fixed(text: &str) -> Fixed {
    Fixed::parse(text).unwrap()
}
pub fn known(text: &str) -> TextValue {
    TextValue::from_option(Some(text), Reason::new("The recording does not hold this name").unwrap())
}
pub fn an_icon(art: Art, name: &str, count: Option<u32>, detail: Option<TextValue>) -> Icon {
    Icon { art, name: Text::new(name).unwrap(), count, detail }
}
pub fn a_status(word: TextValue, mark: StatusMark, tone: Tone) -> Status {
    Status { word, mark, tone }
}
pub fn a_rate(won: Value, lost: Value) -> TableCell {
    TableCell::WinRate(Box::new(WinRate::new(won, lost)))
}
