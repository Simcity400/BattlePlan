use crate::common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use app_state::layout::{Catalogue, Cell, PageId, PagesDocument, PlacementId, Share, ViewRef};
use serde_json::{Value, json};

const SESSION: &str = "widgets-sweep";
const FRAME: &str = "1920x4000";
const ROOM: f32 = 3200.0;
const LEAST_ACROSS: usize = 4;
const SIZES: [&str; 3] = ["least", "normal", "expanded"];
const HOURS: [&str; 2] = ["middle", "last"];
const PENDING: [&str; 5] = ["absent", "loading", "loading-labelled", "waiting", "held"];
const SHOWN: usize = 40;

type Seen = BTreeMap<(String, usize, usize), (String, Vec<String>)>;

struct Dir(PathBuf, OnceLock<common::served::Served>);

impl Dir {
    fn command(&self) -> Command {
        let mut command = Command::new(common::battleplan());
        command.env("BATTLEPLAN_CLI_SHIM", "1");
        command.env("BATTLEPLAN_BUNDLED_FONTS", "1");
        command.env("BATTLEPLAN_TEST_SHADER_CACHE", std::env::temp_dir().join("battleplan-test-shaders"));
        command.env("BATTLEPLAN_HEADLESS_NO_DRAW", "1");
        command.env("BATTLEPLAN_AGENT_DIR", self.0.join("agent"));
        command
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        drop(self.1.take());
        let _ = self.command().args(["session", "stop", "--all"]).output();
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

struct Sheet {
    id: String,
    size: usize,
    views: Vec<(u32, String)>,
}

fn cli(root: &Dir, args: &[&str]) -> Value {
    if args[0] == "app" {
        return root.1.get_or_init(|| common::served::Served::start(root.command())).ask(&[args, &["--session", SESSION]].concat());
    }
    let output = root.command().args(args).output().expect("the program starts");
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("{args:?} did not reply with one JSON envelope: {e}\n{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)));
    assert_eq!(output.status.success(), reply["ok"] == true, "{args:?} ended with {}, against its reply: {reply}", output.status);
    reply
}

fn ok(root: &Dir, args: &[&str]) -> Value {
    let reply = cli(root, args);
    assert!(reply["ok"] == true, "{args:?} did not succeed: {reply}");
    let defs = app_agent::registry::defs();
    app_agent::validate::check(&reply, &json!({ "$ref": "#/$defs/Envelope" }), &defs).unwrap_or_else(|why| panic!("{args:?}: the reply breaks the envelope schema: {why}"));
    let command = app_agent::registry::find(reply["command"].as_str().unwrap()).unwrap();
    app_agent::validate::check(&reply["result"], &(command.result)(), &defs).unwrap_or_else(|why| panic!("{args:?}: the result breaks the schema of {}: {why}\n{reply}", command.name));
    reply["result"].clone()
}

fn name(view: &ViewRef) -> String {
    format!("{}/{}", view.kind, view.view)
}

fn placement(at: usize) -> PlacementId {
    PlacementId(u32::try_from(at + 1).expect("the catalogue lists fewer views than a u32 holds"))
}

fn laid_out(catalogue: &Catalogue, views: &[ViewRef]) -> (PagesDocument, Vec<Sheet>) {
    let grid = app_base::export_meta::grid();
    let fits = |rows: u16| f32::from(rows) * (grid.row + grid.gap) <= ROOM;
    let mut least: Vec<Vec<(usize, Cell)>> = vec![Vec::new()];
    let mut used = 0_u16;
    let order: Vec<usize> = (0..views.len()).collect();
    for row in order.chunks(LEAST_ACROSS) {
        let tallest = row.iter().map(|&at| catalogue.least_rows(&views[at])).max().unwrap_or(1);
        if !fits(used + tallest) {
            least.push(Vec::new());
            used = 0;
        }
        used += tallest;
        let page = least.last_mut().expect("a page to fill");
        for &at in row {
            let y = u16::try_from(page.len()).expect("a page holds few widgets");
            page.push((at, Cell { x: Share::ZERO, y, w: Share::new(1, 12), h: catalogue.least_rows(&views[at]) }));
        }
    }
    let mut normal: Vec<Vec<(usize, Cell)>> = vec![Vec::new()];
    let mut heights = [0_u16; 3];
    for (at, view) in views.iter().enumerate() {
        let size = catalogue.view(view).expect("every listed view has a catalogue entry").size;
        let mut column = (0..3).min_by_key(|&column| heights[column]).unwrap_or(0);
        if !fits(heights[column] + size.h) {
            normal.push(Vec::new());
            heights = [0; 3];
            column = 0;
        }
        let x = Share::new(u32::try_from(column).expect("three columns"), 3);
        normal.last_mut().expect("a page to fill").push((at, Cell { x, y: heights[column], w: size.w, h: size.h }));
        heights[column] += size.h;
    }
    let mut document = Catalogue::default().document();
    let blank = document.pages.remove(0);
    let mut out = Vec::new();
    for (size, groups) in [least, normal].into_iter().enumerate() {
        for (at, group) in groups.into_iter().enumerate() {
            let id = format!("sweep-{}-{}", SIZES[size], at + 1);
            let mut page = blank.clone();
            page.id = PageId(id.clone());
            page.label = Some(format!("Sweep {} {}", SIZES[size], at + 1));
            page.layouts[0].placements = group.iter().map(|(view, cell)| catalogue.placement(&views[*view], placement(*view), Some(*cell)).expect("every listed view can be placed")).collect();
            out.push(Sheet { id, size, views: group.iter().map(|(view, _)| (placement(*view).0, name(&views[*view]))).collect() });
            document.pages.push(page);
        }
    }
    document.shown = document.pages[0].id.clone();
    (document, out)
}

fn kebab(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, c) in text.chars().enumerate() {
        if c.is_uppercase() && at > 0 {
            out.push('-');
        }
        out.extend(c.to_lowercase());
    }
    out
}

fn flat(text: &str) -> String {
    text.replace('\r', "").replace('\n', "\\n")
}

fn shown(sources: &[&Value], nodes: &Value) -> (String, Vec<String>) {
    let mut lines = Vec::new();
    for key in ["title", "body", "reason", "says", "control", "faults"] {
        if let Some(text) = sources.iter().find_map(|source| source.get(key).and_then(Value::as_str)) {
            lines.push(format!("{key}: {}", flat(text)));
        }
    }
    for node in nodes.as_array().into_iter().flatten() {
        let mut line = format!("  {}: {}", kebab(node["role"].as_str().unwrap_or_default()), flat(node["name"].as_str().unwrap_or_default()));
        if let Some(value) = node["value"].as_str() {
            line.push_str(" = ");
            line.push_str(&flat(value));
        }
        if let Some(hour) = node["hour"].as_i64() {
            line.push_str(&format!(" @{hour}"));
        }
        lines.push(line);
    }
    let body = sources.iter().find_map(|source| source.get("body").and_then(Value::as_str)).unwrap_or("absent").to_owned();
    (body, lines)
}

fn scrub(text: &str, root: &Path) -> String {
    let native = root.display().to_string();
    text.replace(&native, "<dir>").replace(&native.replace('\\', "/"), "<dir>")
}

fn listed(items: &[String]) -> String {
    let mut text = items.iter().take(SHOWN).cloned().collect::<Vec<_>>().join("\n  ");
    if items.len() > SHOWN {
        text.push_str(&format!("\n  and {} more", items.len() - SHOWN));
    }
    text
}

fn blocks(text: &str) -> BTreeMap<&str, Vec<&str>> {
    let mut out: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut head = "";
    for line in text.lines() {
        match line.strip_prefix("## ") {
            Some(next) => {
                head = next;
                out.entry(head).or_default();
            }
            None => out.entry(head).or_default().push(line),
        }
    }
    out
}

fn compared(golden: &str, now: &str) -> (BTreeSet<String>, Vec<String>) {
    let (was, is) = (blocks(golden), blocks(now));
    let heads: BTreeSet<&str> = was.keys().chain(is.keys()).copied().collect();
    let mut views = BTreeSet::new();
    let mut lines = Vec::new();
    for head in heads {
        let before = was.get(head).map_or(&[][..], Vec::as_slice);
        let after = is.get(head).map_or(&[][..], Vec::as_slice);
        if before == after && was.contains_key(head) == is.contains_key(head) {
            continue;
        }
        views.insert(head.split(" | ").next().unwrap_or(head).to_owned());
        if lines.len() < 5 {
            let at = (0..before.len().max(after.len())).find(|&at| before.get(at) != after.get(at)).unwrap_or(0);
            let line = |side: &[&str]| side.get(at).map_or_else(|| "(nothing)".to_owned(), |line| (*line).to_owned());
            lines.push(format!("{head}, line {}:\n    golden: {}\n    now:    {}", at + 1, line(before), line(after)));
        }
    }
    (views, lines)
}

#[test]
fn playback_time_charts_and_rings_accept_their_legend_selection() {
    use app_shell::catalogue;
    use app_state::layout::OptionValue;

    let given = BTreeMap::from([
        (views::chart::HIDDEN.name.to_owned(), OptionValue::Rows(vec!["first".to_owned()])),
        (views::chart::LEGEND.name.to_owned(), OptionValue::Choice("bottom".to_owned())),
    ]);
    for entry in &catalogue::build().views {
        let Some(view) = catalogue::find(&entry.view) else { continue };
        if view.family == views::Family::TimeChart || entry.view.view == "ring" {
            let options = catalogue::options(view, &given).unwrap();
            if view.family == views::Family::TimeChart {
                assert_eq!(options.choice(views::chart::LEGEND.name), "bottom", "{}", name(&entry.view));
            }
            assert_eq!(options.rows(views::chart::HIDDEN.name), &[std::sync::Arc::from("first")], "{}", name(&entry.view));
        }
    }
}

#[test]
fn a_legend_shows_only_when_the_end_labels_do_not_name_the_lines() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use views::OptionValue;
    use views::chart::{Asked, END_LABELS, LEGEND};
    use widget_core::{Ctx, Family, Fixed, Format, Paint, Value};
    use widget_time_chart::{ChartState, ChartTarget, TimeChart, TimeChartBuilder, Who};

    const SCHEMA: &[views::OptionSpec] = &[LEGEND, END_LABELS];
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    for (legend, end_labels, shown) in [(None, true, false), (None, false, true), (Some("top"), true, true)] {
        let given = legend.map(|at| (LEGEND.name.to_owned(), OptionValue::Choice(at.into())));
        let given = given.into_iter().chain([(END_LABELS.name.to_owned(), OptionValue::Toggle(end_labels))]);
        let mut chart = TimeChartBuilder::lines(0, 48, "Factories", Format::Integer);
        Asked::of(&views::Options::of(SCHEMA, given).unwrap()).apply(&mut chart);
        chart.step();
        chart.line("Axis", Who::named("Axis", Paint::Series(0))).reading(0, Value::known(Fixed::from(40)));
        let ended = Value::NotApplicable(dataset::rows::reason("Dissolved"));
        for ended_line in 1..=20u8 {
            let name = format!("Entente {ended_line}");
            chart.line(&name, Who::named(&name, Paint::Series(ended_line % 7))).reading(0, Value::known(Fixed::from(20))).reading(24, ended.clone());
        }
        let model = chart.build().unwrap();
        let layout = TimeChart::layout(&model, None, &ChartState::default(), scene_marks::Rect::from_size(0.0, 0.0, 450.0, 300.0), &cx, None);
        assert_eq!(layout.legend.is_some(), shown, "legend {legend:?} with end labels {end_labels}");
        if !shown {
            let more = layout.label_more.as_ref().unwrap();
            assert!(more.rect.y1 <= layout.plot.y1, "the count of unnamed lines stays above the time axis");
            assert_eq!(more.text.glyphs.len(), "+20 More".len());
            let card = widget_time_chart::tooltip(&model, &layout, &ChartTarget::LabelMore).unwrap();
            assert!(card.title.is_empty() && card.names_all, "the card does not repeat the count it was opened from");
            let named: Vec<&str> = card.rows.iter().filter(|row| row.swatch.is_some()).map(|row| row.label.as_str()).collect();
            assert_eq!(named, (1..=20).map(|at| format!("Entente {at}")).collect::<Vec<_>>(), "a count names everything it counts");
            for row in &card.rows {
                let last = widget_core::tooltip::TipValue::WithCount { count: widget_core::date::format_day(23), figure: "20".into() };
                assert_eq!(row.value, last, "a line that has ended gives its last figure and when that was");
            }
        }
    }
}

#[test]
fn pictured_lines_drop_their_names_only_when_too_many_to_label() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, Paint, Value};
    use widget_time_chart::{ChartState, TimeChart, TimeChartBuilder, Who};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    for (count, named) in [(3, true), (26, false)] {
        let mut chart = TimeChartBuilder::lines(0, 1, "Stored", Format::Integer);
        chart.step().legend(false).end_labels(true);
        for at in 0..count {
            let name = format!("Self-Propelled Anti-Aircraft {at}");
            let icon = dataset::art::sprite("equipment", name.as_str());
            chart.line(&name, Who::named(&name, Paint::Series(at % 7)).art(icon)).reading(0, Value::known(Fixed::from(i32::from(at / 2) * 40)));
        }
        let model = chart.build().unwrap();
        let body = scene_marks::Rect::from_size(0.0, 0.0, 450.0, 300.0);
        let layout = TimeChart::layout(&model, None, &ChartState::default(), body, &cx, None);
        assert!(layout.labels.iter().all(|label| label.name.is_some() == named && label.flags.is_empty()), "{count} lines");
        assert_eq!(layout.label_more.is_some(), !named);
        if !named {
            assert!(layout.plot.width() > body.width() * 0.7, "the chart keeps the room the names would take: {}", layout.plot.width());
        }
    }
}

#[test]
fn compact_shares_use_the_visible_total_and_keep_the_hidden_legend_entry() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::model::Paint;
    use widget_core::{Ctx, Family, Fixed, Format, Value};
    use widget_time_chart::{ChartState, TimeChart, TimeChartBuilder, Who};

    let mut chart = TimeChartBuilder::share(0, 1, "Divisions", Format::Integer);
    chart.step().end_labels(true).hidden(&["strained".into()]);
    for (name, count) in [("supplied", 80), ("strained", 20)] {
        chart.line(name, Who::named(name, Paint::Series(0))).reading(0, Value::known(Fixed::from(count)));
    }
    let model = chart.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 320.0, 240.0);
    let layout = TimeChart::layout(&model, None, &ChartState::default(), body, &cx, None);
    let (_, entries, _) = layout.legend.unwrap();
    assert!(entries.iter().any(|e| e.label == "supplied 100%" && !e.hidden), "{entries:?}");
    assert!(entries.iter().any(|e| e.id.as_deref() == Some("strained") && e.hidden), "{entries:?}");
}

#[test]
fn chart_icons_stay_with_their_legend_labels_readings_and_hover_values() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::model::Paint;
    use widget_core::{Ctx, Family, Fixed, Format, Out, Value};
    use widget_time_chart::{ChartState, ChartTarget, TimeChart, TimeChartBuilder, Who};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let mut chart = TimeChartBuilder::lines(0, 1, "Support", Format::Integer);
    chart.step().legend(true).end_labels(true);
    let icons = [dataset::art::sprite("mod_stability", "Stability"), dataset::art::sprite("mod_support", "Support")];
    for (i, icon) in icons.iter().enumerate() {
        let who = Who::named(&icon.short, Paint::Series(i as u8)).art(icon.clone());
        chart.line(&icon.short, who).reading(0, Value::known(Fixed::from(80 - i as i32)));
    }
    let model = chart.build().unwrap();
    for (width, height, expanded) in [(340.0, 360.0, false), (340.0, 360.0, true), (1200.0, 360.0, false), (1200.0, 600.0, true)] {
        let mut state = ChartState::default();
        TimeChart::expanded(&mut state, expanded);
        let body = scene_marks::Rect::from_size(0.0, 0.0, width, height);
        let layout = TimeChart::layout(&model, None, &state, body, &cx, None);
        let (_, entries, hits) = layout.legend.as_ref().unwrap();
        if expanded && width >= styles.frame.compact_width {
            assert_eq!(layout.readings.len(), icons.len());
            assert!(hits[0].1.x1 < hits[1].1.x0 && hits[1].1.x1 <= body.x1);
            for ((_, hit), reading) in hits.iter().zip(&layout.readings) {
                assert!(hit.width() >= styles.table.media_art_w + reading.name.width.max(reading.value.width));
                assert!(hit.y1 <= layout.plot.y0 || hit.y0 >= layout.plot.y1);
            }
        } else {
            assert!(layout.readings.is_empty());
        }
        let mut out = Out::new();
        TimeChart::marks(&model, &layout, &state, &cx, &mut out);
        let rows = widget_time_chart::tooltip(&model, &layout, &ChartTarget::Hour(0)).unwrap().lines();
        for icon in &icons {
            let at = entries.iter().position(|e| e.art.as_ref() == Some(icon)).unwrap();
            assert!(entries[at].label.starts_with(&*icon.short));
            assert_eq!(entries[at].flag_name, None);
            assert!(hits[at].1.width() > cx.text.width(&entries[at].label, &cx.ty(styles.legend.font)) + styles.table.icon_size);
            assert!(out.picture().wants.art.iter().any(|(handle, _)| handle == &icon.handle));
            assert!(rows.iter().any(|row| row.label_icon.as_ref() == Some(icon)));
            if width > styles.frame.compact_width {
                assert!(layout.labels.iter().any(|l| l.art.as_ref() == Some(icon) && l.name.is_none()));
            }
        }
    }
}

#[test]
fn a_split_chart_draws_only_the_countries_that_fit_keeps_the_followed_one_and_counts_the_rest() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::model::Paint;
    use widget_core::{Ctx, Family, Fixed, Format, Value};
    use widget_time_chart::{ChartState, ChartTarget, Role, TimeChart, TimeChartBuilder, Who};

    let countries: Vec<String> = (1..=12).map(|at| format!("Country {at}")).collect();
    let mut chart = TimeChartBuilder::lines(0, 48, "Factories", Format::Integer);
    chart.split(true).follow(&countries[11]);
    for (at, country) in countries.iter().enumerate() {
        let count = 120 - 10 * at as i32;
        chart.line(country, Who::named(country, Paint::Series(0))).reading(0, Value::known(Fixed::from(count)));
        for part in ["Military", "Civilian"] {
            chart.line(&format!("{country}/{part}"), Who::named(part, Paint::Series(1)).role(Role::Part)).reading(0, Value::known(Fixed::from(count / 2)));
        }
    }
    let model = chart.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    for (width, height, whole) in [(260.0, 110.0, false), (300.0, 180.0, false), (420.0, 240.0, false), (640.0, 130.0, false), (900.0, 420.0, true)] {
        let body = scene_marks::Rect::from_size(0.0, 0.0, width, height);
        let layout = TimeChart::layout(&model, None, &ChartState::default(), body, &cx, None);
        let panels = &layout.panels.as_ref().unwrap().panels;
        for (at, panel) in panels.iter().enumerate() {
            assert!(panel.plot.height() >= styles.time_chart.panel_plot_min_height && panel.plot.y1 <= body.y1, "{width}x{height}: {:?}", panel.plot);
            for other in &panels[at + 1..] {
                assert!(panel.plot.x1 <= other.plot.x0 || panel.plot.y1 <= other.head.y0, "{width}x{height}: {:?} meets {:?}", panel.key, other.key);
            }
        }
        assert!(panels.iter().any(|panel| panel.key.as_str() == countries[11]), "{width}x{height}: the followed country is always drawn");
        assert!(panels.len() == 1 || panels[0].key.as_str() == countries[0], "{width}x{height}: the largest country leads");
        let folded = layout.label_more.as_ref().map_or(0, |more| more.keys.len());
        assert_eq!((panels.len() + folded, folded == 0), (countries.len(), whole), "{width}x{height}: every country is drawn or counted");
        if let Some(more) = &layout.label_more {
            assert!(panels.iter().all(|panel| more.rect.x0 >= panel.plot.x1 || more.rect.y0 >= panel.plot.y1), "{width}x{height}: the count has its own place");
            assert_eq!(widget_time_chart::tooltip(&model, &layout, &ChartTarget::LabelMore).unwrap().rows.len(), folded, "{width}x{height}: hovering the count names the rest");
        }
    }
}

#[test]
fn a_narrow_table_gives_up_its_least_important_columns_before_it_cuts_a_name_short() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, Text, TextValue, Value};
    use widget_table::{TableBuilder, TableFamily};

    let mut table = TableBuilder::new(0);
    let name = table.text("name", "Equipment").pinned().id();
    let figures: Vec<_> = ["Factories", "Efficiency", "Output", "Produced", "Lost"].iter().enumerate().map(|(at, label)| table.figure(label, label, Format::Integer).priority(at as u16).id()).collect();
    for (key, count) in [("Infantry Equipment", 120_000), ("Infantry Fighting Vehicle", 4_500)] {
        let row = table.row(key).text(name, TextValue::Known(Text::new(key).unwrap()));
        figures.iter().fold(row, |row, &figure| row.value(figure, Value::known(Fixed::from(count))));
    }
    let model = table.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let whole = cx.text.width("Infantry Fighting Vehicle", &cx.ty(styles.table.name_font));
    let fit = |width: f32| TableFamily::layout(&model, None, &Default::default(), scene_marks::Rect::from_size(0.0, 0.0, width, 200.0), &cx, None).fit;
    assert!(fit(900.0).hidden.is_empty(), "a wide table shows every column");
    for width in 340..900 {
        let fit = fit(width as f32);
        let (x0, x1) = fit.cols[0].inner();
        assert!(fit.hidden.is_empty() || fit.content <= fit.room + styles.frame.fit_slack, "at {width} hiding a column leaves the table inside its room");
        assert!(fit.cols.len() <= 3 || whole - (x1 - x0) < styles.table.column_min_width, "at {width} a table with columns to spare never cuts a name short: {} of {whole}", x1 - x0);
    }
    for width in [360.0, 400.0, 440.0] {
        let fit = fit(width);
        let (x0, x1) = fit.cols[0].inner();
        assert!(whole - (x1 - x0) < styles.table.column_min_width, "at {width} the longest name keeps its room: {} of {whole}", x1 - x0);
        let shown: Vec<usize> = fit.cols.iter().map(|col| col.column).collect();
        assert!(shown.len() >= 3 && shown.is_sorted() && fit.hidden.iter().all(|hidden| shown.iter().all(|shown| shown < hidden)), "at {width} the least important columns go first: {shown:?}");
    }
}

#[test]
fn a_table_hides_a_date_before_it_cuts_the_equipment_named_between_two_countries() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Art, Ctx, Direction, Family, Fixed, Format, Text, TextValue, Value};
    use widget_table::{TableBuilder, TableFamily, Who};

    let mut table = TableBuilder::new(0);
    let sender = table.who("item", "From").pinned().id();
    let receiver = table.who("receiver", "To").keep().id();
    let equipment = table.who("equipment", "Equipment").keep().id();
    let schedule = table.text("schedule", "Schedule").id();
    let delivered = table.figure("delivered", "Delivered", Format::Integer).bars().id();
    let last = table.date("last", "Last").id();
    let since = table.date("since", "Since").id();
    table.sort(delivered, Direction::Descending);
    let text = |words: &str| TextValue::Known(Text::new(words).unwrap());
    let country = |name: &str, tag: &str| Who::new(text(name)).art(Art::new(format!("flag-chain/1/{tag}"), tag));
    let day = |date: &str| Value::known(Fixed::from(dataset::definitions::game_start_hour(date).unwrap()));
    let (zedland, bexmark) = (country("Zedland", "ZZA"), country("Bexmark", "ZZB"));
    for (key, amount, often, from, to, dates) in [
        ("ZG Carbine MkII Mk. III", 107_269, "Once", &zedland, &bexmark, ["1941.9.20", "1941.9.18"]),
        ("ZG Carbine MkII", 12_903_333, "16,000/day", &bexmark, &zedland, ["1939.7.28", "1939.7.26"]),
    ] {
        table
            .row(key)
            .who(sender, from.clone())
            .who(receiver, to.clone())
            .who(equipment, Who::new(text(key)).art(dataset::art::sprite("zz_carbine", "Carbine")))
            .text(schedule, text(often))
            .value(delivered, Value::known(Fixed::from(amount)))
            .date(last, day(dates[0]))
            .date(since, day(dates[1]));
    }
    let model = table.build().unwrap();
    let fonts = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &fonts, 1);
    let laid = |width: f32| TableFamily::layout(&model, None, &Default::default(), scene_marks::Rect::from_size(0.0, 0.0, width, 300.0), &cx, None);
    let (narrow, wide) = (laid(470.0), laid(900.0));
    assert!(wide.fit.hidden.is_empty(), "a wide table shows every column");
    assert_eq!(narrow.fit.hidden, [model.column("since").unwrap()], "only the start date makes way");
    let named = model.column("equipment").unwrap();
    for row in ["ZG Carbine MkII Mk. III", "ZG Carbine MkII"] {
        let cell = narrow.placed(&row.into()).unwrap().outs.iter().find(|cell| cell.column == named).expect("the equipment is always named");
        assert!(cell.marks.iter().all(|mark| !matches!(mark, widget_table::Mark::Text { text, .. } if text.truncated)), "{row} is cut");
    }
}

#[test]
fn chart_end_labels_draw_the_name_and_number_on_one_baseline() {
    use scene_marks::{Fades, Key};
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::panel::PanelView;
    use widget_core::{Body, Clock, Ctx, Fixed, Format, FrameContent, Paint, Panel, Subject, Value};
    use widget_time_chart::{TimeChart, TimeChartBuilder, Who};

    app_shell::install();
    let text = scene_text::TextSystem::bundled_only();
    for scale in [Scale::ONE, Scale::new(1.25).unwrap()] {
        let tokens = Tokens::resolve(Theme::dark(), scale);
        let styles = FamilyStyles::at(scale);
        let cx = Ctx::new(&tokens, &styles, &text, 1);
        let mut chart = TimeChartBuilder::stacked(0, 1, "Factories", Format::Integer);
        chart.step().end_labels(true);
        for (i, (name, count)) in [("Trade Imports", 146), ("Available", 46)].into_iter().enumerate() {
            chart.line(name, Who::named(name, Paint::Series(i as u8))).reading(0, Value::known(Fixed::from(count)));
        }
        let subject = Subject { subject: "Factories".into(), things: "Factories".into(), loading_label: None, pinned: false };
        let mut panel = Panel::<TimeChart>::new(FrameContent::default(), subject, (scale.px(560.0), scale.px(340.0)));
        panel.set_model(chart.build().unwrap(), None);
        panel.set_body(Body::Picture);
        panel.rebuild(&cx, Fades::NONE);
        panel.pose(&cx, &Clock::still(0.0));
        let layout = panel.layout().unwrap();
        assert_eq!(layout.labels.len(), 2);
        for label in &layout.labels {
            let key = Key::of((layout.stacked.ns, "label-marks", label.key.as_str()));
            let top = |part: &'static str| panel.scene().painted_bounds(key.child(part)).unwrap().0.y0;
            let name = top("name") + label.name.as_ref().unwrap().ascent;
            let value = top("value") + label.value.ascent;
            assert_eq!(name.round(), value.round(), "{} at {scale:?}", label.full_name);
        }
    }
}

#[test]
fn playback_clicking_an_end_label_hides_only_its_line_even_when_values_tie() {
    use scene_marks::{Fades, Key, Point};
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::panel::PanelView;
    use widget_core::{Body, Button, Clock, Ctx, Fixed, Format, FrameContent, Paint, Panel, Subject, Value};
    use widget_time_chart::{TimeChart, TimeChartBuilder, Who};

    app_shell::install();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    for tied in [false, true] {
        let mut chart = TimeChartBuilder::lines(0, 1, "Support", Format::Integer);
        chart.step().legend(false).end_labels(true);
        for (i, name) in ["Stability", "Support"].into_iter().enumerate() {
            let icon = widget_core::Art::new(format!("flag-chain/1/{name}"), name);
            let value = if tied || i == 0 { 80 } else { 50 };
            chart.line(name, Who::named(name, Paint::Series(i as u8)).art(icon)).reading(0, Value::known(Fixed::from(value)));
        }
        let subject = Subject { subject: "Support".into(), things: "Values".into(), loading_label: None, pinned: false };
        let mut panel = Panel::<TimeChart>::new(FrameContent::default(), subject, (1000.0, 400.0));
        panel.set_names(!tied);
        panel.set_model(chart.build().unwrap(), None);
        panel.set_body(Body::Picture);
        panel.rebuild(&cx, Fades::NONE);
        panel.pose(&cx, &Clock::still(0.0));
        let l = panel.layout().unwrap();
        assert_eq!(l.labels.len(), if tied { 1 } else { 2 });
        let label = &l.labels[l.labels.len() - 1];
        let slot = Key::of((l.stacked.ns, "label", label.key.as_str()));
        let pos = panel.scene().transform(slot).unwrap().translate;
        let x = pos.x + styles.time_chart.end_label_art * label.with.len() as f32;
        let at = Point::new(x + styles.bars.flag_w * 0.5, pos.y);
        let expected = label.with.last().unwrap_or(&label.key).clone();
        assert_eq!(panel.over(at), Some(widget_core::Target::Body(widget_time_chart::ChartTarget::Label(expected.clone()))), "at {at:?}, tied={tied}");
        panel.press(&cx, at, Button::Primary);
        assert_eq!(panel.release(&cx, at, Button::Primary), [widget_core::legend_toggle::intent(&[], expected.as_str())]);
    }
}

#[test]
fn expanded_ring_uses_the_height_and_keeps_small_shares_selectable() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, Value};
    use widget_heat::breakdown::{Breakdown, BreakdownBuilder, BreakdownState, Form, Mark, Who};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let mut ring = BreakdownBuilder::new(0, Form::Ring, "Lost", Format::Integer);
    ring.whole(Value::known(Fixed::from(100)));
    ring.part("army", Who::plain("Army"), Value::known(Fixed::from(97)));
    ring.part("navy", Who::plain("Navy"), Value::known(Fixed::from(3)));
    let model = ring.build().unwrap();
    let mut state = BreakdownState::default();
    Breakdown::expanded(&mut state, true);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 1200.0, 600.0);
    let layout = Breakdown::layout(&model, None, &state, body, &cx, None);
    let dial = layout.dial.unwrap();
    assert!(dial.width() >= body.height() * 0.8);
    assert_eq!(dial.centre(), body.centre());
    assert!(layout.list.is_none());
    assert!(layout.natural.height.is_none());
    assert_eq!(Breakdown::body_total(&layout).unwrap().centre(), dial.centre());
    let mut shares = Vec::new();
    for mark in &layout.picture {
        if let Mark::SectorHit { angles: (a, b), .. } = mark {
            shares.push((b - a) / std::f32::consts::TAU);
        }
    }
    assert_eq!(shares.len(), 2);
    assert!(shares.iter().any(|share| (share - 0.03).abs() < 0.0001));
    state.list.hover = Some(layout.entries[0].piece.clone());
    let hovered = Breakdown::layout(&model, None, &state, body, &cx, None);
    assert!(Breakdown::body_total(&hovered).is_none());
    assert_eq!(hovered.dial, layout.dial);
}

#[test]
fn expanded_ring_labels_and_slices_work_without_a_list() {
    use scene_marks::{Fades, Point};
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::natural::Plate;
    use widget_core::panel::PanelView;
    use widget_core::{Body, Button, Clock, Ctx, Family, Fixed, Format, FrameContent, Mods, Nav, Panel, Subject, Target, Value};
    use widget_heat::breakdown::{Breakdown, BreakdownBuilder, Form, Mark, Piece, Who};

    app_shell::install();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let amount = |n: i32| Value::known(Fixed::from(n));
    let mut ring = BreakdownBuilder::new(0, Form::Ring, "Lost", Format::Integer);
    ring.whole(amount(100));
    ring.part("army", Who::plain("Army"), amount(97));
    ring.child("army", "armor", Who::plain("Armored Vehicles"), amount(96));
    ring.child("army", "support", Who::plain("Support"), amount(1));
    ring.part("navy", Who::plain("Navy"), amount(3));
    let subject = Subject { subject: "Equipment Losses".into(), things: "Equipment".into(), loading_label: None, pinned: false };
    let mut panel = Panel::<Breakdown>::new(FrameContent { title: subject.subject.clone(), ..Default::default() }, subject, (1200.0, 650.0));
    let model = ring.build().unwrap();
    let compact = scene_marks::Rect::from_size(0.0, 0.0, 260.0, 200.0);
    let small = Breakdown::layout(&model, None, panel.state(), compact, &cx, None);
    for parent in &small.level.parts {
        assert!(small.picture.iter().any(|m| matches!(m, Mark::Toggle { name, .. } if name == &parent.full)));
    }
    panel.set_model(model, None);
    panel.set_body(Body::Picture);
    panel.set_plate(Some(Plate::Whole));
    let draw = |panel: &mut Panel<Breakdown>| {
        panel.rebuild(&cx, Fades::NONE);
        panel.pose(&cx, &Clock::still(0.0));
    };
    draw(&mut panel);
    let layout = panel.layout().unwrap();
    assert!(layout.list.is_none());
    assert_eq!(layout.entries.len(), 4);
    let army = layout.entries[0].piece.clone();
    let semantic = layout.picture.iter().find_map(|mark| match mark {
        Mark::Said { name, key, .. } if name == "Army" => Some(*key),
        _ => None,
    }).unwrap();
    let labels: Vec<_> = layout.picture.iter().filter_map(|mark| match mark {
        Mark::Area { piece: piece @ Piece::Legend(_), rect } => Some((piece.clone(), *rect)),
        _ => None,
    }).collect();
    assert_eq!(labels.len(), layout.entries.len(), "{labels:?}");
    for (i, (piece, rect)) in labels.iter().enumerate() {
        assert!(rect.x0 >= layout.body.x0 && rect.x1 <= layout.body.x1);
        assert!(rect.y0 >= layout.body.y0 && rect.y1 <= layout.body.y1);
        assert_eq!(panel.pick(rect.centre()).unwrap().target, Target::Body(piece.clone()));
        for (_, other) in &labels[..i] {
            assert!(other.x1 <= rect.x0 || other.x0 >= rect.x1 || other.y1 <= rect.y0 || other.y0 >= rect.y1);
        }
    }
    let toggle = Piece::Legend("army".into());
    let tip = Breakdown::tooltip(panel.model().unwrap(), layout, &toggle, None).unwrap();
    assert_eq!(tip.click, Some(widget_core::tooltip::Click::Hide));
    assert_eq!(tip.rows, Breakdown::tooltip(panel.model().unwrap(), layout, &army, None).unwrap().rows);
    let label = labels.iter().find(|(piece, _)| *piece == toggle).unwrap().1.centre();
    let arrow = layout.picture.iter().find_map(|m| match m {
        Mark::Area { piece, rect } if *piece == army => Some(rect.centre()),
        _ => None,
    }).unwrap();
    let slice = layout.picture.iter().find_map(|m| match m {
        Mark::SectorHit { centre, radii: (a, b), .. } => Some(Point::new(centre.x + f32::midpoint(*a, *b), centre.y)),
        _ => None,
    }).unwrap();
    panel.pointer_move(&cx, label);
    draw(&mut panel);
    assert!(Breakdown::body_total(panel.layout().unwrap()).is_none());
    panel.press(&cx, label, Button::Primary);
    draw(&mut panel);
    assert_eq!(panel.release(&cx, label, Button::Primary), [widget_core::legend_toggle::intent(&[], "army")]);
    assert!(panel.state().path.is_empty());
    for point in [arrow, slice] {
        panel.pointer_move(&cx, point);
        draw(&mut panel);
        assert_eq!(panel.pick(point).unwrap().target, Target::Body(army.clone()));
        panel.press(&cx, point, Button::Primary);
        panel.release(&cx, point, Button::Primary);
        draw(&mut panel);
        assert_eq!(panel.state().path.len(), 1);
        let back = panel.layout().unwrap().dial.unwrap().centre();
        panel.press(&cx, back, Button::Primary);
        panel.release(&cx, back, Button::Primary);
        draw(&mut panel);
        assert!(panel.state().path.is_empty());
    }
    panel.activate(&cx, semantic);
    draw(&mut panel);
    assert_eq!(panel.state().path.len(), 1);
    panel.key(&cx, Nav::Escape, Mods::default(), 0);
    draw(&mut panel);
    panel.pointer_move(&cx, slice);
    panel.key(&cx, Nav::Home, Mods::default(), 0);
    panel.key(&cx, Nav::Down, Mods::default(), 1);
    draw(&mut panel);
    let pointed = |panel: &Panel<Breakdown>| Breakdown::pointed(panel.model().unwrap(), panel.state(), panel.layout().unwrap());
    assert_eq!(pointed(&panel), Some(panel.layout().unwrap().entries[1].piece.clone()));
    panel.pointer_move(&cx, label);
    assert_eq!(pointed(&panel), Some(toggle));
    panel.key(&cx, Nav::Up, Mods::default(), 2);
    panel.key(&cx, Nav::Activate, Mods::default(), 3);
    assert_eq!(panel.state().path.len(), 1);
    draw(&mut panel);
    let hub = panel.layout().unwrap().centre_back.unwrap();
    let back = panel.semantics().into_iter().find(|node| node.bounds == hub && node.name.starts_with("Back To ")).unwrap();
    panel.activate(&cx, back.key);
    draw(&mut panel);
    assert!(panel.state().path.is_empty());
    assert!(panel.layout().unwrap().centre_back.is_none());
}

