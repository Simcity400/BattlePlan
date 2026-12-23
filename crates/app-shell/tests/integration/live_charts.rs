use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use dashboard_engine::live::{Generation, Live, WindowAsk};
use dataset::level::{Bucket, Held, RECORDED};
use dataset::parts::UNSPLIT;
use dataset::{Instance, stream::Dark};
use recorder_forms::recorded::OpenControl;
use views::{Beside, OptionValue, Program, Side};
use widget_models::time_chart::Answer;

use crate::common;
use crate::common::charts::{CEASED, GUNS, HAULERS, MILITARY_FACTORIES, PEACE, POOL_GROWS, PRODUCTION_FIRST, PRODUCTION_LAST, RIFLES, SHARE, STOCK_LAST, STRANGERS_PEACE, TRUCKS, UNREAD, ZZA, ZZB, at, lines, lines_of_stock_table, read_live, stock_table, unlike_the_hours_alone, untrue_in_spite_of_gaps};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("bp-live-charts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn opened(path: &Path, cache: &Path) -> std::sync::Arc<Live> {
    let control = OpenControl { cache_root: Some(cache.to_path_buf()), ..OpenControl::default() };
    let opened = app_shell::native::Native::open_with(path, app_shell::native::campaign(path).unwrap(), &app_state::session::Joins::new(), &control).unwrap().0;
    let branch = opened.recording.branches.iter().find(|branch| branch.main).unwrap().id;
    opened.native.live(branch).unwrap()
}

fn stockpile() -> Instance {
    let descriptor = catalogue::dataset("production.stockpile").unwrap().descriptor();
    descriptor.instance(descriptor.defaults())
}

