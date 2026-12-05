use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::level::{Bucket, Held, RECORDED};
use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Facts, Instance, Registration};
use replay_data::rows::{AirForceTotalRow, NavyTotalRow, Recorded as Cell, TableId};
use timeline::Span;
use views::{Base, Gain, Scope, Window};
use widget_core::model::series::flag;

use crate::core::Request;
use crate::live::{Generation, Live, Recorded, Recording, Refusal, WindowAsk};

struct Held1(Campaign);

impl Recorded for Held1 {
    fn recording(&self) -> &Recording {
        &self.0.recording
    }

    fn branch(&self) -> u64 {
        1
    }

    fn stretches(&self) -> &[(u32, i32, i32)] {
        &self.0.stretches
    }

    fn span(&self) -> Span {
        self.0.span
    }

    fn facts(&self) -> &Facts {
        &self.0.facts
    }

    fn scoped(&self, work: &mut dyn FnMut()) {
        work();
    }
}

const HOURS: i32 = 1_440;
const DARK: std::ops::RangeInclusive<i32> = 400..=405;

fn air_forces() -> Campaign {
    let recorded = recording(2, |synthetic, ordinal| {
        let hour = i32::try_from(ordinal).unwrap();
        if DARK.contains(&hour) {
            return;
        }
        let mut rows = vec![
            AirForceTotalRow { slot: 0, roster_planes: Cell::Value(i64::from((hour * 7) % 50)), ..Default::default() },
            AirForceTotalRow { slot: 1, roster_planes: Cell::Value(i64::from(hour / 24)), ..Default::default() },
            AirForceTotalRow { slot: 3, roster_planes: if hour % 37 < 5 { Cell::NotRecorded } else { Cell::Value(i64::from(hour / 10)) }, ..Default::default() },
            AirForceTotalRow { slot: 4, roster_planes: Cell::Value(9), ..Default::default() },
        ];
        if (hour / 100) % 3 != 1 {
            rows.push(AirForceTotalRow { slot: 2, roster_planes: Cell::Value(i64::from(hour % 13)), ..Default::default() });
        }
        if hour >= 700 {
            rows.push(AirForceTotalRow { slot: 5, roster_planes: Cell::Value(i64::from(1_000 - hour / 3)), ..Default::default() });
        }
        snapshot(synthetic, TableId::AirForceTotals, &rows);
    });
    Campaign { facts: Facts::default(), recording: recorded, stretches: vec![(0, 0, 899), (0, 960, HOURS - 1)], span: Span::new(0, HOURS - 1).unwrap(), witnessed: BTreeMap::new() }
}

fn air_force() -> (Registration, Instance) {
    let registration = Registration::Stream(&native_world::air_force::DATASET);
    let descriptor = registration.descriptor();
    (registration, descriptor.instance(descriptor.defaults()))
}

const SHIPS_AT_THE_BOUND: i64 = i64::MAX / 100_000;

fn navies() -> Campaign {
    let recorded = recording(2, |synthetic, ordinal| {
        let hour = i32::try_from(ordinal).unwrap();
        if DARK.contains(&hour) {
            return;
        }
        let mut rows = vec![
            NavyTotalRow { slot: 0, roster_ships: Cell::Value(i64::from((hour * 7) % 50)), ..Default::default() },
            NavyTotalRow { slot: 1, roster_ships: Cell::Value(i64::from(hour / 24)), ..Default::default() },
            NavyTotalRow { slot: 3, roster_ships: if hour % 37 < 5 { Cell::NotRecorded } else { Cell::Value(i64::from(hour / 10)) }, ..Default::default() },
            NavyTotalRow { slot: 4, roster_ships: Cell::Value(SHIPS_AT_THE_BOUND - i64::from(hour % 3)), ..Default::default() },
        ];
        if (hour / 100) % 3 != 1 {
            rows.push(NavyTotalRow { slot: 2, roster_ships: Cell::Value(i64::from(hour % 13)), ..Default::default() });
        }
        snapshot(synthetic, TableId::NavyTotals, &rows);
    });
    Campaign { facts: Facts::default(), recording: recorded, stretches: vec![(0, 0, 899), (0, 960, HOURS - 1)], span: Span::new(0, HOURS - 1).unwrap(), witnessed: BTreeMap::new() }
}

fn navy() -> (Registration, Instance) {
    let registration = Registration::Stream(&native_world::navy::DATASET);
    let descriptor = registration.descriptor();
    (registration, descriptor.instance(descriptor.defaults()))
}