#[test]
fn expanded_ring_filters_children_and_keeps_restoration_available_at_zero() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, Value};
    use widget_heat::breakdown::{Breakdown, BreakdownBuilder, BreakdownState, Form, Mark, Who, child_key};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let amount = |n: i32| Value::known(Fixed::from(n));
    let state = BreakdownState { every: true, ..Default::default() };
    let body = scene_marks::Rect::from_size(0.0, 0.0, 1200.0, 600.0);
    let layout = |hidden: &[std::sync::Arc<str>]| {
        let mut ring = BreakdownBuilder::new(0, Form::Ring, "Lost", Format::Integer);
        ring.whole(amount(100)).hidden(hidden);
        ring.part("army", Who::plain("Army"), amount(90));
        ring.child("army", "armor", Who::plain("Armored Vehicles"), amount(60));
        ring.child("army", "support", Who::plain("Support"), amount(30));
        ring.part("air", Who::plain("Air"), amount(10));
        let model = ring.build().unwrap();
        let layout = Breakdown::layout(&model, None, &state, body, &cx, None);
        assert_eq!(layout.picture.iter().filter(|m| matches!(m, Mark::Toggle { hidden: true, .. })).count(), hidden.len());
        layout
    };
    let partial = layout(&[child_key("army", "armor").into()]);
    assert_eq!(partial.level.whole, amount(40));
    let army = &partial.level.parts[0];
    assert_eq!(army.share, Some(0.75));
    assert_eq!(army.own[0].within, Some(1.0));
    let one = layout(&["army".into()]);
    assert_eq!(one.level.parts[0].share, Some(1.0));
    let none = layout(&["army".into(), "air".into()]);
    assert!(none.level.parts.is_empty());
    assert!(none.level.whole.is_zero());
    assert!(!none.picture.iter().any(|m| matches!(m, Mark::Sector { .. })));
}

#[test]
fn civilian_ic_banks_the_recorded_power_changes_separately_from_factory_counts() {
    use dashboard_base::test_fixtures::{CAMPAIGN, fixture_loads_with_files};
    use replay_data::rows::{CountryFactoriesRow, TableId, TableRows, sample_extended_table};
    use replay_frame::frame::TableView;

    let root = Dir(std::env::temp_dir().join(format!("battleplan-civilian-ic-{}", std::process::id())), OnceLock::new());
    std::fs::create_dir_all(&root.0).unwrap();
    let recording = root.0.join("civilian.battleplan");
    let files = [("common/defines/zz_factories.lua", "NDefines = { NProduction = { BASE_FACTORY_SPEED = 3, POWERED_FACTORY_SPEED = 7 } }")];
    fixture_loads_with_files(&recording, CAMPAIGN, &[(0..33, 0)], &files, &|hour, frame| {
        let factories = [701, 801].map(|country| CountryFactoriesRow { country, civilian_unavailable: 2, consumer_goods: 2, ..Default::default() });
        frame.tables[TableId::CountryFactories.index()] = TableView::Complete(TableRows::CountryFactories(factories.into())).into();
        let table = TableId::CountryProductionModifiers;
        let Some(TableRows::CountryProductionModifiers(mut rows)) = sample_extended_table(table, 0) else { unreachable!() };
        rows.truncate(1);
        rows[0].country = 701;
        rows[0].power_raw = match hour {
            0..8 => 0,
            8..32 => 50_000,
            _ => 100_000,
        };
        if hour >= 32 {
            let mut second = rows[0].clone();
            second.country = 801;
            rows.push(second);
        }
        frame.tables[table.index()] = TableView::Complete(TableRows::CountryProductionModifiers(rows)).into();
        if replay_data::cadence::is_refresh(table, hour) {
            frame.metrics.table_ns[table.index()] = 1;
        }
    });
    let result = ok(&root, &["data", "read", recording.to_str().unwrap(), "production.civilian-use", "--hour", "32"]);
    let rows = result["readings"][0]["rows"].as_array().unwrap();
    let row = |key: &str| rows.iter().find(|row| row[0] == key).unwrap();
    let col = |key: &str| 2 + result["columns"].as_array().unwrap().iter().position(|c| c["key"] == key).unwrap();
    let priced = row("?>7>0");
    assert_eq!(priced[col("ic")], 14, "{result}");
    assert_eq!(priced[col("banked:ic")], (6 * 8 + 10 * 24) * 100_000);
    let missing = row("?>8>0");
    assert_eq!(missing[col("banked:factories")], 2 * 32 * 100_000);
    assert_eq!(missing[col("banked:ic")]["atLeast"], 0, "missing output must not become an exact zero");
}

#[test]
fn civilian_ic_keeps_project_diagnostics_and_rows_across_background_reads() {
    use std::sync::Arc;
    use dashboard_engine::{Content, Decision, Page, Placement, hosted::{Sided, WindowSided, controls}};
    use dataset::log::{Birth, Entry};
    use dataset::stream::Dark;
    use views::{Base, Gain, Side, Slice, Window, WindowSide};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Body, Fixed, Panel, Text, TextValue, Value};
    use widget_heat::breakdown::Breakdown;

    app_shell::install();
    dashboard_widgets::install();
    let view = catalogue::view("construction-spending", "ring").unwrap();
    let options = view.options([("country".into(), views::OptionValue::Country(Some("ZZA".into())))]).unwrap();
    let placement = Placement { key: 0, view, options, rect: scene_marks::Rect::from_size(0.0, 0.0, 600.0, 400.0) };
    let mut page = Page::new(vec![placement], timeline::Span::new(0, 24).unwrap()).unwrap();
    let table = |i: usize| Table::new(view.reads[i].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let text = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
    let number = |n: i32| Cell::Value(Value::known(Fixed::from(n)));
    let mut labels = table(1);
    labels.push("ZZA#7".into(), vec![Cell::Empty; labels.columns().len()]).unwrap();
    let sides = [Side::Read(dataset::State::new(labels).into()), Side::Without("No separate spending table".into())];
    let mut spending = table(0);
    for (parent, key, name) in [("", "", ""), ("", "construction", "Construction"), ("construction", "new", "New"), ("construction/new", "mill", "Mill")] {
        let mut cells = vec![Cell::Empty; spending.columns().len()];
        for (column, value) in [("to", number(7)), ("since", number(0)), ("ic", number(24)), ("banked:ic", number(0))] {
            cells[spending.column(column).unwrap()] = value;
        }
        for (column, value) in [("part", key), ("parent", parent), ("name", name)] {
            if !value.is_empty() {
                cells[spending.column(column).unwrap()] = text(value);
            }
        }
        spending.push(RowKey::new(format!("7:{key}")), cells).unwrap();
    }
    let content = Content::Table(dataset::State::new(spending).into());
    let log = table(3);
    let mut cells = vec![Cell::Empty; log.columns().len()];
    for (key, value) in [("country", Cell::Int(7)), ("building", text("Mill")), ("work", Cell::Key("new".into())), ("construction-output", number(1))] {
        cells[log.column(key).unwrap()] = value;
    }
    let base = dataset::log_read::Page {
        hour: 0, ask: dataset::log_read::Ask { limit: 10, ..Default::default() }, total: 0, bounded: false,
        rows: Vec::new(), gaps: Vec::new(), light: None, cost: Default::default(),
    };
    let birth = Entry::Born(Birth { id: 1, cells, index: Vec::new(), children: Vec::new() });
    let gains = [(1, birth), (2, Entry::Dark(Dark::Gap("Missed hour".into()))), (3, Entry::Sight)]
        .into_iter().map(|(hour, entry)| (hour, Gain::Log { hour, entries: vec![entry] })).collect();
    let window = Window::new(Base::Log(Box::new(base)), 0, 3, gains);
    page.set_spawn(Some(Arc::new(|job| std::thread::spawn(job).join().unwrap())));
    for (hour, side, reason, rows) in [
        (1, WindowSide::Without("Log unavailable".into()), Some("Log unavailable"), 0),
        (2, WindowSide::Read(Slice { window: Arc::clone(&window), through: 2 }), Some("Missed hour"), 1),
        (3, WindowSide::Read(Slice { window, through: 3 }), None, 1),
    ] {
        let decision = page.engine().decide(page.hosted(0).source(), false);
        let decision = Decision { body: Body::Picture, now: Some(content.clone()), hour, at: hour, playback: Some(hour), ..decision };
        let host = page.hosted_mut(0);
        host.set_room(0);
        for (at, side) in sides.iter().enumerate() {
            host.beside(at, Sided { side: side.clone(), hour: Some(hour), next: None, refused: None });
        }
        host.beside_window(2, WindowSided { side, hour: Some(hour), refused: None });
        assert!(!host.apply(decision.clone()));
        assert!(host.apply(decision));
        assert_eq!(host.view().body(), &Body::Picture);
        assert_eq!(controls().diagnostic(host.panel()), reason.map(|why| ("production.construction-log", Arc::from(why), hour)));
        let model = host.panel().downcast_ref::<Panel<Breakdown>>().unwrap().model().unwrap();
        assert_eq!(model.spec.0.details.len(), rows);
    }
}

#[test]
fn air_factory_months_only_confirm_zero_when_the_whole_month_was_recorded() {
    use widget_core::date::first_hour_of_month;
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Bound, Fixed, Text, TextValue, Value};

    app_shell::install();
    let view = catalogue::view("military-factory-spending", "months").unwrap();
    let views::Program::TimeChart(chart) = view.program else { panic!("expected a spending chart") };
    let options = view.options([
        ("country".into(), views::OptionValue::Country(Some("AAA".into()))),
        ("scope".into(), views::OptionValue::Choice("air".into())),
    ]).unwrap();
    let first = first_hour_of_month(1942, 12).unwrap();
    let january = first_hour_of_month(1943, 1).unwrap();
    let hour = january + 24;
    let read = dataset::chart_read::Read::assembled(0, i64::from(first), Default::default(), BTreeMap::new(), first, hour);
    let window = views::Window::new(views::Base::Series(Box::new(read)), first, hour, vec![]);
    let slice = views::Slice { window, through: hour };
    let table = |index: usize| Table::new(view.reads[index].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let number = |n: i32| Cell::Value(Value::known(Fixed::from(n)));
    let mut holders = table(1);
    let mut holder = vec![Cell::Empty; holders.columns().len()];
    holder[holders.column("tag").unwrap()] = Cell::Text(TextValue::Known(Text::new("AAA").unwrap()));
    holder[holders.column("slot").unwrap()] = number(1);
    holder[holders.column("first").unwrap()] = number(first);
    holders.push(RowKey::new(format!("AAA#1@{first}")), holder).unwrap();
    let country = views::Side::Read(dataset::State::new(holders).into());
    let why = dataset::rows::reason("The first hour was only partly recorded");
    for amount in [Value::Zero, Value::partial(Fixed::ZERO, why.clone(), Bound::AtLeast), Value::NotRecorded(why)] {
        let complete = amount.is_zero();
        let mut totals = table(2);
        let mut month = vec![Cell::Empty; totals.columns().len()];
        month[totals.column("slot").unwrap()] = number(1);
        month[totals.column("month").unwrap()] = number(1942 * 12 + 11);
        month[totals.column("amount").unwrap()] = Cell::Value(amount.clone());
        totals.push(RowKey::from("s1/m23315/"), month).unwrap();
        let project = |table| {
            let sides = [country.clone(), views::Side::Read(dataset::State::new(table).into())];
            (chart.project)(&options, &slice, &views::Beside::new(view.beside(), &sides), hour).unwrap()
        };
        let model = project(totals.clone());
        let expected = if complete { "No Air Military Factory IC" } else { "No Air Military Factory IC Recorded" };
        assert_eq!(model.spec().empty.as_ref().unwrap().label(), expected);
        assert_eq!(model.spec().months.as_ref().unwrap().quiet.is_some(), complete);

        let mut next = vec![Cell::Empty; totals.columns().len()];
        next[totals.column("slot").unwrap()] = number(1);
        next[totals.column("month").unwrap()] = number(1943 * 12);
        next[totals.column("part").unwrap()] = Cell::Text(TextValue::Known(Text::new("new").unwrap()));
        next[totals.column("amount").unwrap()] = number(50);
        totals.push(RowKey::from("s1/m23316/new"), next).unwrap();
        let series = project(totals);
        let reading = series.answer(&RowKey::from("new"), january - 1);
        let Some(widget_time_chart::Answer::At { value, .. } | widget_time_chart::Answer::Listed { value, .. }) = reading else {
            panic!("expected a December reading, got {reading:?}");
        };
        assert_eq!(value, amount);
    }
}

#[test]
fn military_factory_ring_uses_recorded_ic_when_one_domain_is_missing() {
    use dataset::categories::{CATEGORY, CATEGORY_KEY, Category};
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Bound, Ctx, Family, Fixed, Text, TextValue, Value};
    use widget_heat::breakdown::{Breakdown, BreakdownState};

    app_shell::install();
    let view = catalogue::view("military-factory-spending", "ring").unwrap();
    let views::Program::Stamped(views::Stamped::Breakdown(project)) = view.program else { panic!("expected a spending ring") };
    let options = view.options([("country".into(), views::OptionValue::Country(Some("ZZA".into())))]).unwrap();
    let why = dataset::rows::reason("Missed hour at a load");
    let missing = Value::NotRecorded(why.clone());
    let partial = |n| Value::partial(Fixed::from(n), why.clone(), Bound::AtLeast);
    let spending = |whole: Value| {
        let mut table = Table::new(view.reads[0].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let text = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
        let mut add = |part: &str, parent: &str, amount: Value, category: Option<Category>| {
            let mut row = vec![Cell::Empty; table.columns().len()];
            for (column, value) in [("owner", "ZZA#7"), ("part", part), ("parent", parent), ("name", part)] {
                if !value.is_empty() {
                    row[table.column(column).unwrap()] = text(value);
                }
            }
            row[table.column("value").unwrap()] = Cell::Value(amount);
            if let Some(cat) = category {
                row[table.column(CATEGORY_KEY.key).unwrap()] = text(cat.token());
                row[table.column(CATEGORY.key).unwrap()] = text(cat.token());
            }
            let key = ["ZZA#7", parent, part].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("/");
            table.push(RowKey::new(key), row).unwrap();
        };
        add("", "", whole.clone(), None);
        if !whole.is_absent() && !whole.is_zero() {
            add("new", "", whole.clone(), None);
            let amount = |n| if whole.exact().is_some() { Value::known(Fixed::from(n)) } else { partial(n) };
            add("tank", "new", amount(80), Some(Category::Armor));
            add("rifle", "new", amount(20), Some(Category::Land));
        }
        dataset::State::new(table)
    };
    let build = |land, air| {
        let state = spending(land);
        let sides = [views::Side::Read(spending(air).into())];
        project(&options, &state, &state.population, &views::Beside::new(view.beside(), &sides), 0).unwrap()
    };
    let exact = Value::known(Fixed::from(100));
    assert_eq!(build(exact.clone(), Value::Zero).spec.0.whole, exact);
    assert_eq!(build(missing.clone(), missing.clone()).spec.0.whole, missing);
    for (scope, label) in [("air", "No Air Military Factory IC"), ("land", "No Land Military Factory IC"), ("all", "No Military Factory IC")] {
        let selected = view.options([
            ("country".into(), views::OptionValue::Country(Some("ZZA".into()))),
            ("scope".into(), views::OptionValue::Choice(scope.into())),
        ]).unwrap();
        let state = spending(Value::Zero);
        let sides = [views::Side::Read(spending(if scope == "all" { Value::Zero } else { exact.clone() }).into())];
        let empty = project(&selected, &state, &state.population, &views::Beside::new(view.beside(), &sides), 0).unwrap();
        assert_eq!(empty.spec.0.empty.as_ref().unwrap().label(), label);
    }
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    for model in [build(partial(100), missing.clone()), build(missing, exact)] {
        assert_eq!(model.spec.0.whole, partial(100));
        let body = scene_marks::Rect::from_size(0.0, 0.0, 440.0, 250.0);
        let layout = Breakdown::layout(&model, None, &BreakdownState::default(), body, &cx, None);
        assert_eq!(layout.level.parts.iter().map(|p| p.share).collect::<Vec<_>>(), [Some(0.8), Some(0.2)]);
    }
}

#[test]
fn a_country_ring_keeps_its_labels_beside_mixed_precision_ic_totals() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Bound, Ctx, Family, Fixed, Format, NumberFormat, Value};
    use widget_heat::breakdown::{Breakdown, BreakdownBuilder, BreakdownState, Form, Mark, Who};

    app_shell::install();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let amount = |n: i32| Value::known(Fixed::from(n));
    let partial = |n: i32| Value::partial(Fixed::from(n), dataset::rows::reason("Incomplete"), Bound::AtLeast);
    let mut ring = BreakdownBuilder::new(0, Form::Ring, "Used", Format::Number(NumberFormat::new(0)));
    ring.whole(partial(1_209_942)).unit("IC").legend(true);
    ring.part("construction", Who::plain("Construction"), partial(692_194));
    ring.child("construction", "new", Who::plain("New"), partial(692_194));
    ring.part("trade", Who::plain("Trade Imports"), amount(346_348));
    ring.part("consumer", Who::plain("Consumer Goods"), amount(158_700));
    ring.part("licence", Who::plain("Licence Imports"), amount(12_700));
    let model = ring.build().unwrap();
    let body = scene_marks::Rect::from_size(0.0, 0.0, 410.0, 260.0);
    let layout = Breakdown::layout(&model, None, &BreakdownState::default(), body, &cx, None);
    let list = layout.list.unwrap();
    assert_eq!(list.rows.len(), 4);
    for row in &list.rows {
        assert!(row.marks.iter().all(|m| !matches!(m, Mark::Text { text, .. } if text.glyphs.is_empty() || text.truncated)), "{:?}", row.piece);
    }
    let mut direct = model.into_model();
    direct.spec.0.legend = false;
    for rect in [body, scene_marks::Rect::from_size(0.0, 0.0, 900.0, 480.0)] {
        let layout = Breakdown::layout(&direct, None, &BreakdownState::default(), rect, &cx, None);
        for part in ["construction", "trade", "consumer", "licence"] {
            let drawn = |kind: &'static str| layout.picture.iter().any(|m| matches!(m, Mark::Text { key, .. } if *key == scene_marks::Key::of(("breakdown", kind, part))));
            assert!(drawn("share") && !drawn("arc label"), "{part} should show its percentage once beside the amount");
        }
    }
}

#[test]
fn equipment_losses_keep_ring_shares_when_a_merge_credits_equipment() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, Value};
    use widget_heat::breakdown::{Breakdown, BreakdownBuilder, BreakdownState, Form, Mark, Step, Who};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 560.0, 260.0);
    let amount = |n: i32| Value::known(Fixed::from(n));
    let layout = |total, hidden: &[std::sync::Arc<str>], path| {
        let mut ring = BreakdownBuilder::new(0, Form::Ring, "Lost", Format::Integer);
        ring.whole(amount(total)).unit("IC").hidden(hidden);
        ring.part("combat", Who::plain("In Combat"), amount(80));
        ring.child("combat", "tanks", Who::plain("Heavy Tank"), amount(60));
        ring.child("combat", "guns", Who::plain("Artillery"), amount(20));
        ring.part("attrition", Who::plain("By Attrition"), amount(20));
        ring.child("attrition", "tanks", Who::plain("Heavy Tank"), amount(15));
        ring.child("attrition", "guns", Who::plain("Artillery"), amount(10));
        ring.child("attrition", "credit", Who::plain("Credit"), amount(-5));
        ring.part("merge", Who::plain("Division Merges"), amount(-10));
        let model = ring.build().unwrap();
        let state = BreakdownState { path, ..Default::default() };
        Breakdown::layout(&model, None, &state, body, &cx, None)
    };
    let root = layout(90, &[], vec![]);
    assert_eq!(root.level.whole, amount(90));
    let combat = &root.level.parts[0];
    assert_eq!(combat.share, Some(0.8));
    assert_eq!(combat.own[0].share, Some(0.6));
    assert_eq!(combat.own[0].within, Some(0.75));
    assert_eq!(root.level.parts[1].share, Some(0.2));
    let tanks = &root.level.parts[1].own[0];
    assert_eq!(tanks.within, Some(0.6));
    assert_eq!(tanks.share, Some(0.12));
    assert_eq!(root.level.parts[2].share, None);
    for cause in ["combat", "attrition"] {
        assert!(root.picture.iter().any(|m| matches!(m, Mark::Text { key, .. } if *key == scene_marks::Key::of(("breakdown", "share", cause)))));
    }
    let filtered = layout(90, &["attrition".into()], vec![]);
    assert_eq!(filtered.level.whole, amount(70));
    assert_eq!(filtered.level.parts[0].share, Some(1.0));
    assert_eq!(filtered.level.parts[0].own[0].share, Some(0.75));
    let drilled = layout(90, &[], vec![Step::Row("combat".into())]);
    assert_eq!(drilled.level.parts[0].share, Some(0.75));
    let adjusted = layout(90, &[], vec![Step::Row("attrition".into())]);
    assert_eq!(adjusted.level.whole, amount(20));
    assert_eq!(adjusted.level.parts[0].share, Some(0.6));
    assert!(layout(80, &[], vec![]).level.base.is_none(), "a signed sum exceeding the total still has no valid base");
}

#[test]
fn expanded_ring_construction_keeps_ic_and_the_same_total_through_the_project_drill() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, Input, Nav, Value};
    use widget_heat::breakdown::{Breakdown, BreakdownBuilder, BreakdownState, Detail, DetailCell, DetailColumn, DetailRow, DetailTable, Form, Step, Who, child_key};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let amount = |n: i32| Value::known(Fixed::from(n));
    let mut ring = BreakdownBuilder::new(0, Form::Ring, "Used", Format::Integer);
    ring.whole(amount(750)).unit("IC");
    ring.part("construction", Who::plain("Construction"), amount(500));
    ring.child("construction", "new", Who::plain("New"), amount(400));
    let new = child_key("construction", "new");
    ring.child(&new, "a", Who::plain("Building A"), amount(300));
    ring.child(&new, "b", Who::plain("Building B"), amount(100));
    let building = child_key(&new, "a");
    ring.detail(Some(&building), Detail::Table(DetailTable {
        title: "Projects".into(), columns: ["Place", "IC", "Levels", "Factories"].map(|head| DetailColumn { head: head.into(), unit: None }).to_vec(),
        rows: (1..=50).map(|n| DetailRow {
            key: widget_core::RowKey::new(n.to_string()),
            cells: vec![DetailCell::Figure(amount(n)), DetailCell::Amount(amount(6)), DetailCell::Figure(amount(2)), DetailCell::Figure(amount(15))],
        }).collect(),
    }));
    ring.child("construction", "repair", Who::plain("Repair"), amount(100));
    ring.part("other", Who::plain("Other Uses"), amount(250));
    let mut model = ring.build().unwrap().into_model();
    let body = scene_marks::Rect::from_size(0.0, 0.0, 1200.0, 600.0);
    for form in [Form::Ring, Form::Parts, Form::Mosaic] {
        model.spec.0.form = form;
        let mut state = BreakdownState { every: true, ..Default::default() };
        let layout = |state: &BreakdownState| Breakdown::layout(&model, None, state, body, &cx, None);
        let root = layout(&state);
        assert_eq!(model.spec.0.unit.as_deref(), Some("IC"));
        assert_eq!(root.level.parts[0].share, Some(2.0 / 3.0));
        assert!(root.level.parts[0].drills);
        state.path.push(Step::Row("construction".into()));
        let costs = layout(&state);
        assert_eq!(costs.level.total(&model), &amount(750));
        assert_eq!(costs.level.whole, amount(500));
        assert_eq!(costs.level.parts[0].share, Some(0.8));
        state.path.push(Step::Row(new.as_str().into()));
        let buildings = layout(&state);
        assert_eq!(buildings.level.whole, amount(400));
        assert_eq!(buildings.level.parts[0].share, Some(0.75));
        assert_eq!(buildings.level.total(&model), &amount(750));
        state.path.push(Step::Row(building.as_str().into()));
        let projects = layout(&state);
        assert!(projects.level.parts.is_empty() && projects.dial.is_none());
        assert_eq!(projects.entries.len(), 50);
        for i in 0..4usize {
            let head = scene_marks::Key::of(("breakdown", "detail", "head")).child(i);
            assert!(projects.picture.iter().any(|mark| matches!(mark, widget_heat::breakdown::Mark::Text { key, .. } if *key == head)));
        }
        let first = &projects.entries[0].piece;
        assert!(Breakdown::tooltip(&model, &projects, first, None).is_none());
        let narrow = Breakdown::layout(&model, None, &state, scene_marks::Rect::from_size(0.0, 0.0, 160.0, 200.0), &cx, None);
        assert!(Breakdown::tooltip(&model, &narrow, first, None).is_some());
        let home = Input::Key { nav: Nav::Home, mods: Default::default(), time_ms: 0 };
        let (focused, _) = Breakdown::reduce(&model, &narrow, &state, &home, &cx);
        assert_eq!(Breakdown::pointed(&model, &focused, &narrow).as_ref(), Some(first));
        let second = narrow.entries[1].piece.clone();
        let rect = narrow.anchor(&second);
        let over = widget_core::Hit { target: second.clone(), rect, local: rect.centre() };
        let moved = Input::Move { at: rect.centre(), over: Some(over) };
        let (pointed, _) = Breakdown::reduce(&model, &narrow, &focused, &moved, &cx);
        assert_eq!(Breakdown::pointed(&model, &pointed, &narrow), Some(second));
        let end = Input::Key { nav: Nav::End, mods: Default::default(), time_ms: 0 };
        let (mut state, _) = Breakdown::reduce(&model, &projects, &state, &end, &cx);
        state.list.scroll.snap();
        let last = layout(&state).list.unwrap();
        assert!(last.scroll > 0.0);
        assert_eq!(last.rows.last().unwrap().piece, projects.entries[49].piece);
    }
}

#[test]
fn drilled_headers_single_named_loss_stays_visible_through_a_chain_of_categories() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, Value};
    use widget_heat::breakdown::{Breakdown, BreakdownBuilder, BreakdownState, Form, Mark, Who, child_key};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let amount = Value::known(Fixed::from(1200));
    let body = scene_marks::Rect::from_size(0.0, 0.0, 840.0, 500.0);
    for form in [Form::Ring, Form::Parts, Form::Mosaic] {
        let mut builder = BreakdownBuilder::new(0, form, "Lost", Format::Integer);
        builder.whole(amount.clone()).unit("Dockyard IC");
        builder.part("navy", Who::plain("Navy"), amount.clone());
        builder.child("navy", "sinkings", Who::plain("Sinkings"), amount.clone());
        builder.child(&child_key("navy", "sinkings"), "convoys", Who::plain("Convoys"), amount.clone());
        let model = builder.build().unwrap();
        let layout = Breakdown::layout(&model, None, &BreakdownState::default(), body, &cx, None);
        assert_eq!(layout.level.parts.len(), 1);
        assert!(layout.picture.iter().any(|mark| matches!(mark, Mark::Said { name, value, .. } if name.ends_with("Convoys") && value.contains("Dockyard IC"))));
    }

    let mut builder = BreakdownBuilder::new(0, Form::Ring, "Lost", Format::Integer);
    builder.whole(Value::known(Fixed::from(2400))).unit("IC");
    builder.part("combat", Who::plain("Combat"), amount.clone());
    builder.part("destruction-garrison", Who::plain("Resistance Attacks On Garrisons"), amount.clone());
    builder.child("destruction-garrison", "rifles", Who::plain("Infantry Equipment"), amount.clone());
    builder.child(&child_key("destruction-garrison", "rifles"), "design", Who::plain("Rifle Design"), amount.clone());
    let model = builder.build().unwrap();
    let pinned = Breakdown::rooted(&BreakdownState::default(), &["r:destruction-garrison".into(), "n:Resistance Attacks On Garrisons".into()]);
    let layout = Breakdown::layout(&model, None, &pinned, body, &cx, None);
    assert!(layout.missing_root.is_none());
    assert_eq!(layout.level.whole, amount);
    assert_eq!(layout.level.parts.len(), 1);
    assert!(layout.picture.iter().any(|mark| matches!(mark, Mark::Said { name, .. } if name.ends_with("Rifle Design"))));
}

#[test]
fn army_casualties_keep_the_combat_log_total_and_drill_only_into_the_selected_year() {
    use dataset::log::Occurrence;
    use dataset::log_read::{Page, Row};
    use widget_core::date::first_hour_of_month;
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Bound, Fixed, Text, TextValue, Value};
    use widget_table::{FlagList, TableCell};

    app_shell::install();
    let view = catalogue::view("army-casualties", "default").unwrap();
    let views::Program::Table(project) = view.program else { panic!("expected the campaign casualty table") };
    let table = |i: usize| Table::new(view.reads[i].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let word = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
    let number = |n: i32| Cell::Value(Value::known(Fixed::from(n)));
    let start = first_hour_of_month(1942, 11).unwrap();
    let jan = first_hour_of_month(1943, 1).unwrap();
    let hour = jan + 24;
    let mut holders = table(1);
    for (slot, tag) in [(1, "AAA"), (2, "BBB"), (3, "CCC")] {
        let mut row = vec![Cell::Empty; holders.columns().len()];
        for (key, value) in [("tag", word(tag)), ("name", word(tag)), ("slot", number(slot)), ("first", number(start))] {
            row[holders.column(key).unwrap()] = value;
        }
        holders.push(RowKey::new(format!("{tag}#{slot}@{start}")), row).unwrap();
    }
    let sides = [views::Side::Read(dataset::State::new(holders).into())];
    let log = table(2);
    let mut cells = vec![Cell::Empty; log.columns().len()];
    cells[log.column("date").unwrap()] = Cell::Int(i64::from(jan - 1));
    cells[log.column("attackers").unwrap()] = word("2,3");
    cells[log.column("defenders").unwrap()] = word("1");
    let occurrence = Occurrence { id: 1, born: jan, index: vec![], cells, children: vec![], amended: None };
    let page = Page {
        hour, ask: Default::default(), total: 1, bounded: false,
        rows: vec![Row { position: 0, occurrence }], gaps: vec![], light: None, cost: Default::default(),
    };
    let window = views::Window::new(views::Base::Log(Box::new(page)), start, hour, vec![]);
    let windows = [views::WindowSide::Read(views::Slice { window, through: hour })];
    let beside = views::Beside::with_windows(&view.reads[1..2], &sides, &view.reads[2..], &windows);
    let add_loss = |losses: &mut Table, month, cause: Option<&str>, amount| {
        let mut row = vec![Cell::Empty; losses.columns().len()];
        row[losses.column("slot").unwrap()] = number(1);
        row[losses.column("month").unwrap()] = number(month);
        row[losses.column("part").unwrap()] = cause.map_or(Cell::Empty, word);
        row[losses.column("amount").unwrap()] = Cell::Value(amount);
        losses.push(RowKey::new(format!("{month}/{}", cause.unwrap_or_default())), row).unwrap();
    };
    let mut losses = table(0);
    let december = 1942 * 12 + 11;
    for (month, cause, amount) in [(december - 1, "ground", 25), (december, "ground", 70), (december, "air", 5), (december + 1, "air", 20)] {
        add_loss(&mut losses, month, Some(cause), Value::known(Fixed::from(amount)));
    }
    let options = view.options([("country".into(), views::OptionValue::Country(Some("AAA".into())))]).unwrap();
    let read = |state: &dataset::State, options: &views::Options| project(options, state, &state.population, &beside, hour).unwrap();
    let state = dataset::State::new(losses.clone());
    let campaign = read(&state, &options);
    let summary = campaign.spec().summary.as_ref().unwrap();
    assert_eq!(summary.total.exact(), Some(Fixed::from(120)));
    assert_eq!((summary.first, summary.last), (start, hour));
    let into = campaign.row_drill(0).unwrap();
    let drilled = options.drilled(Some(views::Drilled { path: into.ids.clone(), root: 0, label: None }));
    let year = read(&state, &drilled);
    let summary = year.spec().summary.as_ref().unwrap();
    assert_eq!((summary.first, summary.last), (start, jan - 1));
    assert_eq!(summary.total.exact(), Some(Fixed::from(100)));
    assert_eq!(year.len(), 2);
    assert!(year.row_drill(1).is_none());
    assert_eq!(year.rows().cell(1, year.column("lost").unwrap()).value().unwrap().exact(), Some(Fixed::from(75)));
    let TableCell::Flags(FlagList::Listed(flags, _)) = year.rows().cell(1, year.column("opponents").unwrap()) else { panic!("expected recorded opponents") };
    assert_eq!(flags.len(), 2);
    assert!(flags.iter().all(|flag| flag.note.as_ref().unwrap().as_str() == "1 recorded battle"));

    add_loss(&mut losses, december - 2, None, Value::NotRecorded(dataset::rows::reason("No combat log")));
    let partial = read(&dataset::State::new(losses), &drilled);
    assert!(partial.rows().cell(0, partial.column("lost").unwrap()).value().unwrap().measured().is_none());
    assert_eq!(partial.spec().summary.as_ref().unwrap().total, Value::partial(Fixed::from(100), dataset::rows::reason("No combat log"), Bound::AtLeast));

    let why = dataset::rows::reason("Only battles involving players were recorded");
    let lower_bound = |n| Value::partial(Fixed::from(n), why.clone(), Bound::AtLeast);
    let mut incomplete = table(0);
    add_loss(&mut incomplete, december - 1, None, Value::NotRecorded(why.clone()));
    for (cause, count) in [("ground", 100), ("air", 0), ("navy", 0)] {
        add_loss(&mut incomplete, december, Some(cause), lower_bound(count));
    }
    let state = dataset::State::new(incomplete);
    let campaign = read(&state, &options);
    assert_eq!(campaign.spec().summary.as_ref().unwrap().total, lower_bound(100));
    assert_eq!(campaign.rows().cell(0, campaign.column("lost").unwrap()).value(), Some(&lower_bound(100)));
    let model = read(&state, &drilled);
    let summary = model.spec().summary.as_ref().unwrap();
    assert_eq!(summary.total, lower_bound(100));
    assert_eq!(summary.parts[1].value, Value::NotRecorded(why.clone()));
    let column = model.column("lost").unwrap();
    assert_eq!(model.rows().cell(0, column).value(), Some(&Value::NotRecorded(why.clone())));
    let TableCell::Figure(lost) = model.rows().cell(1, column) else { panic!("expected casualties") };
    assert_eq!(lost.value, lower_bound(100));
    assert_eq!(lost.split[0].share, Fixed::from(1));
    assert_eq!(model.rows().cell(1, model.column("share").unwrap()).value(), Some(&Value::partial(Fixed::from(1), why, Bound::Partial)));

    let mut quiet = table(0);
    add_loss(&mut quiet, december - 1, None, Value::Zero);
    let model = read(&dataset::State::new(quiet), &drilled);
    assert!(matches!(model.rows().cell(0, model.column("share").unwrap()).value(), Some(Value::NotApplicable(_))));
}

#[test]
fn yearly_loss_bars_keep_recorded_months_and_mark_incomplete_totals() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, Input, Intent, Nav, Value, date::first_hour_of_month, model::Paint};
    use widget_time_chart::{ChartState, ChartTarget, Darkness, TimeChart, TimeChartBuilder, Who};

    let hour = |year, month| first_hour_of_month(year, month).unwrap();
    let mut builder = TimeChartBuilder::stacked(hour(1939, 1), hour(1943, 1) - 1, "Losses", Format::Integer);
    builder.months(true).by_year(true);
    builder.gap(hour(1941, 5), Some(hour(1941, 6) - 1), Darkness::Gap, "Recording interrupted");
    let missing = Value::NotRecorded("No combat log".into());
    for (i, name) in ["Ground", "Air"].into_iter().enumerate() {
        let mut line = builder.line(name, Who::named(name, Paint::Series(i as u8)));
        for year in 1939..=1942 {
            for month in 1..=12 {
                let value = match (year, month, name) {
                    (1939, 1, "Ground") => Value::known(Fixed::from(30_000)),
                    (1939, 3, "Ground") => Value::known(Fixed::from(6_182)),
                    (1939 | 1940, _, _) => missing.clone(),
                    (1941, 1, "Air") => Value::known(Fixed::from(45)),
                    (1941, 5, _) => continue,
                    _ => Value::Zero,
                };
                line = line.reading(hour(year, month), value);
            }
        }
    }
    let model = builder.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 560.0, 310.0);
    let layout = |drill| TimeChart::layout(&model, None, &ChartState { drill, ..Default::default() }, body, &cx, None);
    let years = layout(None);
    let bars = years.months.as_ref().unwrap();
    assert_eq!(bars.totals.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["36,182+", "45+", "0"]);
    assert_eq!(bars.cols[0].extent().1, 36_182.0);
    assert!(!bars.cols[1].drawn());
    assert!(bars.cols[2].lower_bound());
    assert!(bars.cols[3].total().unwrap().is_zero());
    let key = |nav| Input::Key { nav, mods: Default::default(), time_ms: 0 };
    let (home, spoken) = TimeChart::reduce(&model, &years, &ChartState::default(), &key(Nav::Home), &cx);
    assert!(matches!(spoken.as_slice(), [Intent::Announce(text)] if text == "Total, 1939: 36,182 or more"));
    let (_, spoken) = TimeChart::reduce(&model, &years, &home, &key(Nav::Down), &cx);
    assert!(matches!(spoken.as_slice(), [Intent::Announce(text)] if text == "Ground, 1939: 36,182 or more"));
    let zoom = ChartState { zoom: Some(widget_time_chart::Zoom::Window(hour(1939, 1), hour(1942, 1) - 1)), ..Default::default() };
    let zoomed = TimeChart::layout(&model, None, &zoom, body, &cx, None);
    let (_, spoken) = TimeChart::reduce(&model, &zoomed, &zoom, &key(Nav::End), &cx);
    assert!(matches!(spoken.as_slice(), [Intent::Announce(text)] if text == "Total, 1941: 45 or more"));
    let tip = widget_time_chart::tooltip(&model, &years, &ChartTarget::Hour(hour(1939, 12))).unwrap().lines();
    for label in ["Total", "Ground"] {
        assert_eq!(tip.iter().find(|row| row.label == label).unwrap().figure(), Some("36,182+"));
    }
    let tip = widget_time_chart::tooltip(&model, &years, &ChartTarget::Hour(hour(1941, 12))).unwrap().lines();
    assert!(tip.iter().all(|row| row.label != "Ground"));
    assert_eq!(tip.iter().find(|row| row.label == "Air").unwrap().figure(), Some("45+"));
    let months = layout(Some(1939)).months.unwrap();
    assert_eq!(months.cols[0].parts[0].value.exact(), Some(Fixed::from(30_000)));
    assert!(months.cols[0].lower_bound());
    assert!(!months.cols[1].drawn());
    assert!(months.cols[2].drawn());
    assert!(layout(Some(1941)).months.unwrap().cols[4].dark.is_some());

    let mut quiet = TimeChartBuilder::stacked(hour(1939, 1), hour(1940, 1) - 1, "Losses", Format::Integer);
    quiet.months(true).by_year(true).quiet_months(bars.cols[0].month, bars.cols[0].last);
    let quiet = quiet.build().unwrap();
    let empty = TimeChart::layout(&quiet, None, &ChartState::default(), body, &cx, None);
    let (_, spoken) = TimeChart::reduce(&quiet, &empty, &ChartState::default(), &key(Nav::Home), &cx);
    assert!(spoken.is_empty());

    let mut single = TimeChartBuilder::stacked(hour(1939, 1), hour(1940, 2), "Losses", Format::Integer);
    single.months(true).by_year(true);
    single.line("Ground", Who::named("Ground", Paint::Series(0)))
        .reading(hour(1939, 1), Value::known(Fixed::from(10)))
        .reading(hour(1940, 1), Value::Zero)
        .reading(hour(1940, 2), missing);
    let single = single.build().unwrap();
    let years = TimeChart::layout(&single, None, &ChartState::default(), body, &cx, None);
    let tip = widget_time_chart::tooltip(&single, &years, &ChartTarget::Hour(hour(1940, 2))).unwrap().lines();
    assert_eq!(tip.iter().find(|row| row.label == "Total").unwrap().figure(), Some("0+"));
}

