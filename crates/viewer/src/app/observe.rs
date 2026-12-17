use dashboard_core::protocol::{MapOptions, ObservedCountry};
use content_reader_map::map::ProvinceKind;
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;
use viewer_foundation::perspective::Country;
use viewer_map_modes::map_mode::{MapMode, Stock};

pub(crate) fn ctrl_click_target(
    frame: &DecodedFrame,
    mode: &MapMode,
    province: u32,
    kind: Option<ProvinceKind>,
    ours: u32,
) -> Result<Option<ObservedCountry>, String> {
    if matches!(mode, MapMode::Stock(Stock::StrategicAir | Stock::StrategicNavy)) {
        return Ok(None);
    }
    match kind {
        Some(ProvinceKind::Sea) => return Ok(None),
        Some(ProvinceKind::Land | ProvinceKind::Lake) => {}
        None => return Err(format!("province {province} has no class in the content")),
    }
    let provinces = frame.complete::<tables::Provinces>().map_err(|why| format!("Provinces: {why}"))?;
    let state = provinces
        .binary_search_by_key(&province, |row| row.id)
        .map(|at| provinces[at].state)
        .map_err(|_| format!("Provinces province {province} is absent"))?;
    if state == 0 {
        return Ok(None);
    }
    let states = frame.complete::<tables::States>().map_err(|why| format!("States: {why}"))?;
    let owner = states
        .binary_search_by_key(&state, |row| row.id)
        .map(|at| states[at].owner)
        .map_err(|_| format!("States state {state} is absent"))?;
    if owner as i32 <= 0 {
        return Ok(None);
    }
    let links = frame.complete::<tables::CountryLinks>().map_err(|why| format!("CountryLinks: {why}"))?;
    let slot = links
        .binary_search_by_key(&owner, |link| link.id)
        .map(|at| links[at].canonical_slot)
        .map_err(|_| format!("CountryLinks holds no link {owner}, state {state}'s owner"))?;
    if slot == ours {
        return Ok(None);
    }
    let countries = frame.complete::<tables::Countries>().map_err(|why| format!("Countries: {why}"))?;
    let tag = countries
        .iter()
        .rev()
        .find(|country| country.canonical_slot == slot)
        .ok_or_else(|| format!("Countries holds no country in slot {slot}, state {state}'s owner"))?;
    Ok(Some(ObservedCountry { slot, tag: String::from_utf8_lossy(&tag.tag).into_owned(), sequence: 0 }))
}

pub(crate) fn host_country(options: &MapOptions) -> Country {
    match (options.country_slot, &options.country) {
        (Some(slot), tag) => Country::Slot { slot, tag: tag.clone().unwrap_or_default() },
        (None, Some(tag)) => Country::Tag(tag.clone()),
        (None, None) => Country::Recorded,
    }
}

impl super::Viewer {
    pub(crate) fn ctrl_click(
        &mut self,
        document: &crate::document::Document,
        frame: Option<&DecodedFrame>,
        ours: Option<u32>,
        province: u32,
        shift: bool,
        ctx: &eframe::egui::Context,
    ) -> bool {
        if self.picker.country_pinned {
            return false;
        }
        let Some(ours) = ours else {
            return false;
        };
        let mode = self.shown_mode().clone();
        let kind = document.content.counters.kinds.get(&province).copied();
        let head = super::head_rows::head(super::live_of(&self.playhead_map));
        if self.held_clicks.is_empty()
            && let Some(read) = self.head_rows.clicks(head, frame, |frame| ctrl_click_target(frame, &mode, province, kind, ours))
        {
            match read {
                Err(why) => self.overlay_loading.push(format!("the Ctrl+click's country: {why}")),
                Ok(None) => return false,
                Ok(Some(target)) => self.observe(target),
            }
            return true;
        }
        let ground = !(shift && !(self.unit_selection.units().is_empty() && self.fleet_selection.fleets().is_empty() && self.air_selection.wings().is_empty()));
        self.click(document, super::held_clicks::Click::Observe { viewer: ours, province, mode, ground, shift }, frame, ctx);
        true
    }

    pub(super) fn observe(&mut self, mut target: ObservedCountry) {
        self.trace_switch(target.slot, &target.tag, "switch_click");
        let to = Country::Slot { slot: target.slot, tag: target.tag.clone() };
        target.sequence = self.observing.ask(to.clone(), now_micros());
        self.picker.events.push(super::picker::ViewEvent::Observe(target));
        self.perspective.country = to;
    }

    pub(crate) fn host_perspective(&mut self, options: &MapOptions) {
        let country = self.observing.shown(host_country(options), options.observed);
        if country != self.perspective.country
            && let Country::Slot { slot, tag } = &country
        {
            self.trace_switch(*slot, tag, "switch_host");
        }
        self.perspective.country = country;
        self.perspective.fog = options.fog;
    }
}

#[derive(Default)]
pub(crate) struct Observing {
    sequence: u64,
    asked: Option<(u64, Country)>,
}

impl Observing {
    fn ask(&mut self, to: Country, now: u64) -> u64 {
        self.sequence = (self.sequence + 1).max(now);
        self.asked = Some((self.sequence, to));
        self.sequence
    }

    fn shown(&mut self, host: Country, echoed: Option<u64>) -> Country {
        match &self.asked {
            Some((sequence, latest)) if echoed.is_none_or(|echoed| echoed < *sequence) => latest.clone(),
            _ => {
                self.asked = None;
                host
            }
        }
    }
}

fn now_micros() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_micros() as u64)
}
