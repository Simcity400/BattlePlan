use std::any::Any;
use std::sync::Arc;

use dashboard_engine::core::{Content, SourceId};
use dashboard_engine::hosted::{Carried, Detached, Hosted, Presentation};
use dashboard_engine::page::Placement;
use dashboard_host::hosted::{At as PerHour, Model, NOT_A_WINDOW, NOT_RESTAMPED, PanelControls, Projection, Stamped as StampedProj, Steps, Widget, gain_rows, table};
use dataset::State;
use dataset::log_read::Page;
use dataset::rows::Population;
use views::{Beside, Blocked, Gain, Options, Program, Slice, Stamped, View};
use widget_bars::{Bars, BarsModel, Bind};
use widget_card::{Card, meter::Meters, upgrades::Upgrades};
use widget_core::{Panel, model::Valid};
use widget_flow::Flow;
use widget_heat::{HeatLanes, HeatMatrix, breakdown::Breakdown};
use widget_table::TableFamily;
use widget_time_chart::{ChartState, TimeChart, Zoom};
use widget_timeline::Timeline;

pub fn install() {
    dashboard_engine::hosted::register_host(host);
}

pub fn host(placement: Placement, source: SourceId) -> Box<dyn Hosted> {
    match placement.view.program {
        Program::Bars(_) | Program::BarsAt(_) => Widget::boxed(BuiltProgram::of(placement.view, &placement.options), placement, source, &Controls),
        Program::Table(program) => Widget::boxed(PerHour::<TableFamily>(program), placement, source, &Controls),
        Program::Meter(program) => Widget::boxed(PerHour::<Meters>(program), placement, source, &Controls),
        Program::Breakdown(program) => Widget::boxed(PerHour::<Breakdown>(program), placement, source, &Controls),
        Program::Card(program) => Widget::boxed(PerHour::<Card>(program), placement, source, &Controls),
        Program::Flow(program) => Widget::boxed(PerHour::<Flow>(program), placement, source, &Controls),
        Program::HeatMatrix(program) => Widget::boxed(PerHour::<HeatMatrix>(program), placement, source, &Controls),
        Program::Upgrades(program) => Widget::boxed(PerHour::<Upgrades>(program), placement, source, &Controls),
        Program::TimeChart(program) => Widget::boxed(Steps::<TimeChart> { stepping: program, zoom: chart_zoom, hover: |model, state| state.wanted(model), exact: |state, hour, read| Some(state.read(hour, read)) }, placement, source, &Controls),
        Program::Timeline(program) => Widget::boxed(Steps::<Timeline>::new(program), placement, source, &Controls),
        Program::HistoryTable(program) => Widget::boxed(Steps::<TableFamily>::new(program), placement, source, &Controls),
        Program::HeatLanes(program) => Widget::boxed(Steps::<HeatLanes>::new(program), placement, source, &Controls),
        Program::Log(program) => Widget::boxed(Logs::new(program, placement.view.options), placement, source, &Controls),
        Program::Stamped(Stamped::Bars(_)) => Widget::boxed(BuiltProgram::of(placement.view, &placement.options), placement, source, &Controls),
        Program::Stamped(Stamped::Table(program)) => Widget::boxed(StampedProj::<TableFamily>(program), placement, source, &Controls),
        Program::Stamped(Stamped::Meter(program)) => Widget::boxed(StampedProj::<Meters>(program), placement, source, &Controls),
        Program::Stamped(Stamped::Breakdown(program)) => Widget::boxed(StampedProj::<Breakdown>(program), placement, source, &Controls),
        Program::Stamped(Stamped::Card(program)) => Widget::boxed(StampedProj::<Card>(program), placement, source, &Controls),
        Program::Stamped(Stamped::Flow(program)) => Widget::boxed(StampedProj::<Flow>(program), placement, source, &Controls),
        Program::Stamped(Stamped::HeatMatrix(program)) => Widget::boxed(StampedProj::<HeatMatrix>(program), placement, source, &Controls),
        Program::Stamped(Stamped::Upgrades(program)) => Widget::boxed(StampedProj::<Upgrades>(program), placement, source, &Controls),
        Program::Stamped(Stamped::Log(program)) => Widget::boxed(Logs::stamped(program, placement.view.options), placement, source, &Controls),
    }
}

fn chart_zoom(state: &ChartState) -> Option<(i32, i32)> {
    match state.zoom {
        Some(Zoom::Window(a, z)) => Some((a, z)),
        Some(Zoom::Whole) | None => None,
    }
}

struct Controls;

impl PanelControls for Controls {
    fn present(&self, panel: &mut dyn Any, current: &Presentation, presentation: &Presentation) {
        if presentation.table != current.table
            && let Some(saved) = &presentation.table
            && let Some(table) = panel.downcast_mut::<Panel<widget_table::TableFamily>>()
        {
            let state = table.state().with_saved(saved);
            table.set_state(state);
        }
        if presentation.folded != current.folded {
            if let Some(card) = panel.downcast_mut::<Panel<widget_card::Card>>()
                && card.state().saved() != presentation.folded
            {
                let state = card.state().with_saved(&presentation.folded);
                card.set_state(state);
            }
            if let Some(meter) = panel.downcast_mut::<Panel<widget_card::meter::Meters>>()
                && meter.state().saved() != presentation.folded
            {
                let state = meter.state().with_saved(&presentation.folded);
                meter.set_state(state);
            }
        }
    }