#[test]
fn drilled_headers_months_use_a_fresh_scale_for_each_selected_year() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, Value, date::first_hour_of_month, model::Paint};
    use widget_time_chart::{ChartState, TimeChart, TimeChartBuilder, Who};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let hour = |year, month| first_hour_of_month(year, month).unwrap();
    let mut builder = TimeChartBuilder::stacked(hour(1938, 1), hour(1940, 1), "Losses", Format::Integer);
    builder.months(true).by_year(true);
    let mut line = builder.line("army", Who::named("Army", Paint::Series(0)));
    for year in [1938, 1939] {
        for month in 1..=12 {
            line = line.reading(hour(year, month), Value::known(Fixed::from(if year == 1938 { 10 } else { 300 })));
        }
    }
    line.reading(hour(1940, 1), Value::known(Fixed::from(42)));
    let model = builder.build().unwrap();
    let body = scene_marks::Rect::from_size(0.0, 0.0, 840.0, 500.0);
    let layout = |drill| TimeChart::layout(&model, None, &ChartState { drill, ..Default::default() }, body, &cx, None);
    let years = layout(None);
    let months = years.months.as_ref().unwrap();
    assert!(months.cols.last().unwrap().open);
    assert_eq!(months.slot_title(months.slots.last().unwrap()), "1940");
    assert_eq!(months.totals.last().unwrap().text, "42");
    let annual = years.domain;
    let quiet = layout(Some(1938)).domain;
    assert!(quiet.target.1 < annual.target.1);
    assert_ne!(quiet.key, annual.key);
    assert_ne!(quiet.key, layout(Some(1939)).domain.key);
}

#[test]
fn expanded_ring_detail_keeps_its_target_and_shows_both_shares_in_place() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, Out, Value};
    use widget_heat::breakdown::{self, Breakdown, BreakdownBuilder, BreakdownLayout, BreakdownState, Form, Mark, Who};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let amount = |n: i32| Value::known(Fixed::from(n));
    let mut ring = BreakdownBuilder::new(0, Form::Ring, "Lost", Format::Integer);
    ring.whole(amount(100)).unit("IC").count_label("Units").per_unit("Average Production Cost").legend(true);
    ring.part("army", Who::plain("Army"), amount(80));
    ring.child("army", "armor", Who::plain("Armor"), amount(60)).count(amount(10));
    let long_name = "Workshop & Survey Equipment";
    ring.child("army", "support", Who::plain(long_name), amount(20));
    ring.part("navy", Who::plain("Navy"), amount(20));
    let model = ring.build().unwrap();
    let mut state = BreakdownState::default();
    let compact = Breakdown::layout(&model, None, &state, scene_marks::Rect::from_size(0.0, 0.0, 354.0, 260.0), &cx, None);
    let list = compact.list.as_ref().unwrap();
    let wrapped = list.rows.iter().find(|row| row.marks.iter().any(|m| matches!(m, Mark::Said { name, .. } if name == long_name))).unwrap();
    assert!(wrapped.height > styles.breakdown.sub_row_height);
    assert!(wrapped.marks.iter().all(|m| !matches!(m, Mark::Text { text, .. } if text.truncated)));
    assert!(list.extent <= list.rect.height());
    Breakdown::expanded(&mut state, true);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 1200.0, 600.0);
    let layout = Breakdown::layout(&model, None, &state, body, &cx, None);
    let army = &layout.level.parts[0];
    let armor = &army.own[0].piece;
    let targets = |l: &BreakdownLayout| l.picture.iter().filter_map(|mark| match mark {
        Mark::SectorHit { radii, angles, gap, .. } => Some((*radii, *angles, *gap)),
        _ => None,
    }).collect::<Vec<_>>();
    let hits = targets(&layout);
    let ((inner, boundary), _, _) = hits[0];
    let ((start, outer), (a, b), gap) = hits[1];
    assert_eq!(start, boundary);
    assert_eq!(gap, 0.0);
    assert!(outer - start >= (boundary - inner) / 2.0);
    assert!(((b - a) / std::f32::consts::TAU - 0.6).abs() < 0.0001);
    state.list.hover = Some(armor.clone());
    let hovered = Breakdown::layout(&model, None, &state, body, &cx, None);
    assert_eq!(hits, targets(&hovered));
    let tip = Breakdown::tooltip(&model, &hovered, armor, None).unwrap();
    assert!(!tip.adds(), "{:?}", tip.lines());
    let mut out = Out::new();
    Breakdown::marks(&model, &hovered, &state, &cx, &mut out);
    let sectors: Vec<_> = out.picture().eased.iter().filter(|e| e.enter.is_some()).collect();
    assert_eq!(sectors.len(), hits.len());
    assert!(sectors[1].to.to[1] > outer);
    assert_eq!(sectors[2].to.to[1], outer);
    assert!(sectors[2].shade.to < sectors[1].shade.to);
    state.path = breakdown::drill_to(&model, &hovered, &state, &army.piece).unwrap();
    let drilled = Breakdown::layout(&model, None, &state, body, &cx, None);
    assert_eq!(&drilled.level.parts[0].piece, armor);
    let mut into = Out::new();
    Breakdown::marks(&model, &drilled, &state, &cx, &mut into);
    let (before, from) = out.finish();
    let (after, to) = into.finish();
    let mut scene = scene_marks::Scene::new();
    let mut pose = widget_core::Pose::new();
    let still = widget_core::Clock::still(0.0);
    scene.reconcile(before, scene_marks::Fades::NONE);
    pose.apply(&from, &still, &tokens, &mut scene);
    scene.reconcile(after, scene_marks::Fades::NONE);
    let frame = widget_core::Clock { reset: false, dt: 1.0 / 60.0, ..still };
    pose.apply(&to, &frame, &tokens, &mut scene);
    assert!(scene.draw_iter().any(|(_, slot)| slot.nudge[0] > 0.0 && slot.nudge[1] < 0.0));
    let angle_remaining = |scene: &scene_marks::Scene| scene.draw_iter().map(|(_, slot)| slot.nudge[3].abs()).fold(0.0_f32, f32::max);
    let opening = angle_remaining(&scene);
    assert!((opening - std::f32::consts::TAU * 0.2).abs() < 0.001);
    pose.apply(&to, &frame, &tokens, &mut scene);
    assert!(angle_remaining(&scene) > 0.0 && angle_remaining(&scene) < opening);
    pose.apply(&to, &widget_core::Clock { reduced: true, ..frame }, &tokens, &mut scene);
    assert!(scene.draw_iter().all(|(_, slot)| slot.nudge == [0.0; 4]));
    let back = breakdown::back(&state);
    assert!(back.list.hover.is_none());
    let restored = Breakdown::layout(&model, None, &back, body, &cx, None);
    assert_eq!(hits, targets(&restored));
}

#[test]
fn hovering_a_ring_slice_opens_a_card_only_for_what_the_ring_does_not_show() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, Value};
    use widget_heat::breakdown::{Breakdown, BreakdownBuilder, BreakdownState, Form, Who};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let amount = |n: i32| Value::known(Fixed::from(n));
    let mut ring = BreakdownBuilder::new(1, Form::Ring, "PP Spent", Format::Integer);
    ring.whole(amount(4629)).unit("PP");
    ring.part("daily", Who::plain("Daily Costs"), amount(1887));
    ring.child("daily", "cost", Who::plain("Daily Political Power Cost"), amount(1887));
    ring.part("advisors", Who::plain("Advisors"), amount(2742));
    ring.child("advisors", "long", Who::plain("Captains Of Industry"), amount(1700));
    ring.child("advisors", "other", Who::plain("Silent Workhorse"), amount(1042));
    let model = ring.build().unwrap();
    let body = scene_marks::Rect::from_size(0.0, 0.0, 450.0, 300.0);
    let hovered = |piece: &widget_heat::breakdown::Piece| {
        let mut state = BreakdownState::default();
        state.list.hover = Some(piece.clone());
        let layout = Breakdown::layout(&model, None, &state, body, &cx, None);
        Breakdown::tooltip(&model, &layout, piece, None).unwrap()
    };
    let still = Breakdown::layout(&model, None, &BreakdownState::default(), body, &cx, None);
    let part = |name: &str| still.level.parts.iter().find(|part| part.name == name).unwrap();
    let daily = part("Daily Costs");
    assert_eq!(daily.full, "Daily Costs", "a slice is not also named after the only part inside it");
    let card = hovered(&daily.piece);
    assert!(!card.adds(), "the ring already names the slice and gives its amount and share: {:?} {:?}", card.title, card.lines());
    for inner in &part("Advisors").own {
        let card = hovered(&inner.piece);
        assert!(card.title_seen, "the ring names {}", inner.name);
        assert!(card.lines().iter().all(|row| row.label != "PP Spent"), "and gives its amount: {:?}", card.lines());
    }
}

#[test]
fn a_ring_slices_card_stays_out_of_the_middle_of_the_ring_and_in_the_window() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, Value};
    use widget_heat::breakdown::{Breakdown, BreakdownBuilder, BreakdownState, Form, Who};

    app_shell::install();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let amount = |n: i32| Value::known(Fixed::from(n));
    let mut ring = BreakdownBuilder::new(1, Form::Ring, "IC Spent", Format::Integer);
    ring.whole(amount(900)).unit("IC");
    for (part, children) in [("Trade Imports", 0), ("Consumer Goods", 2), ("Construction", 7)] {
        ring.part(part, Who::plain(part), amount(300));
        for i in 0..children {
            ring.child(part, &format!("{i}"), Who::plain(&format!("Civilian Factories {i}")), amount(300 / children));
        }
    }
    let model = ring.build().unwrap();
    let (width, height) = (450.0, 300.0);
    let layout = Breakdown::layout(&model, None, &BreakdownState::default(), scene_marks::Rect::from_size(0.0, 0.0, width, height), &cx, None);
    let slices: Vec<_> = layout.level.parts.iter().flat_map(|part| std::iter::once(part).chain(part.own.iter())).map(|slice| slice.piece.clone()).collect();
    let dial = layout.dial.unwrap();
    let kit = app_shell::components::Kit::new(&tokens, &styles, true);
    let ctx = egui::Context::default();
    ctx.set_fonts(app_shell::style::fonts());
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 460.0));
    let shown = |r: scene_marks::Rect, at: egui::Vec2| egui::Rect::from_min_max(egui::pos2(r.x0, r.y0), egui::pos2(r.x1, r.y1)).translate(at);
    let (mut cards, mut named) = (0, 0);
    for at in [egui::Vec2::ZERO, egui::vec2(250.0, 0.0), egui::vec2(0.0, 160.0), egui::vec2(250.0, 160.0), egui::vec2(125.0, 80.0)] {
        for piece in &slices {
            let tip = Breakdown::tooltip(&model, &layout, piece, None).unwrap();
            if !tip.adds() {
                continue;
            }
            let hole = shown(tip.hole.expect("a ring says where its middle is"), at);
            let place = app_shell::components::CardPlace { anchor: shown(tip.anchor, at), within: egui::Rect::from_min_size(at.to_pos2(), egui::vec2(width, height)), hole: Some(hole), label: tip.label.map(|label| shown(label, at)) };
            for turn in 0..24_u8 {
                let reach = hole.width().midpoint(dial.width()) / 2.0;
                let pointer = hole.center() + egui::Vec2::angled(f32::from(turn) * std::f32::consts::TAU / 24.0) * reach;
                let id = egui::Id::new(("ring card", cards));
                for _ in 0..3 {
                    let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(window), ..Default::default() }, |ui| app_shell::components::tooltip(ui.ctx(), &kit, id, &tip, place, Some(pointer)));
                    output.textures_delta.clear();
                }
                let card = ctx.memory(|memory| memory.area_rect(id)).expect("the card is drawn");
                let covered = card.intersect(hole);
                assert!(!covered.is_positive(), "{} at {at:?} turn {turn}: {card:?} covers the middle {hole:?}", tip.title);
                assert!(window.contains_rect(card), "{} at {at:?} turn {turn}: {card:?} leaves the window", tip.title);
                assert!(!card.contains(pointer), "{} at {at:?} turn {turn}: {card:?} is under the pointer {pointer:?}", tip.title);
                cards += 1;
                named += u32::from(place.label.is_none_or(|label| !card.intersect(label).is_positive()));
            }
        }
    }
    assert!(cards > 1000, "{cards}");
    assert_eq!(named, cards, "and the slice's own label stays in view");
}

#[test]
fn expanded_ring_restores_its_scale_after_a_dense_drill_down() {
    use scene_marks::{Fades, Point};
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::natural::Plate;
    use widget_core::panel::PanelView;
    use widget_core::{Body, Button, Clock, Ctx, Fixed, Format, FrameContent, FrameControl, Panel, Subject, Target, Value};
    use widget_heat::breakdown::{self, Breakdown, BreakdownBuilder, Form, Who};

    app_shell::install();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let amount = |n: i32| Value::known(Fixed::from(n));
    let mut ring = BreakdownBuilder::new(0, Form::Ring, "Lost", Format::Integer);
    ring.whole(amount(100)).legend(true);
    ring.part("army", Who::plain("Army"), amount(80));
    ring.child("army", "armor", Who::plain("Armor"), amount(60));
    let armor = breakdown::child_key("army", "armor");
    for i in 0..20 {
        let name = format!("Heavy Tank Destroyer Production Variant {i}");
        ring.child(&armor, &i.to_string(), Who::plain(&name), amount(3));
    }
    ring.child("army", "support", Who::plain("Support"), amount(20));
    ring.part("navy", Who::plain("Navy"), amount(20));
    let model = ring.build().unwrap();
    let subject = Subject { subject: "Equipment Losses".into(), things: "Equipment".into(), loading_label: None, pinned: false };
    let mut panel = Panel::<Breakdown>::new(FrameContent { title: subject.subject.clone(), ..Default::default() }, subject, (1200.0, 650.0));
    panel.set_model(model.clone(), None);
    panel.set_body(Body::Picture);
    panel.set_plate(Some(Plate::Whole));
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    let overview = panel.layout().unwrap();
    let height = overview.entries[0].span.1;
    let mut into = panel.state().clone();
    into.path = breakdown::drill_to(&model, overview, &into, &overview.level.parts[0].piece).unwrap();
    panel.set_state(into);
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    let army = panel.layout().unwrap();
    let army_rows: Vec<_> = army.entries.iter().map(|row| row.span).collect();
    let mut into = panel.state().clone();
    into.path = breakdown::drill_to(&model, army, &into, &army.level.parts[0].piece).unwrap();
    panel.set_state(into);
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    assert!(panel.layout().unwrap().entries[0].span.1 < height);
    for depth in [1, 0] {
        let layout = panel.layout().unwrap();
        let centre = layout.dial.unwrap().centre();
        let disc = layout.centre_back.unwrap();
        let inner = layout.picture.iter().find_map(|m| match m {
            breakdown::Mark::SectorHit { radii, .. } => Some(radii.0),
            _ => None,
        }).unwrap();
        assert!((disc.width() - inner * 2.0).abs() < 0.001);
        let point = |x: f32, y: f32| Point::new(centre.x + inner * x, centre.y + inner * y);
        for at in [centre, point(0.98, 0.0), point(-0.95, 0.0), point(0.0, -0.98), point(0.0, 0.98)] {
            assert_eq!(panel.over(at), Some(Target::Frame(FrameControl::Back)));
        }
        assert!(matches!(panel.over(point(0.78, 0.78)), Some(Target::Body(_))), "the corner belongs to a slice");
        let at = point(-0.6, 0.55);
        panel.pointer_move(&cx, at);
        panel.rebuild(&cx, Fades::NONE);
        assert_eq!(panel.layout().unwrap().centre_back, Some(disc));
        panel.press(&cx, at, Button::Primary);
        panel.release(&cx, at, Button::Primary);
        panel.rebuild(&cx, Fades::NONE);
        panel.pose(&cx, &Clock::still(0.0));
        assert_eq!(panel.state().path.len(), depth);
        if depth == 1 {
            let restored: Vec<_> = panel.layout().unwrap().entries.iter().map(|row| row.span).collect();
            assert_eq!(restored, army_rows);
        }
    }
    assert!(panel.layout().unwrap().centre_back.is_none());
    assert_eq!(panel.layout().unwrap().entries[0].span.1, height);
}

#[test]
fn drilled_headers_keep_the_measure_readable_when_it_fits() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::Ctx;
    use widget_core::frame::{Drill, FrameContent, Look};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let content = FrameContent {
        title: "Equipment Losses".into(),
        measure: Some("Land & Air".into()),
        back: Some(Drill { title: Some("Armored Vehicles Losses".into()), path: vec!["Armored Vehicles".into()], parent: None, suffix: String::new() }),
        ..Default::default()
    };
    let wide = widget_frame::layout(&content, 1200.0, 600.0, false, &cx);
    let Look::Chip { text: Some(label), .. } = wide.measure.unwrap().look else { panic!("missing measure") };
    assert!(!label.truncated);
    let narrow = widget_frame::layout(&content, 320.0, 240.0, false, &cx);
    let (left, title) = narrow.title.unwrap();
    assert!(left + title.width <= narrow.measure.unwrap().rect.x0);
}

#[test]
fn one_country_production_counts_new_units_and_separates_rework_costs() {
    use app_shell::catalogue;
    use app_state::layout::OptionValue;
    use dataset::categories::{CATEGORY_ART, CATEGORY_KEY, Category};
    use game_model::production_detail::{DesignRow, PURPOSE_CONVERTED, PURPOSE_NEW, PURPOSE_REFIT, encode_design_rows};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Fixed, Text, TextValue, Value};
    use widget_models::breakdown::col;

    let view = |kind: &str| catalogue::find(&ViewRef { kind: kind.into(), view: "country".into() }).unwrap();
    let schema = view("equipment-produced").reads[0].dataset.columns;
    let mut table = Table::new(schema.iter().map(|c| Column::new(c.key, c.label)).collect());
    let named = |name: &str| Cell::Text(TextValue::Known(Text::new(name).unwrap()));
    for (holder, flags) in [("C/AAA#1", 3), ("C/BBB#2", 3), ("C/CCC#3", 7)] {
        let mut row = vec![Cell::Empty; schema.len()];
        row[table.column("flags").unwrap()] = Cell::Value(Value::known(Fixed::from(flags)));
        table.push(RowKey::from(holder), row).unwrap();
    }
    let line = |purpose, units, cost: i64| DesignRow { purpose, units, spent: Some(cost * 100_000), ..DesignRow::default() };
    let mut add = |key: &str, category: Category, archetype: &str, lines: &[DesignRow]| {
        let mut row = vec![Cell::Empty; schema.len()];
        row[table.column(CATEGORY_KEY.key).unwrap()] = named(category.token());
        row[table.column(CATEGORY_ART.key).unwrap()] = Cell::Art(dataset::art::sprite("category", category.token()));
        row[table.column("type-key").unwrap()] = named(archetype);
        row[table.column("type-name").unwrap()] = named(category.token());
        row[table.column(dataset::NAME.key).unwrap()] = named(key);
        row[table.column(dataset::ART.key).unwrap()] = Cell::Art(dataset::art::sprite("design", "Design"));
        row[table.column("payload").unwrap()] = named(&encode_design_rows(lines));
        table.push(RowKey::from(key), row).unwrap();
    };
    add("M/AAA#1/d:1", Category::Armor, "tank", &[line(PURPOSE_NEW, 4, 40), line(PURPOSE_CONVERTED, 2, 7)]);
    add("M/AAA#1/d:2", Category::Armor, "tank", &[line(PURPOSE_NEW, 6, 60)]);
    add("M/AAA#1/d:3", Category::Air, "wing", &[line(PURPOSE_NEW, 3, 15)]);
    add("M/AAA#1/d:4", Category::ScreenShips, "hull", &[line(PURPOSE_NEW, 1, 100), line(PURPOSE_REFIT, 3, 20)]);
    add("M/BBB#2/d:5", Category::Armor, "tank", &[line(PURPOSE_NEW, 500, 5000)]);
    let state = dataset::State::new(table);
    let mut types = Table::new(vec![Column::new("type-key", "Type"), Column::new(dataset::ART.key, "Art")]);
    for (token, key) in ["wing", "tank", "hull"].into_iter().enumerate() {
        types.push(RowKey::new(format!("t#{token}")), vec![named(key), Cell::Art(dataset::art::sprite(key, key))]).unwrap();
    }
    let sides = [views::Side::Read(dataset::State::new(types).into())];
    let ring = catalogue::find(&ViewRef { kind: "equipment-produced".into(), view: "ring".into() }).unwrap();
    let views::Program::Stamped(views::Stamped::Breakdown(project_ring)) = ring.program else { panic!("expected a production ring") };
    let ring_for = |tag: &str, scope: &str| {
        let options = catalogue::options(ring, &BTreeMap::from([
            ("country".into(), OptionValue::Country(Some(tag.into()))),
            ("scope".into(), OptionValue::Choice(scope.into())),
        ])).unwrap();
        project_ring(&options, &state, &state.population, &views::Beside::new(ring.beside(), &sides), 0).unwrap()
    };
    for (scope, total, figures) in [
        ("air", 15, vec![(15, 3), (15, 3)]),
        ("land", 107, vec![(107, 10), (47, 4), (60, 6)]),
    ] {
        let model = ring_for("AAA", scope);
        assert_eq!(model.spec.0.whole.exact(), Some(Fixed::from(total)));
        assert_eq!(model.spec.0.count_label.as_deref(), Some("New Units"));
        let rows = &model.rows;
        let parent = rows.column(col::PARENT).unwrap();
        let ic = rows.column(col::VALUE).unwrap();
        let count = rows.column(col::COUNT).unwrap();
        assert_eq!(rows.len(), figures.len());
        for (row, (spent, units)) in figures.into_iter().enumerate() {
            assert_eq!(rows.cell(row, parent).key(), (row > 0).then_some(&rows.rows()[0].key));
            assert_eq!(rows.cell(row, ic).value().unwrap().exact(), Some(Fixed::from(spent)));
            assert_eq!(rows.cell(row, count).value().unwrap().exact(), Some(Fixed::from(units)));
        }
    }
    assert_eq!(ring_for("AAA", "all").spec.0.whole.exact(), Some(Fixed::from(122)));
    let table_for = |kind: &str, tag: &str, scope: Option<&str>, sides: &[views::Side]| {
        let view = view(kind);
        let views::Program::Stamped(views::Stamped::Table(project)) = view.program else { panic!("expected a production table") };
        let mut given = BTreeMap::from([("country".into(), OptionValue::Country(Some(tag.into())))]);
        if let Some(scope) = scope {
            given.insert("scope".into(), OptionValue::Choice(scope.into()));
        }
        let options = catalogue::options(view, &given).unwrap();
        project(&options, &state, &state.population, &views::Beside::new(view.beside(), sides), 0).unwrap()
    };
    for (kind, scope, expected, designs, archetype) in [
        ("equipment-produced", Some("land"), [10, 107, 7], 2, "tank"),
        ("equipment-produced", Some("air"), [3, 15, 0], 1, "wing"),
        ("ships-produced", None, [1, 120, 20], 1, "hull"),
    ] {
        let model = table_for(kind, "AAA", scope, &sides);
        assert_eq!(model.rows.len(), 1 + designs);
        let col = model.column("type").unwrap();
        let label = |row| match model.rows.cell(row, col) {
            widget_table::TableCell::Who(who) => who,
            _ => panic!("expected an equipment row"),
        };
        assert!(model.rows.info(0).branch);
        let count = if designs == 1 { "1 Design" } else { "2 Designs" };
        assert_eq!(label(0).sub.as_ref().and_then(TextValue::text).map(Text::as_str), Some(count));
        assert_eq!(label(0).art.as_ref(), Some(&dataset::art::sprite(archetype, archetype)));
        for row in 1..=designs {
            assert_eq!(model.rows.info(row).parent.as_ref(), Some(model.rows.key(0)));
            assert_eq!(label(row).art.as_ref(), Some(&dataset::art::sprite("design", "Design")));
        }
        let missing = table_for(kind, "AAA", scope, &[]);
        assert!(matches!(missing.rows.cell(0, col), widget_table::TableCell::Who(who) if who.art.is_none()));
        let actual = ["new", "spent", "rework"].map(|key| {
            let col = model.rows.columns().iter().position(|c| c.key.as_ref() == key).unwrap();
            model.rows.cell(0, col).value().unwrap().exact().unwrap()
        });
        assert_eq!(actual, expected.map(Fixed::from));
    }
    for (kind, tag, scope, expected) in [
        ("equipment-produced", "BBB", Some("air"), "No Air Equipment Produced"),
        ("equipment-produced", "CCC", Some("air"), "No Air Production Recorded"),
        ("equipment-produced", "CCC", Some("land"), "No Land Production Recorded"),
        ("ships-produced", "BBB", None, "No Ships Produced"),
    ] {
        let model = table_for(kind, tag, scope, &[]);
        assert_eq!(model.spec.0.empty.as_ref().unwrap().message.as_ref(), expected);
        if let Some(scope) = scope {
            let ring = ring_for(tag, scope);
            assert_eq!(ring.spec.0.empty.as_ref().unwrap().label(), expected);
        }
    }
}

#[test]
fn ships_outside_the_named_groups_are_split_by_their_own_type() {
    use app_shell::catalogue;
    use dataset::categories::{CATEGORY, CATEGORY_KEY, Category};
    use game_model::production_detail::{DesignRow, PURPOSE_NEW, encode_design_rows};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Fixed, Text, TextValue, Value};

    let view = catalogue::find(&ViewRef { kind: "ships-produced".into(), view: "mix".into() }).unwrap();
    let blank = |at: usize| Table::new(view.reads[at].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let named = |name: &str| Cell::Text(TextValue::Known(Text::new(name).unwrap()));
    let mut models = blank(1);
    let mut holder = vec![Cell::Empty; models.columns().len()];
    holder[models.column("flags").unwrap()] = Cell::Value(Value::known(Fixed::from(3)));
    models.push(RowKey::from("C/AAA#1"), holder).unwrap();
    for (key, category, heading, archetype, kind, cost) in [
        ("M/AAA#1/d:1", Category::CapitalShips, "Capital Ships", "heavy", "Heavy Hull", 50),
        ("M/AAA#1/d:2", Category::ScreenShips, "Screen Ships", "light", "Light Hull", 30),
        ("M/AAA#1/d:3", Category::OtherShips, "Other Ships", "submarine", "Submarine", 20),
        ("M/AAA#1/d:4", Category::OtherShips, "Other Ships", "convoy", "Convoy", 900),
    ] {
        let mut row = vec![Cell::Empty; models.columns().len()];
        let made = DesignRow { purpose: PURPOSE_NEW, units: 1, spent: Some(cost * 100_000), ..DesignRow::default() };
        for (column, value) in [(CATEGORY_KEY.key, category.token()), (CATEGORY.key, heading), ("type-key", archetype), ("type-name", kind), (dataset::NAME.key, key), ("payload", &encode_design_rows(&[made]))] {
            row[models.column(column).unwrap()] = named(value);
        }
        models.push(RowKey::from(key), row).unwrap();
    }
    let sides = [views::Side::Read(dataset::State::new(models).into()), views::Side::Without("no labels".into()), views::Side::Without("no types".into())];
    let views::Program::BarsAt(project) = view.program else { panic!("expected a mix of parts") };
    let state = dataset::State::new(blank(0));
    let model = project(&view.options([]).unwrap(), &state, &state.population, &views::Beside::new(view.beside(), &sides), 0).unwrap();
    let parts: Vec<&str> = model.rows.columns().iter().filter(|c| c.key.starts_with("part:")).map(|c| &*c.label).collect();
    assert_eq!(parts, ["Capital Ships", "Screen Ships", "Convoy", "Submarine"]);
}

#[test]
fn ship_designs_filters_by_country_and_links_to_the_recorded_ships() {
    use app_shell::catalogue;
    use app_state::layout::OptionValue;
    use dataset::categories::{CATEGORY, CATEGORY_KEY, Category};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Fixed, Text, TextValue, Value};

    let view = catalogue::find(&ViewRef { kind: "ship-designs".into(), view: "default".into() }).unwrap();
    let views::Program::Stamped(views::Stamped::Table(project)) = view.program else { panic!("expected a design table") };
    let schema = view.reads[0].dataset.columns;
    let mut table = Table::new(schema.iter().map(|c| Column::new(c.key, c.label)).collect());
    let named = |name: &str| Cell::Text(TextValue::Known(Text::new(name).unwrap()));
    for (key, kind, editable) in [
        ("AAA#1/1", Category::Armor, true),
        ("AAA#1/2", Category::Air, true),
        ("AAA#1/3", Category::CapitalShips, true),
        ("AAA#1/4", Category::ScreenShips, true),
        ("AAA#1/5", Category::OtherShips, false),
        ("AAA#1/7", Category::OtherShips, true),
        ("BBB#2/6", Category::CapitalShips, true),
    ] {
        let mut row = vec![Cell::Empty; schema.len()];
        row[table.column(CATEGORY_KEY.key).unwrap()] = named(kind.token());
        row[table.column(CATEGORY.key).unwrap()] = named(kind.token());
        row[table.column(dataset::NAME.key).unwrap()] = named(key);
        row[table.column("equipment").unwrap()] = named(key);
        row[table.column("family").unwrap()] = named(kind.token());
        row[table.column("state").unwrap()] = named("Current");
        row[table.column("customisable").unwrap()] = Cell::Value(Value::known(Fixed::from(i32::from(editable))));
        table.push(RowKey::from(key), row).unwrap();
    }
    let state = dataset::State::new(table);
    let options = catalogue::options(view, &BTreeMap::from([("country".into(), OptionValue::Country(Some("AAA".into())))])).unwrap();
    let model = project(&options, &state, &state.population, &views::Beside::NONE, 0).unwrap();
    let designs: Vec<_> = (0..model.rows.len()).filter_map(|i| {
        let key = model.rows.key(i).as_str();
        if key.starts_with("category:") { return None; }
        Some((key, model.rows.info(i).detail.as_ref().map(|detail| detail.subject.as_ref())))
    }).collect();
    assert_eq!(designs, [("AAA#1/3", Some("design:3")), ("AAA#1/4", Some("design:4")), ("AAA#1/5", None), ("AAA#1/7", Some("design:7"))]);
    let headings = (0..model.rows.len()).filter(|&i| model.rows.key(i).as_str().starts_with("category:")).count();
    assert_eq!(headings, 3, "two models of one ship type share its heading");
    let speed = model.columns().iter().position(|c| c.key.as_ref() == "speed").unwrap();
    assert_eq!(model.look(speed).unit.as_deref(), Some("kn"));
}

#[test]
fn a_new_agency_is_compared_before_it_has_an_upgrade_or_an_operative() {
    use app_shell::catalogue;
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Fixed, Text, TextValue, Value};

    let view = catalogue::find(&ViewRef { kind: "agency-comparison".into(), view: "default".into() }).unwrap();
    let views::Program::Stamped(views::Stamped::Table(project)) = view.program else { panic!("expected an agency table") };
    let schema = view.reads[0].dataset.columns;
    let mut table = Table::new(schema.iter().map(|c| Column::new(c.key, c.label)).collect());
    let mut row = vec![Cell::Empty; schema.len()];
    for (key, cell) in [
        ("agency", Cell::Text(TextValue::Known(Text::new("Zed Bureau").unwrap()))),
        ("defense", Cell::Text(TextValue::Known(Text::new("1.0").unwrap()))),
        ("defense-level", Cell::Value(Value::known(Fixed::from(1)))),
        ("maximum", Cell::Value(Value::known(Fixed::from(1)))),
        ("active", Cell::Value(Value::known(Fixed::from(0)))),
        ("upgrades", Cell::Value(Value::known(Fixed::from(0)))),
    ] {
        row[table.column(key).unwrap()] = cell;
    }
    table.push(RowKey::from("ZZA#7"), row).unwrap();
    let state = dataset::State::new(table);
    let options = catalogue::options(view, &BTreeMap::new()).unwrap();
    let model = project(&options, &state, &state.population, &views::Beside::NONE, 0).unwrap();
    assert_eq!((0..model.rows.len()).map(|row| model.rows.key(row).as_str()).collect::<Vec<_>>(), ["ZZA#7"]);
}

#[test]
fn equipment_losses_keep_factory_and_dockyard_costs_separate() {
    use app_shell::catalogue;
    use app_state::layout::OptionValue;
    use dataset::categories::{CATEGORY, CATEGORY_KEY, Category};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Bound, Fixed, Text, TextValue, Value};
    use widget_models::breakdown::col;

    let view = catalogue::find(&ViewRef { kind: "equipment-losses".into(), view: "ring".into() }).unwrap();
    let mut table = Table::new(view.reads[0].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let named = |name: &str| Cell::Text(TextValue::Known(Text::new(name).unwrap()));
    let mut add = |path: &str, category: Option<Category>, cost: Option<i32>| {
        let mut row = vec![Cell::Empty; table.columns().len()];
        row[table.column(dataset::parts::NAME.key).unwrap()] = named(path);
        row[table.column(dataset::parts::VALUE).unwrap()] = Cell::Value(Value::known(Fixed::from(1)));
        if let Some(cost) = cost {
            row[table.column("ic").unwrap()] = Cell::Value(Value::known(Fixed::from(cost)));
        }
        if let Some(category) = category {
            row[table.column(CATEGORY_KEY.key).unwrap()] = named(category.token());
            row[table.column(CATEGORY.key).unwrap()] = named(category.token());
        }
        table.push(RowKey::from(path), row).unwrap();
    };
    add("AAA#1", None, Some(9999));
    add("AAA#1/lend-lease-sunk/t1/v1", Some(Category::Land), Some(10));
    add("AAA#1/lend-lease-sunk/t2/v2", Some(Category::Air), Some(30));
    add("AAA#1/lend-lease-sunk/t3/v3", Some(Category::OtherShips), Some(100));
    add("AAA#1/destruction-attrition/t4/v4", Some(Category::Armor), Some(20));
    add("AAA#1/destruction-air_naval_aa/t2/v2", Some(Category::Air), Some(40));
    add("AAA#1/sunk-ships/t5/v5", Some(Category::ScreenShips), Some(200));
    add("AAA#1/sunk-ships/t6/v6", Some(Category::CapitalShips), Some(300));
    add("AAA#1/sunk-ships/t7/v7", None, Some(400));
    add("AAA#1/sunk-convoys", None, Some(50));
    let state = dataset::State::new(table);
    for (kind, scope, expected, unit) in [
        ("equipment-losses", None, 100, "IC"),
        ("equipment-losses", Some("land"), 30, "IC"),
        ("equipment-losses", Some("air"), 70, "IC"),
        ("air-equipment-losses", None, 70, "IC"),
        ("naval-equipment-losses", None, 1050, "Dockyard IC"),
    ] {
        for form in ["parts", "ring", "mosaic"] {
            let view = catalogue::find(&ViewRef { kind: kind.into(), view: form.into() }).unwrap();
            let views::Program::Stamped(views::Stamped::Breakdown(project)) = view.program else { panic!("expected a loss breakdown") };
            if kind != "equipment-losses" {
                assert!(!view.options.iter().any(|o| matches!(o.name, "scope" | "land-source")));
            }
            for split in ["branch", "cause"] {
                let mut given = BTreeMap::from([
                    ("country".into(), OptionValue::Country(Some("AAA".into()))),
                    ("splitBy".into(), OptionValue::Choice(split.into())),
                ]);
                if let Some(scope) = scope {
                    given.insert("scope".into(), OptionValue::Choice(scope.into()));
                }
                let options = catalogue::options(view, &given).unwrap();
                let model = project(&options, &state, &state.population, &views::Beside::NONE, 0).unwrap();
                assert_eq!(model.spec.0.whole.exact(), Some(Fixed::from(expected)), "{kind} {scope:?} {form} {split}");
                assert_eq!(model.spec.0.unit.as_deref(), Some(unit));
                let rows = &model.rows;
                let count = rows.column(col::COUNT).unwrap();
                let cost = rows.column(col::VALUE).unwrap();
                let parent = rows.column(col::PARENT).unwrap();
                let parents: BTreeSet<&str> = rows.rows().iter().filter_map(|row| row.cells[parent].key()).map(RowKey::as_str).collect();
                let grouped: BTreeSet<&str> = rows.rows().iter().filter(|row| parents.contains(row.key.as_str())).filter_map(|row| row.cells[parent].key()).map(RowKey::as_str).collect();
                let designs = rows.rows().iter().filter_map(|row| {
                    assert_eq!(row.cells[count].value().is_some(), !grouped.contains(row.key.as_str()), "units belong only to types and designs");
                    (!parents.contains(row.key.as_str())).then(|| row.cells[cost].value().unwrap())
                });
                assert!(rows.rows().iter().all(|row| !row.key.as_str().ends_with(Category::OtherShips.token())), "the game's catch-all group is never shown");
                assert_eq!(Value::sum(designs).unwrap(), model.spec.0.whole);
            }
        }
    }

    let mut counts = state.table;
    let cost = counts.column("ic").unwrap();
    let units = counts.column(dataset::parts::VALUE).unwrap();
    let land = counts.position(&RowKey::from("AAA#1/lend-lease-sunk/t1/v1")).unwrap();
    counts.set(land, cost, Cell::Empty);
    counts.set(land, units, Cell::Value(Value::known(Fixed::from(7))));
    let armour = counts.position(&RowKey::from("AAA#1/destruction-attrition/t4/v4")).unwrap();
    counts.set(armour, cost, Cell::Value(Value::partial(Fixed::from(20), dataset::rows::reason("Incomplete average cost"), Bound::Partial)));
    let state = dataset::State::new(counts);
    let views::Program::Stamped(views::Stamped::Breakdown(project)) = view.program else { panic!("expected the loss ring") };
    let options = catalogue::options(view, &BTreeMap::from([("country".into(), OptionValue::Country(Some("AAA".into())))])).unwrap();
    let model = project(&options, &state, &state.population, &views::Beside::NONE, 0).unwrap();
    assert!(matches!(model.spec.0.whole, Value::Partial { bound: Bound::Partial, .. }));
    let options = catalogue::options(view, &BTreeMap::from([
        ("country".into(), OptionValue::Country(Some("AAA".into()))),
        ("count".into(), OptionValue::Choice("units".into())),
    ])).unwrap();
    let model = project(&options, &state, &state.population, &views::Beside::NONE, 0).unwrap();
    assert_eq!(model.spec.0.whole.exact(), Some(Fixed::from(10)), "counts include unpriced equipment and combine repeated designs across causes");
    assert_eq!(model.spec.0.unit.as_deref(), Some("Units"));
}

