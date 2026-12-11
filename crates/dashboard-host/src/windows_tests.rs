use std::sync::{Arc, LazyLock};

use dataset::level::Bucket;
use recording::{Choices, Limits, Reader};
use recording_format::{Cell, FileWriter, Refresh, RunId, RunStart, StartReason};
use timeline::Span;
use views::{Base, Gain, Scope};
use widget_core::model::series::flag;

use dashboard_engine::core::Request;
use dashboard_engine::live::{Generation, Live, OnReader, WindowAsk};

const HOURS: i32 = 1_440;

fn air_forces() -> Live {
    static READER: LazyLock<Reader> = LazyLock::new(|| {
        let mut writer = FileWriter::create(Vec::new()).unwrap();
        let table = replay_data::rows::TableId::AirForceTotals;
        let field = dataset::fold::column(table, "roster_planes") as u16;
        let columns: Vec<_> = table.schema().iter().map(|&kind| (recording_format::ColumnKind::of(kind), recording_format::Class::Hourly)).collect();
        let spec = recording_format::TableSpec::state(table.into(), Refresh::Hourly, false, &columns);
        for (id, first, last) in [(0, 0, 899), (1, 960, HOURS - 1)] {
            let run = RunId(id);
            let join = (id == 1).then_some(recording_format::Join { parent: RunId(0), hour: first, evidence: recording_format::Evidence::Only, carried: false });
            let start = RunStart { first, reason: if join.is_some() { StartReason::Load } else { StartReason::Start }, join, candidates: Vec::new(), branch: Some(1), loaded: None };
            let index = writer.begin_run(run, start).unwrap().declare(spec.clone());
            for hour in first..=last {
                let rows = writer.run(run).unwrap().state(index).unwrap();
                rows.standing(if (400..=405).contains(&hour) { recording_format::Standing::NotRecorded(recording_format::StringId(0)) } else { recording_format::Standing::Complete });
                for (key, value) in [(0, Some(hour * 7 % 50)), (1, Some(hour / 24)), (2, Some(hour % 13)), (3, (hour % 37 >= 5).then_some(hour / 10)), (4, Some(9)), (5, Some(1000 - hour / 3))] {
                    if (key == 2 && hour / 100 % 3 == 1) || (key == 5 && hour < 700) {
                        if let Some(row) = rows.ordinal(key).filter(|&row| rows.is_alive(row)) {
                            rows.died(row);
                        }
                    } else {
                        let row = rows.born(key);
                        rows.set(row, field, value.map_or(Cell::Unrecorded, |n| Cell::number(i64::from(n))));
                    }
                }
                writer.end_hour(run, hour).unwrap();
            }
            writer.finish_run(run).unwrap();
        }
        Reader::open(Arc::new(writer.into_sink()), Limits::ASSIGNED).unwrap()
    });
    let line = READER.line(1, &Choices::default()).unwrap();
    Live::on_reader(Arc::new(OnReader::new(READER.clone(), line, dataset::Facts::default())), catalogue::dataset, catalogue::recorded_series)
}

fn scope(px: u32, trailing: Option<u32>, zoom: Option<(i32, i32)>) -> Scope {
    Scope { trailing, px, zoom, log: None }
}

#[test]
fn a_window_bucket_says_which_hours_were_recorded_dark_and_between_sessions() {
    crate::install();
    widget_frame::install();
    let descriptor = &native_world::air_force::AIR_FORCE;
    let instance = descriptor.instance(descriptor.defaults());
    let live = air_forces();
    let ask = WindowAsk { instance, at: live.at(HOURS - 1), scope: scope(10, None, None) };
    let answer = live.windows(&[ask], &Generation::default()).remove(0).expect("the whole campaign charts");
    let total = |pick: fn(&dashboard_engine::live::Coverage) -> u32| answer.coverage.iter().map(pick).sum::<u32>();
    assert_eq!(total(|c| c.hours), total(|c| c.recorded) + total(|c| c.unrecorded) + total(|c| c.gap), "every hour of a closed bucket is recorded, unrecorded or between sessions");
    assert_eq!(total(|c| c.unrecorded), 6, "the six hours without the table are unrecorded, never zero");
    assert_eq!(total(|c| c.gap), 60, "the hours between the two sessions are a gap");
    let Base::Series(read) = &answer.slice.window.base else { panic!("a chart window holds a series") };
    let dark: Vec<&Bucket> = (0..read.closed.len()).filter_map(|i| read.closed.recorded_at(i)).filter(|recorded| recorded.dark.is_some()).collect();
    assert!(!dark.is_empty() && dark.iter().all(|recorded| recorded.sum.flags & flag::MISSING != 0), "a bucket holding dark hours marks the recording's coverage missing there");
}