#[test]
fn a_stockpile_chart_says_at_every_hour_what_its_table_says() {
    let _readers = common::recording_readers();
    let folder = Folder::new("stock");
    let path = folder.0.join("stock.battleplan");
    common::charts::stock_of_two_countries(&path);
    let live = opened(&path, &folder.0.join("cache"));
    let every = stockpile();
    let whole = lines(&live, &every, 0..=STOCK_LAST);
    for hour in 0..=STOCK_LAST {
        let state = stock_table(&live, &every, hour);
        let mut drawn = at(&whole, hour);
        let dark = matches!(drawn.remove(&RECORDED), Some(Held::Dark(Dark::Blind(_))));
        assert_eq!((dark, state.missing.is_some()), (UNREAD.contains(&hour), UNREAD.contains(&hour)), "hour {hour}: whether the chart and the table are refused");
        let told = lines_of_stock_table(&state);
        let (listed, idle): (BTreeMap<_, _>, BTreeMap<_, _>) = drawn.into_iter().partition(|(key, _)| told.contains_key(key));
        assert_eq!(listed, told, "hour {hour}: the chart's lines and the table");
        assert!(idle.iter().all(|(&key, held)| if key as u32 & SHARE == 0 { *held == Held::Value(0) } else { matches!(held, Held::Missing(_)) }), "hour {hour}: the table leaves out only a type that holds nothing, not {idle:?}");
    }

    let key = |slot: u64, part: u32| views::series::part_key(slot, part);
    let held = |hour: i32, slot: u64, part: u32| at(&whole, hour).remove(&key(slot, part));
    let missing = |hour: i32, slot: u64, part: u32| matches!(held(hour, slot, part), Some(Held::Missing(_)));
    assert_eq!([held(25, ZZA, RIFLES), held(25, ZZA, GUNS)], [Some(Held::Value(5_300_000)), None], "both designs are rifles");
    assert_eq!([held(26, ZZA, RIFLES), held(26, ZZA, GUNS)], [Some(Held::Value(2_700_000)), Some(Held::Value(2_700_000))], "the second design became guns with its amount as before");
    assert_eq!([held(32, ZZB, RIFLES), held(33, ZZB, RIFLES)], [Some(Held::Value(6_600_000)), Some(Held::Value(10_200_000))], "the other country's rifles are handed over");
    assert_eq!([held(3, ZZA, RIFLES | SHARE), held(21, ZZA, RIFLES | SHARE)], [Some(Held::Value(-4_240)), Some(Held::Value(1_247))], "the balance over the need");
    assert!(missing(17, ZZA, RIFLES) && held(17, ZZA, RIFLES | SHARE) == Some(Held::Value(458)), "while no design has a type the rifles' stock is not known and their balance over the need still is");
    assert!(missing(21, ZZA, TRUCKS | SHARE) && missing(21, ZZB, RIFLES | SHARE), "a type without a need and a country without needs have no share");
    let why = |hour: i32| held(hour, ZZA, GUNS | SHARE);
    assert!(why(35) != why(36) && why(35) == why(38) && missing(35, ZZA, GUNS | SHARE) && missing(36, ZZA, GUNS | SHARE), "guns have no share for another reason in the hours in which the country has no needs at all");
    assert!(missing(8, ZZA, RIFLES) && !missing(8, ZZB, RIFLES) && !missing(10, ZZA, RIFLES), "designs without a type hold back their own country's types while they hold some");
    let types_unread = Held::Missing("The type of some of this country's equipment couldn't be read at this hour.".into());
    let unread = |hour: i32| [ZZA, ZZB].map(|slot| held(hour, slot, UNSPLIT).as_ref() == Some(&types_unread));
    assert_eq!([6, 8, 10, 11, 16, 17, 20, 21].map(unread), [[false; 2], [true, false], [false; 2], [false; 2], [false; 2], [true; 2], [true; 2], [false; 2]], "a country says that its types could not be read while it holds something without one, and no other country does");
    assert!(missing(13, ZZB, RIFLES) && !missing(13, ZZA, RIFLES), "a convoy pool no type can be given holds back its own country's types");
    let countries = |hour: i32| at(&whole, hour).into_keys().filter(|&key| key != RECORDED).map(|key| key >> 32).collect::<BTreeSet<_>>();
    assert_eq!([*CEASED.start() - 1, *CEASED.start(), *CEASED.end(), *CEASED.end() + 1].map(|hour| countries(hour).len()), [2, 1, 1, 2], "a country leaves and comes back at hours when nothing else moves");
    assert_eq!([held(46, ZZB, HAULERS), held(50, ZZB, HAULERS)], [None, Some(Held::Value(700_000))], "a convoy type first named while the chart was refused takes the pool");
}

#[test]
fn a_stockpile_chart_shows_an_amount_that_changes_where_its_hourly_points_begin() {
    let _readers = common::recording_readers();
    let folder = Folder::new("edge");
    let path = folder.0.join("stock.battleplan");
    common::charts::stock_of_two_countries(&path);
    let live = opened(&path, &folder.0.join("cache"));
    let view = catalogue::view("equipment-stockpile", "time").unwrap();
    let Program::TimeChart(chart) = view.program else { panic!("the stockpile over time is a chart") };
    let options = view.options([("country".to_owned(), OptionValue::Country(Some("ZZB".into())))]).unwrap();
    let sides: Vec<Side> = view.beside().iter().map(|read| Side::Read(stock_table(&live, &read.dataset.instance(read.dataset.defaults()), POOL_GROWS))).collect();
    let convoys = |px: u32| {
        let scope = views::Scope { trailing: None, px, zoom: None, log: None };
        let slice = live.windows(&[WindowAsk { instance: stockpile(), at: live.at(POOL_GROWS), scope }], &Generation::default()).remove(0).unwrap().slice;
        let model = (chart.project)(&options, &slice, &Beside::new(view.beside(), &sides), POOL_GROWS).unwrap();
        let held: Vec<i128> = model
            .keys()
            .filter(|key| key.as_str().split('@').next() == Some(&format!("part{HAULERS}")))
            .filter_map(|key| match model.answer(key, POOL_GROWS) {
                Some(Answer::At { value, .. }) => value.exact().map(|held| held.trunc()),
                _ => None,
            })
            .collect();
        (1 << slice.window.shift(), held)
    };
    assert_eq!([convoys(512), convoys(16)], [(1, vec![9]), (4, vec![9])], "the convoys at the hour the pool grew, with an hour and with four hours to a point; that hour is the first of its four");
}