type Charting = (fn() -> Campaign, (Registration, Instance), &'static views::series::Look);

fn charted_series() -> [Charting; 2] {
    [(air_forces, air_force(), &native_world::lines::AIR_FORCE), (navies, navy(), &native_world::lines::NAVY)]
}

fn shown(buckets: &BTreeMap<u64, Bucket>) -> BTreeMap<u64, Bucket> {
    buckets.iter().filter(|(_, bucket)| bucket.sum.flags & !(flag::ABSENT | flag::BREAK_BEFORE | flag::BREAK_AFTER) != 0).map(|(key, bucket)| (*key, bucket.clone())).collect()
}

fn scope(px: u32, trailing: Option<u32>, zoom: Option<(i32, i32)>) -> Scope {
    Scope { trailing, px, zoom, log: None }
}

#[test]
fn a_chart_window_from_the_pyramid_equals_the_window_from_levels() {
    for (campaign_of, (registration, instance), look) in charted_series() {
        a_chart_window_equals_the_window_from_levels(campaign_of, registration, &instance, look);
    }
}

fn a_chart_window_equals_the_window_from_levels(campaign_of: fn() -> Campaign, registration: Registration, instance: &Instance, look: &views::series::Look) {
    let campaign = campaign_of();
    let span = campaign.span;
    let live = Live::new(Arc::new(Held1(campaign)), catalogue::dataset, catalogue::recorded_series);
    let asked = [
        (scope(100, None, None), HOURS - 1),
        (scope(100, None, None), 1_000),
        (scope(100, None, None), 1_003),
        (scope(100, None, None), 1_001),
        (scope(100, None, None), 1_006),
        (scope(100, None, None), 1_040),
        (scope(100, None, None), 990),
        (scope(100, None, None), 1_003),
        (scope(100, None, None), 930),
        (scope(100, None, None), 37),
        (scope(100, None, None), 1_000),
        (scope(10, None, None), HOURS - 1),
        (scope(600, None, None), 1_200),
        (scope(1, None, None), HOURS - 1),
        (scope(50, Some(300), None), 1_200),
        (scope(40, None, Some((100, 700))), HOURS - 1),
    ];
    let campaign = campaign_of();
    for (scope, hour) in asked {
        let (first, last, shift) = crate::windows::shape(span, &scope, hour);
        let baked = bake::testing::chart(&campaign, registration, instance, first, last, shift);
        let ask = WindowAsk { instance: instance.clone(), at: live.at(hour), scope: scope.clone() };
        let answer = match live.windows(&[ask], &Generation::new(2)).remove(0) {
            Ok(answer) => answer,
            Err(refusal) => panic!("{scope:?} at hour {hour} is refused: {refusal:?}"),
        };
        assert_eq!((answer.first, answer.last, answer.shift, answer.generation), (first, last, shift, 2), "{scope:?} at hour {hour}: the window's shape");
        let Base::Series(read) = &answer.slice.window.base else { panic!("{scope:?} at hour {hour}: a chart window holds a series") };
        assert_eq!((read.shift, read.first, read.closed.len()), (baked.shift, baked.first, baked.closed.len()), "{scope:?} at hour {hour}: the same buckets");
        assert_eq!(answer.coverage.len(), read.closed.len(), "{scope:?} at hour {hour}: every closed bucket says what it covers");
        for (at, (pyramid, levels)) in read.closed.iter().zip(&baked.closed).enumerate() {
            assert_eq!(shown(pyramid), shown(levels), "{scope:?} at hour {hour}: bucket {} differs between the pyramid and the levels", baked.first + at as i64);
        }
        assert_eq!(read.entered, baked.entered, "{scope:?} at hour {hour}: what enters the open bucket");
        let gains = answer.slice.window.gains(None, last, |gains| gains.to_vec());
        let levels: Vec<(i32, Gain)> = baked.gains.iter().map(|gain| match gain {
            dataset::chart_read::Gain::Hour { hour, .. } => (*hour, Gain::Series(gain.clone())),
            dataset::chart_read::Gain::Closed { bucket } => panic!("the open bucket closes no bucket, yet bucket {bucket} closed"),
        }).collect();
        assert_eq!(gains, levels, "{scope:?} at hour {hour}: the open bucket's hours");
        let fresh = views::Slice { window: Window::new(Base::Series(Box::new(baked)), first, last, levels), through: last };
        for lines in [views::series::Lines::default(), top(2)] {
            let moved = views::series::chart(look, &lines, &answer.slice, last).map(|model| (*model).clone());
            let made = views::series::chart(look, &lines, &fresh, last).map(|model| (*model).clone());
            assert_eq!(moved, made, "{scope:?} at hour {hour}: a chart moved here through the asks before draws what a chart made fresh at this window draws");
        }
    }
}

fn top(lines: u32) -> views::series::Lines {
    let options = views::Options::of(views::series::OPTIONS, vec![("top".to_owned(), views::OptionValue::Count(Some(lines)))]).unwrap();
    views::series::Lines::of(&options, &views::Beside::NONE)
}

#[test]
fn a_window_bucket_says_which_hours_were_recorded_dark_and_between_sessions() {
    let (_, instance) = air_force();
    let live = Live::new(Arc::new(Held1(air_forces())), catalogue::dataset, catalogue::recorded_series);
    let ask = WindowAsk { instance, at: live.at(HOURS - 1), scope: scope(10, None, None) };
    let answer = live.windows(&[ask], &Generation::default()).remove(0).expect("the whole campaign charts");
    let total = |pick: fn(&crate::live::Coverage) -> u32| answer.coverage.iter().map(pick).sum::<u32>();
    assert_eq!(total(|c| c.hours), total(|c| c.recorded) + total(|c| c.unrecorded) + total(|c| c.gap), "every hour of a closed bucket is recorded, unrecorded or between sessions");
    assert_eq!(total(|c| c.unrecorded), 6, "the six hours without the table are unrecorded, never zero");
    assert_eq!(total(|c| c.gap), 60, "the hours between the two sessions are a gap");
    let Base::Series(read) = &answer.slice.window.base else { panic!("a chart window holds a series") };
    let dark: Vec<&Bucket> = read.closed.iter().filter_map(|buckets| buckets.get(&RECORDED)).filter(|recorded| recorded.dark.is_some()).collect();
    assert!(!dark.is_empty() && dark.iter().all(|recorded| recorded.sum.flags & flag::MISSING != 0), "a bucket holding dark hours marks the recording's coverage missing there");
}

#[test]
fn a_series_hour_is_read_live_and_equals_the_baked_hour() {
    for (campaign_of, (registration, instance), _) in charted_series() {
        a_series_hour_equals_the_baked_hour(campaign_of, registration, instance);
    }
}

fn a_series_hour_equals_the_baked_hour(campaign_of: fn() -> Campaign, registration: Registration, instance: Instance) {
    let campaign = campaign_of();
    let baked = bake::testing::series(&campaign, registration, &instance);
    let live = Live::new(Arc::new(Held1(campaign_of())), catalogue::dataset, catalogue::recorded_series);
    for hour in [0, 1, 36, 37, 300, 400, 403, 406, 699, 700, 899, 960, 1_200, HOURS - 1] {
        let mut expected: BTreeMap<u64, Held> = baked.keys(hour).clone();
        expected.insert(RECORDED, baked.dark(hour).cloned().map_or(Held::Value(1), Held::Dark));
        let expected = views::series::state(instance.descriptor, &expected);
        match live.answer(&[crate::live::Ask { instance: instance.clone(), at: live.at(hour), sort: None, rows: None }], &Generation::default()).remove(0) {
            Ok(answer) => assert!(*answer.state == *expected, "{instance} at hour {hour}: the live hour differs from the baked hour"),
            Err(refusal) => panic!("{instance} at hour {hour}: {refusal:?}"),
        }
    }
    assert!(matches!(live.answer(&[crate::live::Ask { instance, at: live.at(930), sort: None, rows: None }], &Generation::default()).remove(0), Err(Refusal::Gap(_))), "an hour between sessions is a named gap");
}

#[test]
fn only_recorded_columns_are_charted_live_and_logs_never_are() {
    let (_, air) = air_force();
    let window = |log: Option<views::LogAsk>| Request { source: 0, hour: 10, generation: 0, serial: 0, window: Some(Scope { trailing: None, px: 100, zoom: None, log }) };
    assert!(crate::live::serves(catalogue::dataset, catalogue::recorded_series, &air, &window(None)), "a slot-keyed series over a summarized column is charted live");
    assert!(!crate::live::serves(catalogue::dataset, catalogue::recorded_series, &air, &window(Some(views::LogAsk { offset: 0, limit: 10, filter: None }))), "a series is never read as a log");
    let power = catalogue::dataset("politics.political-power").expect("political power is registered").descriptor();
    assert!(!crate::live::serves(catalogue::dataset, catalogue::recorded_series, &power.instance(power.defaults()), &window(None)), "a series keyed through who holds each tag stays prepared");
    for name in ["air.force-size", "naval.navy-size", "world.territory"] {
        let registration = catalogue::dataset(name).unwrap_or_else(|| panic!("{name} is registered"));
        assert!(catalogue::read_live(registration), "{name} is read whole from the recording");
    }
}

fn air_force_lines(options: &views::Options, slice: &views::Slice, beside: &views::Beside<'_>, hour: i32) -> Result<widget_core::model::Valid<widget_time_chart::TimeChartModel>, String> {
    views::series::chart(&native_world::lines::AIR_FORCE, &views::series::Lines::of(options, beside), slice, hour)
}

fn air_force_step(options: &views::Options, slice: &views::Slice, beside: &views::Beside<'_>, model: &mut widget_core::model::Valid<widget_time_chart::TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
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

const RECENT: &[views::OptionSpec] = &[views::common::TOP, views::common::FOLLOW, views::common::COUNTRIES, views::chart::follow(true), views::chart::days(14), views::chart::END_LABELS, views::chart::FROM, views::chart::TO, views::chart::LOG];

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
    let live = Live::new(Arc::new(Held1(air_forces())), catalogue::dataset, catalogue::recorded_series);
    let options = view.options(Vec::new()).unwrap();
    let placement = crate::page::Placement { key: 0, view, options: options.clone(), rect: scene_marks::Rect::new(0.0, 0.0, 160.0, 300.0) };
    let mut page = crate::page::Page::new(vec![placement], Span::new(0, HOURS - 1).unwrap()).unwrap();
    let mut generation = 0;
    let mut drag = |hour: i32| {
        generation += 1;
        let at = crate::cadence::Clock { position: f64::from(hour), speed: 0.0, frame_rate: 60.0, playing: false, generation };
        let asks: Vec<(dataset::Instance, Request)> = page.requests(&at).into_iter().map(|request| (page.engine().instance(request.source).clone(), request)).collect();
        assert!(asks.iter().all(|(_, request)| request.window.is_some()), "the chart asks for a window");
        for delivery in live.deliver(&asks, &page.wanted()) {
            page.deliver(delivery);
        }
        let stats = page.update(&cx, &at, 1.0 / 60.0, scene_marks::Fades::NONE, |_, _| {});
        let shown = page.panel_of::<widget_time_chart::TimeChart>(0).and_then(|panel| panel.model()).map(|model| (**model).clone()).expect("the chart shows a picture");
        assert_eq!(shown.hour(), hour, "the chart shows the hour under the pointer in the frame it was answered");
        let fresh = Live::new(Arc::new(Held1(air_forces())), catalogue::dataset, catalogue::recorded_series);
        let answer = fresh.windows(&[WindowAsk { instance: asks[0].0.clone(), at: fresh.at(hour), scope: asks[0].1.window.clone().unwrap() }], &Generation::default()).remove(0).expect("a fresh window");
        let made = air_force_lines(&options, &answer.slice, &views::Beside::NONE, hour).map(|model| (*model).clone());
        assert_eq!(Ok(shown), made, "at hour {hour}: the dragged chart draws what a chart made fresh at this window draws");
        let (first, last, shift) = crate::windows::shape(Span::new(0, HOURS - 1).unwrap(), asks[0].1.window.as_ref().unwrap(), hour);
        Dragged { rows: stats.rows_projected, kept: live.kept_held(), buckets: dataset::level::bucket_of(last, shift) - dataset::level::bucket_of(first, shift) }
    };
    hours.iter().map(|&hour| drag(hour)).collect()
}

#[test]
fn a_live_chart_dragged_over_hours_it_holds_projects_no_row_again_and_new_hours_cost_their_rows() {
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
    let hours: Vec<i32> = (400..HOURS).step_by(6).collect();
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
    type Queue = Arc<std::sync::Mutex<Vec<Box<dyn FnOnce() + Send>>>>;
    let tokens = scene_style::Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Dark), scene_style::Scale::ONE);
    let styles = scene_style::FamilyStyles::at(scene_style::Scale::ONE);
    let text = widget_core::testing::MonoMeasure { em: 0.55 };
    let cx = widget_core::Ctx::new(&tokens, &styles, &text, 0);
    let live = Live::new(Arc::new(Held1(air_forces())), catalogue::dataset, catalogue::recorded_series);
    let view = &AIR_FORCE_LINES;
    let placement = crate::page::Placement { key: 0, view, options: view.options(Vec::new()).unwrap(), rect: scene_marks::Rect::new(0.0, 0.0, 160.0, 300.0) };
    let mut page = crate::page::Page::new(vec![placement], Span::new(0, HOURS - 1).unwrap()).unwrap();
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
    let mut show = |page: &mut crate::page::Page, hour: i32| {
        generation += 1;
        let at = crate::cadence::Clock { position: f64::from(hour), speed: 0.0, frame_rate: 60.0, playing: false, generation };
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
