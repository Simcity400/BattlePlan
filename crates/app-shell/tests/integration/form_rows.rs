use crate::common;

use std::path::{Path, PathBuf};

use dashboard_base::test_fixtures::{LEADERS_LOADED, fixture_leaders_recording};
use recorder_forms::recorded::OpenControl;
use recorder_forms::rows::{FormRow, FormRows, UNBUILT, agrees, build, layout};
use recording::{Choices, Hour, Refusal};
use recording_format::{Carry, FormKind};
use replay::campaign::recorded::Threads;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[derive(Default)]
struct Met {
    built: usize,
    joined: usize,
    births: usize,
    deaths: usize,
    cells: usize,
    refused_unions: usize,
}

fn kept_by_row(folder: &Path, path: &Path, met: &mut Met) {
    let control = OpenControl { cache_root: Some(folder.join("cache")), ..OpenControl::default() };
    let recorded = recorder_forms::recorded::open(path, Threads::Global, &control).unwrap().recorded;
    let reader = recorded.reader();
    let choices = Choices::default();
    let going = recording::Generation::new(0);
    let seen = |rows: Vec<FormRow>| {
        let mut rows: Vec<_> = rows.into_iter().map(|(key, rank, row, cells, name)| (key, rank, row, cells, name.map(|name| name.to_vec()))).collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        rows
    };
    for tip in reader.branches().tips(&choices) {
        let line = reader.line(tip.id, &choices).unwrap();
        let hours: Vec<Hour> = line.stretches.iter().flat_map(|stretch| stretch.first..=stretch.last).collect();
        let (first, last) = (hours[0], hours[hours.len() - 1]);
        let middle = hours[hours.len() / 2];
        let asked = [last, first, middle, first + 1, last - 1, middle - 1, first];
        let joined = line.stretches.len() > 1;
        for (decl, registration) in recorder_forms::decl::written() {
            if !registration.chain() || decl.not_live.is_some() || recorder_forms::kind_of(decl, registration) != FormKind::Points {
                continue;
            }
            for instance in recorder_forms::instances(registration.descriptor()) {
                let name = recorder_forms::form_name(&instance);
                let (Ok(form), Ok(attrs)) = (recorder_forms::back::form_of(reader, registration, &name), recorder_forms::back::form_of(reader, registration, &format!("{name}{}", recorder_forms::TABLE))) else { continue };
                let (kept, width) = layout(reader, &going, &line, attrs, decl, registration).unwrap_or_else(|why| panic!("{name} on branch {}: its columns do not read: {why:?}", tip.id));
                let bytes = match build(reader, &going, &line, form, &name, &kept, width) {
                    Ok(bytes) => bytes,
                    Err(Refusal::Refused { name: UNBUILT, detail }) if joined && decl.carry == Carry::Union => {
                        assert!(detail.contains("Union across a join"), "{name} on branch {} is refused for the wrong reason: {detail}", tip.id);
                        met.refused_unions += 1;
                        continue;
                    }
                    Err(why) => panic!("{name} on branch {}: its rows are not kept by row: {why:?}", tip.id),
                };
                let file = folder.join(format!("{}-{}.rows", tip.id, name.replace(|c: char| !c.is_ascii_alphanumeric(), "_")));
                std::fs::write(&file, &bytes).unwrap();
                let rows = FormRows::open(std::fs::File::open(&file).unwrap()).unwrap();
                agrees(reader, &going, &line, form, &rows, &kept, width, &hours).unwrap_or_else(|why| panic!("{name} on branch {}: {why}", tip.id));
                let shown: Vec<_> = hours.iter().map(|&hour| seen(rows.at(hour, "", &kept, width).unwrap())).collect();
                for (at, pair) in shown.windows(2).enumerate() {
                    let (before, now) = (&pair[0], &pair[1]);
                    met.births += now.iter().filter(|row| !before.iter().any(|held| held.0 == row.0)).count();
                    met.deaths += before.iter().filter(|held| !now.iter().any(|row| row.0 == held.0)).count();
                    met.cells += now.iter().filter(|row| before.iter().any(|held| held.0 == row.0 && held.3 != row.3)).count();
                    let (a, b) = (hours[at], hours[at + 1]);
                    let unchanged = rows.unchanged(a, b, "").unwrap();
                    assert_eq!(unchanged, rows.unchanged(b, a, "").unwrap(), "{name} on branch {}: unchanged reads the same either way between hours {a} and {b}", tip.id);
                    assert!(!unchanged || before == now, "{name} on branch {}: the rows file says nothing changed between hours {a} and {b}, but its rows differ", tip.id);
                }
                for &hour in &asked {
                    let every = seen(rows.at(hour, "", &kept, width).unwrap());
                    let mut prefixes: Vec<String> = vec![String::new(), "\u{7f}".to_owned()];
                    for (_, _, key, ..) in &every {
                        let key = key.as_ref().unwrap().as_str();
                        prefixes.extend([key.to_owned(), key.chars().take(key.chars().count() / 2).collect(), key.chars().take(1).collect()]);
                    }
                    for prefix in &prefixes {
                        let expected: Vec<_> = every.iter().filter(|row| row.2.as_ref().unwrap().as_str().starts_with(prefix.as_str())).cloned().collect();
                        assert_eq!(seen(rows.at(hour, prefix, &kept, width).unwrap()), expected, "{name} on branch {} at hour {hour}: the rows under {prefix:?} are those of the whole answer whose keys begin with it", tip.id);
                    }
                }
                met.built += 1;
                met.joined += usize::from(joined && shown.iter().any(|rows| !rows.is_empty()));
            }
        }
    }
}