#[test]
fn equipment_losses_distinguish_an_unread_interval_from_zero() {
    use app_shell::catalogue;
    use app_state::layout::OptionValue;
    use dataset::categories::{CATEGORY, CATEGORY_KEY, Category};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Bound, Fixed, Text, TextValue, Value};

    let why = dataset::rows::reason("The first hour was only partly recorded");
    for (kind, scope, nothing, expected) in [
        ("equipment-losses", None, "No Equipment Losses", Value::NotRecorded(why.clone())),
        ("equipment-losses", Some("land"), "No Land Equipment Losses", Value::NotRecorded(why.clone())),
        ("equipment-losses", Some("air"), "No Air Equipment Losses", Value::NotRecorded(why.clone())),
        ("air-equipment-losses", None, "No Air Equipment Losses", Value::NotRecorded(why.clone())),
        ("naval-equipment-losses", None, "No Naval Equipment Losses", Value::Zero),
    ] {
        let view = catalogue::find(&ViewRef { kind: kind.into(), view: "ring".into() }).unwrap();
        let views::Program::Stamped(views::Stamped::Breakdown(project)) = view.program else { panic!("expected a loss breakdown") };
        let mut given = BTreeMap::from([("country".into(), OptionValue::Country(Some("AAA".into())))]);
        if let Some(scope) = scope {
            given.insert("scope".into(), OptionValue::Choice(scope.into()));
        }
        let options = catalogue::options(view, &given).unwrap();
        let mut table = Table::new(view.reads[0].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let mut row = vec![Cell::Empty; table.columns().len()];
        let value = table.column(dataset::parts::VALUE).unwrap();
        row[value] = Cell::Value(Value::Zero);
        table.push(RowKey::from("AAA#1"), row.clone()).unwrap();
        let state = dataset::State::new(table);
        let empty = project(&options, &state, &state.population, &views::Beside::NONE, 0).unwrap();
        assert_eq!(empty.spec.0.whole, Value::Zero);
        assert_eq!(empty.spec.0.empty.as_ref().unwrap().label(), nothing);
        let mut table = state.table;
        row[value] = Cell::Value(Value::NotRecorded(why.clone()));
        table.set(0, value, row[value].clone());
        table.push(RowKey::from("AAA#1/~destruction-unread"), row).unwrap();
        if kind == "air-equipment-losses" {
            let mut land = vec![Cell::Empty; table.columns().len()];
            let category = Cell::Text(TextValue::Known(Text::new(Category::Land.token()).unwrap()));
            land[table.column(CATEGORY_KEY.key).unwrap()] = category.clone();
            land[table.column(CATEGORY.key).unwrap()] = category;
            land[table.column(dataset::parts::VALUE).unwrap()] = Cell::Value(Value::partial(Fixed::from(1), why.clone(), Bound::AtLeast));
            table.push(RowKey::from("AAA#1/destruction-attrition/t1/v1"), land).unwrap();
        }
        let state = dataset::State::new(table);
        let model = project(&options, &state, &state.population, &views::Beside::NONE, 0).unwrap();
        assert_eq!(model.spec.0.whole, expected, "{kind}");
        let label = if expected.is_absent() { format!("{nothing} Recorded") } else { nothing.to_owned() };
        assert_eq!(model.spec.0.empty.as_ref().unwrap().label(), label);
    }
}

#[test]
fn equipment_losses_keep_ship_pins_and_incomplete_naval_totals() {
    use app_shell::catalogue;
    use app_state::layout::OptionValue;
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Bound, Ctx, Family, Fixed, Value};
    use widget_heat::breakdown::{Breakdown, BreakdownState};

    let view = catalogue::find(&ViewRef { kind: "naval-equipment-losses".into(), view: "ring".into() }).unwrap();
    let views::Program::Stamped(views::Stamped::Breakdown(project)) = view.program else { panic!("expected a loss breakdown") };
    let options = catalogue::options(view, &BTreeMap::from([
        ("country".into(), OptionValue::Country(Some("AAA".into()))),
        ("splitBy".into(), OptionValue::Choice("cause".into())),
    ])).unwrap();
    let mut table = Table::new(view.reads[0].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let row = |value: Value| {
        let mut row = vec![Cell::Empty; table.columns().len()];
        row[table.column(dataset::parts::VALUE).unwrap()] = Cell::Value(value.clone());
        row[table.column("ic").unwrap()] = Cell::Value(value);
        row
    };
    let why = dataset::rows::reason("Convoys were not counted");
    let unread = row(Value::NotRecorded(why.clone()));
    let ship = row(Value::known(Fixed::from(1)));
    table.push(RowKey::from("AAA#1"), unread.clone()).unwrap();
    table.push(RowKey::from("AAA#1/sunk-convoys"), unread).unwrap();
    let build = |table| {
        let state = dataset::State::new(table);
        project(&options, &state, &state.population, &views::Beside::NONE, 0).unwrap()
    };
    assert_eq!(build(table.clone()).spec.0.whole, Value::NotRecorded(why.clone()));
    table.push(RowKey::from("AAA#1/sunk-ships/t1/v1"), ship.clone()).unwrap();
    table.push(RowKey::from("AAA#1/sunk-ships/t2/v2"), ship).unwrap();
    let model = build(table);
    assert_eq!(model.spec.0.whole, Value::partial(Fixed::from(2), why, Bound::AtLeast));

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let pinned = Breakdown::rooted(&BreakdownState::default(), &["r:sunk-ships".into(), "n:Sunk Ships".into()]);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 1200.0, 600.0);
    let layout = Breakdown::layout(&model, None, &pinned, body, &cx, None);
    assert!(layout.missing_root.is_none());
    assert_eq!(layout.level.depth, 1);
    assert_eq!(layout.level.parts.len(), 2);

    let absent = Breakdown::rooted(&BreakdownState::default(), &["r:sunk-convoys".into(), "n:Sunk Convoys".into()]);
    let layout = Breakdown::layout(&model, None, &absent, body, &cx, None);
    assert_eq!(layout.missing_root.as_deref(), Some("No Data for Sunk Convoys"));
}

#[test]
fn equipment_losses_restore_saved_naval_tiles_and_factory_drill_downs() {
    use app_state::layout::OptionValue;
    use app_state::pages::Pages;

    let catalogue = app_shell::catalogue::build();
    let view = ViewRef { kind: "equipment-losses".into(), view: "ring".into() };
    let mut saved = catalogue.document();
    let mut tile = catalogue.placement(&view, PlacementId(1), None).unwrap();
    tile.title = Some("Fleet".into());
    tile.options.insert("scope".into(), OptionValue::Choice("naval".into()));
    tile.options.insert("country".into(), OptionValue::Country(Some("AAA".into())));
    tile.options.insert("showLegend".into(), OptionValue::Toggle(true));
    let mut pinned = catalogue.placement(&view, PlacementId(2), None).unwrap();
    pinned.cell.y = tile.cell.h;
    pinned.root = vec!["r:Dockyards".into(), "r:Dockyards\u{1f}screen".into(), "n:Dockyard IC Lost".into(), "n:Screens".into()];
    let mut factory = catalogue.placement(&view, PlacementId(3), None).unwrap();
    factory.cell.y = pinned.cell.y + pinned.cell.h;
    factory.root = vec!["r:Military Factories".into(), "n:Military Factory IC Lost".into()];
    let mosaic = ViewRef { kind: "equipment-losses".into(), view: "mosaic".into() };
    let mut filtered = catalogue.placement(&mosaic, PlacementId(4), None).unwrap();
    filtered.cell.y = factory.cell.y + factory.cell.h;
    filtered.options.insert("hidden".into(), OptionValue::Rows(vec!["Military Factories".into(), "Dockyards\u{1f}screen".into()]));
    saved.pages[0].layouts[0].placements = vec![tile, pinned, factory, filtered];
    let pages = Pages::new(catalogue, Some(saved));
    let tiles = &pages.document().pages[0].layouts[0].placements;
    assert_eq!(tiles[0].view.kind, "naval-equipment-losses");
    assert_eq!(tiles[0].view.view, "ring");
    assert_eq!(tiles[0].title.as_deref(), Some("Fleet"));
    assert_eq!(tiles[0].options["country"], OptionValue::Country(Some("AAA".into())));
    assert_eq!(tiles[0].options["showLegend"], OptionValue::Toggle(true));
    assert_eq!(tiles[1].view.kind, "naval-equipment-losses");
    assert_eq!(tiles[1].root, ["r:Dockyards\u{1f}screen", "n:Screens"]);
    assert_eq!(tiles[2].view, view);
    assert!(tiles[2].root.is_empty());
    assert_eq!(tiles[3].view.kind, "naval-equipment-losses");
    assert_eq!(tiles[3].view.view, "mosaic");
    assert_eq!(tiles[3].options["hidden"], OptionValue::Rows(vec!["Dockyards\u{1f}screen".into()]));
    assert!(tiles.iter().all(|tile| pages.catalogue().unavailable(tile).is_none()));
}

#[test]
fn occupation_race_keeps_both_legend_targets_when_measures_are_hidden() {
    use app_shell::catalogue;
    use app_state::layout::OptionValue;
    use dataset::level::Held;
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_bars::{Bars, Form};
    use widget_core::{Ctx, Family};

    let view = catalogue::find(&ViewRef { kind: "occupation-trend".into(), view: "race".into() }).unwrap();
    let views::Program::Stamped(views::Stamped::Bars(project)) = view.program else { panic!("expected the occupation race") };
    let held = BTreeMap::from([
        (views::series::part_key(1, 0), Held::Value(14)),
        (views::series::part_key(1, 1), Held::Value(30)),
        (views::series::part_key(1, 2), Held::Value(3)),
    ]);
    let state = views::series::state(view.reads[0].dataset, &held);
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 500.0, 240.0);
    for hidden in [vec![], vec!["resistance"], vec!["compliance"], vec!["resistance", "compliance"]] {
        let mut given = BTreeMap::from([
            ("measure".into(), OptionValue::Choice("both".into())),
            (views::chart::HIDDEN.name.into(), OptionValue::Rows(hidden.iter().map(|s| s.to_string()).collect())),
        ]);
        if hidden.len() == 2 {
            given.insert("countries".into(), OptionValue::Countries(vec!["AAA".into()]));
            given.insert("follow".into(), OptionValue::Country(Some("BBB".into())));
        }
        let options = catalogue::options(view, &given).unwrap();
        let model = project(&options, &state, &state.population, &views::Beside::NONE, 0).unwrap();
        let layout = Bars::layout(&model, None, &Default::default(), body, &cx, None);
        assert_eq!(model.spec.0.form, if hidden.is_empty() { Form::StackedPair } else { Form::Race });
        assert_eq!(layout.visible.is_empty(), hidden.len() == 2);
        assert!(!Bars::empty(&model, &layout));
        assert_eq!(layout.legend_stops.len(), 2);
        let (_, entries) = layout.legend.unwrap();
        for id in ["resistance", "compliance"] {
            let entry = entries.iter().find(|e| e.id.as_deref() == Some(id)).unwrap();
            assert_eq!(entry.hidden, hidden.contains(&id));
        }
    }
}

#[test]
fn trend_hover_keeps_equal_state_counts_with_their_own_percentages() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::model::Paint;
    use widget_core::tooltip::SampleCount;
    use widget_core::{Ctx, Family, Fixed, Format, Value};
    use widget_time_chart::{ChartState, ChartTarget, TimeChart, TimeChartBuilder, Who};

    let mut chart = TimeChartBuilder::lines(0, 1, "Average Resistance", Format::RecordedPercent(1));
    chart.step().sample(&SampleCount { label: "States", singular: "state", plural: "states" });
    let number = |n: i32| Value::known(Fixed::from(n));
    for (name, percent, states) in [("A", 14, 3), ("B", 7, 3), ("C", 0, 1)] {
        chart.line(name, Who::named(name, Paint::Series(0))).reading(0, number(percent)).fact("States", Format::Integer, [(0, number(states))]);
    }
    chart.line("D", Who::named("D", Paint::Series(1))).reading(0, number(5));
    let model = chart.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 320.0, 240.0);
    let layout = TimeChart::layout(&model, None, &ChartState::default(), body, &cx, None);
    let rows = widget_time_chart::tooltip(&model, &layout, &ChartTarget::Hour(0)).unwrap().lines();
    assert_eq!(rows.len(), 4);
    for (name, expected) in [("A", "3 states · 14%"), ("B", "3 states · 7%"), ("C", "1 state · 0%"), ("D", "5%")] {
        assert_eq!(rows.iter().find(|row| row.label == name).unwrap().value.printed().0, expected);
    }
}

#[test]
fn lend_lease_labels_completed_equipment_once_and_preserves_active_rates() {
    use app_shell::catalogue;
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Art, Ctx, Family, Fixed, Text, TextValue, Tone, Value};
    use widget_models::table::exact_text;
    use widget_table::{Choices, TableFamily, TableState, TableTarget};

    let view = catalogue::find(&ViewRef { kind: "lend-lease-agreements".into(), view: "default".into() }).unwrap();
    let views::Program::Stamped(views::Stamped::Table(project)) = view.program else { panic!("expected the agreements table") };
    let mut table = Table::new(view.reads[0].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let monthly = table.column("monthly").unwrap();
    let delivered = table.column("delivered").unwrap();
    let once = table.column("once").unwrap();
    let lost = table.column("lost").unwrap();
    let since = table.column("since").unwrap();
    let equipment = dataset::art::sprite("GFX_support", "Support Equipment");
    let ended = dataset::rows::reason("Delivery terms ended");
    for (key, terms, count, agreed) in [
        ("1:42", ended.clone(), 500, None),
        ("1:77", dataset::rows::label("25%"), 300, None),
        ("1:fuel", ended.clone(), 500, None),
        ("1:terms", ended, 0, None),
        ("1:81", dataset::rows::label("Once"), 0, Some(2000)),
        ("1:82", dataset::rows::label("Once"), 400, Some(600)),
    ] {
        let mut row = vec![Cell::Empty; table.columns().len()];
        row[table.column(dataset::NAME.key).unwrap()] = Cell::Text(TextValue::Known(Text::new("Country A").unwrap()));
        row[table.column(dataset::ART.key).unwrap()] = Cell::Art(Art::new("flag-chain/1/AAA", "AAA"));
        row[table.column("receiver").unwrap()] = Cell::Text(TextValue::Known(Text::new("Country B").unwrap()));
        row[table.column("receiver-art").unwrap()] = Cell::Art(Art::new("flag-chain/1/BBB", "BBB"));
        row[table.column("equipment").unwrap()] = Cell::Text(TextValue::Known(Text::new("Support Equipment").unwrap()));
        row[table.column("equipment-art").unwrap()] = Cell::Art(equipment.clone());
        row[monthly] = Cell::Value(Value::NotApplicable(terms));
        row[delivered] = Cell::Value(Value::known(Fixed::from(count)));
        row[lost] = Cell::Value(if key == "1:82" { Value::known(Fixed::from(20)) } else { Value::Zero });
        row[since] = Cell::Value(Value::known(Fixed::from(60_823_986)));
        if let Some(amount) = agreed {
            row[once] = Cell::Value(Value::known(Fixed::from(amount)));
        }
        table.push(RowKey::from(key), row).unwrap();
    }
    let state = dataset::State::new(table);
    let model = project(&view.options([]).unwrap(), &state, &state.population, &views::Beside::NONE, 0).unwrap();
    let schedule = model.column("schedule").unwrap();
    assert_eq!(exact_text(&model, 0, schedule), "Once");
    assert_eq!(exact_text(&model, 1, schedule), "25%");
    assert_eq!(exact_text(&model, 2, schedule), "");
    assert_eq!(exact_text(&model, 3, schedule), "");
    assert_eq!(exact_text(&model, 4, schedule), "Once");
    let quantity = model.column("delivered").unwrap();
    assert_eq!(exact_text(&model, 0, quantity), "500");
    assert_eq!(exact_text(&model, 4, quantity), "2,000");
    assert_eq!(exact_text(&model, 5, quantity), "400");
    assert_eq!(state.table.cell(4, delivered).value(), Some(&Value::Zero));
    let widget_models::table::TableCell::Figure(figure) = model.rows().cell(4, quantity) else { panic!("expected the one-off quantity") };
    assert_eq!(figure.tip_label.as_deref(), Some("Agreed"));
    assert_eq!(figure.tips.len(), 1);
    assert_eq!(&*figure.tips[0].label, "Received");
    assert!(matches!(figure.tips[0].figure, widget_models::table::TipFigure::Value(Value::Zero, _)));

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 300.0, 360.0);
    let choices = Choices::default()
        .shown_as(&"lost".into(), false, false)
        .shown_as(&"since".into(), false, false)
        .with_column(&"equipment".into(), |column| column.width = Some(96));
    let state = TableState { choices: choices.into(), ..Default::default() };
    let layout = TableFamily::layout(&model, None, &state, body, &cx, None);
    let hover = |key: &str| widget_table::tooltip(&model, &layout, &TableTarget::Cell(key.into(), "delivered".into())).unwrap().lines();
    let pending = hover("1:81");
    assert!(pending.iter().any(|r| r.label == "Agreed" && r.strong && r.figure() == Some("2,000")), "{pending:#?}");
    assert!(pending.iter().any(|r| r.label == "Received" && r.tone == Tone::Muted));
    assert!(pending.iter().any(|r| r.label == "Lost On The Way" && r.tone == Tone::Muted), "{pending:#?}");
    assert!(pending.iter().any(|r| r.figure() == Some("Support Equipment") && r.art.as_ref() == Some(&equipment)), "{pending:#?}");
    assert!(pending.last().is_some_and(|r| r.label == "Since" && r.divider && r.tone == Tone::Muted));
    let active = hover("1:82");
    assert!(active.iter().any(|r| r.label == "Agreed" && r.figure() == Some("600")));
    assert!(active.iter().any(|r| r.label == "Lost On The Way" && r.tone == Tone::Negative));
}

#[test]
fn a_ship_lost_without_a_battle_opens_none_and_a_long_name_leaves_room_for_the_flags() {
    use dataset::log::{Birth, Entry};
    use dataset::log_read::{Ask, Page};
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::model::{Cell, RowKey};
    use widget_core::{Ctx, Family, Text, TextValue};
    use widget_table::{TableCell, TableFamily};

    app_shell::install();
    let view = catalogue::view("ships-sunk", "default").unwrap();
    let program = view.program.log().unwrap();
    let options = view.options([]).unwrap();
    let sift = (program.sift)(&options, &views::Beside::NONE);
    let columns = view.reads[0].dataset.columns;
    let sinking = |hour: i32, name: &str, cause: &str, battle: Option<&str>| {
        let mut cells = vec![Cell::Empty; columns.len()];
        let mut put = |key: &str, cell: Cell| cells[columns.iter().position(|column| column.key == key).unwrap()] = cell;
        let words = |text: &str| Cell::Text(TextValue::Known(Text::new(text).unwrap()));
        put("date", Cell::Int(i64::from(hour)));
        put("ship", words(name));
        put("class", words(if battle.is_some() { "Heavy Cruiser" } else { "Submarine" }));
        put("sea_zone", words(if battle.is_some() { "North Strait" } else { "South Strait" }));
        put("cause", words(cause));
        put("attacker", battle.map_or(Cell::Empty, |_| words("Bexmark")));
        put("victim", words("Grand Duchy Of Zedland"));
        put("battle", battle.map_or_else(|| Cell::Text(TextValue::NotRecorded(dataset::rows::reason("no battle"))), |key| Cell::Key(RowKey::from(key))));
        Entry::Born(Birth { id: hour as u64, index: vec![], cells, children: vec![] })
    };
    let events = [
        sinking(1, "BNS Valkor", "a drill", None),
        sinking(2, "BNS Admiral Of The Northern Strait", "Sunk by ZNS Harrier (Destroyer)", Some("combat-ref:77")),
    ];
    let page = Page {
        hour: 0, ask: Ask { limit: 9, sift, ..Default::default() }, total: 0, bounded: false,
        rows: vec![], gaps: vec![], light: None, cost: Default::default(),
    };
    let page = page.stepped(events.iter().enumerate().map(|(i, e)| (i as i32 + 1, std::slice::from_ref(e))), 2).unwrap();
    let model = (program.project)(&options, &page, &views::Beside::NONE, 2).unwrap();
    let row = |key: &str| (0..model.rows.len()).find(|&row| model.rows.key(row).as_str() == key).unwrap();
    let (drill, fought) = (row("1-1"), row("2-2"));
    assert!(model.rows.info(fought).detail.is_some(), "a ship lost in a battle opens it");
    assert!(model.rows.info(drill).detail.is_none(), "a ship lost without one opens nothing");
    let cause = model.column("cause").unwrap();
    assert!(matches!(model.rows.cell(drill, cause), TableCell::Text(TextValue::Known(text), _) if text.as_str() == "A drill"));

    let text = scene_text::TextSystem::bundled_only();
    let (tokens, styles) = (Tokens::resolve(Theme::dark(), Scale::ONE), FamilyStyles::at(Scale::ONE));
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let layout = TableFamily::layout(&model, None, &Default::default(), scene_marks::Rect::from_size(0.0, 0.0, 400.0, 200.0), &cx, None);
    assert!(!layout.fit.hidden.contains(&model.column("countries").unwrap()), "the flags stay beside a long name");
}

#[test]
fn naval_battles_rank_combined_ic_before_paging_and_keep_results_in_the_expanded_table() {
    use dataset::log::{Birth, Entry};
    use dataset::log_read::{Ask, Page};
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::model::Cell;
    use widget_core::{Ctx, Family, Fixed, Text, TextValue, Value};
    use widget_table::{TableFamily, TableState};

    app_shell::install();
    let view = catalogue::view("naval-battles", "default").unwrap();
    let program = view.program.log().unwrap();
    let options = view.options([]).unwrap();
    let sift = (program.sift)(&options, &views::Beside::NONE);
    let columns = view.reads[0].dataset.columns;
    let index = |key: &str| columns.iter().position(|column| column.key == key).unwrap();
    let battle = |hour: i32, name: &str, attacker: Option<i32>, defender: Option<i32>| {
        let mut cells = vec![Cell::Empty; columns.len()];
        let amount = |ic: Option<i32>| Cell::Value(match ic {
            Some(ic) => Value::known(Fixed::from(ic)),
            None => Value::NotRecorded(dataset::rows::reason("IC unavailable")),
        });
        cells[index("date")] = Cell::Int(i64::from(hour));
        cells[index("battle")] = Cell::Text(TextValue::Known(Text::new(name).unwrap()));
        cells[index("attacker_ic")] = amount(attacker);
        cells[index("defender_ic")] = amount(defender);
        cells[index("result")] = Cell::Text(TextValue::Known(Text::new("Attacker Won").unwrap()));
        Entry::Born(Birth { id: hour as u64, index: vec![], cells, children: vec![] })
    };
    let events = [
        battle(1, "Oldest", Some(60), Some(60)),
        battle(2, "West", Some(100), Some(0)),
        battle(3, "East", Some(0), Some(100)),
        battle(4, "Unknown", None, None),
    ];
    let page = Page {
        hour: 0, ask: Ask { limit: 2, sift, ..Default::default() }, total: 0, bounded: false,
        rows: vec![], gaps: vec![], light: None, cost: Default::default(),
    };
    let page = page.stepped(events.iter().enumerate().map(|(i, e)| (i as i32 + 1, std::slice::from_ref(e))), 4).unwrap();
    assert_eq!(page.total, 4);
    assert_eq!(page.rows.iter().map(|row| row.occurrence.id).collect::<Vec<_>>(), [1, 3]);
    let model = (program.project)(&options, &page, &views::Beside::NONE, 4).unwrap();
    let total = model.column("total_ic").unwrap();
    let result = model.column("result").unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let layout = |width, expanded| {
        let mut state = TableState::default();
        TableFamily::expanded(&mut state, expanded);
        TableFamily::layout(&model, None, &state, scene_marks::Rect::from_size(0.0, 0.0, width, 320.0), &cx, None)
    };
    let compact = layout(320.0, false);
    assert!(compact.fit.cols.iter().any(|c| c.column == total));
    assert!(compact.fit.cols.iter().all(|c| c.column != result));
    let first = compact.order.lines[0].row as usize;
    let widget_models::table::TableCell::Figure(figure) = model.rows().cell(first, total) else { panic!("expected a combined IC loss") };
    assert_eq!(figure.value.measured(), Some(Fixed::from(120)));
    let expanded = layout(1400.0, true);
    for column in [total, result, model.column("ic_lost").unwrap()] {
        assert!(expanded.fit.cols.iter().any(|c| c.column == column));
    }
}

#[test]
fn battle_hovers_keep_both_sides_and_only_show_distinct_times() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, TipValue, Tone, Value};
    use widget_table::{TableBuilder, TableFamily, TableState, TableTarget, Who};

    let mut log = TableBuilder::log(100, None);
    let name = log.who("battle", "Battle").keep().id();
    let date = log.date("date", "Date").keep().id();
    let end = log.date("end", "Ended").id();
    let sides = ("Attacker", "Defender");
    let losses = log.pair("losses", "Casualties", Format::Integer, sides).tone(widget_table::Tone::Negative).id();
    let divisions = log.pair("divisions", "Divisions", Format::Integer, sides).id();
    let count = |n: i32| Value::known(Fixed::from(n));
    log.row("a")
        .who(name, Who::named("Hannover"))
        .at(date, 82)
        .date(end, count(84))
        .pair(losses, count(819), Value::Zero, Vec::new())
        .pair(divisions, count(4), count(2), Vec::new());
    let model = log.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 300.0, 300.0);
    let choices = ["losses", "divisions", "end"].into_iter().fold(widget_table::Choices::default(), |choices, key| choices.shown_as(&key.into(), false, false));
    let state = TableState { choices: choices.into(), ..Default::default() };
    let layout = TableFamily::layout(&model, None, &state, body, &cx, None);
    let tip = widget_table::tooltip(&model, &layout, &TableTarget::Cell("a".into(), "date".into())).unwrap();
    let lines = tip.lines();
    assert_eq!(tip.hour, Some(82));
    assert!(!lines.iter().any(|r| r.label == "Date"));
    assert!(lines.iter().any(|r| r.label == "Ended" && r.figure() == Some(widget_core::date::format_date_time(84).as_str())));
    for (label, pair, expected) in [("Casualties", ["819", "0"], [Tone::Negative, Tone::Muted]), ("Divisions", ["4", "2"], [Tone::Default; 2])] {
        let row = lines.iter().find(|r| r.label == label).unwrap();
        assert!(matches!(&row.value, TipValue::Comparison { heads, values, tones } if heads == &["Attacker", "Defender"] && values == &pair && tones == &expected));
    }
}

#[test]
fn division_template_rules_are_opt_in_even_when_expanded() {
    use app_shell::catalogue;
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Ctx, Family, Fixed, Text, TextValue, Value};
    use widget_table::{Choices, TableFamily, TableState, TableTarget, exact_text};

    let view = catalogue::find(&ViewRef { kind: "division-template".into(), view: "default".into() }).unwrap();
    let views::Program::Stamped(views::Stamped::Table(project)) = view.program else { panic!("expected templates") };
    let mut table = Table::new(view.reads[0].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let mut row = vec![Cell::Empty; table.columns().len()];
    for (key, name) in [("country", "ZZA"), ("name", "Armour"), ("line", "Heavy Tank ×10"), ("support", "Logistics Company")] {
        row[table.column(key).unwrap()] = Cell::Text(TextValue::Known(Text::new(name).unwrap()));
    }
    let rules = [("locked", 0), ("recruits", 1), ("new-equipment", 1), ("foreign-equipment", 0)];
    for (key, n) in rules.into_iter().chain([("obsolete", 0), ("fielded", 2), ("manpower", 12000)]) {
        row[table.column(key).unwrap()] = Cell::Value(Value::known(Fixed::from(n)));
    }
    table.push(RowKey::from("17"), row).unwrap();
    let state = dataset::State::new(table);
    let options = view.options([("country".into(), views::OptionValue::Country(Some("ZZA".into())))]).unwrap();
    let model = project(&options, &state, &state.population, &views::Beside::NONE, 0).unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 1400.0, 400.0);
    let layout = |choices: Choices| TableFamily::layout(&model, None, &TableState { choices: choices.into(), ..Default::default() }, body, &cx, None);
    for opened in [false, true] {
        let choices = Choices { opened, ..Default::default() };
        let shown = layout(choices.clone());
        let tip = widget_table::tooltip(&model, &shown, &TableTarget::Row("17".into())).unwrap().lines();
        assert!(tip.iter().any(|line| line.figure() == Some("Heavy Tank ×10")));
        let menu = choices.arranged(&model);
        for (key, n) in rules {
            let choice = menu.iter().find(|c| &*c.key == key).unwrap();
            assert!(!choice.shown && choice.optional);
            assert!(!tip.iter().any(|line| line.label == *choice.label || line.label == "Equipment"));
            let added = layout(choices.shown_as(&choice.key, true, choice.optional));
            let column = model.column(key).unwrap();
            assert!(added.fit.cols.iter().any(|c| c.column == column), "{key}");
            assert_eq!(exact_text(&model, 0, column), if n == 0 { "No" } else { "Yes" });
        }
    }
}

#[test]
fn division_counters_use_the_media_slot_and_clear_the_name_and_row_edges() {
    use app_shell::catalogue;
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Ctx, Family, Fixed, Text, TextValue, Value};
    use widget_table::{Mark, TableFamily, TableState};

    let view = catalogue::find(&ViewRef { kind: "division-template".into(), view: "default".into() }).unwrap();
    let views::Program::Stamped(views::Stamped::Table(project)) = view.program else { panic!("expected templates") };
    let mut table = Table::new(view.reads[0].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let counters = [("17", dataset::art::unit("mod_cavalry", "Horse")), ("18", dataset::art::template(2, Some("mod_tank"), "Tank"))];
    for (key, art) in &counters {
        let mut row = vec![Cell::Empty; table.columns().len()];
        for (column, name) in [("country", "ZZA"), ("name", &*art.short)] {
            row[table.column(column).unwrap()] = Cell::Text(TextValue::Known(Text::new(name).unwrap()));
        }
        row[table.column("counter").unwrap()] = Cell::Art(art.clone());
        row[table.column("obsolete").unwrap()] = Cell::Value(Value::known(Fixed::from(i32::from(*key == "18"))));
        row[table.column("fielded").unwrap()] = Cell::Value(Value::known(Fixed::from(2)));
        table.push(RowKey::from(*key), row).unwrap();
    }
    let state = dataset::State::new(table);
    let options = view.options([("country".into(), views::OptionValue::Country(Some("ZZA".into())))]).unwrap();
    let model = project(&options, &state, &state.population, &views::Beside::NONE, 0).unwrap();
    let text = scene_text::TextSystem::bundled_only();
    for (width, scale, expanded) in [(385.0, Scale::ONE, false), (1400.0, Scale::new(1.25).unwrap(), true)] {
        let tokens = Tokens::resolve(Theme::dark(), scale);
        let styles = FamilyStyles::at(scale);
        let cx = Ctx::new(&tokens, &styles, &text, 1);
        let mut state = TableState::default();
        TableFamily::expanded(&mut state, expanded);
        std::sync::Arc::make_mut(&mut state.open).insert("obsolete".into(), true);
        let body = scene_marks::Rect::from_size(0.0, 0.0, width, 400.0);
        let layout = TableFamily::layout(&model, None, &state, body, &cx, None);
        let col = layout.fit.cols.iter().find(|c| c.column == model.column("template").unwrap()).unwrap();
        let (width, height, gap) = col.artwork(&model, &styles.table);
        for (key, counter) in &counters {
            let row = layout.placed(&RowKey::from(*key)).unwrap();
            let cell = row.outs.iter().find(|cell| cell.column == col.column).unwrap();
            let icon = cell.marks.iter().find_map(|mark| match mark {
                Mark::TrimmedArt { rect, art } if art == counter => Some(rect),
                _ => None,
            }).unwrap();
            let label = cell.marks.iter().find_map(|mark| match mark {
                Mark::Text { origin, .. } => Some(origin.x),
                _ => None,
            }).unwrap();
            assert!(icon.width() >= width && icon.height() >= height);
            assert!(icon.y0 > 0.0 && icon.y1 < row.height);
            assert!(icon.x0 > cell.spoken.as_ref().unwrap().rect.x0);
            assert!(label >= icon.x1 + gap.min(styles.table.icon_gap) - cx.hairline());
            assert_eq!(label, (icon.centre().x + width * 0.5 + gap).round());
        }
    }
}

#[test]
fn trait_dates_are_specific_to_the_icon_column() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Art, Ctx, Family, Text, TextValue};
    use widget_models::table::Icon;
    use widget_table::{TableBuilder, TableFamily, TableTarget, Who};

    let mut table = TableBuilder::new(0);
    let commander = table.who("commander", "Commander").pinned().id();
    let traits = table.icons("traits", "Traits").unsortable().id();
    let icons = [("Engineer", "First observed 2 May"), ("Organizer", "First observed 2 May"), ("Ranger", "Gained 12 June")].map(|(name, date)| Icon {
        art: Art::new(name, name),
        name: Text::new(name).unwrap(),
        count: None,
        detail: Some(TextValue::Known(Text::new(date).unwrap())),
    });
    table.row("a").who(commander, Who::named("Commander")).icons(traits, icons.to_vec());
    let model = table.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 440.0, 200.0);
    let layout = TableFamily::layout(&model, None, &Default::default(), body, &cx, None);
    let hover = |column: &str| widget_table::tooltip(&model, &layout, &TableTarget::Cell("a".into(), column.into())).unwrap().lines();
    let row = hover("commander");
    assert!(row.iter().all(|line| line.label != "Engineer" && line.label != "Organizer"));
    let details = hover("traits");
    assert_eq!(details.len(), 4);
    assert_eq!(details[0].label, "Ranger");
    assert_eq!(details[0].figure(), Some("Gained 12 June"));
    assert!(details[1].divider && details[1].label == "First observed 2 May");
    assert_eq!(details[2].label, "Engineer");
    assert_eq!(details[2].label_icon.as_ref(), Some(&icons[0].art));
    assert_eq!(details[3].label, "Organizer");
}

#[test]
fn compact_hovers_keep_skill_art_and_colour_only_directional_figures() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Art, Ctx, Family, Fixed, Format, NumberFormat, Tone, Value};
    use widget_table::{Choices, Kind, TableBuilder, TableFamily, TableState, TableTarget, Who};

    let mut table = TableBuilder::new(0);
    let name = table.who("commander", "Commander").pinned().id();
    let icon = Art::new("mod/command", "Coordination");
    let skill = table.figure_as("coord", "Coordination", Format::Integer, Kind::Skill).icon(icon.clone()).id();
    let won = table.figure("won", "Won", Format::Integer).tone(widget_table::Tone::Positive).id();
    let lost = table.figure("lost", "Lost", Format::Integer).tone(widget_table::Tone::Negative).id();
    let signed = Format::Number(NumberFormat::new(0).signed());
    let net = table.figure_as("net", "Balance", signed.clone(), Kind::TwoWay).id();
    let other = table.figure("other", "Reading", signed).id();
    for (key, balance) in [("a", -2), ("b", 2), ("c", 0)] {
        let count = Value::known(Fixed::from(5));
        let value = Value::known(Fixed::from(balance));
        table.row(key).who(name, Who::named(key)).value(skill, count.clone()).value(won, count.clone()).value(lost, count).value(net, value.clone()).value(other, value);
    }
    let model = table.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 300.0, 300.0);
    let choices = ["coord", "won", "lost", "net", "other"].into_iter().fold(Choices::default(), |choices, key| choices.shown_as(&key.into(), false, false));
    let state = TableState { choices: choices.into(), ..Default::default() };
    let layout = TableFamily::layout(&model, None, &state, body, &cx, None);
    let wide = TableFamily::layout(&model, None, &TableState::default(), scene_marks::Rect::from_size(0.0, 0.0, 960.0, 300.0), &cx, None);
    for (key, expected) in [("a", Tone::Negative), ("b", Tone::Positive), ("c", Tone::Muted)] {
        let row = wide.placed(&key.into()).unwrap();
        let ink = |name| {
            let column = model.column(name).unwrap();
            let cell = row.outs.iter().find(|cell| cell.column == column).unwrap();
            cell.marks.iter().find_map(|mark| match mark {
                widget_table::Mark::Text { ink, .. } => Some(*ink),
                _ => None,
            }).unwrap()
        };
        let role = match expected {
            Tone::Positive => styles.table.positive_ink,
            Tone::Negative => styles.table.negative_ink,
            _ => styles.table.primary_ink,
        };
        assert_eq!(ink("net"), cx.ink(role));
        assert_eq!(ink("other"), cx.ink(styles.table.primary_ink));
        let rows = widget_table::tooltip(&model, &layout, &TableTarget::Row(key.into())).unwrap().lines();
        let line = |label: &str| rows.iter().find(|r| r.label == label).unwrap();
        assert_eq!(line("Coordination").label_icon.as_ref(), Some(&icon));
        assert_eq!(line("Coordination").tone, Tone::Default);
        assert_eq!(line("Won").tone, Tone::Positive);
        assert_eq!(line("Lost").tone, Tone::Negative);
        assert_eq!(line("Balance").tone, expected);
        assert_eq!(line("Reading").tone, if key == "c" { Tone::Muted } else { Tone::Default });
    }
}