    fn folded(&self, panel: &dyn Any) -> Option<Vec<String>> {
        panel.downcast_ref::<Panel<widget_card::Card>>().map(|card| card.state().saved()).or_else(|| panel.downcast_ref::<Panel<widget_card::meter::Meters>>().map(|meter| meter.state().saved()))
    }

    fn lanes_shown(&self, panel: &dyn Any) -> Option<usize> {
        let panel = panel.downcast_ref::<Panel<widget_heat::HeatLanes>>()?;
        Some(panel.model()?.lanes.len())
    }

    fn table_menu(&self, panel: &dyn Any) -> Option<widget_models::table::Menu> {
        let panel = panel.downcast_ref::<Panel<widget_table::TableFamily>>()?;
        Some(widget_table::menu_laid(panel.model()?, panel.state(), panel.layout()))
    }

    fn table_saved(&self, panel: &dyn Any) -> Option<widget_models::table::Saved> {
        let panel = panel.downcast_ref::<Panel<widget_table::TableFamily>>()?;
        panel.state().resizing.is_none().then(|| panel.state().saved())
    }

    fn column_resize_cursor(&self, panel: &dyn Any) -> bool {
        panel.downcast_ref::<Panel<widget_table::TableFamily>>().is_some_and(|table| table.state().resize_column().is_some())
    }

    fn hovered_table_detail(&self, panel: &dyn Any) -> Option<(Arc<str>, Arc<str>, u64, Option<i32>)> {
        let panel = panel.downcast_ref::<Panel<widget_table::TableFamily>>()?;
        let model = panel.model()?;
        let layout = panel.layout()?;
        let target = <widget_table::TableFamily as widget_core::Family>::pointed(model, panel.state(), layout)?;
        let row_key = target.row()?;
        let row = model.rows().position(row_key)?;
        let detail = model.rows().info(row).detail.as_ref()?;
        Some((Arc::clone(&detail.detail), Arc::clone(&detail.subject), scene_marks::Key::of(&*row_key.0).0, Some(model.hour())))
    }

    fn chart_stats(&self, panel: &dyn Any) -> Option<(usize, u64)> {
        let panel = panel.downcast_ref::<Panel<widget_time_chart::TimeChart>>()?;
        let lines = &panel.layout()?.lines;
        Some((lines.len(), lines.iter().map(|line| line.points).sum()))
    }
}

pub struct Logs {
    program: views::log::LogProgram,
    specs: &'static [views::OptionSpec],
    stamped: bool,
    page: Option<(Arc<views::Window>, Page)>,
}

impl Logs {
    pub fn new(program: views::log::LogProgram, specs: &'static [views::OptionSpec]) -> Self {
        Logs { program, specs, stamped: false, page: None }
    }

    pub fn stamped(program: views::log::LogProgram, specs: &'static [views::OptionSpec]) -> Self {
        Logs { program, specs, stamped: true, page: None }
    }