#[test]
fn a_points_form_kept_by_row_shows_at_every_hour_exactly_the_rows_its_stored_form_shows_and_a_key_prefix_finds_exactly_its_rows() {
    let _readers = common::recording_readers();
    let folder = Folder(std::env::temp_dir().join(format!("bp-form-rows-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&folder.0);
    std::fs::create_dir_all(&folder.0).unwrap();
    let mut met = Met::default();
    let rich = folder.0.join("rich.battleplan");
    common::rich::recording(&rich, b"form-rows-rich");
    kept_by_row(&folder.0, &rich, &mut met);
    let loaded = folder.0.join("loaded.battleplan");
    fixture_leaders_recording(&loaded, b"form-rows-loaded", &LEADERS_LOADED);
    kept_by_row(&folder.0, &loaded, &mut met);
    assert!(met.built >= 20 && met.joined >= 1, "forms kept by row: {} in all, {} with rows across a join", met.built, met.joined);
    assert!(met.births > 0 && met.deaths > 0 && met.cells > 0, "the forms' rows are born {} times, die {} times and change a cell {} times", met.births, met.deaths, met.cells);
    assert!(met.refused_unions > 0, "a form that unites its rows across a join is refused, not kept by row");
}

#[test]
fn a_dashboard_answer_asked_for_the_rows_under_a_key_prefix_is_made_from_the_rows_file_and_shows_exactly_those_rows_of_the_whole_answer() {
    use dashboard_engine::live::{Ask, Generation};

    let _readers = common::recording_readers();
    let folder = Folder(std::env::temp_dir().join(format!("bp-form-rows-asked-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&folder.0);
    std::fs::create_dir_all(&folder.0).unwrap();
    let path = folder.0.join("rich.battleplan");
    common::rich::recording(&path, b"form-rows-asked");
    let control = OpenControl { cache_root: Some(folder.0.join("cache")), ..OpenControl::default() };
    let (opened, _) = app_shell::native::Native::open_with(&path, app_shell::native::campaign(&path).unwrap(), &app_state::session::Joins::new(), &control).unwrap();
    let generation = Generation::new(0);
    let points = || recorder_forms::decl::written().filter(|(decl, registration)| registration.chain() && decl.not_live.is_none() && recorder_forms::kind_of(decl, *registration) == FormKind::Points);
    let names: Vec<String> = points().flat_map(|(_, registration)| recorder_forms::instances(registration.descriptor())).map(|instance| recorder_forms::form_name(&instance)).collect();
    let rows_in = recorder_forms::local_cache::recording_dir_in(&folder.0.join("cache"), opened.native.reader().file().unwrap(), None);
    opened.native.keep_rows(&rows_in, &names, &generation);
    let live = opened.native.live(opened.recording.branches[0].id).unwrap();
    let stretches = live.reader().stretches();
    let (first, last) = (stretches[0].1, stretches[stretches.len() - 1].2);
    let asked = |instance: &dataset::Instance, hour: Hour| live.answer(&[Ask { instance: instance.clone(), at: live.at(hour) }], &generation).remove(0);
    let middle = first + (last - first) / 2;
    let (mut by_rows, mut refused) = (0usize, 0usize);
    for (_, registration) in points() {
        for whole in recorder_forms::instances(registration.descriptor()) {
            let Ok(shown) = asked(&whole, last) else { continue };
            let Some(prefix) = shown.state.table.rows().iter().find_map(|row| row.key.as_str().split_once('#').map(|(tag, _)| format!("{tag}#"))) else { continue };
            let only = whole.clone().only(&prefix);
            let before = live.reader().counts().forms_by_rows;
            let _ = asked(&only, last);
            let Some(kept) = live.reader().rows_kept(&only) else { continue };
            assert_eq!(live.reader().counts().forms_by_rows > before, kept, "{only}: an answer is made from its rows file exactly when the file is kept");
            if !kept {
                refused += 1;
                continue;
            }
            by_rows += 1;
            for hour in [last, first, middle, last - 1, first + 1, middle, last] {
                let (whole, picked) = (asked(&whole, hour), asked(&only, hour));
                match (whole, picked) {
                    (Ok(whole), Ok(picked)) => {
                        let rows = |state: &dataset::State, under: &str| state.table.rows().iter().filter(|row| row.key.as_str().starts_with(under)).map(|row| (row.key.as_str().to_owned(), format!("{:?}", row.cells))).collect::<Vec<_>>();
                        assert_eq!(rows(&picked.state, ""), rows(&whole.state, &prefix), "{only} under {prefix:?} at hour {hour}: the rows asked for are those of the whole answer, in its order");
                        assert_eq!(format!("{:?}", picked.state.table.columns()), format!("{:?}", whole.state.table.columns()), "{only} at hour {hour}: the same columns");
                        assert_eq!((format!("{:?}", picked.state.missing), format!("{:?}", picked.standing)), (format!("{:?}", whole.state.missing), format!("{:?}", whole.standing)), "{only} at hour {hour}: missing and standing read as the whole answer's");
                    }
                    (whole, picked) => assert_eq!(format!("{:?}", picked.err()), format!("{:?}", whole.err()), "{only} at hour {hour}: refused as the whole answer is"),
                }
            }
        }
    }
    assert!(by_rows >= 3, "datasets answered from their rows files: {by_rows}, refused {refused}");
    let kept: Vec<_> = walkdir(&folder.0.join("cache")).into_iter().filter(|path| path.extension().is_some_and(|ext| ext == "rows")).collect();
    assert!(kept.len() >= by_rows, "each rows file is kept beside its forms: {kept:?}");
}

fn walkdir(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                out.push(path);
            }
        }
    }
    out
}

const RIFLES: u32 = 90_001;
const GUNS: u32 = 90_002;
const TRUCKS: u32 = 90_003;
const UNREAD_DESIGNS: std::ops::RangeInclusive<Hour> = 17..=20;

fn stock_of_two_countries(path: &Path, hours: Hour) {
    use replay_data::rows::{LogisticsEquipmentRow, ProductionLineRow, Recorded, StockpileRow, TableId, TableRows, VariantDefinitionRow};
    use replay_frame::frame::TableView;

    const COUNTRIES: [u32; 2] = [701, 801];
    const DESIGNS: [u64; 3] = [(4 << 32) | 0x46, (5 << 32) | 0x46, (6 << 32) | 0x46];
    dashboard_base::test_fixtures::fixture_loads_with(path, b"stock-of-two", &[(0..hours, 0)], &|hour, frame| {
        if let TableView::Complete(TableRows::Countries(rows)) = &*frame.tables[TableId::Countries.index()] {
            let rows = rows.iter().cloned().map(|row| replay_data::rows::CountryRow { convoys_raw: Some(0), ..row }).collect();
            frame.tables[TableId::Countries.index()] = TableView::Complete(TableRows::Countries(rows)).into();
        }
        let mut stock = Vec::new();
        for (&country, share) in COUNTRIES.iter().zip(1_i64..) {
            for (&variant_handle, ordinal) in DESIGNS[..2].iter().zip(0_u32..) {
                let gone = country == COUNTRIES[1] && ordinal == 1 && (28..30).contains(&hour);
                let handed_over = country == COUNTRIES[0] && ordinal == 0 && hour >= 33;
                if !gone && !handed_over {
                    stock.push(StockpileRow { country, ordinal, variant_handle, amount_raw: 100_000 * share * i64::from(hour + 1 + ordinal as Hour) });
                }
            }
        }
        if hour >= 33 {
            stock.push(StockpileRow { country: COUNTRIES[1], ordinal: 2, variant_handle: DESIGNS[0], amount_raw: 100_000 * i64::from(hour + 1) });
        }
        let line = ProductionLineRow { handle: 9, country: COUNTRIES[usize::from((23..36).contains(&hour))], variant: DESIGNS[2], cost_raw: 200_000, speed_raw: if hour == 35 { 0 } else { 100_000 }, ..Default::default() };
        let designs = if UNREAD_DESIGNS.contains(&hour) {
            TableView::Unavailable { reason: "designs were not read".into() }
        } else {
            TableView::Complete(TableRows::VariantDefinitions([RIFLES, if hour < 26 { RIFLES } else { GUNS }, TRUCKS].into_iter().zip(DESIGNS).map(|(archetype_token, id)| VariantDefinitionRow { id, creator_link: COUNTRIES[0], origin_link: COUNTRIES[0], archetype_token, ..Default::default() }).collect()))
        };
        let need = LogisticsEquipmentRow { country: COUNTRIES[0], archetype: 1, token: RIFLES, balance_raw: 100_000 * i64::from(hour), stock_raw: 0, available_raw: Recorded::Value(Some(1_000_000 + 200_000 * i64::from(hour))) };
        for (table, view) in [
            (TableId::VariantDefinitions, designs),
            (TableId::Stockpiles, TableView::Complete(TableRows::Stockpiles(stock))),
            (TableId::ProductionLines, TableView::Complete(TableRows::ProductionLines(vec![line]))),
            (TableId::LogisticsEquipment, TableView::Complete(TableRows::LogisticsEquipment(vec![need]))),
        ] {
            frame.tables[table.index()] = view.into();
            frame.metrics.table_ns[table.index()] = 1;
        }
    });
}

#[test]
fn a_stockpile_chart_kept_on_disk_for_one_country_is_not_shown_for_another_and_its_lines_say_what_the_table_says() {
    use std::collections::BTreeMap;

    use dashboard_engine::live::{Ask, Generation, Live, WindowAsk};
    use dataset::level::{Bucket, Held, RECORDED};

    const HOURS: Hour = 40;
    let _readers = common::recording_readers();
    let folder = Folder(std::env::temp_dir().join(format!("bp-stock-charts-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&folder.0);
    std::fs::create_dir_all(&folder.0).unwrap();
    let path = folder.0.join("stock.battleplan");
    stock_of_two_countries(&path, HOURS);
    let registration = catalogue::dataset("production.stockpile").unwrap();
    let every = registration.descriptor().instance(registration.descriptor().defaults());
    let asked = [every.clone(), every.clone().only("ZZA#"), every.clone().only("ZZB#")];
    let generation = Generation::new(0);
    let opened = |cache: &str| {
        let control = OpenControl { cache_root: Some(folder.0.join(cache)), ..OpenControl::default() };
        app_shell::native::Native::open_with(&path, app_shell::native::campaign(&path).unwrap(), &app_state::session::Joins::new(), &control).unwrap().0
    };
    let charts = |live: &Live| -> Vec<Vec<BTreeMap<u64, Bucket>>> {
        let last = live.reader().stretches()[0].2;
        let scope = views::Scope { trailing: None, px: 8, zoom: None, log: None };
        asked
            .iter()
            .map(|instance| {
                let answer = live.windows(&[WindowAsk { instance: instance.clone(), at: live.at(last), scope: scope.clone() }], &generation).remove(0).unwrap_or_else(|why| panic!("{instance} {:?}: {why:?}", instance.rows()));
                let views::Base::Series(read) = &answer.slice.window.base else { panic!("{instance} is a chart") };
                (0..read.closed.len()).map(|at| read.closed.to_map(at)).collect()
            })
            .collect()
    };
    let on_disk = |cache: &str| walkdir(&folder.0.join(cache)).into_iter().filter(|path| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("shut"))).count();

    let first = opened("cache");
    let live = first.native.live(first.recording.branches[0].id).unwrap();
    let shown = charts(&live);
    assert!(shown[0].len() >= 4, "a chart this short is not kept on disk: {} closed buckets", shown[0].len());
    assert_eq!(on_disk("cache"), asked.len(), "each question is kept in a file of its own");
    let owners = |chart: &[BTreeMap<u64, Bucket>]| chart.iter().flat_map(|bucket| bucket.keys().filter(|&&key| key != RECORDED).map(|key| key >> 32)).collect::<std::collections::BTreeSet<_>>();
    let (all, one, other) = (owners(&shown[0]), owners(&shown[1]), owners(&shown[2]));
    assert_eq!((all.len(), one.len(), other.len()), (2, 1, 1), "the countries each chart draws: {all:?}, {one:?}, {other:?}");
    assert!(one.is_disjoint(&other), "two countries' charts draw {one:?} and {other:?}");
    let again = opened("cache");
    assert_eq!(charts(&again.native.live(again.recording.branches[0].id).unwrap()), shown, "a second session reads each chart as it was made");

    let (_, from, to) = live.reader().stretches()[0];
    let lines = |instance: &dataset::Instance| {
        let on = live.reader();
        let changes = on.scoped(|| recorder_forms::series_rows::timeline(on.reader(), on.line(), &generation, registration, instance, on.facts(), from, to, generation.load())).unwrap().unwrap();
        let mut lines: BTreeMap<u64, Vec<(Hour, Held)>> = BTreeMap::new();
        for (hour, changes) in changes {
            for (key, held) in changes {
                lines.entry(key).or_default().push((hour, held));
            }
        }
        lines
    };
    let whole = lines(&every);
    let mut parts = lines(&asked[1]);
    parts.extend(lines(&asked[2]));
    assert_eq!(parts, whole, "the two countries' lines are the lines of everyone");
    let held = |key: u64, hour: Hour| whole.get(&key).and_then(|line| line.iter().rev().find(|(since, _)| *since <= hour)).map_or(Held::Absent, |(_, held)| held.clone());
    let mut met = std::collections::BTreeSet::new();
    for hour in from..=to {
        let state = live.answer(&[Ask { instance: every.clone(), at: live.at(hour) }], &generation).remove(0).unwrap().state;
        let stored = state.table.column("stored").unwrap();
        let mut told = BTreeMap::new();
        for (row, listed) in state.table.rows().iter().enumerate().filter(|(_, row)| !row.key.as_str().contains("/v#")) {
            let (country, token) = listed.key.as_str().split_once("/t#").unwrap();
            let (slot, token): (u64, u32) = (country.split_once('#').unwrap().1.parse().unwrap(), token.parse().unwrap());
            let figure = state.table.cell(row, stored).value().and_then(|value| value.exact()).map(|figure| (figure.to_f64() * 1e5).round() as i64);
            told.insert(views::series::part_key(slot, token), figure.map_or_else(|| panic!("{} at hour {hour} has no figure", listed.key.as_str()), Held::Value));
            met.insert((UNREAD_DESIGNS.contains(&hour), token));
        }
        let drawn: BTreeMap<u64, Held> = whole.keys().filter(|&&key| key != RECORDED && key as u32 & (1 << 31) == 0).map(|&key| (key, held(key, hour))).filter(|(_, held)| *held != Held::Absent).collect();
        assert_eq!(drawn, told, "hour {hour}: the chart's lines and the table");
    }
    assert_eq!(met, [(false, RIFLES), (false, GUNS), (false, TRUCKS), (true, 0)].into(), "the types met while designs were read and while they were not");
}