#[test]
fn expanded_clock_groups_the_readings_and_restores_the_custom_scale() {
    use scene_marks::Fades;
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_card::{Card, CardBuilder, HeroLook};
    use widget_core::natural::{Plate, Room};
    use widget_core::panel::PanelView;
    use widget_core::{Body, Ctx, Fixed, Format, FrameContent, Icon, Panel, Subject, Value};

    app_shell::install();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let clock = |paused| {
        let mut b = CardBuilder::new(0, "Recorded", Format::ClockSeconds);
        b.hero("recorded", "Recorded", Format::ClockSeconds, Value::known(Fixed::from(60)));
        b.hero("playing", "Playing", Format::ClockSeconds, Value::known(Fixed::from(45))).look(HeroLook::Reading(Icon::Play));
        b.hero("paused", "Paused", Format::ClockSeconds, paused).look(HeroLook::Reading(Icon::Pause));
        b.hero("pauses", "Pauses", Format::Integer, Value::known(Fixed::from(1))).look(HeroLook::Reading(Icon::History));
        b.build().unwrap()
    };
    let tile = (480.0, 260.0);
    let full = (1400.0, 720.0);
    let subject = Subject { subject: "Campaign Clock".into(), things: "Readings".into(), loading_label: None, pinned: false };
    let mut panel = Panel::<Card>::new(FrameContent { title: subject.subject.clone(), ..Default::default() }, subject, tile);
    panel.set_zoom(1.1);
    panel.set_model(clock(Value::known(Fixed::from(15))), None);
    panel.set_body(Body::Picture);
    panel.rebuild(&cx, Fades::NONE);
    let compact = panel.layout().unwrap();
    let (track, share) = compact.head.playback.unwrap();
    assert_eq!(share, 0.75);
    assert!(track.y1 < compact.head.heroes[1].rect.y0);
    let playing = compact.hero_rect("playing").unwrap();
    panel.resize(full);
    panel.set_plate(Some(Plate::Whole));
    panel.rebuild(&cx, Fades::NONE);
    panel.set_plate(panel.plate(Room::of(full, &styles)));
    panel.rebuild(&cx, Fades::NONE);
    let expanded = panel.layout().unwrap();
    let (track, share) = expanded.head.playback.unwrap();
    assert_eq!(share, 0.75);
    assert!(track.width() > playing.width() && track.width() < full.0);
    assert!(track.y1 < expanded.head.heroes[1].rect.y0);
    assert!(expanded.head.heroes[1..].iter().all(|item| item.rect.y0 == expanded.head.heroes[1].rect.y0));
    panel.resize(tile);
    panel.set_plate(None);
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(panel.zoom(), 1.1);
    assert_eq!(panel.layout().unwrap().hero_rect("playing"), Some(playing));
    panel.set_model(clock(Value::NotRecorded(widget_core::Reason::new("Unknown pause state").unwrap())), None);
    panel.resize(full);
    panel.set_plate(Some(Plate::Whole));
    panel.rebuild(&cx, Fades::NONE);
    assert!(panel.layout().unwrap().head.playback.is_none());
}

#[test]
fn active_research_shows_a_separate_bank_for_each_slot_using_the_recorded_limit() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_card::{Card, CardState, Mark, meter::row::Mark as MeterMark, named};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Ctx, Family, Fixed, Value};

    let view = app_shell::catalogue::find(&ViewRef { kind: "active-research".into(), view: "default".into() }).unwrap();
    let views::Program::Card(project) = view.program else { panic!("expected research cards") };
    let options = view.options([("country".into(), views::OptionValue::Country(Some("ZZA".into())))]).unwrap();
    let mut table = Table::new(view.reads[0].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let number = |n: i32| Cell::Value(Value::known(Fixed::from(n)));
    for (slot, days, limit) in [(0, 8, number(8)), (1, 8, number(8)), (2, 2, number(8)), (3, 4, Cell::Empty)] {
        let mut row = vec![Cell::Empty; table.columns().len()];
        row[table.column("slot").unwrap()] = number(slot);
        row[table.column("banked-days").unwrap()] = number(days);
        row[table.column("bank-limit").unwrap()] = limit;
        if slot == 2 {
            row[table.column("status").unwrap()] = Cell::Text(named("Researching"));
            row[table.column("name").unwrap()] = Cell::Text(named("Test Technology"));
            row[table.column("progress").unwrap()] = number(50);
            row[table.column("days-left").unwrap()] = number(11);
        } else {
            row[table.column("status").unwrap()] = Cell::Text(named("Idle"));
        }
        table.push(RowKey::new(format!("ZZA#1/s/{slot}")), row).unwrap();
    }
    let state = dataset::State::new(table);
    let card = project(&options, &state, &state.population, &views::Beside::NONE, 48).unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 520.0, 400.0);
    let layout = Card::layout(&card, None, &CardState::default(), body, &cx, None);
    assert_eq!(layout.visible.len(), 5);
    let expected = [("Test Technology", Some(0.5)), ("2 / 8 Days Banked", Some(0.25)), ("Slot 1", Some(1.0)), ("Slot 2", Some(1.0)), ("4 Days Banked", None)];
    for (row, (label, fraction)) in layout.visible.iter().zip(expected) {
        assert!(row.spoken.spoken.contains(label), "{}", row.spoken.spoken);
        let meter = row.marks.iter().find_map(|m| if let Mark::Meter(row) = m { Some(row) } else { None }).unwrap();
        let track = meter.marks.iter().find_map(|m| if let MeterMark::Track { rect, .. } = m { Some(*rect) } else { None }).unwrap();
        let fill = meter.marks.iter().find_map(|m| if let MeterMark::Fill { rect, .. } = m { Some(rect.from.width()) } else { None });
        assert_eq!(fill, fraction.map(|f| track.width() * f), "{label}");
    }
}

#[test]
fn national_focus_keeps_the_same_track_and_history_while_saving_days() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_card::{Card, CardState, Mark, meter::row::Mark as MeterMark, named};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Ctx, Family, Fixed, TextValue, Value};

    let view = app_shell::catalogue::find(&ViewRef { kind: "national-focus".into(), view: "default".into() }).unwrap();
    let views::Program::Card(project) = view.program else { panic!("expected a focus card") };
    let options = view.options([("country".into(), views::OptionValue::Country(Some("ZZA".into())))]).unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let number = |n: i32| Cell::Value(Value::known(Fixed::from(n)));
    let model = |active, days, limit| {
        let mut table = Table::new(view.reads[0].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let mut row = vec![Cell::Empty; table.columns().len()];
        let name = if active { named("Current focus") } else { TextValue::NotApplicable(dataset::rows::reason("None selected")) };
        row[table.column("name").unwrap()] = Cell::Text(name);
        row[table.column("role").unwrap()] = number(1);
        row[table.column("listed").unwrap()] = number(1);
        row[table.column("progress").unwrap()] = days;
        row[table.column("duration").unwrap()] = limit;
        if active {
            row[table.column("art").unwrap()] = Cell::Art(dataset::art::sprite("mod_active", "Current focus"));
        }
        table.push(RowKey::from("ZZA#1/current"), row).unwrap();
        let mut done = vec![Cell::Empty; table.columns().len()];
        done[table.column("name").unwrap()] = Cell::Text(named("Past focus"));
        done[table.column("role").unwrap()] = number(0);
        done[table.column("completed").unwrap()] = number(24);
        table.push(RowKey::from("ZZA#1/done/0"), done).unwrap();
        let state = dataset::State::new(table);
        project(&options, &state, &state.population, &views::Beside::NONE, 48).unwrap()
    };
    for (width, expanded) in [(320.0, false), (1200.0, true)] {
        let mut state = CardState::default();
        Card::expanded(&mut state, expanded);
        let body = scene_marks::Rect::from_size(0.0, 0.0, width, 380.0);
        let geometry = |active, days, limit, caption: &str, expected: Option<f32>| {
            let card = model(active, days, limit);
            let next = if active { model(false, number(0), number(8)) } else { model(true, number(3), number(70)) };
            let layout = Card::layout(&card, Some(&next), &state, body, &cx, None);
            let mut out = widget_core::Out::new();
            Card::marks(&card, &layout, &state, &cx, &mut out);
            let wants = &out.picture().wants.art;
            assert!(wants.iter().any(|(handle, _)| handle.ends_with(dataset::art::GOAL_UNKNOWN)));
            assert_eq!(wants.iter().any(|(handle, _)| handle.ends_with("mod_active")), active);
            let lead = &layout.visible[0];
            let following = Card::layout(&next, None, &state, body, &cx, None);
            assert_eq!(lead.ids.slot, following.visible[0].ids.slot);
            assert_ne!(lead.ids.marks, following.visible[0].ids.marks);
            assert!(lead.spoken.spoken.contains(caption), "{}", lead.spoken.spoken);
            let art = lead.marks.iter().find_map(|m| if let Mark::Art { rect, .. } = m { Some(*rect) } else { None }).unwrap();
            let meter = lead.marks.iter().find_map(|m| if let Mark::Meter(row) = m { Some(row) } else { None }).unwrap();
            let track = meter.marks.iter().find_map(|m| if let MeterMark::Track { rect, .. } = m { Some(*rect) } else { None }).unwrap();
            let fill = meter.marks.iter().find_map(|m| if let MeterMark::Fill { rect, .. } = m { Some(rect) } else { None });
            assert_eq!(fill.map(|r| r.from.width()), expected.map(|fraction| track.width() * fraction));
            assert!(fill.is_none_or(|r| r.from == r.to), "hold the current fill until the title changes");
            (lead.key.clone(), art, track, layout.row_rect(1), layout.row_rect(2))
        };
        let active = geometry(true, number(35), number(70), "Day 36 Of 70", Some(0.5));
        for days in [0, 1, 2, 8] {
            let caption = format!("{days} / 8 days");
            assert_eq!(geometry(false, number(days), number(8), &caption, Some(days as f32 / 8.0)), active);
        }
        assert_eq!(geometry(false, number(9), number(8), "8 / 8 days", Some(1.0)), active);
        assert_eq!(geometry(false, number(0), number(0), "0 days", Some(0.0)), active);
        assert_eq!(geometry(false, number(1), Cell::Empty, "1 day", None), active);
        assert_eq!(geometry(false, number(3), Cell::Empty, "3 days", None), active);
        assert_eq!(geometry(false, Cell::Empty, number(8), "No National Focus", None), active);
    }
}

#[test]
fn active_and_completed_focus_art_survives_narrow_and_expanded_cards() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_card::{ArtShape, Card, CardBuilder, CardState, ItemLook, Mark, named};
    use widget_core::{Ctx, Family, Format};

    let mut b = CardBuilder::new(0, "Done", Format::Integer);
    b.art_shape(ArtShape::Icon);
    let current = dataset::art::sprite("mod_active", "Active");
    let past = dataset::art::sprite("mod_completed", "Past");
    b.item("active", named("Active")).look(ItemLook::Lead).art(current.clone());
    b.section("completed", named("Completed"));
    b.item("past", named("Past")).art(past.clone());
    let model = b.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let sizes = |width, expanded| {
        let mut state = CardState::default();
        Card::expanded(&mut state, expanded);
        let body = scene_marks::Rect::from_size(0.0, 0.0, width, 340.0);
        let layout = Card::layout(&model, None, &state, body, &cx, None);
        [&current, &past].map(|icon| {
            layout.visible.iter().find_map(|row| row.marks.iter().find_map(|mark| match mark {
                Mark::Art { rect, art, .. } if art == icon => {
                    assert!(rect.y0 >= 0.0 && rect.y1 <= row.slot.height);
                    Some(rect.width())
                }
                _ => None,
            })).unwrap()
        })
    };
    let small = sizes(190.0, false);
    let open = sizes(1200.0, true);
    assert!(open[0] > small[0] && open[1] > small[1]);
}

#[test]
fn expanded_sections_fold_independently_and_reopen_on_the_next_expand() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_card::{Card, CardBuilder, CardState, CardTarget};
    use widget_core::{Ctx, Family, Format, Input, Mods, Nav, Text, TextValue};

    let label = |name: &str| TextValue::Known(Text::new(name).unwrap());
    let mut b = CardBuilder::new(0, "Focus", Format::Integer);
    b.section("active", label("Active"));
    b.item("current", label("In progress"));
    b.section("completed", label("Completed"));
    b.item("past", label("Past focus"));
    let model = b.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 1200.0, 600.0);
    let layout = |state: &CardState| Card::layout(&model, None, state, body, &cx, None);
    let mut state = CardState::default().with_saved(&["completed".into()]);
    assert_eq!(layout(&state).row_rect(3).height(), 0.0);
    Card::expanded(&mut state, true);
    state.list.focus = Some(CardTarget::Row("active".into()));
    let open = layout(&state);
    assert!(open.row_rect(1).height() > 0.0 && open.row_rect(3).height() > 0.0);
    let activate = Input::Key { nav: Nav::Activate, mods: Mods::default(), time_ms: 0 };
    let (mut state, _) = Card::reduce(&model, &open, &state, &activate, &cx);
    Card::expanded(&mut state, true);
    assert_eq!(layout(&state).row_rect(1).height(), 0.0);
    assert_eq!(state.saved(), ["completed"]);
    Card::expanded(&mut state, false);
    let restored = layout(&state);
    assert!(restored.row_rect(1).height() > 0.0);
    assert_eq!(restored.row_rect(3).height(), 0.0);
    Card::expanded(&mut state, true);
    assert!(layout(&state).row_rect(1).height() > 0.0);
}

#[test]
fn expanded_matrix_keeps_the_totals_clear_of_the_rule_and_uses_spare_height() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, Text, TextValue, Value};
    use widget_heat::{Entry, Head, HeatMatrix, MatrixBuilder, MatrixState};

    let mut b = MatrixBuilder::new(0, widget_heat::Scale::sequential(Format::Integer));
    let head = |name: &str| Head::new(TextValue::Known(Text::new(name).unwrap()));
    b.total("Total", Format::Integer, "Others").column("target", head("Target"));
    for name in ["North", "South"] {
        b.row(name, head(name)).cell("target", Entry::value(Value::known(Fixed::from(30)))).margin(Value::known(Fixed::from(45)));
    }
    let model = b.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = scene_marks::Rect::from_size(0.2, 0.8, 1200.0, 600.0);
    let mut state = MatrixState::default();
    let compact = HeatMatrix::layout(&model, None, &state, body, &cx, None);
    HeatMatrix::expanded(&mut state, true);
    let full = HeatMatrix::layout(&model, None, &state, body, &cx, None);
    assert!(full.geo.ch > compact.geo.ch);
    assert_eq!(HeatMatrix::rows_in(&model, &full, body), HeatMatrix::rows_in(&model, &compact, body));
    assert_eq!(full.geo.extent_x, full.geo.grid.width());
    assert_eq!(full.geo.extent_y, full.geo.grid.height());
    assert_eq!(full.geo.grid.height().round(), full.geo.ch * 2.0);
    let rest = full.rest_head.unwrap().0;
    let total = full.margin_head.unwrap().0;
    assert!(rest >= full.geo.grid.x1 + styles.heat_matrix.margin_gap && total > rest);
    for row in full.visible {
        let margin = row.margin.unwrap();
        assert_eq!(margin.rest.unwrap().0, rest);
        assert_eq!(margin.text.unwrap().0, total);
    }
}

#[test]
fn expanded_tables_compare_panes_beside_each_other_only_when_all_columns_fit() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::natural::Room;
    use widget_core::{Ctx, Family, Fixed, Format, Text, TextValue, Value};
    use widget_table::{TableBuilder, TableFamily, TableState, Who};

    let mut b = TableBuilder::new(0);
    let country = b.who("country", "Country").pinned().id();
    let score = b.figure("score", "Participation", Format::Integer).id();
    for side in ["North", "South"] {
        let pane = b.pane(side, TextValue::Known(Text::new(side).unwrap()), None);
        b.row(side).pane(pane).who(country, Who::named(side)).value(score, Value::known(Fixed::from(100)));
    }
    let model = b.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let mut state = TableState::default();
    TableFamily::expanded(&mut state, true);
    let layout = |width| TableFamily::layout(&model, None, &state, scene_marks::Rect::from_size(0.0, 0.0, width, 500.0), &cx, None);
    let wide = layout(1400.0);
    assert!(!wide.stacked && wide.fit.hidden.is_empty());
    assert!(wide.panes[0].x + wide.panes[0].width < wide.panes[1].x);
    let area = (1400.0, wide.natural.height.unwrap());
    assert_eq!(Room::of(area, &styles).grow.by(wide.natural, area), 1.0);
    let narrow = layout(300.0);
    assert!(narrow.stacked);
    assert_eq!(narrow.panes[0].x, narrow.panes[1].x);
}

#[test]
fn faction_members_leave_room_for_the_timeline_and_keep_role_labels_inside_their_bars() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Art, Ctx, Family, Text, TextValue};
    use widget_timeline::{Mark, Timeline, TimelineBuilder, TimelineState, Tone};

    let label = |s: &str| TextValue::Known(Text::new(s).unwrap());
    let flag = Art::new("flag-chain/1/ZZZ", "ZZZ");
    let mut builder = TimelineBuilder::new(60000, 0);
    builder.group("group", label("United Federation of the Northern and Southern Territories")).flag(flag.clone()).sub(label("2 Current · 12 Former")).opens(true);
    builder.run("group", "group", 0, None);
    for (key, name, role, tone) in [("a", "North", "Leader", Tone::Full), ("b", "South", "Member", Tone::Light)] {
        builder.lane(key, label(name)).flag(flag.clone()).within("group");
        builder.run(key, "joined", 0, None).label(label(role)).tone(tone);
    }
    let model = builder.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    for scale in [Scale::ONE, Scale::new(1.25).unwrap()] {
        let tokens = Tokens::resolve(Theme::dark(), scale);
        let styles = FamilyStyles::at(scale);
        let cx = Ctx::new(&tokens, &styles, &text, 1);
        let mut state = TimelineState::default();
        Timeline::expanded(&mut state, true);
        let body = scene_marks::Rect::from_size(0.0, 0.0, 1250.0, 700.0);
        let layout = Timeline::layout(&model, None, &state, body, &cx, None);
        assert!(layout.geo.plot.0 <= styles.timeline.label_width.ceil() + styles.timeline.plot_gap);
        let group = &layout.placed[0];
        let mut lines = 0;
        for mark in &group.head {
            if let Mark::Text { text, origin, .. } = mark {
                assert!(!text.truncated);
                assert!(layout.geo.rows_top + origin.from.y >= text.ascent);
                assert!(origin.from.x + text.width <= layout.geo.plot.0);
                assert!(origin.from.y + text.descent <= group.height);
                lines += 1;
            }
        }
        assert!(lines >= 3);
        assert_eq!(layout.placed.len(), 3);
        for row in &layout.placed[1..] {
            let bar = row.live.iter().find_map(|m| match m {
                Mark::Rect { rect, .. } => Some(rect.from),
                _ => None,
            }).unwrap();
            let (baseline, label) = row.live.iter().find_map(|m| match m {
                Mark::Text { origin, text, .. } => Some((origin.from.y, text)),
                _ => None,
            }).unwrap();
            assert!(baseline - label.ascent > bar.y0 && baseline + label.descent < bar.y1);
            assert!(bar.y0 > 0.0 && bar.y1 < row.height);
            for edge in &row.edges {
                if let Mark::Rect { rect, .. } = edge {
                    assert_eq!((rect.from.y0, rect.from.y1), (bar.y0, bar.y1));
                }
            }
        }
    }
}

#[test]
fn template_comparison_pairs_recorded_details_with_exact_differences() {
    use app_shell::catalogue;
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Bound, Ctx, Family, Fixed, Text, TextValue, Value};
    use widget_models::table::Tone;
    use widget_table::{Mark, TableFamily, TableState, exact_text};

    let view = catalogue::find(&ViewRef { kind: "template-comparison".into(), view: "default".into() }).unwrap();
    let views::Program::Stamped(views::Stamped::Table(project)) = view.program else { panic!("expected template comparison") };
    let table = |index: usize| Table::new(view.reads[index].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let word = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
    let number = |n: i32| Cell::Value(Value::known(Fixed::from(n)));
    let mut panels = table(0);
    panels.push(RowKey::from("division/soft-attack"), vec![word("Soft Attack"), word("Combat Stats"), number(0), number(1), number(0)]).unwrap();
    let panels = dataset::State::new(panels);
    let mut templates = table(1);
    let mut equipment = table(3);
    let support = "Assault Engineer Company, Medium Flame Tank Company, Armored Recon Company, Logistics Company";
    for (key, name, cost, attack, fill) in [("17", "Cavalry", 12000, 30, 100), ("18", "Armour", 11000, 50, 90)] {
        let mut row = vec![Cell::Empty; templates.columns().len()];
        for (column, cell) in [
            ("name", word(name)), ("country", word("ZZA#7")), ("manpower", number(cost)), ("soft-attack", number(attack)),
            ("counter", Cell::Art(dataset::art::unit(name, name))),
            ("fielded", number(2)), ("line", word(name)), ("support", if key == "18" { word(support) } else { Cell::Text(TextValue::NotApplicable(dataset::rows::reason("None"))) }),
        ] {
            row[templates.column(column).unwrap()] = cell;
        }
        templates.push(RowKey::from(key), row).unwrap();
        let mut row = vec![Cell::Empty; equipment.columns().len()];
        row[equipment.column("manpower").unwrap()] = number(fill);
        row[equipment.column("short").unwrap()] = if key == "17" { number(0) } else { Cell::Value(Value::partial(Fixed::from(3), dataset::rows::reason("Incomplete"), Bound::Partial)) };
        equipment.push(RowKey::new(format!("s7/{key}")), row).unwrap();
    }
    let sides = [views::Side::Read(dataset::State::new(templates).into()), views::Side::Without("Unavailable".into()), views::Side::Read(dataset::State::new(equipment).into())];
    let beside = views::Beside::new(&view.reads[1..], &sides);
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    for (base, other, attack, better, worse) in [("17", "18", "+20", Tone::Positive, Tone::Negative), ("18", "17", "−20", Tone::Negative, Tone::Positive)] {
        let options = view.options([("templates".into(), views::OptionValue::Rows(vec![base.into(), other.into()]))]).unwrap();
        let model = project(&options, &panels, &panels.population, &beside, 0).unwrap();
        let foot = TableFamily::foot(&model, &TableState::default(), &cx);
        assert_eq!(foot.scope.unwrap().text(), "2 Templates");
        let index = |key: &str| model.rows.position(&RowKey::from(key)).unwrap();
        let figure = |key: &str, column: &str| model.rows.cell(index(key), model.column(column).unwrap()).figure().unwrap();
        assert!(figure("stat:soft-attack", base).note.is_none());
        assert_eq!(figure("stat:soft-attack", other).note.as_ref().unwrap().as_str(), attack);
        assert_eq!(figure("stat:soft-attack", other).note_tone, better);
        assert_eq!(figure("stat:manpower", other).note_tone, better);
        assert_eq!(figure("stat:fielded:manpower", other).note_tone, worse);
        assert!(figure("stat:fielded:short", other).note.is_none());
        assert_eq!(exact_text(&model, index("support"), model.column("17").unwrap()), "None");
        let column = model.column("18").unwrap();
        assert_eq!(exact_text(&model, index("support"), column), support);
        for (width, expanded) in [(400.0, false), (1000.0, true)] {
            let mut state = TableState::default();
            TableFamily::expanded(&mut state, expanded);
            let body = scene_marks::Rect::from_size(0.0, 0.0, width, 800.0);
            let layout = TableFamily::layout(&model, None, &state, body, &cx, None);
            assert!(layout.fit.cols.iter().all(|c| !c.bars));
            if expanded {
                assert!((layout.fit.room - layout.fit.content).abs() < 1.0);
                for key in [base, other] {
                    let head = layout.heads.iter().find(|h| h.column == model.column(key).unwrap()).unwrap();
                    let (icon, _) = head.icon.as_ref().unwrap();
                    assert!(icon.height() > styles.table.subject_art_h);
                    assert!(icon.y0 > head.rect.y0 && icon.y1 < head.rect.y1);
                    assert!(head.whole && head.x >= icon.x1 + styles.table.flag_gap);
                    assert!(head.x + head.text.width < head.tools[0].1.x0);
                }
            }
            let cell = layout.placed(&"support".into()).unwrap().outs.iter().find(|cell| cell.column == column).unwrap();
            assert_eq!(cell.partial, !expanded);
            if expanded {
                assert!(cell.marks.iter().filter(|m| matches!(m, Mark::Text { .. })).count() > 1);
            }
        }
    }
    let single = view.options([("templates".into(), views::OptionValue::Rows(vec!["18".into()]))]).unwrap();
    let model = project(&single, &panels, &panels.population, &beside, 0).unwrap();
    let mut state = TableState::default();
    TableFamily::expanded(&mut state, true);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 1000.0, 800.0);
    let layout = TableFamily::layout(&model, None, &state, body, &cx, None);
    let column = model.column("18").unwrap();
    let header = layout.heads.iter().find(|h| h.column == column).unwrap();
    assert!(header.icon.is_some() && header.rect.width() > layout.heads[0].rect.width());
    let cell = layout.placed(&"support".into()).unwrap().outs.iter().find(|cell| cell.column == column).unwrap();
    assert!(!cell.partial);

    let options = view.options([("templates".into(), views::OptionValue::Rows(vec!["absent".into(), "17".into(), "18".into()]))]).unwrap();
    let old = dataset::State::new(table(0));
    let model = project(&options, &old, &old.population, &beside, 0).unwrap();
    let foot = TableFamily::foot(&model, &TableState::default(), &cx);
    let dropped = widget_core::frame::Scope::said("Templates");
    let scope = widget_core::frame::counted_scope(foot.scope.as_ref(), Some(&dropped)).unwrap();
    assert_eq!(scope.text(), "3 Templates · 1 Not At This Date");
    assert!(model.rows.position(&RowKey::from("stat:soft-attack")).is_some());
    let row = model.rows.position(&RowKey::from("stat:manpower")).unwrap();
    let cell = |column: &str| model.rows.cell(row, model.column(column).unwrap()).figure().unwrap();
    assert!(cell("absent").value.measured().is_none());
    assert!(cell("17").note.is_none());
    assert_eq!(cell("18").note_tone, Tone::Positive);
}

fn widget_definitions() -> std::sync::Arc<dataset::definitions::Definitions> {
    use dataset::definitions::{Decision, DefinitionSource, Definitions, EquipmentStat, Focus, FocusDetails, FocusIcon, Goal, Hasher, Idea, LeaderTrait, Operation, TokenOf};
    use native_land::template_stats::stat_labels;
    use std::sync::Arc;

    struct Source;
    impl DefinitionSource for Source {
        fn equipment_stat(&self, index: u32) -> Result<Option<EquipmentStat>, String> {
            Ok(stat_labels().find(|(i, _)| *i == index as usize).map(|(_, label)| EquipmentStat {
                keyword: String::new(), label_key: label.to_owned(), higher_is_better: true,
            }))
        }
        fn define_fixed5(&self, _: &str, _: &str) -> Result<i64, String> { Ok(0) }
        fn unit_category_mask(&self, _: &str) -> Result<Option<u64>, String> { Ok(Some(1)) }
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn focus_details(&self, token: &str, _: bool, _: Option<&str>) -> Result<Option<FocusDetails>, String> {
            let icon = FocusIcon::Scripted { fallback: Some("mod_default".into()) };
            Ok(Some(FocusDetails { name_key: token.to_owned(), duration_fixed5: Ok(None), icon: Ok(icon) }))
        }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
        fn digest(&self, _: &mut Hasher) {}
    }
    Arc::new(Definitions::with_source(Arc::new(Source)))
}

#[test]
fn national_focus_reselects_scripted_art_after_a_leader_change_and_rewind() {
    use dataset::keyed::{NameKey, Named};
    use dataset::{Facts, Names, Scripted};
    use std::sync::Arc;
    use widget_core::model::Cell;

    struct Source;
    impl dataset::NameSource for Source {
        fn lookup(&self, key: &str) -> Result<Option<String>, String> { Ok(Some(key.into())) }
        fn scripted(&self, key: &str, _: &[(&str, dataset::Arg<'_>)]) -> Option<String> {
            (key == "dynamic_title").then(|| "[Leader]".into())
        }
        fn digest(&self, _: &mut blake3::Hasher) {}
    }
    impl dataset::ScriptedSource for Source {
        fn expand(&self, _: dataset::Scope<'_>, hour: i32, _: &str, _: &str) -> Result<String, String> {
            Ok(format!("Leader at {hour}"))
        }
        fn focus_icon(&self, tag: &str, hour: i32, _: &str, continuous: bool) -> Result<String, String> {
            assert_eq!(tag, "ZZA");
            assert!(!continuous);
            match hour {
                10 => Ok("mod_first".into()),
                11 => Ok("mod_second".into()),
                _ => Err("leader unavailable".into()),
            }
        }
    }
    let facts = Facts {
        definitions: widget_definitions(),
        names: Arc::new(Names::with_source(Arc::new(Source))),
        scripted: Arc::new(Scripted::with_source(Arc::new(Source))),
        ..Facts::default()
    };
    let resolve = catalogue_native::REGISTRY.namings.iter().find(|n| n.dataset == "politics.focus").unwrap().resolver.unwrap().resolve;
    for token in ["plain_title", "dynamic_title"] {
        let key = NameKey::List(vec![NameKey::Code(0), NameKey::Spelling(token.into()), NameKey::Code(0), NameKey::Recorded("ZZA".into())]);
        for (hour, sprite) in [(10, "mod_first"), (11, "mod_second"), (12, "mod_default"), (10, "mod_first")] {
            let Some(Named::Cells(cells)) = resolve(&facts, "ZZA#1/current", Some(&key), hour) else { panic!() };
            let Cell::Art(art) = &cells[1] else { panic!() };
            let title = if token == "dynamic_title" { format!("Leader at {hour}") } else { token.to_owned() };
            assert_eq!(art.short.as_ref(), title);
            if hour == 12 {
                assert_eq!(dataset::art::stand_in(&art.handle).0, Some(sprite));
                assert_eq!(dataset::art::missing_reason(&art.handle), Some("leader unavailable"));
            } else {
                assert!(art.handle.ends_with(sprite));
            }
        }
    }
}

#[test]
fn division_template_stats_use_the_composition_country_for_shared_local_battalions() {
    use native_land::template_stats::{Framed, Rows, Template, division::stat};
    use replay_data::rows::{SimulationFeatureRow, SubunitDesign, SubunitDesignRow, TemplateSubunit, VariantStatsRow};
    let battalion = |scope, hp| {
        let mut stats = vec![0; VariantStatsRow::BASE_STAT_COUNT];
        stats[stat::MAX_STRENGTH] = hp;
        SubunitDesignRow { scope, token: 17, design: SubunitDesign { stats, ..Default::default() }, ..Default::default() }
    };
    let designs = [battalion(SubunitDesignRow::GLOBAL, 100_000), battalion(2, 200_000), battalion(3, 300_000)];
    let rows = Rows {
        designs: &designs, features: &[SimulationFeatureRow::default()], variants: &[], lanes: &[], upgrades: &[],
        modules: &[], rosters: &[], lexical: &[], links: &[],
    };
    let mut designer = Framed::new(widget_definitions(), rows);
    let mut hp = |scope, local| {
        let units = [TemplateSubunit { token: 17, local, count: 1 }];
        designer.figures(&Template { scope, owner: 2, subunits: &units, excluded: &[] }).and_then(|figures| figures.raw("hp").unwrap())
    };
    assert_eq!(hp(2, 1), Ok(200_000));
    assert_eq!(hp(3, 1), Ok(300_000));
    assert_eq!(hp(3, 0), Ok(100_000));
    assert!(hp(4, 1).is_err());
    assert!(hp(SubunitDesignRow::GLOBAL, 1).is_err());
}

#[test]
fn division_template_and_equipment_copies_require_a_draft_and_reopen_at_their_own_hour() {
    use app_details::details::game::{DESIGNER, DIVISION, DesignVersions};
    use app_state::settings::WindowViews;
    use native_land::template_view::TemplateShown;
    use viewer_game_windows::facts::View;

    let template = |hour| TemplateShown { template: 51, hour, stats: Vec::new() }.subject();
    let mut settings: WindowViews = serde_json::from_str("{}").unwrap();
    assert!(settings.designs.is_empty());
    for (endpoint, subject, later) in [(DIVISION, template(41), template(60)), (DESIGNER, "design:51".to_owned(), "design:51".to_owned())] {
        let source = DesignVersions::new(endpoint, &subject, "Campaign", 1, &settings.designs).unwrap();
        let mut view = View { sub_view: Some("{}".to_owned()), ..View::default() };
        assert!(source.save(&view, 41).is_none());
        view.draft = true;
        view.design_name = Some("First".to_owned());
        let first = source.save(&view, 41).unwrap();
        settings.designs.push(first.clone());
        let encoded = serde_json::to_string(&settings).unwrap();
        let reopened: WindowViews = serde_json::from_str(&encoded).unwrap();
        let versions = |recording, branch| DesignVersions::new(endpoint, &later, recording, branch, &reopened.designs).unwrap();
        for mut unrelated in [versions("Elsewhere", 1), versions("Campaign", 2)] {
            unrelated.step(true);
            assert!(unrelated.selected().is_none());
        }
        let mut copies = versions("Campaign", 1);
        assert!(copies.selected().is_none());
        copies.step(false);
        assert_eq!(copies.selected(), Some(&first));
        assert_eq!(copies.selected().unwrap().hour, 41);
        view.draft = false;
        assert!(copies.save(&view, 41).is_none());
        view.draft = true;
        view.design_name = Some("Second".to_owned());
        settings.designs.push(copies.save(&view, 41).unwrap());
        let mut copies = DesignVersions::new(endpoint, &later, "Campaign", 1, &settings.designs).unwrap();
        copies.step(true);
        assert_eq!(copies.selected(), Some(&first));
        copies.step(true);
        assert_eq!(copies.selected().unwrap().name.as_deref(), Some("Second"));
        let mut renamed = settings.designs.clone();
        renamed.iter_mut().find(|design| **design == first).unwrap().name = Some("Other".to_owned());
        assert_eq!(copies.follow(&renamed), Some(false), "renaming another design leaves the one shown, even when they hold the same edit");
        copies.follow(&settings.designs);
        renamed = settings.designs.clone();
        renamed.iter_mut().rfind(|design| **design != first).unwrap().name = Some("Second Again".to_owned());
        copies.follow(&renamed);
        assert_eq!(copies.selected().unwrap().name.as_deref(), Some("Second Again"), "renaming the one shown keeps it shown");
        copies.follow(&settings.designs);
        let mut fewer = settings.designs.clone();
        fewer.retain(|design| *design != first);
        let last = fewer.last_mut().unwrap();
        last.name = Some("Renamed".to_owned());
        assert_eq!((copies.follow(&fewer), copies.follow(&fewer)), (Some(true), None));
        assert_eq!(copies.selected().unwrap().name.as_deref(), Some("Renamed"), "an open window follows the design it shows when another is removed and it is renamed");
        assert_eq!((copies.follow(&[]), copies.selected()), (Some(true), None), "a design that is removed is no longer shown");
        assert_eq!(copies.follow(&settings.designs), Some(false), "the original stays shown when a design is added");
        copies.step(false);
        copies.step(true);
        assert!(copies.selected().is_none());
    }
}

#[test]
fn template_comparison_ranks_six_countries_drags_the_baseline_and_opens_all_designer_stats() {
    use native_land::{template_stats, template_view};
    use scene_marks::{Fades, Rect};
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::panel::PanelView;
    use widget_core::{Body, Button, Clock, Ctx, Fixed, FrameContent, Intent, Panel, Subject, Text, TextValue, Value};
    use widget_table::TableFamily;

    app_shell::install();
    let view = app_shell::catalogue::find(&ViewRef { kind: "template-comparison".into(), view: "default".into() }).unwrap();
    let views::Program::Stamped(views::Stamped::Table(project)) = view.program else { panic!("expected template comparison") };
    let table = |i: usize| Table::new(view.reads[i].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let word = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
    let number = |n: i32| Cell::Value(Value::known(Fixed::from(n)));
    let panels = dataset::State::new(table(0));
    let mut templates = table(1);
    for (key, tag, attack) in [
        ("1", "AAA", 90001), ("2", "AAA", 90002), ("3", "BBB#1", 95000), ("4", "BBB#2", 80000),
        ("5", "CCC", 70000), ("6", "DDD", 60000), ("7", "EEE", 50000), ("8", "FFF", 40000),
    ] {
        let mut row = vec![Cell::Empty; templates.columns().len()];
        for stat in template_stats::COLUMNS {
            row[templates.column(stat.key).unwrap()] = number(1);
        }
        for (name, value) in [
            ("country", word(tag)), ("name", word(&format!("Division {key}"))), ("width", number(18)), ("manpower", number(9000)),
            ("training-time", number(90)), ("fielded", number(if key == "1" { 50 } else { 0 })),
            ("soft-attack", Cell::Value(Value::known(Fixed::new(attack, 3).unwrap()))),
        ] {
            row[templates.column(name).unwrap()] = value;
        }
        templates.push(RowKey::from(key), row).unwrap();
    }
    let sides = [views::Side::Read(dataset::State::new(templates).into()), views::Side::Without("Unavailable".into()), views::Side::Without("Unavailable".into())];
    let beside = views::Beside::new(&view.reads[1..], &sides);
    let project = |options: views::Options| project(&options, &panels, &panels.population, &beside, 42).unwrap();
    let model = project(view.options([]).unwrap());
    let keys: Vec<_> = model.columns().iter().enumerate().filter(|(i, _)| model.look(*i).subject.is_some()).map(|(_, column)| column.key.as_ref()).collect();
    assert_eq!(keys, ["3", "2", "4", "5", "6", "7"]);
    for key in template_stats::COLUMNS.iter().map(|spec| spec.key).chain(["width", "manpower", "training-time"]) {
        assert!(model.rows.position(&RowKey::new(format!("stat:{key}"))).is_some(), "{key}");
    }
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let subject = Subject { subject: "Template Comparison".into(), things: "Templates".into(), loading_label: None, pinned: false };
    let mut panel = Panel::<TableFamily>::new(FrameContent { title: subject.subject.clone(), ..Default::default() }, subject, (1200.0, 760.0));
    panel.set_model(model, None);
    panel.set_body(Body::Picture);
    panel.set_plate(Some(widget_core::natural::Plate::Whole));
    let draw = |panel: &mut Panel<TableFamily>| {
        panel.rebuild(&cx, Fades::NONE);
        panel.pose(&cx, &Clock::still(0.0));
    };
    draw(&mut panel);
    let headers: Vec<Rect> = panel.layout().unwrap().heads.iter().map(|head| head.rect).collect();
    assert_eq!(headers.len(), 7);
    assert!(headers[6].x1 <= 1200.0);
    let from = headers[6].centre();
    let to = headers[1].centre();
    panel.press(&cx, from, Button::Primary);
    panel.pointer_move(&cx, to);
    draw(&mut panel);
    let intents = panel.release(&cx, to, Button::Primary);
    let [Intent::Rows { option, keys }] = intents.as_slice() else { panic!("expected a reorder, got {intents:?}") };
    assert_eq!(&**option, "templates");
    assert_eq!(keys.iter().map(|k| &**k).collect::<Vec<_>>(), ["7", "3", "2", "4", "5", "6"]);
    let changed = project(view.options([(option.to_string(), views::OptionValue::Rows(keys.clone()))]).unwrap());
    assert_eq!(changed.look(changed.column("7").unwrap()).subject.as_ref().unwrap().mark.as_deref(), Some("Baseline"));
    let attack = changed.rows.position(&RowKey::from("stat:soft-attack")).unwrap();
    assert_eq!(changed.rows.cell(attack, changed.column("3").unwrap()).figure().unwrap().note.as_ref().unwrap().as_str(), "+45");
    panel.set_model(changed, None);
    draw(&mut panel);
    let point = panel.layout().unwrap().heads[1].rect.centre();
    panel.press(&cx, point, Button::Primary);
    let intents = panel.release(&cx, point, Button::Primary);
    let [Intent::OpenDetail(open)] = intents.as_slice() else { panic!("expected the designer, got {intents:?}") };
    assert_eq!(&*open.endpoint.0, template_view::DETAIL);
    let shown = template_view::TemplateShown::of(&open.subject.0).unwrap();
    assert_eq!((shown.template, shown.hour), (7, 42));
    assert_eq!(shown.stats.len(), template_stats::COLUMNS.len());
    assert!(shown.stats.iter().all(|(_, value)| value.is_ok()));
}

#[test]
fn comparison_headers_keep_tools_at_the_trailing_edge() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Art, Ctx, Family, Fixed, Format, Value};
    use widget_table::{Subject, TableBuilder, TableFamily, TableState, TableTarget, Who};

    let mut table = TableBuilder::new(0);
    table.picks("designs");
    let name = table.who("stat", "Stat").pinned().id();
    let subject = Subject { art: Some(Art::new("mod/tank", "Tank")), flag: None, sub: None, short: None, mark: None, detail: None };
    let long = "Panzergrenadierdivision";
    let left = table.figure("a", long, Format::Integer).subject(subject.clone()).unsortable().bars().grow().widest(&[long]).id();
    let right = table.figure("b", "Cavalry", Format::Integer).subject(subject).unsortable().bars().grow().widest(&["Cavalry"]).id();
    table.row("attack").who(name, Who::named("Attack")).value(left, Value::known(Fixed::from(5))).value(right, Value::known(Fixed::from(9)));
    let model = table.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    for (width, expanded) in [(260.0, false), (850.0, true)] {
        let mut state = TableState::default();
        TableFamily::expanded(&mut state, expanded);
        let body = scene_marks::Rect::from_size(0.0, 0.0, width, 240.0);
        let layout = TableFamily::layout(&model, None, &state, body, &cx, None);
        for (key, count) in [("a", 1), ("b", 2)] {
            let head = layout.heads.iter().find(|h| h.column == model.column(key).unwrap()).unwrap();
            assert_eq!(head.tools.len(), count);
            assert!(!head.text.glyphs.is_empty());
            let first = head.tools[0].1;
            assert!(first.x0 > head.x);
            let tip = widget_table::tooltip(&model, &layout, &TableTarget::Head(key.into()));
            if expanded {
                assert!(first.x0 >= head.x + styles.table.subject_art_w);
                assert!(tip.is_none());
            } else if key == "b" {
                assert_eq!(head.text, cx.shape("Cavalry", styles.table.subject_name_font, None));
                assert!(head.x + head.text.width > first.x0);
                assert!(first.y1 <= head.rect.y0 + cx.ty(styles.table.subject_name_font).line_height);
                assert!(tip.is_none());
            } else {
                assert!(head.text.truncated);
                assert_eq!(tip.unwrap().title, long);
            }
            let last = head.tools.last().unwrap().1;
            assert!(last.x1 <= head.rect.x1 && last.x1 >= head.rect.x1 - styles.table.cell_pad_x);
        }
    }
}

#[test]
fn trade_resource_icons_fit_beside_the_heading_and_sort_arrow() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::value::Direction;
    use widget_core::{Ctx, Family, Fixed, Format, Out, Value};
    use widget_table::{TableBuilder, TableFamily, TableState, Who};

    let icon = dataset::resources::column_art("part:mod_steel#2", "part:").unwrap();
    assert_eq!(icon, dataset::art::resource("mod_steel", 2, "mod_steel"));
    assert_eq!(dataset::resources::column_art("ic:resource:17", "ic:"), None);
    let mut table = TableBuilder::new(0);
    let partner = table.who("partner", "Partner").pinned().id();
    let steel = table.figure("part:mod_steel#2", "Steel", Format::Integer).icon(icon.clone()).id();
    table.sort(steel, Direction::Descending);
    table.row("a").who(partner, Who::named("Trade Partner")).value(steel, Value::known(Fixed::from(75)));
    let model = table.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let mut state = TableState::default();
    TableFamily::expanded(&mut state, true);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 1000.0, 320.0);
    let layout = TableFamily::layout(&model, None, &state, body, &cx, None);
    let head = layout.heads.iter().find(|head| head.column == model.column("part:mod_steel#2").unwrap()).unwrap();
    let (rect, art) = head.icon.as_ref().unwrap();
    assert_eq!(art, &icon);
    assert!(head.whole && head.sorted.is_some());
    assert_eq!(head.x - rect.x1, styles.table.icon_gap);
    assert!(head.arrow_x > head.x + head.text.width && head.arrow_x < head.rect.x1);
    let mut out = Out::new();
    TableFamily::marks(&model, &layout, &state, &cx, &mut out);
    assert!(out.picture().wants.art.iter().any(|(handle, _)| handle == &icon.handle));
}