    fn table(&self, options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Model<Self>, Blocked> {
        log_table(&self.program, self.stamped, options, page, beside, hour)
    }
}

fn log_table(program: &views::log::LogProgram, stamped: bool, options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Model<Logs>, Blocked> {
    let model = if stamped { views::log::stamped(program.project, options, page, beside, hour)? } else { (program.project)(options, page, beside, hour)? };
    views::log::matched(program, options, beside, model)
}

impl Projection for Logs {
    type Family = widget_table::TableFamily;

    fn project(&mut self, options: &Options, content: &Content, beside: &Beside<'_>, hour: i32) -> Result<Model<Self>, Blocked> {
        let slice = content.slice().ok_or_else(|| NOT_A_WINDOW.to_owned()).map_err(views::not_recorded)?;
        let options = views::log::options_for(&self.program, self.specs, options, beside).map_err(views::not_recorded)?;
        let page = views::log::page(slice, hour).map_err(views::not_recorded)?;
        let model = self.table(&options, &page, beside, hour);
        self.page = Some((Arc::clone(&slice.window), page));
        model
    }

    fn stamps(&self) -> bool {
        self.stamped
    }

    fn stamp(&self, model: &mut Model<Self>, hour: i32) -> Result<(), String> {
        if !self.stamped {
            return Err(NOT_RESTAMPED.to_owned());
        }
        views::stamp::stamp(model, hour)
    }

    fn steps(&self) -> bool {
        true
    }

    fn hour_only(&mut self, slice: &Slice, from: i32, gains: &[(i32, Gain)], hour: i32) -> bool {
        if !self.stamped {
            return false;
        }
        let through = hour.min(slice.through);
        let Some((window, page)) = self.page.as_mut() else { return false };
        if !Arc::ptr_eq(window, &slice.window) || page.hour < from || page.hour > through {
            return false;
        }
        let fresh = &gains[gains.partition_point(|(at, _)| *at <= page.hour)..];
        if !views::log::still(page, fresh, through) {
            return false;
        }
        page.hour = through;
        true
    }

    fn step(&mut self, options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Model<Self>, from: i32, gains: &[(i32, Gain)], hour: i32) -> Result<u64, Blocked> {
        let options = views::log::options_for(&self.program, self.specs, options, beside).map_err(views::not_recorded)?;
        let through = hour.min(slice.through);
        let held = self.page.take().filter(|(window, page)| Arc::ptr_eq(window, &slice.window) && page.hour >= from && page.hour <= through);
        let Some((_, page)) = held else {
            return Err(views::not_recorded("This log window was replaced and must project from its start".to_owned()));
        };
        let fresh = &gains[gains.partition_point(|(at, _)| *at <= page.hour)..];
        let (page, read) = (views::log::step(&page, fresh, through).map_err(views::not_recorded)?, gain_rows(fresh));
        let rows = read + page.rows.len() as u64;
        *model = self.table(&options, &page, beside, hour)?;
        self.page = Some((Arc::clone(&slice.window), page));
        Ok(rows)
    }

    fn rows(&self, state: &widget_table::TableState) -> Option<u32> {
        state.seen.map(offset_for)
    }

    fn ready(&self, options: &Options, content: &Content, answered: &Beside<'_>) -> bool {
        content.slice().is_none_or(|slice| views::log::ready(&self.program, self.specs, options, slice, answered))
    }

    fn detached(&self) -> Option<Detached<Model<Self>>> {
        let (program, stamped, specs) = (self.program, self.stamped, self.specs);
        Some(Arc::new(move |options, content, beside, hour| {
            let slice = content.slice().ok_or_else(|| NOT_A_WINDOW.to_owned()).map_err(views::not_recorded)?;
            let options = views::log::options_for(&program, specs, options, beside).map_err(views::not_recorded)?;
            let page = views::log::page(slice, hour).map_err(views::not_recorded)?;
            let model = log_table(&program, stamped, &options, &page, beside, hour)?;
            Ok((model, Some(Box::new((Arc::clone(&slice.window), page)) as Carried)))
        }))
    }

    fn absorb(&mut self, carried: Carried) {
        if let Ok(page) = carried.downcast::<(Arc<views::Window>, Page)>() {
            self.page = Some(*page);
        }
    }
}

pub(crate) use views::log::offset_for;

#[derive(Clone)]
pub enum BuiltProgram {
    Bind(Box<Bind>),
    PerHour(views::PerHour<BarsModel>),
    Stamped(views::PerHour<BarsModel>),
}

impl BuiltProgram {
    pub fn of(view: &View, options: &Options) -> Self {
        match view.program {
            Program::Bars(bind) => BuiltProgram::Bind(Box::new(bind(options))),
            Program::BarsAt(program) => BuiltProgram::PerHour(program),
            Program::Stamped(views::Stamped::Bars(program)) => BuiltProgram::Stamped(program),
            _ => BuiltProgram::PerHour(|_, _, _, _, _| Err(views::not_recorded(NOT_BARS))),
        }
    }
}

const NOT_BARS: &str = "This view is not a bars view";

pub(crate) fn projected(built: &BuiltProgram, options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, Blocked> {
    match built {
        BuiltProgram::Bind(bind) => {
            let Population { refused, unplaced, breakdown } = population.clone();
            let followed = bind.followed.is_some().then(|| views::common::followed((**bind).clone(), options, beside));
            widget_bars::project_population(followed.as_ref().unwrap_or(&**bind), &state.table, &widget_bars::Population { refused, unplaced, breakdown }, hour).map_err(views::not_built)
        }
        BuiltProgram::PerHour(program) => program(options, state, population, beside, hour),
        BuiltProgram::Stamped(program) => views::stamp::project(*program, options, state, population, beside, hour),
    }
}

impl Projection for BuiltProgram {
    type Family = Bars;

    fn retuned(&mut self, view: &'static View, options: &Options) {
        *self = BuiltProgram::of(view, options);
    }

    fn project(&mut self, options: &Options, content: &Content, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, Blocked> {
        let state = table(content).map_err(views::not_recorded)?;
        projected(self, options, state, &dataset::rows::population(state), beside, hour)
    }

    fn stamps(&self) -> bool {
        matches!(self, BuiltProgram::Bind(_) | BuiltProgram::Stamped(_))
    }

    fn stamp(&self, model: &mut Valid<BarsModel>, hour: i32) -> Result<(), String> {
        views::stamp::stamp(model, hour)
    }

    fn detached(&self) -> Option<Detached<Valid<BarsModel>>> {
        let built = self.clone();
        Some(Arc::new(move |options, content, beside, hour| {
            let state = table(content).map_err(views::not_recorded)?;
            projected(&built, options, state, &dataset::rows::population(state), beside, hour).map(|model| (model, None))
        }))
    }
}