#[test]
fn two_countries_stockpile_charts_are_kept_on_disk_apart() {
    let _readers = common::recording_readers();
    let folder = Folder::new("kept");
    let path = folder.0.join("stock.battleplan");
    common::charts::stock_of_two_countries(&path);
    let cache = folder.0.join("cache");
    let asked = [stockpile(), stockpile().only("ZZA#"), stockpile().only("ZZB#")];
    let charts = |live: &Live| -> Vec<Vec<BTreeMap<u64, Bucket>>> {
        asked
            .iter()
            .map(|instance| {
                let scope = views::Scope { trailing: None, px: 64, zoom: None, log: None };
                let answer = live.windows(&[WindowAsk { instance: instance.clone(), at: live.at(STOCK_LAST), scope }], &Generation::default()).remove(0).unwrap();
                let views::Base::Series(read) = &answer.slice.window.base else { panic!("{instance} is a chart") };
                (0..read.closed.len()).map(|at| read.closed.to_map(at)).collect()
            })
            .collect()
    };
    let shown = charts(&opened(&path, &cache));
    assert!(shown[0].len() >= 4, "a chart this short is not kept on disk: {} closed buckets", shown[0].len());
    let kept = |folder: &Path| {
        let (mut kept, mut left) = (BTreeMap::new(), vec![folder.to_path_buf()]);
        while let Some(folder) = left.pop() {
            for entry in std::fs::read_dir(folder).unwrap().map(Result::unwrap) {
                if entry.path().is_dir() {
                    left.push(entry.path());
                } else if entry.file_name().to_string_lossy().starts_with("shut") {
                    kept.insert(entry.path(), entry.metadata().unwrap().modified().unwrap());
                }
            }
        }
        kept
    };
    let files = kept(&cache);
    assert_eq!(files.len(), asked.len(), "each question is kept in a file of its own");
    let countries = |chart: &[BTreeMap<u64, Bucket>]| chart.iter().flat_map(BTreeMap::keys).filter(|&&key| key != RECORDED).map(|key| key >> 32).collect::<Vec<_>>().into_iter().collect::<BTreeSet<_>>();
    assert_eq!([0, 1, 2].map(|asked| countries(&shown[asked])), [[ZZA, ZZB].into(), [ZZA].into(), [ZZB].into()], "the countries each chart draws");
    assert_eq!(charts(&opened(&path, &cache)), shown, "a second session reads each chart as it was made");
    assert_eq!(kept(&cache), files, "and writes no file again");
}

#[test]
fn a_chart_read_over_a_range_says_at_every_hour_what_it_says_for_that_hour_alone() {
    let _readers = common::recording_readers();
    let folder = Folder::new("alone");
    let (mut drew, mut unlike) = (BTreeSet::new(), Vec::new());
    for (name, write, every) in [
        ("every-table", (|path| common::charts::every_table_with_a_load(path, true)) as fn(&Path), 1),
        ("stock", common::charts::stock_of_two_countries, 1),
        ("daily", |path| common::charts::daily_production(path, true), 35),
        ("war", common::charts::war_that_ends, 1),
    ] {
        let path = folder.0.join(name).with_extension("battleplan");
        write(&path);
        let live = opened(&path, &folder.0.join(name));
        for instance in read_live() {
            let (figures, found) = unlike_the_hours_alone(&live, &instance, every);
            if figures > 0 {
                drew.insert(instance.name());
            }
            unlike.extend(found);
        }
    }
    assert!(unlike.is_empty(), "{} figures differ, the first of them: {:#?}", unlike.len(), &unlike[..unlike.len().min(12)]);
    let least = ["air.superiority-sides", "land.army", "politics.command-power", "politics.parties", "production.produced", "production.stockpile", "wars.occupiers", "world.weather", "world.weather-modifiers"];
    assert!(least.iter().all(|name| drew.contains(name)), "charts that show a figure in one of the recordings: {drew:?}");
}