fn air_force_lines(options: &views::Options, slice: &views::Slice, beside: &views::Beside<'_>, hour: i32) -> Result<widget_core::model::Valid<widget_time_chart::TimeChartModel>, views::Blocked> {
    views::series::chart(&native_world::lines::AIR_FORCE, &views::series::Lines::of(options, beside), slice, hour)
}

fn air_force_step(options: &views::Options, slice: &views::Slice, beside: &views::Beside<'_>, model: &mut widget_core::model::Valid<widget_time_chart::TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    views::series::step(&native_world::lines::AIR_FORCE, &views::series::Lines::of(options, beside), slice, model, gains, hour)
}

static AIR_FORCE_LINES: views::View = views::View {
    kind: "air-force-size",
    view: "dragged",
    title: "Air force size",
    group: "Air",
    label: "Lines",
    family: views::Family::TimeChart,
    reads: &[views::Read { dataset: &native_world::air_force::AIR_FORCE, params: &[] }],
    options: views::series::OPTIONS,
    choose: None,
    program: views::Program::TimeChart(views::Stepping { project: air_force_lines, step: air_force_step, trailing: |_| None }),
};

const LAST_MONTH: views::OptionSpec = views::OptionSpec { kind: views::OptionKind::Choice { choices: views::chart::WINDOWS, default: views::chart::MONTH }, ..views::chart::WINDOW };
const RECENT: &[views::OptionSpec] = &[views::common::TOP, views::common::FOLLOW, views::common::COUNTRIES, LAST_MONTH, views::chart::END_LABELS, views::chart::FROM, views::chart::TO, views::chart::LOG];

static AIR_FORCE_RECENT: views::View = views::View {
    kind: "air-force-size",
    view: "dragged-recent",
    title: "Air force size",
    group: "Air",
    label: "Lines",
    family: views::Family::TimeChart,
    reads: &[views::Read { dataset: &native_world::air_force::AIR_FORCE, params: &[] }],
    options: RECENT,
    choose: None,
    program: views::Program::TimeChart(views::Stepping { project: air_force_lines, step: air_force_step, trailing: views::chart::trailing }),
};

const KEYED: u64 = 7;

struct Dragged {
    rows: u64,
    kept: usize,
    buckets: i64,
}