#[test]
fn commander_skill_icons_stay_next_to_their_own_values() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Art, Ctx, Family, Fixed, Format, Value};
    use widget_table::{Kind, Mark, TableBuilder, TableFamily, Who};

    let mut table = TableBuilder::new(0);
    let commander = table.who("commander", "Commander").pinned().id();
    let skill = table.figure_as("skill", "Skill", Format::Integer, Kind::Skill).icon(Art::new("mod/skill", "Skill")).id();
    let attack = table.figure_as("attack", "Attack", Format::Integer, Kind::Skill).icon(Art::new("mod/attack", "Attack")).id();
    let won = table.figure("won", "Won", Format::Integer).id();
    for (key, name, level, strength, wins) in [("a", "General", 8, 10, 8), ("b", "General B", 10, 8, 21)] {
        table.row(key).who(commander, Who::named(name))
            .value(skill, Value::known(Fixed::from(level)))
            .value(attack, Value::known(Fixed::from(strength)))
            .value(won, Value::known(Fixed::from(wins)));
    }
    let model = table.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    for width in [400.0, 1000.0] {
        let body = scene_marks::Rect::from_size(0.0, 0.0, width, 200.0);
        let layout = TableFamily::layout(&model, None, &Default::default(), body, &cx, None);
        let pair = |row: &str, key: &str| {
            let row = layout.placed(&row.into()).unwrap();
            let column = model.column(key).unwrap();
            let cell = row.outs.iter().find(|cell| cell.column == column).unwrap();
            let icon = cell.marks.iter().find_map(|mark| match mark {
                Mark::TrimmedArt { rect, .. } => Some(rect),
                _ => None,
            });
            let value_x = cell.marks.iter().find_map(|mark| match mark {
                Mark::Text { origin, .. } => Some(origin.x),
                _ => None,
            }).unwrap();
            let head = layout.heads.iter().find(|head| head.column == column).unwrap();
            let col = layout.fit.cols.iter().find(|col| col.column == column).unwrap();
            assert_eq!(head.x, (head.rect.x0 + col.lead + col.pad).round(), "{key} at {width}");
            if key == "won" {
                assert_eq!(value_x, head.x, "{key} at {width}");
            } else {
                let icon = icon.unwrap();
                assert_eq!(icon.x0, head.x, "{key} at {width}");
                assert_eq!(value_x - icon.x1, styles.table.icon_gap, "{key} at {width}");
            }
            value_x
        };
        for key in ["skill", "attack", "won"] {
            assert_eq!(pair("a", key), pair("b", key), "{key} at {width}");
        }
    }
}

#[test]
fn flags_fill_their_slots_when_a_square_sprite_is_cached() {
    use scene_marks::{ArtId, ArtSize, Fades, Key, Rect, Scene};
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::art::{ArtAtlas, ArtLook};
    use widget_core::{Art, Ctx, Out};

    struct Square;
    impl ArtAtlas for Square {
        fn sprite(&self, _: &str, _: ArtSize) -> Option<ArtId> {
            Some(ArtId(1))
        }

        fn settled(&self, handle: &str, _: ArtSize) -> bool {
            handle == "picture"
        }

        fn look(&self, _: ArtId) -> Option<ArtLook> {
            ArtLook::of([13, 13], &[255; 13 * 13 * 4])
        }
    }

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1).with_art(&Square);
    let mut out = Out::<()>::new();
    let slot = Rect::from_size(10.0, 10.0, 20.0, 13.0);
    let flag = Art::new("flag-chain/1/AAA", "AAA");
    widget_core::art::art_alone(&mut out, Key::of("flag"), slot, &flag, 0.0, &cx);
    widget_core::art::art(&mut out, Key::of("picture"), slot, &Art::new("picture", "Event"), 0.0, &cx);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    assert_eq!(scene.painted_bounds(Key::of("flag")).unwrap().0, slot);
    assert_eq!(scene.painted_bounds(Key::of("picture")).unwrap().0.width(), 13.0);
    assert_eq!(picture.wants.art, [(flag.handle, [20, 13])]);
}

#[test]
fn event_feed_centres_the_event_and_date_independently() {
    use scene_style::{Density, FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Value, date::HOUR_EPOCH};
    use widget_models::table::{Feed, feed as key};
    use widget_table::{Mark, TableBuilder, TableFamily, Who};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::light(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    for (width, density) in [(260.0, Density::Compact), (440.0, Density::Normal), (520.0, Density::Comfortable)] {
        let mut log = TableBuilder::log(HOUR_EPOCH, None);
        log.feed(Feed::Cards).density(density).no_header();
        let date = log.date("date", "Date").hidden().id();
        let title = log.who(key::TITLE, "Event").id();
        let actor = log.who(key::ACTOR, "Country").id();
        let chosen = log.text(key::CHOSEN, "Chosen").absent_as(Value::NotApplicable(dataset::rows::reason("No choice"))).id();
        for (key, name) in [("short", "News"), ("wrapped", "A new proposal\nfor the cabinet"), ("choice", "Proposal")] {
            let row = log.row(key).hour(HOUR_EPOCH).at(date, HOUR_EPOCH).who(title, Who::named(name)).who(actor, Who::named("Zedland"));
            if key == "choice" {
                row.label(chosen, "Accept");
            }
        }
        let model = log.build().unwrap();
        let body = scene_marks::Rect::from_size(0.0, 0.0, width, 300.0);
        let layout = TableFamily::layout(&model, None, &Default::default(), body, &cx, None);
        for key in ["short", "wrapped", "choice"] {
            let row = layout.placed(&key.into()).unwrap();
            let labels = row.marks.iter().filter_map(|(_, mark)| match mark {
                Mark::Text { origin, text, .. } if !text.glyphs.is_empty() => Some((origin, text)),
                _ => None,
            });
            let date_x = labels.clone().map(|(origin, _)| origin.x).reduce(f32::max).unwrap();
            for date in [true, false] {
                let mut top = row.height;
                let mut bottom = 0.0_f32;
                for (origin, text) in labels.clone().filter(|(origin, _)| (origin.x == date_x) == date) {
                    top = top.min(origin.y - text.ascent);
                    bottom = bottom.max(origin.y + text.descent);
                    if !date {
                        assert!(origin.x + text.width <= date_x, "{key} overlaps its date at {width}");
                    }
                }
                assert!(bottom > top);
                assert!((f32::midpoint(top, bottom) - row.height * 0.5).abs() <= 1.5, "{key} at {width}, date={date}, {top}..{bottom} in {}", row.height);
            }
        }
    }
}

#[test]
fn event_feed_shows_a_single_news_recipient_by_flag_and_name() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Art, Ctx, Family, icons::Icon, tooltip::Of};
    use widget_models::table::{Feed, feed as key};
    use widget_table::{Mark, TableBuilder, TableFamily, Who};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::light(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 440.0, 300.0);
    for feed in [Feed::Cards, Feed::Day] {
        let mut log = TableBuilder::log(100, None);
        log.feed(feed).no_header();
        let date = log.date("date", "Date").hidden().id();
        let title = log.who(key::TITLE, "Event").id();
        let seen = log.flags(key::SEEN, "Seen By").id();
        let recipient = Who::named("Zedland").art(Art::new("flag-chain/1/ZZA", "ZZA"));
        let news = Who::named("News").art(dataset::art::sprite("GFX_news", "News"));
        log.row("one").at(date, 100).who(title, news.clone()).flags(seen, vec![recipient.clone()]);
        log.row("many").at(date, 99).who(title, news).flags(seen, vec![recipient, Who::named("Bexmark")]);
        let model = log.build().unwrap();
        let layout = TableFamily::layout(&model, None, &Default::default(), body, &cx, None);
        let one = layout.placed(&"one".into()).unwrap();
        let many = layout.placed(&"many".into()).unwrap();
        assert!(one.marks.iter().any(|(_, mark)| matches!(mark, Mark::Art { art, .. } if &*art.short == "ZZA")));
        assert!(!one.marks.iter().any(|(_, mark)| matches!(mark, Mark::Icon { icon: Icon::Globe, .. })));
        assert!(many.marks.iter().any(|(_, mark)| matches!(mark, Mark::Icon { icon: Icon::Globe, .. })));
        if feed == Feed::Cards {
            assert!(one.said.has(&Of::sub(), "Zedland"));
            assert!(many.said.has(&Of::sub(), "2 Countries"));
        }
    }
}

#[test]
fn event_feed_groups_both_flags_ahead_of_the_event() {
    use scene_style::{Density, FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Art, Ctx, Family, icons::Icon};
    use widget_models::table::{Feed, feed as key};
    use widget_table::{Mark, TableBuilder, TableFamily, Who};

    let text = scene_text::TextSystem::bundled_only();
    let primary = Who::named("First").art(Art::new("flag-chain/1/AAA", "AAA"));
    let other = Art::new("flag-chain/1/BBB", "BBB");
    for feed in [Feed::Day, Feed::Cards] {
        for (width, density, scale) in [(240.0, Density::Compact, 0.9), (380.0, Density::Normal, 1.035), (900.0, Density::Normal, 1.0)] {
            let scale = Scale::new(scale).unwrap();
            let tokens = Tokens::resolve(Theme::dark(), scale);
            let styles = FamilyStyles::at(scale);
            let cx = Ctx::new(&tokens, &styles, &text, 1);
            let mut log = TableBuilder::log(100, None);
            log.feed(feed).density(density).no_header();
            let date = log.date("date", "Date").hidden().id();
            let title = log.who(key::TITLE, "Event").id();
            let actor = log.who(key::ACTOR, "Country").id();
            let targets = log.flags(key::TARGETS, "Countries").id();
            let kind = log.text(key::KIND, "Kind").id();
            log.row("release").at(date, 100).who(actor, primary.clone()).label(kind, "Released")
                .who(title, Who::named("Released: Second")).flags(targets, vec![Who::named("Second").art(other.clone())]);
            log.row("join").at(date, 99).who(actor, primary.clone()).label(kind, "Joined Faction")
                .who(title, Who::named("Joined Faction: Axis").art(other.clone())).flags(targets, vec![]);
            let model = log.build().unwrap();
            let body = scene_marks::Rect::from_size(0.0, 0.0, width, 300.0);
            let layout = TableFamily::layout(&model, None, &Default::default(), body, &cx, None);
            for row in ["release", "join"] {
                let marks = &layout.placed(&row.into()).unwrap().marks;
                let flag = |tag: &str| marks.iter().find_map(|(_, mark)| match mark {
                    Mark::Art { rect, art, .. } if &*art.short == tag => Some(*rect),
                    _ => None,
                }).unwrap();
                let arrow = marks.iter().find_map(|(_, mark)| match mark {
                    Mark::Icon { rect, icon: Icon::Arrow, .. } => Some(rect),
                    _ => None,
                }).unwrap();
                let title_x = marks.iter().find_map(|(_, mark)| match mark {
                    Mark::Text { origin, ink, .. } if *ink == cx.ink(styles.table.primary_ink) => Some(origin.x),
                    _ => None,
                }).unwrap();
                let (first, second) = (flag("AAA"), flag("BBB"));
                assert_eq!((first.y0, first.y1, first.width()), (second.y0, second.y1, second.width()));
                assert!(first.x1 <= arrow.x0 && arrow.x1 <= second.x0 && second.x1 < title_x, "{row} in {feed:?} at {width}");
                if feed == Feed::Cards {
                    let caption = marks.iter().any(|(_, mark)| matches!(mark, Mark::Text { origin, ink, .. }
                        if origin.x == title_x && *ink == cx.ink(styles.table.tertiary_ink)));
                    assert!(!caption, "{row} repeats its event kind under the title at {width}");
                }
            }
        }
    }
}

#[test]
fn compact_event_tables_keep_the_picture_and_the_source_and_target_flags() {
    use dataset::log::Occurrence;
    use dataset::log_read::{Page, Row};
    use dataset::tenures::{Tenure, Tenures};
    use scene_style::{ColourRole, FamilyStyles, Scale, Theme, Tokens};
    use widget_core::model::{Cell, Paint};
    use widget_core::{Art, Ctx, Family, Fixed, Text, TextValue, Value};
    use widget_table::{Mark, TableFamily};

    app_shell::install();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let word = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
    let number = |n: i32| Cell::Value(Value::known(Fixed::from(n)));
    let mut identities = dataset::Identities::default();
    identities.known(0, 200);
    for (slot, tag, from, flag) in [(1, "ZZA", 0, "Old"), (1, "ZZA", 110, "New"), (2, "ZZB", 0, "ZZB")] {
        identities.push_slot(tag, slot, from, dataset::Identity {
            name: TextValue::Known(Text::new(tag).unwrap()), paint: Paint::Role(ColourRole::Missing),
            art: Some(Art::new(format!("flag-chain/1/{flag}"), flag)),
        });
    }
    let tenures = Tenures::new(vec![
        Tenure { slot: 1, tag: "ZZA".into(), first: 0, last: 200 },
        Tenure { slot: 2, tag: "ZZB".into(), first: 0, last: 200 },
    ]);
    let facts = dataset::Facts { tenures: tenures.into(), identities: identities.into(), ..Default::default() };
    let pictures = |kind, variant, values: &[(&str, Cell)], options: Vec<(String, views::OptionValue)>| {
        let view = catalogue::view(kind, variant).unwrap();
        let options = view.options(options).unwrap();
        let sources = view.sources(&options).unwrap();
        let mut holders = (dataset::holders::DATASET.open)(&sources[1], &facts);
        holders.gap_at(150, "Read the holder history at the playhead");
        holders.settle();
        let sides = [views::Side::Read(holders.state())];
        let columns = view.reads[0].dataset.columns;
        let mut cells = vec![Cell::Empty; columns.len()];
        for (key, value) in values {
            cells[columns.iter().position(|c| c.key == *key).unwrap()] = value.clone();
        }
        let rows = (0..2).map(|id| Row {
            position: id, occurrence: Occurrence { born: 120, id, index: vec![], cells: cells.clone(), children: vec![], amended: None },
        }).collect();
        let page = Page { hour: 150, ask: Default::default(), total: 2, bounded: false, rows, gaps: vec![], light: None, cost: Default::default() };
        let beside = views::Beside::new(view.beside(), &sides);
        let model = (view.program.log().unwrap().project)(&options, &page, &beside, 150).unwrap();
        let bounds = scene_marks::Rect::from_size(0.0, 0.0, 560.0, 260.0);
        let cx = Ctx { names: false, ..cx };
        let layout = TableFamily::layout(&model, None, &Default::default(), bounds, &cx, None);
        let row = layout.placed(&"120-0".into()).unwrap();
        if kind == "event-choices" {
            let title = row.outs.iter().find(|cell| &*model.columns()[cell.column].key == "event").unwrap();
            assert!(title.marks.iter().any(|mark| matches!(mark, Mark::Text { text, .. } if !text.glyphs.is_empty())));
        }
        row.outs.iter().flat_map(|cell| &cell.marks).filter_map(|mark| match mark {
            Mark::Art { art, .. } => Some(art.short.to_string()),
            _ => None,
        }).collect::<Vec<_>>()
    };
    let mut event = vec![("date", Cell::Int(100)), ("receiver", Cell::Int(1)), ("event", word("An event")), ("kind", word("News event")), ("option", word("Accept"))];
    event.push(("art", Cell::Art(dataset::art::sprite("GFX_event", "Picture"))));
    assert_eq!(pictures("event-choices", "default", &event, vec![]), ["Picture"]);
    assert!(pictures("event-choices", "default", &event, vec![("art".into(), views::OptionValue::Toggle(false))]).is_empty());
    event.pop();
    assert_eq!(pictures("event-choices", "default", &event, vec![]), ["Old"]);
    let mut threat = [("created", Cell::Int(100)), ("country", Cell::Int(1)), ("target", Cell::Int(2)), ("reason", word("War declared")), ("added", number(3))];
    assert_eq!(pictures("world-tension", "events", &threat, vec![]), ["Old", "ZZB"]);
    threat[0].1 = Cell::Int(120);
    assert_eq!(pictures("world-tension", "events", &threat, vec![]), ["New", "ZZB"]);
}

#[test]
fn table_icons_use_more_of_the_row_without_moving_the_label() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Art, Ctx, Family};
    use widget_table::{Mark, TableBuilder, TableFamily, Who};

    let mut table = TableBuilder::new(0);
    let item = table.who("item", "Item").pinned().id();
    table.row("country").who(item, Who::named("Country").art(Art::new("flag-chain/1/AAA", "AAA")));
    table.row("fuel").who(item, Who::named("Fuel").art(dataset::art::sprite("GFX_fuel", "Fuel")));
    let model = table.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = scene_marks::Rect::from_size(0.0, 0.0, 281.0, 200.0);
    let layout = TableFamily::layout(&model, None, &Default::default(), body, &cx, None);
    let marks = |key: &str| &layout.placed(&key.into()).unwrap().outs[0].marks;
    let label = |key: &str| marks(key).iter().find_map(|mark| match mark {
        Mark::Text { origin, .. } => Some(origin.x),
        _ => None,
    }).unwrap();
    let icon = marks("fuel").iter().find_map(|mark| match mark {
        Mark::TrimmedArt { rect, .. } => Some(rect),
        _ => None,
    }).unwrap();
    assert!(icon.width() > styles.table.flag_w && icon.height() > styles.table.flag_h);
    assert!(icon.y0 >= 0.0 && icon.y1 <= layout.placed(&"fuel".into()).unwrap().height);
    assert!(icon.x1 < label("fuel"));
    assert_eq!(label("fuel"), label("country"));
}

#[test]
fn a_trade_flow_writes_every_figure_of_a_side_the_same_way_and_keeps_its_lower_bounds() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Art, Ctx, Family, Fixed, Format, Value};
    use widget_flow::{Flow, FlowBuilder, End, Mark, Side, Who};
    type Target = <Flow as Family>::Target;

    let countries = [("United States", 943_245_i32), ("German Russia", 617_551), ("German Reich", 577_814), ("United Kingdom", 569_244), ("Nationalist Spain", 367_856)];
    let least = Value::partial(Fixed::from(382_917), widget_core::Reason::new("Not every hour was recorded").unwrap(), widget_core::Bound::AtLeast);
    let mut flow = FlowBuilder::bipartite(0, "Trade", Format::Integer);
    flow.headers("Exporters", "Importers").unit("IC");
    for side in [Side::Left, Side::Right] {
        for (name, _) in countries.iter().chain([&("British Raj", 0)]) {
            flow.node(&format!("{side:?}/{name}"), side, Who::named(name).art(Art::new(format!("flag-chain/1/{name}"), "ZZZ")));
        }
    }
    let mut wanted = std::collections::HashMap::new();
    for (name, amount) in countries {
        let key = format!("{:?}/{name}", Side::Left);
        flow.edge(&key, &format!("{:?}/{name}", Side::Right), Value::known(Fixed::from(amount)));
        wanted.insert(key, (widget_core::format::grouped(amount.unsigned_abs()), format!("{}K", amount / 1000)));
    }
    let raj = format!("{:?}/British Raj", Side::Left);
    flow.edge(&raj, &format!("{:?}/British Raj", Side::Right), least);
    wanted.insert(raj, ("382,917+".to_owned(), "382K+".to_owned()));
    let model = flow.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let mut seen = std::collections::HashSet::new();
    for step in 0..60_u8 {
        let width = 300.0 + 10.0 * f32::from(step);
        let layout = Flow::layout(&model, None, &Default::default(), scene_marks::Rect::from_size(0.0, 0.0, width, 300.0), &cx, None);
        let shorts: Vec<bool> = layout.nodes.iter().filter_map(|node| {
            let Target::Node(End::Node(key)) = &node.target else { return None };
            let (whole, short) = wanted.get(key.as_str())?;
            let drawn = node.marks.iter().rev().find_map(|mark| if let Mark::Text { text, .. } = mark { Some(text.width) } else { None })?;
            let is = |said: &str| (cx.text.width(said, &cx.ty(styles.flow.figure_font)) - drawn).abs() < 0.5;
            assert!(is(whole) || is(short), "{} at {width} is neither {whole} nor {short}", key.as_str());
            Some(is(short))
        }).collect();
        assert_eq!(shorts.len(), wanted.len());
        assert!(shorts.iter().all(|&short| short == shorts[0]), "at {width} the figures mix two forms: {shorts:?}");
        seen.insert(shorts[0]);
    }
    assert_eq!(seen.len(), 2, "both forms are drawn at some width");
}

#[test]
fn a_bar_legend_keeps_its_row_height_at_every_width() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_bars::{Bars, BarsBuilder, BarsState, PartSpec, Who};
    use widget_core::{Ctx, Family, Fixed, Format, Value, model::Paint};

    let parts: Vec<PartSpec> = ["Fighter", "Close Air Support", "Carrier Close Air Support", "Carrier Naval Bomber", "Tactical Bomber", "Heavy Fighter", "Transport Plane", "Other"]
        .iter().zip(0..).map(|(name, at)| PartSpec::new(*name, *name, Paint::Series(at))).collect();
    let mut chart = BarsBuilder::stacked(0, "Aircraft", Format::Integer, &parts);
    for (name, scale) in [("United Kingdom", 9), ("United States", 5), ("Imperial Japan", 3)] {
        chart.share_row(name, Who::named(name, Paint::Series(0)), Value::known(Fixed::from(scale * 36)), parts.iter().zip(1..).map(|(part, n)| (part.key.clone(), Value::known(Fixed::from(scale * n)))));
    }
    let model = chart.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    for step in 0..300_u16 {
        let width = 300.0 + f32::from(step);
        let layout = Bars::layout(&model, None, &BarsState::default(), scene_marks::Rect::from_size(0.0, 0.0, width, 300.0), &cx, None);
        let (rect, entries) = layout.legend.as_ref().expect("a stacked bar has a legend");
        let rows = widget_core::paint::legend_rows(entries, rect.width(), None, &cx).len();
        assert!((rect.height() / rows as f32 - styles.legend.row_height).abs() < 0.01, "at {width}, {rows} rows share {}", rect.height());
    }
}

#[test]
fn only_widgets_that_draw_flags_offer_country_names() {
    use widget_bars::{BarsBuilder, Who};
    use widget_core::model::{Model, Paint};
    use widget_core::{Art, Fixed, Format, Value};

    let race = |art: Option<Art>| {
        let mut b = BarsBuilder::race(0, "Made", Format::Integer);
        let who = Who::named("Convoy", Paint::Series(0));
        b.row("row", match art { Some(art) => who.art(art), None => who }, Value::known(Fixed::from(1)));
        b.build().unwrap()
    };
    assert!(race(Some(Art::new("flag-chain/1/1".to_owned(), "C1".to_owned()))).names_countries());
    assert!(!race(None).names_countries());
    assert!(!race(Some(dataset::art::sprite("convoy", "Convoy"))).names_countries(), "equipment pictures are not countries");
}

#[test]
fn an_alliance_that_does_not_fit_drops_whole_names_and_counts_them() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens, TypeRole};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = widget_core::Ctx::new(&tokens, &styles, &text, 1);
    let width = |text: &str| cx.text.width(text, &cx.ty(TypeRole::Data)).ceil();
    let alliance = "Axis / Long Harbour Mutual Assistance League";
    let whole = cx.fit_joined(alliance, TypeRole::Data, width(alliance));
    assert!(!whole.truncated && whole.width.ceil() == width(alliance));
    let short = cx.fit_joined(alliance, TypeRole::Data, width(alliance) - 40.0);
    assert!(short.truncated && short.width.ceil() == width("Axis +1 More"), "the hover still knows the name is not whole");
    let figures = cx.fit_joined("1,200 / 3,400", TypeRole::Data, width("1,200 / 3,400") - 4.0);
    assert!(figures.width.ceil() != width("1,200 +1 More"), "a pair of figures is never read as names");
}

#[test]
fn a_mix_shows_flags_alone_until_it_is_expanded_and_never_cuts_a_figure() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_bars::{Bars, BarsBuilder, BarsState, PartSpec, Who};
    use widget_core::{Art, Ctx, Family, Fixed, Format, Value, model::Paint};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let parts: Vec<PartSpec> = ["Little Carts & Tin Supplies", "Armor"].iter().zip(0..).map(|(name, at)| PartSpec::new(*name, *name, Paint::Series(at))).collect();
    let mut expanded = BarsState::default();
    Bars::expanded(&mut expanded, true);
    for shares in [false, true] {
        let mut mix = if shares { BarsBuilder::shares(0, "Produced", Format::Integer, &parts) } else { BarsBuilder::stacked(0, "Produced", Format::Integer, &parts) };
        mix.legend(widget_core::legend_at::LegendAt::Side);
        for (i, (name, made)) in (0_i32..).zip([("German Reich", 1_775_208), ("Soviet Union", 1_422_052), ("United Kingdom", 1_259_236), ("Greater Italy", 882_884)]) {
            let who = Who::named(name, Paint::Series(0)).art(Art::new(format!("flag-chain/1/{i}"), format!("C{i}")));
            mix.share_row(name, who, Value::known(Fixed::from(made)), parts.iter().map(|part| (part.key.clone(), Value::known(Fixed::from(made / 2)))));
        }
        let mix = mix.build().unwrap();
        let laid = |state: &BarsState, width: f32| Bars::layout(&mix, None, state, scene_marks::Rect::from_size(0.0, 0.0, width, 260.0), &cx, None);
        for step in 0..40_u8 {
            let layout = laid(&BarsState::default(), 400.0 + 20.0 * f32::from(step));
            assert!(!layout.geo.names.named(), "a mix in a tile names no country");
            assert!(layout.visible.iter().flat_map(|row| &row.marks).all(|mark| !matches!(mark, widget_bars::Mark::Text { text, .. } if text.truncated)), "a mix cuts a figure at step {step}");
            assert!(layout.legend.iter().flat_map(|(_, entries)| entries).all(|entry| !entry.clipped), "the side legend has room for its names at step {step}");
        }
        assert!(laid(&expanded, 1200.0).geo.names.named(), "and names them when expanded");
    }
}

#[test]
fn mosaic_tiles_show_whole_names_or_none() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, Value};
    use widget_heat::breakdown::{Breakdown, BreakdownBuilder, BreakdownState, Form, Mark, Who};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let mut tiles = BreakdownBuilder::new(1, Form::Mosaic, "IC Spent", Format::Integer);
    tiles.whole(Value::known(Fixed::from(225)));
    for (name, amount) in [("Armored Vehicles", 160), ("Infantry Equipment", 30), ("Mechanized", 20), ("Towed Anti-Aircraft", 10), ("Towed Artillery", 5)] {
        tiles.part(name, Who::plain(name), Value::known(Fixed::from(amount)));
    }
    let model = tiles.build().unwrap();
    for step in 0..60_u8 {
        let layout = Breakdown::layout(&model, None, &BreakdownState::default(), scene_marks::Rect::from_size(0.0, 0.0, 200.0 + 10.0 * f32::from(step), 220.0), &cx, None);
        assert!(layout.picture.iter().all(|mark| !matches!(mark, Mark::Text { text, .. } if text.truncated)), "a tile cuts its name at step {step}");
        assert!(step < 23 || layout.form == Form::Mosaic, "a mosaic stays a mosaic at step {step}");
    }
}

#[test]
fn a_timeline_detail_drops_whole_parts_before_it_is_cut() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Text, TextValue};
    use widget_timeline::{Mark, Timeline, TimelineBuilder, TimelineState};

    let label = |s: &str| TextValue::Known(Text::new(s).unwrap());
    let forms = ["Land Warfare \u{b7} Completed \u{b7} 31 Jul 1938", "Land Warfare \u{b7} Completed", "Land Warfare"];
    let mut builder = TimelineBuilder::new(60000, 0);
    builder.lane("howitzer", label("Howitzer")).sub(label(forms[0]));
    builder.run("howitzer", "run", 0, None);
    let model = builder.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let widths = forms.map(|form| cx.text.width(form, &cx.ty(styles.timeline.sub_font)));
    let mut seen = std::collections::HashSet::new();
    for step in 0..60_u8 {
        let body = scene_marks::Rect::from_size(0.0, 0.0, 200.0 + 10.0 * f32::from(step), 300.0);
        let layout = Timeline::layout(&model, None, &TimelineState::default(), body, &cx, None);
        let Some(detail) = layout.placed[0].head.iter().filter_map(|mark| if let Mark::Text { text, .. } = mark { Some(text) } else { None }).nth(1) else { continue };
        if detail.truncated {
            continue;
        }
        let form = widths.iter().position(|width| (width - detail.width).abs() < 0.5);
        seen.insert(form.unwrap_or_else(|| panic!("a detail {} wide is cut inside a part at {}", detail.width, body.width())));
    }
    assert!(seen.contains(&0) && seen.len() > 1, "{seen:?}");
}

#[test]
fn expanded_factors_start_under_their_section_titles() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_bars::{Bars, BarsBuilder, BarsState, Mark, Who};
    use widget_core::{Ctx, Family, Fixed, Format, Previous, Value, model::Paint};

    let mut chart = BarsBuilder::net(0, "Effect", Format::Integer, ("In", "Out"), Format::Integer);
    chart.balance();
    for (title, name, amount) in [("Stability", "Base value", 85), ("War Support", "Heroes killed", -30)] {
        chart.section_with_art(title, title, Some(dataset::art::sprite(title, title)));
        chart.row(name, Who::named(name, Paint::Series(0)), Value::known(Fixed::from(amount)));
    }
    let model = chart.build().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let compact = BarsState::default();
    let mut expanded = compact.clone();
    Bars::expanded(&mut expanded, true);
    for width in [440.0, 1200.0] {
        let body = scene_marks::Rect::from_size(12.0, 0.0, width, 400.0);
        let layout = Bars::layout(&model, None, &compact, body, &cx, None);
        assert_eq!(layout.geo.name_x, body.x0);
        let previous = Previous::<Bars> { model: &model, next: None, state: &compact, body, layout };
        let layout = Bars::layout(&model, None, &expanded, body, &cx, Some(previous));
        assert_eq!(layout.visible.len(), 4);
        for row in &layout.visible {
            let label = row.marks.iter().find_map(|mark| match mark {
                Mark::Text { origin, .. } => Some(origin.to.x),
                _ => None,
            }).unwrap();
            assert_eq!(label, body.x0 + styles.table.media_art_w + styles.bars.flag_gap);
        }
        assert!(layout.geo.name_x + layout.geo.name_w < layout.geo.plot_left);
        assert!(layout.geo.plot_right < layout.geo.readout_x);
    }
}

#[test]
fn the_followed_country_stripe_stays_clear_of_the_flags_in_lend_lease_balance() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_bars::{Bars, BarsBuilder, Mark, Who};
    use widget_core::{Art, Ctx, Family, Fixed, Format, Value, model::Paint};

    let mut chart = BarsBuilder::butterfly(0, "Industry Received", "Industry Sent", Format::Integer);
    for tag in ["ZZA", "ZZB"] {
        let country = Who::named(tag, Paint::Series(0)).art(Art::new(format!("flag-chain/1/{tag}"), tag));
        chart.sides_row(tag, country, Value::known(Fixed::from(200)), Value::known(Fixed::from(80)));
    }
    chart.follow("ZZA");
    let model = chart.finish().unwrap();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    for width in [281.0, 385.0] {
        let body = scene_marks::Rect::from_size(0.0, 0.0, width, 200.0);
        let layout = Bars::layout(&model, None, &Default::default(), body, &cx, None);
        let band = layout.visible.iter().find_map(|row| row.selected).expect("the followed row is highlighted");
        for row in &layout.visible {
            let flag = row.marks.iter().find_map(|mark| match mark {
                Mark::Art { rect, .. } => Some(rect),
                _ => None,
            }).expect("each country has a flag");
            assert!(flag.x0 > band.x0 + styles.bars.selected_edge, "the flag clears the full stripe at width {width}");
        }
    }
}