#[test]
fn the_sides_of_a_war_change_at_the_hour_it_ends_though_nothing_else_moves() {
    let _readers = common::recording_readers();
    let folder = Folder::new("war");
    let path = folder.0.join("war.battleplan");
    common::charts::war_that_ends(&path);
    let live = opened(&path, &folder.0.join("cache"));
    let descriptor = catalogue::dataset("air.superiority-sides").unwrap().descriptor();
    let whole = lines(&live, &descriptor.instance(descriptor.defaults()), 0..=39);
    let refused = [STRANGERS_PEACE - 1, STRANGERS_PEACE].map(|hour| matches!(at(&whole, hour).get(&RECORDED), Some(Held::Dark(_))));
    assert_eq!(refused, [true, false], "the sides are not known while a country without a slot is at war, and known from the hour that war ends");
    let shown = [PEACE - 2, PEACE - 1, PEACE, PEACE + 1].map(|hour| at(&whole, hour));
    let sides = shown.each_ref().map(|lines| lines.keys().filter(|&&key| key != RECORDED).count());
    assert!(sides == [2, 2, 3, 3], "two allies are one side until the war ends, and two sides after it: {shown:#?}");
}

#[test]
fn what_factories_made_in_a_day_is_not_said_from_a_running_total_that_is_itself_incomplete() {
    let _readers = common::recording_readers();
    let folder = Folder::new("unplaced");
    let path = folder.0.join("daily.battleplan");
    common::charts::daily_production(&path, false);
    let live = opened(&path, &folder.0.join("cache"));
    let descriptor = catalogue::dataset("production.produced").unwrap().descriptor();
    let instance = descriptor.instance(descriptor.params([("count", "ic"), ("measure", "day")]).unwrap());
    let whole = lines(&live, &instance, PRODUCTION_FIRST..=PRODUCTION_LAST);
    let held = |part: u32| at(&whole, PRODUCTION_FIRST + 5 * 24).remove(&views::series::part_key(ZZA, part));
    assert!(matches!(held(RIFLES), Some(Held::Value(_))), "what was made of a type is known: {:?}", held(RIFLES));
    assert!(matches!(held(MILITARY_FACTORIES), Some(Held::Missing(why)) if why.ends_with("in this period is not known")), "one type's factories are not known, so neither is what the military factories made in the day: {:?}", held(MILITARY_FACTORIES));
}

#[test]
fn a_figure_shown_in_spite_of_missing_hours_is_the_true_one() {
    let _readers = common::recording_readers();
    let folder = Folder::new("gaps");
    let (mut drew, mut untrue) = (BTreeSet::new(), Vec::new());
    for (name, write) in [("daily", common::charts::daily_production as fn(&Path, bool)), ("every-table", common::charts::every_table_with_a_load)] {
        let [whole, gapped] = [false, true].map(|gaps| {
            let path = folder.0.join(format!("{name}-{gaps}.battleplan"));
            write(&path, gaps);
            opened(&path, &path.with_extension("cache"))
        });
        for instance in read_live() {
            let (figures, found) = untrue_in_spite_of_gaps(&whole, &gapped, &instance);
            if figures > 0 {
                drew.insert(instance.to_string());
            }
            untrue.extend(found);
        }
    }
    assert!(untrue.is_empty(), "{} figures are not the recording's, the first of them: {:#?}", untrue.len(), &untrue[..untrue.len().min(12)]);
    let over_a_period: Vec<_> = read_live().iter().filter(|instance| instance.name() == "production.produced").map(ToString::to_string).collect();
    assert!(over_a_period.len() == 12 && over_a_period.iter().all(|chart| drew.contains(chart)), "what was made in a day, a week and a month is shown before the hours that are missing: {drew:?}");
}
