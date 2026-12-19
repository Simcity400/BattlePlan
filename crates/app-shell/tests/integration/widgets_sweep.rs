use crate::common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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

struct Dir(PathBuf);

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

fn cli(root: &Dir, args: &[&str]) -> (Output, Value) {
    let mut all = args.to_vec();
    if args[0] == "app" {
        all.extend(["--session", SESSION]);
    }
    let output = root.command().args(&all).output().expect("the program starts");
    let reply = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("{all:?} did not reply with one JSON envelope: {e}\n{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)));
    (output, reply)
}

fn ok(root: &Dir, args: &[&str]) -> Value {
    let (output, reply) = cli(root, args);
    assert!(output.status.success() && reply["ok"] == true, "{args:?} did not succeed: {reply}");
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
fn every_time_chart_accepts_its_legend_selection() {
    use app_shell::catalogue;
    use app_state::layout::OptionValue;

    let given = BTreeMap::from([
        (views::chart::HIDDEN.name.to_owned(), OptionValue::Rows(vec!["first".to_owned()])),
        (views::chart::LEGEND.name.to_owned(), OptionValue::Choice("bottom".to_owned())),
    ]);
    for entry in &catalogue::build().views {
        let Some(view) = catalogue::find(&entry.view) else { continue };
        if view.family == views::Family::TimeChart {
            let options = catalogue::options(view, &given).unwrap();
            assert_eq!(options.choice(views::chart::LEGEND.name), "bottom", "{}", name(&entry.view));
            assert_eq!(options.rows(views::chart::HIDDEN.name), &[std::sync::Arc::from("first")], "{}", name(&entry.view));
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
fn comparison_headers_keep_tools_at_the_trailing_edge() {
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};
    use widget_core::{Art, Ctx, Family, Fixed, Format, Value};
    use widget_table::{Subject, TableBuilder, TableFamily, TableState, TableTarget, Who};

    let mut table = TableBuilder::new(0);
    table.picks("designs");
    let name = table.who("stat", "Stat").pinned().id();
    let subject = Subject { art: Some(Art::new("mod/tank", "Tank")), flag: None, sub: None, short: None, mark: None };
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
fn every_widget_view_draws_something_real_in_every_size_and_says_the_same_as_last_time() {
    let unplaced = app_shell::catalogue::unplaced();
    assert!(
        unplaced.is_empty(),
        "Every widget kind needs exactly one row in CATEGORIES in crates/app-base/src/catalogue.rs, in the group it belongs to, carrying its icon, its time choices and any view order, and every default page tile must name a real view. A kind without a row is not offered at all:\n  {}",
        unplaced.join("\n  ")
    );
    let root = Dir(std::env::temp_dir().join(format!("battleplan-widgets-sweep-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let recording = root.0.join("rich.battleplan");
    let (first, hours) = common::rich::recording(&recording, b"widgets-sweep");
    let at = [first + hours / 2, first + hours - 1];
    let catalogue = app_shell::catalogue::build();
    let views: Vec<ViewRef> = catalogue.views.iter().filter(|entry| !entry.map).map(|entry| entry.view.clone()).collect();
    let (document, sheets) = laid_out(&catalogue, &views);
    let profile = root.0.join("profile");
    let config = platform::Folders::under(&profile, &profile).config().expect("a profile config folder");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("settings.json"), serde_json::to_vec(&app_state::document::Stored(app_state::settings::Settings::default())).unwrap()).unwrap();
    std::fs::write(config.join("pages.json"), serde_json::to_vec(&app_state::document::Stored(document)).unwrap()).unwrap();
    ok(&root, &["session", "start", SESSION, "--size", FRAME, "--scale", "1", "--idle", "60", "--from-profile", "--data", profile.to_str().unwrap()]);
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--hour", &at[0].to_string(), "--timeout", "180"]);

    let none = Value::Null;
    let mut seen: Seen = BTreeMap::new();
    let mut waits = Vec::new();
    for (h, hour) in at.iter().enumerate() {
        ok(&root, &["app", "playback", "--seek", &hour.to_string(), "--timeout", "120"]);
        for sheet in &sheets {
            ok(&root, &["app", "show", &format!("page:{}", sheet.id), "--timeout", "60"]);
            let (_, waited) = cli(&root, &["app", "wait", "--pictured", "--timeout", "60"]);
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