#[test]
fn playback_inserts_a_continuous_stack_and_never_slides_a_completed_item_through_its_heading() {
    use scene_marks::{Fades, Key, Scene};
    use scene_style::{Scale, Theme, Tokens};
    use widget_core::out::{Moving, Out, Slide};
    use widget_core::{Clock, Pose};

    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let key = |id: u32| Key::of(("item", id));
    for rate in [30.0, 60.0, 120.0] {
        for card in [false, true] {
            let mut pose = Pose::new();
            let mut scene = Scene::new();
            let clock = Clock { dt: 1.0 / rate, interval: 1.0 / rate, playing: true, reduced: false, reset: false, fraction: 0.0 };
            let layout = |scene: &mut Scene, hour, items: &[(u32, f32)]| {
                let mut out = Out::<()>::new();
                out.clock(hour);
                for &(id, y) in items {
                    if card {
                        out.slide(Slide::row(key(id), y, 12.0));
                    } else {
                        out.moving(Moving { key: key(id), x: 0.0, y, offset: 12.0, glide: true, axis: None, opacity: 1.0 });
                    }
                }
                let (build, picture) = out.finish();
                scene.reconcile(build, Fades::NONE);
                picture
            };
            let first = layout(&mut scene, 0, &[(1, 0.0), (2, 20.0), (3, 52.0)]);
            pose.apply(&first, &clock, &tokens, &mut scene);
            let more = layout(&mut scene, 12, &[(4, 0.0), (5, 20.0), (1, 52.0), (2, 72.0)]);
            pose.apply(&more, &clock, &tokens, &mut scene);
            let y = |scene: &Scene, id| scene.transform(key(id)).unwrap().translate.y;
            assert!(y(&scene, 4) < 12.0);
            assert_eq!(y(&scene, 1) - y(&scene, 5), 32.0);
            let more = layout(&mut scene, 18, &[(6, 0.0), (4, 20.0), (5, 40.0), (1, 72.0)]);
            for _ in 0..rate as usize {
                pose.apply(&more, &clock, &tokens, &mut scene);
                assert_eq!(y(&scene, 4) - y(&scene, 6), 20.0);
                assert_eq!(y(&scene, 1) - y(&scene, 5), 32.0);
            }
            assert_eq!(y(&scene, 6), 12.0);
            let complete = layout(&mut scene, 19, &[(7, 0.0), (4, 20.0), (6, 40.0), (5, 72.0)]);
            pose.apply(&complete, &clock, &tokens, &mut scene);
            assert_eq!(y(&scene, 6), 52.0);
            assert_eq!(y(&scene, 4), 32.0);
        }
    }
}

#[test]
fn playback_sorted_tables_glide_and_distinct_ranks_survive_identical_printed_values() {
    use scene_marks::{Fades, Key, Rect, Scene};
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Clock, Ctx, Direction, Family, Fixed, Format, Out, Pose, Value};
    use widget_table::{TableBuilder, TableFamily, TableState, Who};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let body = Rect::from_size(0.0, 0.0, 600.0, 300.0);
    let state = TableState::default();
    let clock = Clock { dt: 1.0 / 60.0, interval: 0.05, playing: true, reduced: false, reset: false, fraction: 0.0 };
    for ranked in [false, true] {
        let mut pose = Pose::new();
        let mut scene = Scene::new();
        for hour in [0, 1] {
            let mut table = TableBuilder::new(hour);
            let who = table.who("country", "Country").pinned().id();
            let score = table.figure("score", "Stability", Format::RecordedPercent(0)).id();
            table.sort(score, Direction::Descending);
            if ranked {
                table.ranked();
            }
            let shift = if ranked { 1 } else { 100 };
            for (name, number) in [("A", 6000), ("B", if hour == 0 { 6000 - shift } else { 6000 + shift })] {
                table.row(name).who(who, Who::named(name)).value(score, Value::known(Fixed::new(number, 2).unwrap()));
            }
            let model = table.build().unwrap();
            let layout = TableFamily::layout(&model, None, &state, body, &cx, None);
            let mut out = Out::new();
            TableFamily::marks(&model, &layout, &state, &cx, &mut out);
            let (build, picture) = out.finish();
            scene.reconcile(build, Fades::NONE);
            let top = |index: usize| Key::of(("table", "line", &layout.placed.iter().find(|p| p.row == Some(index)).unwrap().id));
            pose.apply(&picture, &clock, &tokens, &mut scene);
            let y = |scene: &Scene| scene.transform(top(0)).unwrap().translate.y;
            if hour == 1 {
                let mid = y(&scene);
                for _ in 0..60 {
                    pose.apply(&picture, &clock, &tokens, &mut scene);
                }
                let first = scene.transform(top(1)).unwrap().translate.y;
                assert!(first < mid && mid < y(&scene), "ranked={ranked}, top={first}, mid={mid}, end={}", y(&scene));
            }
        }
    }
}

#[test]
fn race_axes_leave_units_to_the_visible_footer_and_reclaim_the_line() {
    use scene_marks::Fades;
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_bars::{Bars, BarsBuilder, Who};
    use widget_core::{Body, Ctx, Fixed, Format, FrameContent, Paint, Panel, Subject, Valid, Value, frame::Total};

    app_shell::install();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    for summed in [false, true] {
        let mut chart = BarsBuilder::race(0, "Fielded Manpower", Format::Integer);
        let value = Value::known(Fixed::from(8000));
        chart.unit("Manpower").row("ZZA", Who::named("Alpine", Paint::Series(0)), value.clone());
        let mut model = chart.finish().unwrap();
        if summed {
            model.spec.0.total = Some(Total { value, format: Format::Integer, unit: Some("Manpower".into()), out: None });
        }
        let subject = Subject { subject: "Army Size".into(), things: "Countries".into(), loading_label: None, pinned: false };
        let mut panel = Panel::<Bars>::new(FrameContent::default(), subject, (540.0, 330.0));
        panel.set_model(Valid::new(model).unwrap(), None);
        panel.set_body(Body::Picture);
        for shown in [true, false, true] {
            panel.set_footers(shown);
            panel.rebuild(&cx, Fades::NONE);
            let layout = panel.layout().unwrap();
            assert!(layout.ticks.is_some());
            assert_eq!(layout.axis_unit.is_none(), shown);
            if shown {
                let foot = panel.foot();
                let words = foot.total.as_ref().map_or_else(|| foot.scope.as_ref().unwrap().text(), Total::printed);
                assert!(words.contains("Manpower"));
                assert!((layout.body.y1 - layout.rows_top - layout.viewport - styles.bars.pad_bottom - styles.bars.axis_height).abs() < 0.01);
            }
        }
        if !summed {
            panel.set_frame(FrameContent { title: "Manpower".into(), campaign: Some("Pinned date".into()), ..Default::default() });
            panel.rebuild(&cx, Fades::NONE);
            assert_eq!(panel.foot().scope.as_ref().unwrap().text(), "Pinned date");
            assert!(panel.layout().unwrap().axis_unit.is_some());
        }
    }
}

#[test]
fn playback_moves_whole_rows_at_full_opacity_and_picks_the_front_country_during_overtakes() {
    use scene_marks::{Fades, Point, Presented, Rect, Role, Scene, record::kind};
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_bars::{BarTarget, Bars, BarsBuilder, BarsState, Mark, Who};
    use widget_core::{Art, Clock, Ctx, Direction, Family, Fixed, Format, Out, Paint, Pose, Target, Value};

    let text = scene_text::TextSystem::bundled_only();
    for (width, scale) in [(281.0, Scale::ONE), (385.0, Scale::ONE), (840.0, Scale::new(1.5).unwrap())] {
        let tokens = Tokens::resolve(Theme::dark(), scale);
        let styles = FamilyStyles::at(scale);
        let cx = Ctx::new(&tokens, &styles, &text, 1);
        let body = Rect::from_size(14.0, 0.0, width, 300.0);
        let state = BarsState::default();
        let mut pose = Pose::new();
        pose.pass_text(styles.ranked_row.pass_text_opacity);
        let mut scene = Scene::new();
        let clock = Clock { dt: 1.0 / 60.0, interval: 0.05, playing: true, reduced: false, reset: false, fraction: 0.0 };
        for (hour, baltic, central, frames) in [(0, 200, 50, 30), (1, 200, 400, 30), (2, 200, 50, 30), (3, 200, 400, 3), (4, 350, 400, 30)] {
            let mut chart = BarsBuilder::race(hour, "Army Size", Format::Integer);
            chart.ranked().sorted(Direction::Descending).follow("ZZC");
            for (tag, name, value) in [("ZZA", "Alpine", 300), ("ZZB", "Baltic", baltic), ("ZZC", "Central", central)] {
                let country = Who::named(name, Paint::Series(0)).art(Art::new(format!("flag-chain/1/{tag}"), tag));
                chart.row(tag, country, Value::known(Fixed::from(value)));
            }
            let model = chart.finish().unwrap();
            let layout = Bars::layout(&model, None, &state, body, &cx, None);
            if hour == 0 {
                let mut inspecting = BarsState::default();
                inspecting.list.hover = Some(BarTarget::Row(layout.visible[0].key.clone()));
                let inspected = Bars::layout(&model, None, &inspecting, body, &cx, None);
                let counting = |i: usize| inspected.visible[i].marks.iter().any(|m| matches!(m, Mark::Text { text, .. } if text.number));
                assert!(!counting(0) && counting(1));
            }
            let band = layout.visible.iter().find_map(|row| row.selected).unwrap();
            assert!(layout.geo.rank_x > band.x0 + styles.bars.selected_edge);
            for row in &layout.visible {
                assert!(row.marks[..row.head].iter().any(|mark| matches!(mark, Mark::Text { origin, .. } if origin.from.x == layout.geo.rank_x.round())));
            }
            let mut out = Out::new();
            Bars::marks(&model, &layout, &state, &cx, &mut out);
            let (build, picture) = out.finish();
            scene.reconcile(build, Fades::NONE);
            let mut crossed = false;
            for _ in 0..frames {
                pose.apply(&picture, &clock, &tokens, &mut scene);
                let positions: Vec<_> = layout.visible.iter().map(|row| {
                    let label = scene.transform(row.ids.slot).unwrap();
                    let bar = scene.transform(row.ids.bar.child(0usize)).unwrap();
                    assert_eq!(label.opacity, 1.0);
                    assert_eq!(bar.opacity, 1.0);
                    assert_eq!(label.translate.y, bar.translate.y);
                    label.translate.y
                }).collect();
                let visible: Vec<_> = scene.semantics().into_iter().filter(|n| n.role == Role::ListItem).map(|n| n.bounds).collect();
                assert_eq!(visible.len(), positions.len());
                for (i, bounds) in visible.iter().enumerate() {
                    assert!(visible[..i].iter().all(|other| !other.intersects(bounds)));
                }
                let mut view = Presented::default();
                view.apply(&scene.full_patch());
                let mut covered = std::collections::BTreeSet::new();
                let mut painted = std::collections::BTreeSet::new();
                for (mark, slot) in view.draw_iter().filter(|(m, s)| m.kind == kind::RECT && s.translate[0] == layout.axes[0].origin) {
                    let clip = view.clips[mark.clip as usize - 1];
                    let top = mark.a[1] + slot.translate[1];
                    let bottom = mark.a[3] + slot.translate[1];
                    covered.extend(top as i32..bottom as i32);
                    for y in top.max(clip.y0) as i32..bottom.min(clip.y1) as i32 {
                        assert!(painted.insert(y), "Two bars cover pixel {y} at {positions:?}");
                        let row = positions.iter().position(|&pos| pos == slot.translate[1]).unwrap();
                        let hit = scene.hit(Point::new(layout.axes[0].origin + 8.0, y as f32 + 0.5)).unwrap();
                        assert_eq!(picture.target(hit), Some(Target::Body(BarTarget::Row(layout.visible[row].key.clone()))), "At {y} in {positions:?}");
                    }
                }
                assert!(!covered.is_empty());
                assert_eq!(painted, covered, "Gap at {positions:?}");
                for &behind in &positions[1..] {
                    if (positions[0] - behind).abs() < layout.row_height {
                        crossed = true;
                        let y = f32::midpoint(positions[0], behind) + layout.row_height * 0.5;
                        let hit = scene.hit(Point::new(layout.geo.rank_x, y)).unwrap();
                        assert_eq!(picture.target(hit), Some(Target::Body(BarTarget::Row(layout.visible[0].key.clone()))));
                    }
                }
            }
            assert_eq!(crossed, hour != 0);
            if frames == 30 {
                for row in &layout.visible {
                    assert_eq!(scene.transform(row.ids.slot).unwrap().translate.y, (layout.rows_top + row.top).round());
                }
            }
        }
    }
}

#[test]
fn playback_rankings_retarget_during_a_pass_and_settle_on_pause_seek_or_reduced_motion() {
    use scene_marks::{Fades, Key, Scene};
    use scene_style::{Scale, Theme, Tokens};
    use widget_core::out::{Moving, Out, Ranked};
    use widget_core::{Clock, Pose};

    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let mut pose = Pose::new();
    let mut scene = Scene::new();
    let clock = Clock { dt: 1.0 / 60.0, interval: 0.05, playing: true, reduced: false, reset: false, fraction: 0.0 };
    let key = |id: u32| Key::of(("rank", id));
    let layout = |scene: &mut Scene, hour, order: [u32; 3]| {
        let mut out = Out::<()>::new();
        out.clock(hour);
        out.layered(order.iter().enumerate().map(|(i, id)| (key(*id), i as f32 * 24.0)));
        for (i, id) in order.into_iter().enumerate() {
            let row = key(id);
            let bar = row.child("bar");
            for key in [row, bar] {
                out.moving(Moving { key, x: 0.0, y: i as f32 * 24.0, offset: 0.0, glide: true, axis: None, opacity: 1.0 });
            }
            out.ranked(Ranked { row, with: (Some(bar), None), place: i as u32, enter: Some(72.0), leave: Some(72.0), up: row.child("up"), down: row.child("down"), tie: None });
        }
        let (build, picture) = out.finish();
        scene.reconcile(build, Fades::NONE);
        picture
    };
    let y = |scene: &Scene, id| scene.transform(key(id)).unwrap().translate.y;
    let first = layout(&mut scene, 0, [1, 2, 3]);
    pose.apply(&first, &clock, &tokens, &mut scene);
    let pass = layout(&mut scene, 1, [2, 1, 3]);
    pose.apply(&pass, &clock, &tokens, &mut scene);
    assert!(y(&scene, 1) > 0.0 && y(&scene, 1) < 24.0);
    let next = layout(&mut scene, 2, [3, 2, 1]);
    pose.apply(&next, &clock, &tokens, &mut scene);
    assert!(y(&scene, 3) < 48.0);
    assert!(pose.cue(key(3)).unwrap().up);
    let paused = Clock { playing: false, interval: f32::INFINITY, ..clock };
    for _ in 0..180 {
        pose.apply(&next, &paused, &tokens, &mut scene);
        assert_eq!(scene.transform(key(3)), scene.transform(key(3).child("bar")));
    }
    assert_eq!(y(&scene, 3), 0.0);
    assert!(pose.due().is_none());
    let seek = layout(&mut scene, 500, [4, 3, 2]);
    pose.apply(&seek, &clock, &tokens, &mut scene);
    assert_eq!(y(&scene, 4), 0.0);
    assert_eq!(y(&scene, 3), 24.0);
    assert!(pose.cue(key(3)).is_none());
    let reduced = layout(&mut scene, 501, [2, 3, 4]);
    pose.apply(&reduced, &Clock { reduced: true, ..clock }, &tokens, &mut scene);
    assert_eq!(y(&scene, 4), 48.0);
    assert!(pose.due().is_none());
}

#[test]
fn playback_counts_in_place_retargets_and_shows_the_exact_reading_at_rest() {
    use scene_marks::{Color, Fades, Key, Point, Presented, Scene};
    use scene_style::{FamilyStyles, Scale, Theme, Tokens, TypeRole};
    use widget_core::{Clock, Ctx, Out, Pose};

    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let text = scene_text::TextSystem::bundled_only();
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let alphabet = "0123456789,.%";
    let glyphs = cx.shape(alphabet, TypeRole::Data, None).glyphs;
    let screen = |scene: &mut Scene| {
        let mut presented = Presented::default();
        presented.apply(&scene.full_patch());
        presented.draw_iter().map(|(record, _)| {
            assert_eq!(Color(record.color).a(), 255);
            let digit = glyphs.iter().position(|g| g.id.0 == record.color2).unwrap();
            char::from(alphabet.as_bytes()[digit])
        }).collect::<String>()
    };
    let reading = |scene: &mut Scene, hour, value| {
        let mut out = Out::<()>::new();
        out.clock(hour);
        out.b.text(Key::of("amount"), Point::new(0.0, 16.0), &cx.shape(value, TypeRole::Data, None), Color::hex(0xffffff));
        let (build, picture) = out.finish();
        scene.reconcile(build, Fades::NONE);
        picture
    };
    for interval in [1.0, 1.0 / 168.0] {
        let mut scene = Scene::new();
        let mut pose = Pose::new();
        let clock = Clock { dt: 1.0 / 60.0, interval, playing: true, reduced: false, reset: false, fraction: 0.0 };
        let start = reading(&mut scene, 0, "1,000");
        pose.apply(&start, &clock, &tokens, &mut scene);
        let rising = reading(&mut scene, 1, "3,000");
        pose.apply(&rising, &clock, &tokens, &mut scene);
        let middle = screen(&mut scene);
        assert!("1,000" < middle.as_str() && middle.as_str() < "3,000", "{middle}");
        let falling = reading(&mut scene, 2, "1,000");
        pose.apply(&falling, &clock, &tokens, &mut scene);
        let back = screen(&mut scene);
        assert!("1,000" < back.as_str() && back < middle, "{back}");
        pose.apply(&falling, &Clock { playing: false, ..clock }, &tokens, &mut scene);
        assert_eq!(screen(&mut scene), "1,000");
        let base = reading(&mut scene, 3, "15.2%");
        pose.apply(&base, &clock, &tokens, &mut scene);
        let pct = reading(&mut scene, 4, "45.2%");
        pose.apply(&pct, &clock, &tokens, &mut scene);
        let moving = screen(&mut scene);
        assert!(moving.ends_with('%') && "15.2%" < moving.as_str() && moving.as_str() < "45.2%");
        pose.apply(&pct, &Clock { reduced: true, ..clock }, &tokens, &mut scene);
        assert_eq!(screen(&mut scene), "45.2%");
        pose.apply(&pct, &clock, &tokens, &mut scene);
        let jumped = reading(&mut scene, 400, "78.3%");
        pose.apply(&jumped, &clock, &tokens, &mut scene);
        assert_eq!(screen(&mut scene), "78.3%");
    }
}

#[test]
fn playback_finishes_digit_and_row_fades_when_readings_accelerate_or_motion_is_reduced() {
    use scene_marks::{Color, Fades, Key, Point, Scene};
    use scene_style::{FamilyStyles, Scale, Theme, Tokens, TypeRole};
    use widget_core::out::{Out, Slide};
    use widget_core::{Clock, Ctx, Pose};

    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let text = scene_text::TextSystem::bundled_only();
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let reading = |hour, number, id| {
        let mut out = Out::<()>::new();
        out.clock(hour);
        out.slide(Slide::row(Key::of(id), 0.0, 0.0));
        let glyphs = cx.shape(number, TypeRole::Data, None);
        assert!(glyphs.number);
        out.b.text(Key::of("reading"), Point::new(0.0, 16.0), &glyphs, Color::rgba(255, 255, 255, 255));
        out.finish()
    };
    let mut scene = Scene::new();
    let mut pose = Pose::new();
    let clock = Clock { dt: 1.0 / 60.0, interval: 1.0, playing: true, reduced: false, reset: false, fraction: 0.0 };
    let (build, first) = reading(0, "18", 1);
    scene.reconcile(build, Fades::NONE);
    pose.apply(&first, &clock, &tokens, &mut scene);
    let (build, next) = reading(1, "19", 1);
    scene.reconcile(build, Fades::NONE);
    pose.apply(&next, &clock, &tokens, &mut scene);
    assert!(!scene.is_settled());
    pose.apply(&next, &Clock { interval: clock.dt, ..clock }, &tokens, &mut scene);
    assert!(scene.is_settled());
    assert_eq!(scene.record_count(), 2);
    let (build, last) = reading(2, "20", 2);
    scene.reconcile(build, Fades { enter: 0.2, exit: 0.2 });
    assert!(!scene.is_settled());
    pose.apply(&last, &Clock { reduced: true, ..clock }, &tokens, &mut scene);
    assert!(scene.is_settled());
    assert!(scene.transform(Key::of(1)).is_none());
    assert_eq!(scene.record_count(), 2);
}