fn dragged(view: &'static views::View, hours: &[i32]) -> Vec<Dragged> {
    let tokens = scene_style::Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Dark), scene_style::Scale::ONE);
    let styles = scene_style::FamilyStyles::at(scene_style::Scale::ONE);
    let text = widget_core::testing::MonoMeasure { em: 0.55 };
    let cx = widget_core::Ctx::new(&tokens, &styles, &text, 0);
    let live = air_forces();
    let options = view.options(Vec::new()).unwrap();
    let placement = dashboard_engine::page::Placement { key: 0, view, options: options.clone(), rect: scene_marks::Rect::new(0.0, 0.0, 160.0, 300.0) };
    let mut page = dashboard_engine::page::Page::new(vec![placement], Span::new(0, HOURS - 1).unwrap()).unwrap();
    let mut generation = 0;
    let mut drag = |hour: i32| {
        generation += 1;
        let at = dashboard_engine::cadence::Clock { position: f64::from(hour), speed: 0.0, frame_rate: 60.0, playing: false, generation };
        let asks: Vec<(dataset::Instance, Request)> = page.requests(&at).into_iter().map(|request| (page.engine().instance(request.source).clone(), request)).collect();
        assert!(asks.iter().all(|(_, request)| request.window.is_some()), "the chart asks for a window");
        for delivery in live.deliver(&asks, &page.wanted()) {
            page.deliver(delivery);
        }
        let stats = page.update(&cx, &at, 1.0 / 60.0, scene_marks::Fades::NONE, |_, _| {});
        let shown = page.panel_of::<widget_time_chart::TimeChart>(0).and_then(|panel| panel.model()).map(|model| (**model).clone()).expect("the chart shows a picture");
        assert_eq!(shown.hour(), hour, "the chart shows the hour under the pointer in the frame it was answered");
        let fresh = air_forces();
        let answer = fresh.windows(&[WindowAsk { instance: asks[0].0.clone(), at: fresh.at(hour), scope: asks[0].1.window.clone().unwrap() }], &Generation::default()).remove(0).expect("a fresh window");
        let made = air_force_lines(&options, &answer.slice, &views::Beside::NONE, hour).map(|model| (*model).clone());
        assert_eq!(Ok(shown), made, "at hour {hour}: the dragged chart draws what a chart made fresh at this window draws");
        let (first, last, shift) = dashboard_engine::windows::shape(Span::new(0, HOURS - 1).unwrap(), asks[0].1.window.as_ref().unwrap(), hour);
        Dragged { rows: stats.rows_projected, kept: live.kept_held(), buckets: dataset::level::bucket_of(last, shift) - dataset::level::bucket_of(first, shift) }
    };
    hours.iter().map(|&hour| drag(hour)).collect()
}

#[test]
fn a_live_chart_dragged_over_hours_it_holds_projects_no_row_again_and_new_hours_cost_their_rows() {
    crate::install();
    widget_frame::install();
    let rows: Vec<u64> = dragged(&AIR_FORCE_LINES, &[1_005, 1_004, 1_005, 1_007, 1_040, 990]).iter().map(|step| step.rows).collect();
    assert!(rows[0] > 0, "the first picture reads its window");
    assert_eq!(rows[1], 0, "back over hours the chart holds: no row is projected again");
    assert_eq!(rows[2], 0, "forward over hours the chart holds: no row is projected again");
    assert_eq!(rows[3], 0, "forward into two hours of the open bucket, where the lines shown do not change: the chart steps through their changes and projects nothing");
    assert!(rows[4] <= (1_040 - 1_007) * KEYED, "forward into a new bucket: {} rows, at most the hours entered times the lines and the coverage", rows[4]);
    assert!(rows[5] <= (990 - 976 + 2) * KEYED, "back into a bucket the chart held only as a summary: {} rows, at most its hours to the pointer times the lines and the coverage", rows[5]);
}

#[test]
fn a_live_chart_in_a_recent_window_dragged_over_hours_costs_only_the_hours_its_window_enters() {
    crate::install();
    widget_frame::install();
    let hours = [1_005, 1_004, 1_005, 1_007, 1_040, 990];
    let rows: Vec<u64> = dragged(&AIR_FORCE_RECENT, &hours).iter().map(|step| step.rows).collect();
    assert!(rows[0] > 0, "the first picture reads its window");
    for (at, pair) in hours.windows(2).enumerate() {
        let moved = u64::from((pair[1] - pair[0]).unsigned_abs());
        assert!(rows[at + 1] <= (moved + 2) * KEYED, "from hour {} to {}: {} rows, at most the hours the window enters at its two ends times the lines and the coverage", pair[0], pair[1], rows[at + 1]);
    }
}