#[test]
fn a_new_choice_keeps_the_whole_old_picture_until_its_own_answer_and_then_changes_in_one_frame() {
    use dashboard_engine::{Clock, Content, Delivery, Found, Page, Placement, Presentation, Request, TimeBind};
    use scene_marks::Fades;
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use views::OptionValue;
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Body, CountryChip, Ctx, Fixed, FrameControl, Text, TextValue, TimeChip, Value};

    const NOW: i32 = 10;
    app_shell::install();
    dashboard_widgets::install();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let clock = Clock { position: f64::from(NOW), speed: 0.0, frame_rate: 60.0, playing: false, generation: 1 };

    #[derive(Clone, Copy)]
    struct Choice {
        view: &'static str,
        country: &'static str,
        source: &'static str,
        lost: i32,
    }
    let placement = |choice: Choice| {
        let view = catalogue::view("equipment-losses", choice.view).unwrap();
        let options = view.options([("country".into(), OptionValue::Country(Some(choice.country.into()))), ("land-source".into(), OptionValue::Choice(choice.source.into()))]).unwrap();
        Placement { key: 0, view, options, rect: scene_marks::Rect::from_size(0.0, 0.0, 480.0, 320.0) }
    };
    let title = |choice: Choice| format!("Losses of {} by {}", choice.country, choice.source);
    let views = ["parts", "ring", "mosaic"];
    let headed = |title: String, country: &str| Presentation {
        title: Some(title),
        country: Some(CountryChip { label: country.into(), art: None, count: None, shown: None, pinned: false }),
        ..Presentation::default()
    };
    let presented = |choice: Choice| Presentation {
        views: Some(widget_core::ViewSwitch {
            label: "View".into(),
            choices: views.map(|view| catalogue::view("equipment-losses", view).unwrap().label.to_owned()).into(),
            ids: views.into(),
            current: u16::try_from(views.iter().position(|view| *view == choice.view).unwrap()).unwrap(),
            icon: widget_core::icons::Icon::Layers,
        }),
        ..headed(title(choice), choice.country)
    };
    let used = |page: &Page| page.hosted(0).view().frame().changing.iter().map(|changing| (changing.control, changing.text.clone())).collect::<Vec<_>>();
    let painted = |page: &Page, key: scene_marks::Key| page.hosted(0).view().scene().painted().iter().any(|painted| painted.key == key);
    let marked = |page: &Page, control: FrameControl| painted(page, scene_marks::Key::of(("frame", control)).child("spinner"));
    let pressed = |page: &Page, control: FrameControl| painted(page, scene_marks::Key::of(("frame", "lit", control)));
    let lit = |page: &Page, told: &[(FrameControl, String)], when: &str| {
        assert_eq!(used(page), told, "{when}: every control that was used says what it changes to");
        for (control, text) in told {
            assert!(pressed(page, *control) && !marked(page, *control), "{when}: {control:?} stays pressed, without a mark in its first half second, however long the app had rested before");
            assert!(page.hosted(0).view().semantics().into_iter().any(|node| node.value.is_some_and(|value| value.spoken == *text)), "{when}: a screen reader hears {text}");
        }
    };
    let mark = |choice: Choice| format!("Rifles of {}", choice.country);
    let content = |choice: Choice| {
        let columns = catalogue::view("equipment-losses", choice.view).unwrap().reads[0].dataset.columns;
        let mut table = Table::new(columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let word = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
        let owner = format!("{}#1", choice.country);
        for (key, cells) in [
            (owner.clone(), vec![(dataset::parts::NAME.key, word(choice.country))]),
            (format!("{owner}/attrition/rifle/model"), vec![
                (dataset::parts::NAME.key, word("Model")),
                (dataset::parts::VALUE, Cell::Value(Value::known(Fixed::from(choice.lost)))),
                ("ic", Cell::Value(Value::known(Fixed::from(choice.lost)))),
                (dataset::categories::CATEGORY.key, word(&mark(choice))),
                (dataset::categories::CATEGORY_KEY.key, word(dataset::categories::Category::Land.token())),
            ]),
        ] {
            let mut row = vec![Cell::Empty; table.columns().len()];
            for (column, cell) in cells {
                row[table.column(column).unwrap()] = cell;
            }
            table.push(RowKey::from(key.as_str()), row).unwrap();
        }
        Content::Table(dataset::State::new(table).into())
    };
    let choose = |page: &mut Page, choice: Choice| {
        page.arrange(vec![placement(choice)]).unwrap();
        page.set_presentation(0, presented(choice));
    };
    let frame = |page: &mut Page| -> Vec<Request> {
        let asked = page.requests(&clock);
        page.update(&cx, &clock, 1.0 / 60.0, Fades { enter: 0.2, exit: 0.2 }, |_, _| {});
        asked
    };
    let answer = |page: &mut Page, asked: Vec<Request>, found: Found| asked.into_iter().map(|request| page.deliver(Delivery { request, found: found.clone() })).collect::<Vec<_>>();
    let reading = |choice: Choice| Found::Reading { shows: NOW, quality: timeline::Quality::Exact, content: content(choice) };
    let said = |page: &Page| {
        let view = page.hosted(0).view();
        assert!(view.scene().mark_count() > 0, "the widget is never empty");
        let changing = |words: &String| view.frame().changing.iter().any(|changing| words.contains(&changing.text));
        let nodes = view.semantics().into_iter().flat_map(|node| std::iter::once(node.name).chain(node.value.map(|value| value.spoken))).filter(|words| !changing(words)).collect::<Vec<_>>();
        (view.body().clone(), view.frame().title.clone(), nodes)
    };
    let says = |page: &Page, words: &str| said(page).2.iter().any(|name| name.contains(words));
    let alone = |choice: Choice| {
        let mut page = Page::new(vec![placement(choice)], timeline::Span::new(0, 24).unwrap()).unwrap();
        page.set_presentation(0, presented(choice));
        let asked = frame(&mut page);
        assert!(!asked.is_empty() && answer(&mut page, asked, reading(choice)).iter().all(|taken| *taken));
        frame(&mut page);
        said(&page)
    };
    let tip = |page: &Page| {
        let showing = page.showing(0);
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 320.0));
        let controls = app_runtime::seen::controls(&page.hosted(0).view().semantics(), rect, showing.presentation.title.as_deref().unwrap(), 1.0, 60.0);
        app_shell::popovers::drawn_reading(&controls, showing.answered)
    };
    let shows_only = |page: &Page, shown: Choice, others: &[Choice], when: &str| {
        let (body, drawn_title, names) = said(page);
        assert_eq!(drawn_title, title(shown), "{when}: the title belongs to the figures under it");
        assert_eq!(page.hosted(0).view().frame().country.as_ref().unwrap().label, shown.country, "{when}: so does the country");
        assert!(says(page, &shown.lost.to_string()), "{when}: {names:?}");
        assert!(others.iter().all(|other| other.lost == shown.lost || !says(page, &other.lost.to_string())), "{when}: {names:?}");
        let marked = |names: &[String]| names.iter().any(|name| name.contains(&mark(shown)));
        assert_eq!(marked(&names), marked(&alone(shown).2), "{when}: {names:?}");
        let tip = tip(page).unwrap_or_default();
        assert!(page.showing(0).answered || tip.contains(shown.country), "{when}: the header's tooltip speaks of the figures under it: {tip}");
        assert!(used(page).iter().filter(|(control, _)| *control != FrameControl::Menu && *control != FrameControl::ViewMenu).all(|(_, text)| tip.contains(text)), "{when}: and says what they change to: {tip}");
        assert!(!names.iter().any(|name| others.iter().any(|other| other.country != shown.country && name.contains(other.country))), "{when}: {names:?}");
        body
    };

    let first = Choice { view: "parts", country: "AAA", source: "destruction", lost: 111 };
    let second = Choice { country: "BBB", lost: 222, ..first };
    let third = Choice { source: "combat-log", lost: 333, ..second };
    let fourth = Choice { view: "ring", country: "CCC", lost: 444, ..third };
    let mut page = Page::new(vec![placement(first)], timeline::Span::new(0, 24).unwrap()).unwrap();
    page.set_presentation(0, presented(first));
    let asked = frame(&mut page);
    answer(&mut page, asked, reading(first));
    frame(&mut page);
    assert_eq!(said(&page), alone(first));
    assert!(said(&page).2.iter().any(|name| name.contains(&mark(first))), "the picture names whose losses it shows");

    let country = |from: &str, to: &str| (FrameControl::Country, format!("{from}, changing to {to}"));
    let view = |from: &str, to: &str| (FrameControl::ViewMenu, format!("{from}, changing to {to}"));
    for (old, new, told) in [
        (first, second, vec![country("AAA", "BBB")]),
        (second, third, vec![(FrameControl::Menu, "Land Losses: Every Destruction, changing to Game's Combat Log".to_owned())]),
        (third, fourth, vec![view("Parts", "Ring"), country("BBB", "CCC")]),
        (fourth, first, vec![view("Ring", "Parts"), country("CCC", "AAA"), (FrameControl::Menu, "Land Losses: Game's Combat Log, changing to Every Destruction".to_owned())]),
    ] {
        assert!(used(&page).is_empty(), "nothing is lit while the picture shows what is chosen");
        choose(&mut page, new);
        let mut asked = Vec::new();
        for at in 0..4 {
            asked.extend(page.requests(&clock));
            page.update(&cx, &clock, if at == 0 { 3.0 } else { 1.0 / 60.0 }, Fades { enter: 0.2, exit: 0.2 }, |_, _| {});
            let when = format!("frame {at} between {} and {}", title(old), title(new));
            assert_eq!(shows_only(&page, old, &[new], &when), Body::Held { since: NOW }, "{when}");
            assert!(!page.showing(0).answered, "{when}: the widget's own answer is still to come");
            assert_eq!((page.showing(0).hour, page.showing(0).placement.options.country("country")), (Some(NOW), Some(old.country)), "{when}: what is shown is one thing");
            assert!(says(&page, "Live"), "{when}: the clock has not moved on from these figures");
            lit(&page, &told, &when);
            assert!(page.hosted(0).held().is_empty() && page.hosted(0).drawn_view().is_none(), "{when}: the old picture does not decide what a menu shows as chosen");
        }
        page.update(&cx, &clock, 0.6, Fades::NONE, |_, _| {});
        page.update(&cx, &clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
        assert!(told.iter().all(|(control, _)| marked(&page, *control)), "after half a second the mark turns on what was used");
        assert!(!marked(&page, FrameControl::Time), "the time was not what changed");
        assert!(!asked.is_empty(), "{} asks a question of its own", title(new));
        assert!(answer(&mut page, asked, reading(new)).iter().all(|taken| *taken));
        frame(&mut page);
        assert_eq!(said(&page), alone(new), "one frame after its answer, nothing of {} is left", title(old));
        assert!(page.showing(0).answered);
    }

    choose(&mut page, second);
    let left = frame(&mut page);
    choose(&mut page, fourth);
    let mut asked = frame(&mut page);
    assert!(!left.is_empty() && answer(&mut page, left, reading(second)).iter().all(|taken| !*taken), "nobody waits for the choice that was left");
    asked.extend(frame(&mut page));
    shows_only(&page, first, &[second, fourth], "a choice was made and left again");
    answer(&mut page, asked, reading(fourth));
    frame(&mut page);
    assert_eq!(said(&page), alone(fourth));

    let refusals = [
        Found::Gap(recording::Gap { first: NOW, last: NOW, reason: "The recorder was closed".into() }),
        Found::Outside,
        reading(Choice { country: "DDD", ..first }),
        Found::NotShown("Not drawn here".into()),
        Found::NotOverTime("Not kept over time".into()),
        Found::NotUpToDate("Made by an older version".into()),
        Found::Failed("the disk went away".into()),
    ];
    for (at, found) in refusals.into_iter().enumerate() {
        let choice = if at % 2 == 0 { first } else { second };
        let before = said(&page);
        choose(&mut page, choice);
        let asked = frame(&mut page);
        assert_eq!(said(&page).1, before.1, "the old picture, or the old refusal, stays until there is an answer");
        answer(&mut page, asked, found.clone());
        frame(&mut page);
        let (body, drawn_title, names) = said(&page);
        assert!(page.showing(0).answered && !body.shows_picture() && !matches!(body, Body::Loading { .. }), "{found:?} is an answer too: {body:?}");
        assert_eq!(drawn_title, title(choice));
        assert!(!names.iter().any(|name| name.contains("Rifles of")), "{names:?}");
    }

    choose(&mut page, second);
    let asked = frame(&mut page);
    answer(&mut page, asked, reading(second));
    frame(&mut page);
    assert_eq!(said(&page), alone(second), "a choice made after an error shows as usual");
    page.set_analytics_updating(Some((None, "Made by an older version".into())));
    choose(&mut page, first);
    let asked = frame(&mut page);
    assert_eq!((asked.is_empty(), page.showing(0).body()), (false, &Body::Waiting));
    answer(&mut page, asked, Found::NotUpToDate("Made by an older version".into()));
    frame(&mut page);
    shows_only(&page, second, &[first], "the new choice needs analytics that are being updated");
    let own = page.showing(0).body();
    assert!(!page.showing(0).answered && matches!(own, Body::UpdatingAnalytics { .. }), "{own:?}");
    assert!(app_runtime::measure::standing(Some(own), None, |_| false).settled(), "the update that this widget waits for does not wait for the widget");
    page.set_analytics_updating(None);
    frame(&mut page);
    assert!(page.showing(0).answered && matches!(page.showing(0).body(), Body::NotUpToDate { .. }));

    choose(&mut page, second);
    let asked = frame(&mut page);
    answer(&mut page, asked, reading(second));
    frame(&mut page);
    let later = Choice { lost: 555, ..second };
    page.set_time(0, TimeBind::Pin(4));
    page.set_presentation(0, headed("Losses of the BBB Republic".into(), "BBB Republic"));
    let asked = frame(&mut page);
    assert_eq!(shows_only(&page, second, &[first, later], "another time was chosen, at which the country has another name"), Body::Held { since: NOW });
    lit(&page, &[(FrameControl::Time, format!("Live, changing to {}", TimeChip::Pinned { hour: Some(4) }.label()))], "another time was chosen");
    let showing = page.showing(0);
    assert_eq!((showing.time, showing.hour, showing.answered), (TimeBind::Follow, Some(NOW), false), "a click on these figures means their hour");
    assert_eq!(showing.presentation.title.as_deref(), Some(&*title(second)));
    assert!(!asked.is_empty());
    answer(&mut page, asked, Found::Reading { shows: 4, quality: timeline::Quality::Exact, content: content(later) });
    frame(&mut page);
    let (body, drawn_title, _) = said(&page);
    assert_eq!((body, &*drawn_title), (Body::Picture, "Losses of the BBB Republic"));
    assert!(says(&page, "555") && !says(&page, "222"), "the figures of the other time came with its name");
    assert_eq!((page.showing(0).time, page.showing(0).hour, page.showing(0).answered), (TimeBind::Pin(4), Some(4), true));

    let mut page = Page::new(vec![placement(first)], timeline::Span::new(0, 24).unwrap()).unwrap();
    page.set_presentation(0, presented(first));
    let asked = frame(&mut page);
    answer(&mut page, asked, reading(first));
    frame(&mut page);
    choose(&mut page, second);
    let at_rest = page.fraction(0);
    let mut asked = Vec::new();
    let playing = |step: u16| Clock { position: f64::from(NOW) + f64::from(step) * 0.05, speed: 3.0, playing: true, ..clock };
    for step in 1..=180 {
        let clock = playing(step);
        asked.extend(page.requests(&clock));
        page.update(&cx, &clock, 1.0 / 60.0, Fades { enter: 0.2, exit: 0.2 }, |_, _| {});
        let when = format!("{:.2} s after the choice, while the campaign plays", f64::from(step) / 60.0);
        assert_eq!(shows_only(&page, first, &[second], &when), Body::Held { since: NOW }, "{when}");
        assert_eq!((page.showing(0).hour, page.fraction(0)), (Some(NOW), at_rest), "{when}: the old picture stands still");
        let moved_on = clock.position >= f64::from(NOW + 1);
        assert_eq!((says(&page, "Live"), says(&page, widget_core::frame::HELD)), (!moved_on, moved_on), "{when}: figures of an hour that has passed say so");
    }
    for request in asked {
        let shows = request.hour;
        page.deliver(Delivery { request, found: Found::Reading { shows, quality: timeline::Quality::Exact, content: content(second) } });
    }
    page.update(&cx, &playing(180), 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert_eq!(shows_only(&page, second, &[first], "answered while the campaign plays"), Body::Picture);
    assert!(says(&page, "Live") && page.showing(0).answered);

    let whole_group = || headed("Losses of the Pact".into(), "The Pact");
    let mut page = Page::new(vec![placement(first)], timeline::Span::new(0, 24).unwrap()).unwrap();
    page.set_presentation(0, presented(first));
    let asked = frame(&mut page);
    answer(&mut page, asked, reading(first));
    frame(&mut page);
    page.stand(0);
    page.set_presentation(0, whole_group());
    for step in 1..=30 {
        for request in page.requests(&playing(step)) {
            let shows = request.hour;
            page.deliver(Delivery { request, found: Found::Reading { shows, quality: timeline::Quality::Exact, content: content(first) } });
        }
        page.update(&cx, &playing(step), 1.0 / 60.0, Fades::NONE, |_, _| {});
        page.stand(0);
        assert_eq!(shows_only(&page, first, &[second], "a group was picked whose members are still to come"), Body::Held { since: NOW });
        assert_eq!((page.showing(0).hour, page.showing(0).answered), (Some(NOW), false), "the old picture stands still and answers for itself");
        if step < 25 {
            lit(&page, &[country("AAA", "The Pact")], "a group was picked whose members are still to come");
        }
    }
    page.arrange(vec![placement(first)]).unwrap();
    page.set_presentation(0, whole_group());
    let asked = frame(&mut page);
    answer(&mut page, asked, reading(first));
    frame(&mut page);
    assert_eq!((said(&page).1.as_str(), page.showing(0).answered), ("Losses of the Pact", true), "the group's name comes with the group's figures");

    let tag = |tag: &str| OptionValue::Country(Some(tag.into()));
    let chart = |country: &str, window: Option<&str>| Presentation { window: window.map(str::to_owned), ..headed("Chart".into(), country) };
    let choice = |chosen: &str| OptionValue::Choice(chosen.into());
    let measured = |measure: &str| Presentation { measure: Some(measure.into()), ..chart("Factions", None) };
    let war = OptionValue::Row(Some("1.0".into()));
    for ((kind, views), [from, to], [then, now], told) in [
        (("army-size", ["lines"; 2]), [vec![("follow", tag("AAA"))], vec![("follow", tag("BBB"))]], [chart("Top 10", None), chart("Top 10", None)], (FrameControl::Country, "Top 10, changing")),
        (("army-size", ["lines"; 2]), [vec![("window", choice("start"))], vec![("window", choice("year"))]], [chart("Top 10", None), chart("Top 10", Some("Year"))], (FrameControl::Time, "Live, changing to Year")),
        (("army-size", ["lines"; 2]), [vec![], vec![("countryNames", OptionValue::Toggle(false))]], [chart("Top 10", None), chart("Top 10", None)], (FrameControl::Menu, "Country Names: On, changing to Off")),
        (("faction-strength", ["race"; 2]), [vec![("measure", choice("territory")), ("territoryMeasure", choice("victoryPoints"))], vec![("measure", choice("factories"))]], [measured("Territory"), measured("Factories")], (FrameControl::Measure, "Territory, changing to Factories")),
        (("war-contribution", ["measure"; 2]), [vec![("country", tag("AAA"))], vec![("country", tag("AAA")), ("war", war)]], [chart("AAA", None), chart("AAA", None)], (FrameControl::Country, "AAA, changing")),
        (("army-losses-by-month", ["default", "equipment"]), [vec![("country", tag("AAA"))], vec![("country", tag("AAA"))]], [chart("AAA", None), chart("AAA", None)], (FrameControl::ViewMenu, "Manpower, changing to Equipment")),
    ] {
        let lines = |view: &str, given: Vec<(&str, OptionValue)>| {
            let view = catalogue::view(kind, view).unwrap();
            Placement { key: 0, view, options: view.options(given.into_iter().map(|(option, value)| (option.to_owned(), value))).unwrap(), rect: scene_marks::Rect::from_size(0.0, 0.0, 480.0, 320.0) }
        };
        let mut page = Page::new(vec![lines(views[0], from)], timeline::Span::new(0, 24).unwrap()).unwrap();
        page.set_presentation(0, then);
        let asked = frame(&mut page);
        answer(&mut page, asked, Found::NotShown("Not drawn here".into()));
        frame(&mut page);
        page.arrange(vec![lines(views[1], to)]).unwrap();
        page.set_presentation(0, now);
        assert_eq!(used(&page), [(told.0, told.1.to_owned())], "{kind}: an option belongs to the control whose menu shows it, and one that is hidden, or that the new view does not know, to none");
    }

    let narrow = |choice: Choice| Placement { rect: scene_marks::Rect::from_size(0.0, 0.0, 130.0, 320.0), ..placement(choice) };
    let mut page = Page::new(vec![narrow(first)], timeline::Span::new(0, 24).unwrap()).unwrap();
    page.set_presentation(0, presented(first));
    let asked = frame(&mut page);
    answer(&mut page, asked, reading(first));
    frame(&mut page);
    page.arrange(vec![narrow(second)]).unwrap();
    page.set_presentation(0, presented(second));
    frame(&mut page);
    assert!(pressed(&page, FrameControl::Menu) && !pressed(&page, FrameControl::Country), "a control that is folded into the settings presses the settings");
    page.update(&cx, &clock, 0.6, Fades::NONE, |_, _| {});
    page.update(&cx, &clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert!(marked(&page, FrameControl::Menu));

    let designs = |country: &str| {
        let view = catalogue::view("ship-designs", "default").unwrap();
        Placement { key: 0, view, options: view.options([("country".into(), tag(country))]).unwrap(), rect: scene_marks::Rect::from_size(0.0, 0.0, 900.0, 320.0) }
    };
    let ships = {
        let columns = catalogue::view("ship-designs", "default").unwrap().reads[0].dataset.columns;
        let mut table = Table::new(columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let mut row = vec![Cell::Empty; columns.len()];
        let kind = dataset::categories::Category::CapitalShips.token();
        for (column, text) in [(dataset::categories::CATEGORY_KEY.key, kind), (dataset::categories::CATEGORY.key, kind), (dataset::NAME.key, "Hood"), ("equipment", "Hood"), ("family", kind), ("state", "Current")] {
            row[table.column(column).unwrap()] = Cell::Text(TextValue::Known(Text::new(text).unwrap()));
        }
        table.push(RowKey::from("AAA#1/1"), row).unwrap();
        Content::Table(dataset::State::new(table).into())
    };
    let mut page = Page::new(vec![designs("AAA")], timeline::Span::new(0, 24).unwrap()).unwrap();
    page.set_presentation(0, headed("Designs".into(), "AAA"));
    let source = page.hosted(0).source();
    for request in frame(&mut page) {
        let found = if request.source == source { Found::Reading { shows: NOW, quality: timeline::Quality::Exact, content: ships.clone() } } else { Found::NotShown("Not drawn here".into()) };
        page.deliver(Delivery { request, found });
    }
    frame(&mut page);
    page.arrange(vec![designs("BBB")]).unwrap();
    page.set_presentation(0, headed("Designs".into(), "BBB"));
    let menu = |page: &Page| dashboard_engine::hosted::controls().table_menu(page.hosted(0).panel()).expect("the table that is shown has a menu");
    let columns: Vec<_> = menu(&page).columns.iter().filter(|column| column.shown && !column.locked).map(|column| column.key.clone()).take(2).collect();
    for column in &columns {
        let held = menu(&page);
        page.set_presentation(0, Presentation { table: Some(held.with(held.shown(column, false))), ..headed("Designs".into(), "BBB") });
    }
    assert!(columns.len() == 2 && menu(&page).columns.iter().all(|column| !column.shown || !columns.contains(&column.key)), "the second column switched off while the widget waits does not take back the first");
}

#[test]
fn war_contribution_lists_real_wars_inline_and_scrolls_to_older_choices() {
    use dashboard_engine::{Content, Decision, Input, Page, Placement, hosted::{Sided, WindowSided}};
    use scene_marks::{Fades, Point, Role};
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::body::{Action, Pick, Set};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Body, Button, Clock, Ctx, Fixed, Intent, Mods, Nav, Step, Text, TextValue, Value};

    app_shell::install();
    let view = catalogue::view("war-contribution", "sides").unwrap();
    let table = |i: usize| Table::new(view.reads[i].dataset.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let word = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
    let number = |n: i32| Cell::Value(Value::known(Fixed::from(n)));
    let mut labels = table(1);
    let mut label = vec![Cell::Empty; labels.columns().len()];
    for (key, value) in [("kind", "war"), ("war", "1.0"), ("label", "Northern War")] {
        label[labels.column(key).unwrap()] = word(value);
    }
    labels.push(RowKey::from("1.0"), label).unwrap();
    let sides = [views::Side::Read(dataset::State::new(labels).into()), views::Side::Without("Unavailable".into()), views::Side::Without("Unavailable".into())];
    let beside = views::Beside::new(view.beside(), &sides);
    let mut contributions = table(0);
    let empty = dataset::State::new(table(0));
    for id in 1..=40 {
        for (side, tag) in [(0, "AAA"), (1, "BBB")] {
            let mut row = vec![number(1); contributions.columns().len()];
            for (key, value) in [
                ("war", word(&format!("{id}.0"))), ("tag", word(tag)), ("name", word(&format!("{tag} {id}"))),
                ("side", number(side)), ("attacks", number(1 - side)), ("participants", number(2)),
                ("active", number(i32::from(id == 1))), ("as-of", number(if id == 1 { 42 } else { id })),
                ("slot", number(side + 1)), ("outside", number(0)),
            ] {
                row[contributions.column(key).unwrap()] = value;
            }
            contributions.push(RowKey::from(format!("{id}.0:{tag}#{}", side + 1).as_str()), row).unwrap();
        }
    }
    let state = dataset::State::new(contributions);
    let options = |country: &str, id: Option<&str>| view.options([
        ("country".into(), views::OptionValue::Country(Some(country.into()))),
        ("war".into(), views::OptionValue::Row(id.map(Into::into))),
    ]).unwrap();
    let project = |view: &views::View, state: &dataset::State, o: views::Options| match view.program {
        views::Program::Table(f) => f(&o, state, &state.population, &beside, 42).map(|_| ()),
        views::Program::BarsAt(f) => f(&o, state, &state.population, &beside, 42).map(|_| ()),
        _ => panic!("unexpected contribution view"),
    };
    let choices = project(view, &state, options("CCC", None)).unwrap_err();
    let rows = &choices.ask().unwrap().1.rows;
    assert_eq!(rows.len(), 40);
    assert_eq!(&*rows[0].pick.label, "Northern War");
    assert_eq!(&*rows[0].detail, "Active · AAA 1 vs. BBB 1");
    assert!(rows[0].active);
    assert_eq!(&*rows[1].pick.label, "AAA 40 vs. BBB 40");
    for v in [view, catalogue::view("war-contribution", "measure").unwrap()] {
        let none = project(v, &empty, options("CCC", None)).unwrap_err();
        let ask = none.ask().unwrap().1;
        assert!(ask.control.is_none() && ask.rows.is_empty());
        assert_eq!(project(v, &state, options("CCC", Some("41.0"))).unwrap_err(), choices);
        project(v, &state, options("CCC", Some("2.0"))).unwrap();
        project(v, &state, options("AAA", None)).unwrap();
    }

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    dashboard_widgets::install();
    let placement = |id| Placement { key: 0, view, options: options("AAA", Some(id)), rect: scene_marks::Rect::from_size(0.0, 0.0, 340.0, 232.0) };
    let mut page = Page::new(vec![placement("41.0")], timeline::Span::new(0, 50).unwrap()).unwrap();
    let content = Content::Table(state.into());
    let draw = |page: &mut Page, hour| {
        let decision = page.engine().decide(page.hosted(0).source(), true);
        let host = page.hosted_mut(0);
        for (at, side) in sides[..2].iter().enumerate() {
            host.beside(at, Sided { side: side.clone(), hour: Some(hour), next: None, refused: None });
        }
        host.beside_window(2, WindowSided { side: views::WindowSide::Without("Unavailable".into()), hour: Some(hour), refused: None });
        host.apply(Decision { body: Body::Picture, now: Some(content.clone()), hour, at: hour, playback: Some(hour), ..decision });
        host.rebuild(&cx, Fades::NONE);
        host.pose(&cx, Clock { reduced: true, ..Clock::still(0.0) }, Fades::NONE);
    };
    let input = |page: &mut Page, event| page.hosted_mut(0).input(&cx, event).intents;
    let key = |nav| Input::Key { nav, mods: Mods::default(), time_ms: 0 };
    let picked = |intents: Vec<Intent>, id: &str| {
        let [Intent::State(Action::Pick(Pick { option, set: Set::Choice(key), .. }))] = intents.as_slice() else { panic!("{intents:?}") };
        assert_eq!((&**option, &**key), ("war", id));
    };
    draw(&mut page, 42);
    let nodes = |page: &Page| page.hosted(0).view().semantics();
    let first = nodes(&page).into_iter().find(|n| n.name == "Northern War" && n.role == Role::Button)
        .unwrap_or_else(|| panic!("expected a war picker, got {:?}", page.hosted(0).view().body()));
    let at = first.bounds.centre();
    input(&mut page, Input::Press(at, Button::Primary));
    draw(&mut page, 43);
    picked(input(&mut page, Input::Release(at, Button::Primary)), "1.0");
    let rail = Point::new(first.bounds.x1 + styles.frame.rail_gap + styles.frame.rail_width * 0.5, first.bounds.y0 + 2.0);
    input(&mut page, Input::Press(rail, Button::Primary));
    draw(&mut page, 44);
    input(&mut page, Input::Release(Point::new(rail.x, rail.y + first.bounds.height()), Button::Primary));
    draw(&mut page, 44);
    assert!(!nodes(&page).iter().any(|n| n.key == first.key));
    input(&mut page, key(Nav::Home));
    draw(&mut page, 44);
    assert!(nodes(&page).iter().any(|n| n.key == first.key));
    input(&mut page, Input::Wheel { at, delta: Point::default(), step: Step::Notches(1) });
    draw(&mut page, 44);
    assert!(!nodes(&page).iter().any(|n| n.key == first.key));
    input(&mut page, key(Nav::End));
    draw(&mut page, 44);
    let last = nodes(&page).into_iter().find(|n| n.name == "AAA 2 vs. BBB 2").unwrap();
    assert_eq!(last.bounds.height(), first.bounds.height());
    picked(page.hosted_mut(0).activate(&cx, last.key), "2.0");
    picked(input(&mut page, key(Nav::Activate)), "2.0");
    page.arrange(vec![placement("2.0")]).unwrap();
    draw(&mut page, 44);
    assert_eq!(page.hosted(0).view().body(), &Body::Picture);
    picked(input(&mut page, key(Nav::Escape)), "41.0");
}

#[test]
fn a_range_asked_again_shows_its_whole_total_from_before_until_both_ends_and_the_names_are_new() {
    use dashboard_engine::{Clock, Content, Delivery, Found, Page, Placement, TimeBind};
    use scene_marks::Fades;
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Ctx, Fixed, Text, TextValue, Value};

    app_shell::install();
    dashboard_widgets::install();
    let (from, to) = (10, 20);
    let view = catalogue::view("trade-flows", "flow").unwrap();
    let options = view
        .options([
            ("measure".into(), views::OptionValue::Choice("ic".into())),
            (views::flow::PERIOD.name.into(), views::OptionValue::Choice(views::flow::TOTAL.into())),
            (views::flow::SINCE.name.into(), views::OptionValue::Number(Some(from.into()))),
            (views::flow::UNTIL.name.into(), views::OptionValue::Number(Some(to.into()))),
        ])
        .unwrap();
    let paid = |ic: i32| Cell::Value(Value::known(Fixed::from(ic * 2_400_000)));
    let number = |n: i32| Cell::Value(Value::known(Fixed::from(n)));
    let word = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
    let answer = |instance: &dataset::Instance, hour: i32, new: bool| {
        let mut table = Table::new(instance.descriptor.columns.iter().filter(|c| !c.key.ends_with(':')).map(|c| Column::new(c.key, c.label)).collect());
        let mut push = |key: &str, cells: &[(&str, Cell)]| {
            let mut row = vec![Cell::Empty; table.columns().len()];
            for (column, cell) in cells {
                row[table.column(column).unwrap_or_else(|| panic!("{instance} has {column}"))] = cell.clone();
            }
            table.push(RowKey::from(key), row).unwrap();
        };
        match instance.name() {
            "economy.trade-totals" => {
                let total = match (hour == from, new) {
                    (true, false) => 100,
                    (false, false) => 300,
                    (true, true) => 120,
                    (false, true) => 360,
                };
                push("7>8", &[("from", number(7)), ("to", number(8)), ("since", number(hour)), ("ic", number(0)), ("banked:ic", paid(total))]);
            }
            "economy.trade" => push("7>8", &[("from", number(7)), ("to", number(8)), ("ic", number(1))]),
            _ => {
                let names = if new { ["Zedland", "Bexmark"] } else { ["ZZA", "ZZB"] };
                for (slot, name) in [(7, names[0]), (8, names[1])] {
                    push(&format!("{name}#{slot}"), &[("name", word(name))]);
                }
            }
        }
        Found::Reading { shows: hour, quality: timeline::Quality::Exact, content: Content::Table(dataset::State::new(table).into()) }
    };

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let clock = Clock { position: 24.0, speed: 0.0, frame_rate: 60.0, playing: false, generation: 1 };
    let opened = || {
        let placement = Placement { key: 0, view, options: options.clone(), rect: scene_marks::Rect::from_size(0.0, 0.0, 640.0, 420.0) };
        let mut page = Page::new(vec![placement], timeline::Span::new(0, 24).unwrap()).unwrap();
        page.set_time(0, TimeBind::Range { from, to });
        page
    };
    let shown = |page: &mut Page| {
        let _ = page.frame(&clock);
        page.update(&cx, &clock, 0.0, Fades::NONE, |_, _| {});
        format!("{:?} {:?}", page.hosted(0).view().body(), page.hosted(0).view().semantics().iter().map(|node| (&node.name, &node.value)).collect::<Vec<_>>())
    };
    let answered = |page: &mut Page, new: bool| {
        for request in page.requests(&clock) {
            let found = answer(page.engine().instance(request.source), request.hour, new);
            assert!(page.deliver(Delivery { request, found }));
        }
        shown(page)
    };
    let (before, after) = (answered(&mut opened(), false), answered(&mut opened(), true));
    assert!(before.contains("200") && before.contains("ZZA") && after.contains("240") && after.contains("Zedland"), "both are whole: {before} {after}");

    let inputs = opened().requests(&clock).len();
    assert!(inputs >= 4, "the rates, the names and both ends are asked for: {inputs}");
    for last in 0..inputs {
        let mut page = opened();
        assert_eq!(answered(&mut page, false), before);
        page.renew();
        let mut requests = page.requests(&clock);
        assert_eq!(requests.len(), inputs, "everything is asked again");
        assert_eq!(shown(&mut page), before, "the picture stays while nothing is answered");
        requests.rotate_left((last + 1) % inputs);
        for (at, request) in requests.into_iter().enumerate() {
            let found = answer(page.engine().instance(request.source), request.hour, true);
            assert!(page.deliver(Delivery { request, found }));
            assert_eq!(shown(&mut page), *if at + 1 < inputs { &before } else { &after }, "input {at} of {inputs}, with {last} as the last");
        }
    }
}

#[test]
fn playback_keeps_the_whole_chooser_in_place_and_another_time_keeps_it_until_answered() {
    use dashboard_engine::{Decision, Page, Placement};
    use widget_core::Body;
    use widget_core::body::{Action, Ask, Block};

    dashboard_widgets::install();
    let view = catalogue::view("design-comparison", "default").unwrap();
    let options = view.options([("country".into(), views::OptionValue::Country(Some("ZZA".into())))]).unwrap();
    let placement = Placement { key: 0, view, options, rect: scene_marks::Rect::from_size(0.0, 0.0, 460.0, 314.0) };
    let mut page = Page::new(vec![placement], timeline::Span::new(0, 24).unwrap()).unwrap();
    let source = page.hosted(0).source();
    let waiting = Decision { body: Body::Waiting, ..page.engine().decide(source, true) };
    let paused = Decision { body: Body::Waiting, ..page.engine().decide(source, false) };
    let prompt = Body::Blocked { block: Block::NotHere, ask: Ask::titled("No Designs").offering(Action::Choose("Choose Designs")) };
    let ready = Decision { body: prompt.clone(), chip: waiting.rest, ..waiting.clone() };
    let host = page.hosted_mut(0);
    host.apply(ready.clone());
    host.apply(waiting.clone());
    assert_eq!(host.view().body(), &prompt);
    host.apply(paused);
    assert_eq!(host.view().body(), &Body::Waiting);
    host.apply(ready);
    page.set_time(0, dashboard_engine::TimeBind::Pin(4));
    page.hosted_mut(0).apply(waiting);
    assert_eq!(page.hosted(0).view().body(), &prompt, "another time keeps what was shown until it has its own answer");
    assert!(!page.showing(0).answered);
}

#[test]
fn playback_ring_slices_keep_their_order_as_their_shares_cross() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Ctx, Family, Fixed, Format, Previous, Value};
    use widget_heat::breakdown::{Breakdown, BreakdownBuilder, BreakdownState, Form, Who};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 1);
    let ring = |hour, army: i32| {
        let mut ring = BreakdownBuilder::new(hour, Form::Ring, "Lost", Format::Integer);
        ring.whole(Value::known(Fixed::from(100)));
        ring.part("army", Who::plain("Army"), Value::known(Fixed::from(army)));
        ring.part("air", Who::plain("Air Force"), Value::known(Fixed::from(100 - army)));
        ring.build().unwrap()
    };
    let body = scene_marks::Rect::from_size(0.0, 0.0, 720.0, 420.0);
    let first = ring(1, 51);
    let state = BreakdownState::default();
    let layout = Breakdown::layout(&first, None, &state, body, &cx, None);
    assert!(layout.dial.is_some());
    assert_eq!(layout.level.parts[0].name, "Army");
    let seen = Breakdown::settle(&first, &layout, &state);
    let prior = Previous::<Breakdown> { model: &first, next: None, state: &state, body, layout };
    let next = ring(2, 49);
    let shifted = Breakdown::layout(&next, None, &seen, body, &cx, Some(prior));
    assert_eq!(shifted.level.parts[0].name, "Army");
    assert_eq!(shifted.level.parts[0].amount, Some(49.0));
    let seen_next = Breakdown::settle(&next, &shifted, &seen);
    let prior = Previous::<Breakdown> { model: &next, next: None, state: &seen, body, layout: shifted };
    let seek = Breakdown::layout(&ring(500, 49), None, &seen_next, body, &cx, Some(prior));
    assert_eq!(seek.level.parts[0].name, "Air Force");
}

#[test]
fn every_widget_view_draws_something_real_in_every_size_and_says_the_same_as_last_time() {
    let unplaced = app_shell::catalogue::unplaced();
    assert!(
        unplaced.is_empty(),
        "Every widget kind needs exactly one row in CATEGORIES in crates/app-base/src/catalogue.rs, in the group it belongs to, carrying its icon, its time choices and any view order, and every default page tile must name a real view. A kind without a row is not offered at all:\n  {}",
        unplaced.join("\n  ")
    );
    let root = Dir(std::env::temp_dir().join(format!("battleplan-widgets-sweep-{}", std::process::id())), OnceLock::new());
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let recording = root.0.join("rich.battleplan");
    let (first, hours) = common::rich::recording(&recording, b"widgets-sweep");
    let at = [first + hours / 2, first + hours - 1];
    let catalogue = app_shell::catalogue::build();
    let unexplained: BTreeSet<&str> = catalogue.views.iter().map(|entry| entry.view.kind.as_str()).filter(|kind| app_base::about::widget(kind).is_none()).collect();
    assert!(unexplained.is_empty(), "every widget says what it shows; these do not: {unexplained:?}");
    let views: Vec<ViewRef> = catalogue.views.iter().filter(|entry| !entry.map).map(|entry| entry.view.clone()).collect();
    let (document, sheets) = laid_out(&catalogue, &views);
    let profile = root.0.join("profile");
    let config = platform::Folders::under(&profile, &profile).config().expect("a profile config folder");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("pages.json"), serde_json::to_vec(&app_state::document::Stored(document)).unwrap()).unwrap();
    ok(&root, &["session", "start", SESSION, "--size", FRAME, "--scale", &common::one_pixel_per_point(), "--idle", "60", "--from-profile", "--data", profile.to_str().unwrap()]);
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--hour", &at[0].to_string(), "--timeout", "180"]);

    let none = Value::Null;
    let mut seen: Seen = BTreeMap::new();
    let mut waits = Vec::new();
    for (h, hour) in at.iter().enumerate() {
        ok(&root, &["app", "playback", "--seek", &hour.to_string(), "--timeout", "120"]);
        for sheet in &sheets {
            ok(&root, &["app", "show", &format!("page:{}", sheet.id), "--timeout", "60"]);
            let waited = cli(&root, &["app", "wait", "--pictured", "--timeout", "60"]);
            if waited["ok"] != true {
                let waiting = waited["error"]["details"]["waiting"].as_array().into_iter().flatten();
                let names: Vec<String> = waiting.map(|w| sheet.views.iter().find(|(n, _)| w["widget"] == *n).map_or_else(|| w["title"].to_string(), |(_, name)| name.clone())).collect();
                let what = if names.is_empty() { waited.to_string() } else { names.join(", ") };
                waits.push(format!("page {} ({} size) at the {} hour never settled, still waiting on {what}", sheet.id, SIZES[sheet.size], HOURS[h]));
            }
            let read = || {
                let state = ok(&root, &["app", "state", "--fields", "page"]);
                let written = ok(&root, &["app", "state", "--debug"]);
                let path = written["path"].as_str().expect("app state --debug names the file it wrote");
                let debug: Value = serde_json::from_slice(&std::fs::read(path).unwrap_or_else(|e| panic!("the debug snapshot {path} could not be read: {e}"))).unwrap();
                let mut read = Vec::new();
                for (n, view) in &sheet.views {
                    let drawn = debug["dashboard"]["widgets"].as_array().into_iter().flatten().find(|w| w["placement"] == *n && w["hidden"] == false && w["excluded"] == false);
                    let Some(drawn) = drawn else { continue };
                    let told = state["page"]["widgets"].as_array().into_iter().flatten().find(|w| w["n"] == *n).unwrap_or(&none);
                    read.push((view.clone(), shown(&[told, drawn], &drawn["semantics"])));
                }
                read
            };
            ok(&root, &["app", "wait", "--seconds", "0.25"]);
            let mut steady = read();
            let mut settled = false;
            for _ in 0..10 {
                ok(&root, &["app", "wait", "--seconds", "0.25"]);
                let again = read();
                settled = again == steady;
                if settled {
                    break;
                }
                steady = again;
            }
            if !settled {
                waits.push(format!("page {} ({} size) at the {} hour kept changing after it was pictured", sheet.id, SIZES[sheet.size], HOURS[h]));
            }
            for (view, said) in steady {
                seen.insert((view, sheet.size, h), said);
            }
            if sheet.size != 1 {
                continue;
            }
            for (n, view) in &sheet.views {
                let widget = format!("{}/{n}", sheet.id);
                let reply = ok(&root, &["app", "widget", &widget, "--expand", "--values", "--timeout", "60"]);
                if reply["pictured"] != true {
                    waits.push(format!("{view} (expanded at the {} hour) never settled, still waiting on {}", HOURS[h], reply["waiting"]));
                }
                if reply["expanded"] == true {
                    seen.insert((view.clone(), 2, h), shown(&[&reply], &reply["values"]));
                }
                let restored = ok(&root, &["app", "widget", &widget, "--restore", "--timeout", "60"]);
                assert_eq!(restored["expanded"], false, "{view} remained expanded after restore");
            }
        }
    }

    let mut text = String::new();
    for ((view, size, hour), (_, lines)) in &seen {
        text.push_str(&format!("## {view} | {} | {}\n", SIZES[*size], HOURS[*hour]));
        for line in lines {
            text.push_str(line);
            text.push('\n');
        }
    }
    let text = scrub(&text, &root.0);
    let fresh = std::env::temp_dir().join(format!("battleplan-widgets-{}.txt", std::process::id()));
    std::fs::write(&fresh, &text).unwrap_or_else(|e| panic!("the new widget document could not be written to {}: {e}", fresh.display()));
    let golden = common::manifest_dir().join("tests").join("integration").join("golden").join("widgets.txt");
    let bless = std::env::var_os("BATTLEPLAN_BLESS").is_some();
    if bless {
        std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
        std::fs::write(&golden, &text).unwrap_or_else(|e| panic!("the golden file {} could not be written: {e}", golden.display()));
    }

    let mut tally: BTreeMap<(usize, &str), usize> = BTreeMap::new();
    for ((_, size, _), (body, _)) in &seen {
        *tally.entry((*size, body.as_str())).or_default() += 1;
    }
    let says = |lines: &[String]| lines.iter().any(|line| line.starts_with("  "));
    println!("What {} widget views show at the middle and last hours of the synthetic recording:", views.len());
    for (size, label) in SIZES.iter().enumerate() {
        let counts: Vec<String> = tally.iter().filter(|((at, _), _)| *at == size).map(|((_, body), count)| format!("{body} {count}")).collect();
        println!("  {label}: {}", counts.join(", "));
    }
    let wordless = seen.values().filter(|(body, lines)| body == "picture" && !says(lines)).count();
    let real = views
        .iter()
        .filter(|view| (0..SIZES.len()).all(|size| (0..HOURS.len()).all(|hour| seen.get(&(name(view), size, hour)).is_some_and(|(body, lines)| body == "picture" && says(lines)))))
        .count();
    println!("  {real} of {} views show a picture with words in every size at both hours; {wordless} pictures say nothing in words", views.len());

    let missing: Vec<String> = views
        .iter()
        .flat_map(|view| (0..SIZES.len()).flat_map(move |size| (0..HOURS.len()).map(move |hour| (name(view), size, hour))))
        .filter(|key| !seen.contains_key(key))
        .map(|(view, size, hour)| format!("{view} ({} at the {} hour)", SIZES[size], HOURS[hour]))
        .collect();
    assert!(missing.is_empty(), "{} of {} widget view sizes were never on screen, so nothing was read from them:\n  {}\nThe document of what was read is at {}", missing.len(), views.len() * SIZES.len() * HOURS.len(), listed(&missing), fresh.display());
    let mut pending: Vec<String> = seen
        .iter()
        .filter(|(_, (body, _))| PENDING.contains(&body.as_str()))
        .map(|((view, size, hour), (body, _))| format!("{view} ({} at the {} hour) still shows {body}", SIZES[*size], HOURS[*hour]))
        .collect();
    pending.extend(waits);
    assert!(pending.is_empty(), "{} widget views were still loading or waiting after the program said the page had settled:\n  {}\nThe document is at {}", pending.len(), listed(&pending), fresh.display());
    let failed: Vec<String> = seen
        .iter()
        .filter(|(_, (body, _))| body == "failed-retry")
        .map(|((view, size, hour), (_, lines))| format!("{view} ({} at the {} hour): {}", SIZES[*size], HOURS[*hour], lines.iter().skip(2).take(3).cloned().collect::<Vec<_>>().join(" / ")))
        .collect();
    assert!(failed.is_empty(), "{} widget views show a failed body:\n  {}\nThe document is at {}", failed.len(), listed(&failed), fresh.display());

    if bless {
        return;
    }
    let Ok(was) = std::fs::read_to_string(&golden).map(|was| was.replace("\r\n", "\n")) else {
        panic!("The golden file {} is missing. Run this test once with BATTLEPLAN_BLESS=1 to write it from what the widgets show now, read it, and commit it. What they show now is at {}", golden.display(), fresh.display());
    };
    if was != text {
        let (differ, first) = compared(&was, &text);
        let differ: Vec<String> = differ.into_iter().collect();
        panic!(
            "The widgets no longer say what the golden file says. {} widget views differ:\n  {}\nFirst differences:\n  {}\nThe new document is at {}. If the change is intended, run with BATTLEPLAN_BLESS=1 to replace {}.",
            differ.len(),
            listed(&differ),
            first.join("\n  "),
            fresh.display(),
            golden.display()
        );
    }
}

#[derive(Default)]
struct ArrivingArt {
    held: std::cell::RefCell<BTreeMap<String, Vec<(scene_marks::ArtSize, scene_marks::ArtId)>>>,
    broken: std::cell::RefCell<BTreeSet<String>>,
    revision: std::cell::Cell<u64>,
}

impl ArrivingArt {
    const BROKEN: scene_marks::ArtId = scene_marks::ArtId(u32::MAX);

    fn arrive(&self, handle: &str, size: scene_marks::ArtSize) {
        let id = handle.bytes().chain(size[0].to_le_bytes()).chain(size[1].to_le_bytes()).fold(0_u32, |id, byte| id.wrapping_mul(31).wrapping_add(u32::from(byte)));
        self.held.borrow_mut().entry(handle.to_owned()).or_default().push((size, scene_marks::ArtId(id)));
        self.revision.set(self.revision.get() + 1);
    }

    fn fail(&self, handle: &str) {
        self.broken.borrow_mut().insert(handle.to_owned());
        self.revision.set(self.revision.get() + 1);
    }
}

impl widget_core::art::ArtAtlas for ArrivingArt {
    fn sprite(&self, handle: &str, size: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
        if self.broken.borrow().contains(handle) {
            return Some(Self::BROKEN);
        }
        let held = self.held.borrow();
        let sizes = held.get(handle)?;
        sizes.iter().find(|(at, _)| *at == size).or(sizes.last()).map(|(_, id)| *id)
    }

    fn settled(&self, handle: &str, size: scene_marks::ArtSize) -> bool {
        self.broken.borrow().contains(handle) || self.held.borrow().get(handle).is_some_and(|sizes| sizes.iter().any(|(at, _)| *at == size))
    }

    fn revision(&self) -> u64 {
        self.revision.get()
    }

    fn invalidation_revision(&self) -> u64 {
        0
    }

    fn placeholder(&self, sprite: scene_marks::ArtId) -> bool {
        sprite == Self::BROKEN
    }

    fn look(&self, sprite: scene_marks::ArtId) -> Option<widget_core::art::ArtLook> {
        let held = self.held.borrow();
        let (size, _) = held.values().flatten().find(|(_, id)| *id == sprite)?;
        widget_core::art::ArtLook::of(*size, &vec![u8::MAX; size[0] as usize * size[1] as usize * 4])
    }
}

fn arrives_as_if_always_there<F: widget_core::Family>(model: impl Fn() -> widget_core::Valid<F::Model>, broken: &[&str]) {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::art::ArtAtlas;
    use widget_core::panel::PanelView;
    use widget_core::{Body, Clock, Ctx, FrameContent, Panel, Subject};

    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let panel = || {
        let subject = Subject { subject: "Artwork".into(), things: "Rows".into(), loading_label: None, pinned: false };
        let mut panel = Panel::<F>::new(FrameContent::default(), subject, (900.0, 420.0));
        panel.set_model(model(), None);
        panel.set_body(Body::Picture);
        panel
    };
    let draw = |panel: &mut Panel<F>, art: &ArrivingArt| {
        let cx = Ctx::new(&tokens, &styles, &text, 1).with_art(art);
        panel.rebuild(&cx, scene_marks::Fades::NONE);
        panel.pose(&cx, &Clock::still(0.0));
    };
    let shown = |panel: &Panel<F>| {
        let marks: Vec<_> = panel.scene().draw_iter().map(|(mark, slot)| {
            let mark = scene_marks::record::Record { slot: 0, clip: 0, ..mark };
            (mark, slot.translate, slot.scale, slot.opacity)
        }).collect();
        (marks, panel.semantics(), panel.drawn())
    };
    let lands = |art: &ArrivingArt, handle: &str, size| if broken.contains(&handle) { art.fail(handle) } else { art.arrive(handle, size) };

    let late = ArrivingArt::default();
    let mut waited = panel();
    draw(&mut waited, &late);
    let mut asked = waited.picture().wants.art.clone();
    asked.sort_by_key(|(handle, _)| !broken.contains(&&**handle));
    assert!(asked.len() > 2, "{asked:?}");
    let ready = ArrivingArt::default();
    for (handle, size) in &asked {
        lands(&ready, handle, *size);
    }
    let mut whole = panel();
    draw(&mut whole, &ready);
    for (handle, size) in &asked {
        if !broken.contains(&&**handle) {
            for other in [size.map(|edge| edge.div_ceil(2)), size.map(|edge| edge * 3)] {
                late.arrive(handle, other);
                draw(&mut waited, &late);
                assert!(late.settled(handle, *size) || waited.picture().wants.art.contains(&(handle.clone(), *size)), "{handle} at {size:?} is no longer asked for once {other:?} has come");
            }
        }
        lands(&late, handle, *size);
        draw(&mut waited, &late);
    }
    for panel in [&waited, &whole] {
        assert!(panel.picture().wants.art.is_empty(), "still asked for: {:?}", panel.picture().wants.art);
    }
    let ((now, now_nodes, now_facts), (then, then_nodes, then_facts)) = (shown(&waited), shown(&whole));
    assert_eq!(now.len(), then.len());
    for (now, then) in now.iter().zip(&then) {
        assert_eq!(now, then);
    }
    assert_eq!(now_nodes, then_nodes);
    assert_eq!(now_facts, then_facts);
}

#[test]
fn artwork_that_arrives_late_or_in_another_size_first_ends_as_if_it_had_always_been_there() {
    use widget_core::model::Paint;
    use widget_core::{Art, Fixed, Format, Valid, Value};

    app_shell::install();
    let flag = |tag: &str| Art::new(format!("flag-chain/1/{tag}"), tag);
    arrives_as_if_always_there::<widget_table::TableFamily>(
        || {
            use widget_table::{Kind, TableBuilder, Who};
            let mut table = TableBuilder::new(0);
            let general = table.who("general", "General").pinned().id();
            let sides = table.flags("sides", "Sides").id();
            let skill = table.figure_as("skill", "Skill", Format::Integer, Kind::Skill).icon(Art::new("mod/skill", "Skill")).id();
            let steel = table.figure("steel", "Steel", Format::Integer).icon(Art::new("mod/steel", "Steel")).id();
            let coal = table.figure("coal", "Coal", Format::Integer).icon(Art::new("mod/coal", "Coal")).id();
            for (at, tag) in ["ZZA", "ZZB", "ZZC", "ZZD"].into_iter().enumerate() {
                let value = |more: i32| Value::known(Fixed::from(more + at as i32));
                table.row(tag).who(general, Who::named(tag).art(Art::new(format!("mod/portrait-{tag}"), tag))).flags(sides, vec![Who::named(tag).art(flag(tag)), Who::named("Other").art(flag("ZZA"))])
                    .value(skill, value(3)).value(steel, value(40)).value(coal, value(7));
            }
            table.build().unwrap()
        },
        &["mod/coal"],
    );
    arrives_as_if_always_there::<widget_bars::Bars>(
        || {
            use widget_bars::{BarsBuilder, Who};
            let mut bars = BarsBuilder::race(0, "Manpower", Format::Integer);
            for (at, tag) in ["ZZA", "ZZB", "ZZC", "ZZD"].into_iter().enumerate() {
                bars.row(tag, Who::named(tag, Paint::Series(at as u8)).art(flag(tag)), Value::known(Fixed::from(900 - 100 * at as i32)));
            }
            Valid::new(bars.finish().unwrap()).unwrap()
        },
        &[],
    );
    arrives_as_if_always_there::<widget_time_chart::TimeChart>(
        || {
            use widget_time_chart::{TimeChartBuilder, Who};
            let mut chart = TimeChartBuilder::lines(0, 1, "Support", Format::Integer);
            chart.step().legend(true).end_labels(true);
            for (at, name) in ["mod_stability", "mod_support", "mod_unity"].into_iter().enumerate() {
                chart.line(name, Who::named(name, Paint::Series(at as u8)).art(dataset::art::sprite(name, name))).reading(0, Value::known(Fixed::from(80 - 20 * at as i32)));
            }
            chart.build().unwrap()
        },
        &[],
    );
}