#[test]
fn a_recent_window_played_across_the_campaign_keeps_the_buckets_of_its_window_not_of_the_hours_played() {
    crate::install();
    widget_frame::install();
    let hours: Vec<i32> = (800..HOURS).step_by(6).collect();
    let steps = dragged(&AIR_FORCE_RECENT, &hours);
    let lines = 6 + 1;
    for (hour, step) in hours.iter().zip(&steps) {
        let bound = usize::try_from(2 * step.buckets.max(1)).unwrap() * (2 * lines + 1);
        println!("hour {hour}: kept {} cells for a window of {} buckets (bound {bound})", step.kept, step.buckets);
        assert!(step.kept <= bound, "at hour {hour}: the recent chart keeps {} cells, more than {bound} for its window of {} buckets kept twice over its {lines} lines", step.kept, step.buckets);
    }
    let (early, late) = (&steps[steps.len() / 4], &steps[steps.len() - 1]);
    assert_eq!(early.buckets, late.buckets, "a recent window keeps its width");
    assert!(late.kept <= early.kept + usize::try_from(late.buckets).unwrap() * lines, "after {} hours more played the recent chart keeps {} cells against {}: what it keeps does not grow with the hours played", hours[hours.len() - 1] - hours[steps.len() / 4], late.kept, early.kept);
}

#[test]
fn a_step_that_does_not_fit_the_frame_is_projected_off_it_and_one_that_fits_is_made_in_it() {
    crate::install();
    widget_frame::install();
    type Queue = Arc<std::sync::Mutex<Vec<Box<dyn FnOnce() + Send>>>>;
    let tokens = scene_style::Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Dark), scene_style::Scale::ONE);
    let styles = scene_style::FamilyStyles::at(scene_style::Scale::ONE);
    let text = widget_core::testing::MonoMeasure { em: 0.55 };
    let cx = widget_core::Ctx::new(&tokens, &styles, &text, 0);
    let live = air_forces();
    let view = &AIR_FORCE_LINES;
    let placement = dashboard_engine::page::Placement { key: 0, view, options: view.options(Vec::new()).unwrap(), rect: scene_marks::Rect::new(0.0, 0.0, 160.0, 300.0) };
    let mut page = dashboard_engine::page::Page::new(vec![placement], Span::new(0, HOURS - 1).unwrap()).unwrap();
    let queue: Queue = Arc::default();
    let held = Arc::clone(&queue);
    page.set_spawn(Some(Arc::new(move |job| held.lock().unwrap().push(job))));
    let run_all = |queue: &Queue| {
        let jobs: Vec<_> = std::mem::take(&mut *queue.lock().unwrap());
        let ran = jobs.len();
        jobs.into_iter().for_each(|job| job());
        ran
    };
    let mut generation = 0;
    let mut show = |page: &mut dashboard_engine::page::Page, hour: i32| {
        generation += 1;
        let at = dashboard_engine::cadence::Clock { position: f64::from(hour), speed: 0.0, frame_rate: 60.0, playing: false, generation };
        let asks: Vec<(dataset::Instance, Request)> = page.requests(&at).into_iter().map(|request| (page.engine().instance(request.source).clone(), request)).collect();
        for delivery in live.deliver(&asks, &page.wanted()) {
            page.deliver(delivery);
        }
        page.update(&cx, &at, 1.0 / 60.0, scene_marks::Fades::NONE, |_, _| {});
        page.panel_of::<widget_time_chart::TimeChart>(0).and_then(|panel| panel.model()).map(|model| model.hour())
    };
    show(&mut page, 1_005);
    assert_eq!(run_all(&queue), 1, "the first picture is projected off the frame thread");
    assert_eq!(show(&mut page, 1_005), Some(1_005));
    assert_eq!((show(&mut page, 1_006), run_all(&queue)), (Some(1_006), 0), "a step that fits what the frame has left is made in the frame");
    page.set_budget(0);
    assert_eq!(show(&mut page, 1_007), Some(1_006), "a step that does not fit the frame leaves it, and the picture stays while it is made");
    assert_eq!(run_all(&queue), 1, "it is projected once, off the frame thread, so the frame never waits for it");
    page.set_budget(u64::MAX);
    assert_eq!(show(&mut page, 1_007), Some(1_007), "and is shown once it lands");
}
