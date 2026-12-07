use super::*;

pub struct TechnologyDispatch<'a> {
    pub lanes: usize,
    pub acquire:
        &'a mut dyn FnMut(Vec<TechnologyPart>) -> Result<Vec<TechnologyPart>, &'static str>,
    pub acquire_focus: Option<
        &'a mut dyn FnMut(Vec<FocusPart>) -> Result<Vec<FocusPart>, &'static str>,
    >,
    pub acquire_delayed: Option<
        &'a mut dyn FnMut(Vec<DelayedCensusPart>) -> Result<Vec<DelayedCensusPart>, &'static str>,
    >,
}
pub struct DelayedCensusPart {
    pub(super) context: collector_observers::event_feed_observer::DelayedCensus,
    pub(super) countries: Vec<(engine_native_memory::country_identity::Country, [bool; 2])>,
    pub(super) results: Vec<Result<collector_observers::event_feed_observer::PreparedOwner, &'static str>>,
}
impl DelayedCensusPart {
    pub fn capture(&mut self, memory: &impl Memory) {
        self.results.clear();
        if engine_allocation::reserve(&mut self.results, self.countries.len()).is_err() {
            return;
        }
        for &(country, work) in &self.countries {
            self.results.push(
                collector_observers::event_feed_observer::read_delayed_country(
                    memory,
                    self.context,
                    country,
                    work,
                ),
            );
        }
    }
}
pub struct FocusPart {
    ordinal: usize,
    countries: Vec<engine_native_memory::country_identity::Country>,
    focus: Vec<cnational_focus_progress::Row>,
    completed: Vec<cnational_focus_progress::CompletedRow>,
    text: Vec<u8>,
    focus_ranges: Vec<std::ops::Range<usize>>,
    completed_ranges: Vec<std::ops::Range<usize>>,
    text_ranges: Vec<std::ops::Range<usize>>,
    outcomes: Vec<(Outcome, Outcome, usize)>,
    complete: bool,
}
impl FocusPart {
    pub fn capture(&mut self, memory: &impl Memory, base: usize) {
        let _reads = read_accounting::table(TABLES[0]);
        self.complete = false;
        self.focus_ranges.clear();
        self.completed_ranges.clear();
        self.text_ranges.clear();
        self.outcomes.clear();
        let (mut f_end, mut c_end, mut t_end) = (0usize, 0usize, 0usize);
        for country in &self.countries {
            let result = cnational_focus_progress::walk_buffer(
                memory,
                base,
                country.pointer,
                country.id,
                engine_native_memory::walk::Buffer::Growing(&mut self.focus).suffix(f_end),
                engine_native_memory::walk::Buffer::Growing(&mut self.completed).suffix(c_end),
                engine_native_memory::walk::Buffer::Growing(&mut self.text).suffix(t_end),
            );
            let f_len = result.outcome.len();
            let c_len = result.completed_outcome.len();
            let t_len = result.bytes_len;
            self.focus_ranges.push(f_end..f_end + f_len);
            self.completed_ranges.push(c_end..c_end + c_len);
            self.text_ranges.push(t_end..t_end + t_len);
            self.outcomes.push((
                result.outcome,
                result.completed_outcome,
                result.required_bytes,
            ));
            f_end += f_len;
            c_end += c_len;
            t_end += t_len;
        }
        self.complete = true;
    }
}
pub(super) struct PreparedFocus {
    parts: Vec<FocusPart>,
    part: usize,
    country: usize,
}
impl PreparedFocus {
    #[expect(clippy::too_many_arguments, reason = "internal focus row splice")]
    pub(super) fn copy_country(
        &mut self,
        country: u32,
        focus: &mut Vec<cnational_focus_progress::Row>,
        completed: &mut Vec<cnational_focus_progress::CompletedRow>,
        focus_text: &mut Vec<u8>,
        first: usize,
        completed_first: usize,
        text_first: usize,
    ) -> Option<(Outcome, Outcome, usize, usize)> {
        let part = self.parts.get(self.part)?;
        if part.countries.get(self.country)?.id != country {
            return None;
        }
        let (f_outcome, c_outcome, req_bytes) = part.outcomes[self.country];
        let f_range = part.focus_ranges[self.country].clone();
        let c_range = part.completed_ranges[self.country].clone();
        let t_range = part.text_ranges[self.country].clone();
        let f_end = first + f_range.len();
        let c_end = completed_first + c_range.len();
        let t_len = t_range.len();
        let t_end = text_first + t_len;
        if !grow_vec(focus, f_end) || !grow_vec(completed, c_end) || !grow_vec(focus_text, t_end) {
            return None;
        }
        focus[first..f_end].copy_from_slice(&part.focus[f_range]);
        for row in &mut focus[first..f_end] {
            for span in [&mut row.tree, &mut row.current, &mut row.continuous]
                .into_iter()
                .flatten()
            {
                span.start += text_first;
            }
        }
        completed[completed_first..c_end].copy_from_slice(&part.completed[c_range]);
        for row in &mut completed[completed_first..c_end] {
            row.token.start += text_first;
        }
        focus_text[text_first..t_end].copy_from_slice(&part.text[t_range]);
        self.country += 1;
        if self.country == part.countries.len() {
            self.part += 1;
            self.country = 0;
        }
        Some((f_outcome, c_outcome, t_len, req_bytes))
    }
}
pub(super) struct FocusPreparation {
    pub(super) roster:
        Option<Vec<Result<Option<engine_native_memory::country_identity::Country>, &'static str>>>,
    pub(super) prepared: Option<PreparedFocus>,
    pub(super) scanned: bool,
}

pub(super) fn prepare_focus(
    memory: &impl Memory,
    countries: &ccountry::Reader<'_, impl Memory>,
    existing_roster: Option<
        &[Result<Option<engine_native_memory::country_identity::Country>, &'static str>],
    >,
    lanes: usize,
    acquire: &mut dyn FnMut(Vec<FocusPart>) -> Result<Vec<FocusPart>, &'static str>,
    mut needs_read: impl FnMut(engine_native_memory::country_identity::Country) -> bool,
) -> Option<FocusPreparation> {
    if lanes <= 1 {
        return None;
    }
    let owned_roster = if existing_roster.is_some() {
        None
    } else {
        let mut roster = engine_allocation::advisory(|| {
            engine_allocation::vec(countries.count() as usize).ok()
        })?;
        for slot in 1..countries.count() {
            let country = countries.at(slot);
            roster.push(country);
            if country.is_err() {
                break;
            }
        }
        Some(roster)
    };
    let roster_slice = existing_roster.or(owned_roster.as_deref())?;
    if roster_slice.last().is_some_and(Result::is_err) {
        return Some(FocusPreparation {
            roster: owned_roster,
            prepared: None,
            scanned: false,
        });
    }
    let _ = memory;
    let mut scanned = false;
    let parts = engine_allocation::advisory(|| {
        let mut live = engine_allocation::vec(roster_slice.len()).ok()?;
        for country in roster_slice.iter().filter_map(|c| c.ok().flatten()) {
            if needs_read(country) {
                live.push(country);
            }
        }
        scanned = true;
        if live.len() < 4 {
            return None;
        }
        let width = live.len().div_ceil(lanes);
        let mut parts = engine_allocation::vec(live.len().div_ceil(width)).ok()?;
        for (ordinal, chunk) in live.chunks(width).enumerate() {
            parts.push(FocusPart {
                ordinal,
                countries: copy_vec(chunk).ok()?,
                focus: Vec::new(),
                completed: Vec::new(),
                text: Vec::new(),
                focus_ranges: engine_allocation::vec(chunk.len()).ok()?,
                completed_ranges: engine_allocation::vec(chunk.len()).ok()?,
                text_ranges: engine_allocation::vec(chunk.len()).ok()?,
                outcomes: engine_allocation::vec(chunk.len()).ok()?,
                complete: false,
            });
        }
        Some(parts)
    });
    let Some(parts) = parts else {
        return Some(FocusPreparation {
            roster: owned_roster,
            prepared: None,
            scanned,
        });
    };
    let expected = parts.len();
    let Ok(mut parts) = acquire(parts) else {
        return Some(FocusPreparation {
            roster: owned_roster,
            prepared: None,
            scanned,
        });
    };
    parts.sort_unstable_by_key(|p| p.ordinal);
    if parts.len() != expected
        || parts
            .iter()
            .enumerate()
            .any(|(i, p)| p.ordinal != i || !p.complete)
    {
        return Some(FocusPreparation {
            roster: owned_roster,
            prepared: None,
            scanned,
        });
    }
    Some(FocusPreparation {
        roster: owned_roster,
        prepared: Some(PreparedFocus {
            parts,
            part: 0,
            country: 0,
        }),
        scanned,
    })
}
pub struct ResearchChunk {
    ordinal: usize,
    game_state: usize,
    countries: Vec<engine_native_memory::country_identity::Country>,
    enabled_modifiers: bool,
    take_available: bool,
    force_full: bool,
    research_context: Result<engine_research::research_inputs::Context, &'static str>,
    modifier_context: Result<engine_research::research_modifiers::Context, &'static str>,
    inputs: Vec<engine_research::research_inputs::Row>,
    bonuses: Vec<engine_research::research_inputs::BonusRow>,
    modifiers: Vec<engine_research::research_modifiers::Row>,
    input_ranges: Vec<std::ops::Range<usize>>,
    bonus_ranges: Vec<std::ops::Range<usize>>,
    modifier_ranges: Vec<std::ops::Range<usize>>,
    outcomes: Vec<[Outcome; 3]>,
    hold_metas: Vec<Option<crate::drift::ResearchMeta>>,
    complete: bool,
}

impl ResearchChunk {
    pub fn capture(&mut self, memory: &impl Memory, base: usize) {
        let _reads = read_accounting::table(TABLES[RESEARCH[0]]);
        let Ok(countries) = ccountry::Reader::new(memory, base, self.game_state) else {
            self.complete = false;
            return;
        };
        let mut input_len = 0_usize;
        let mut bonus_len = 0_usize;
        let mut modifier_len = 0_usize;
        let mut witnesses = engine_research::research_modifiers::Witnesses::default();
        for &country in &self.countries {
            let input_start = input_len;
            let bonus_start = bonus_len;
            let modifier_start = modifier_len;
            let (inputs, bonuses, status_pointer) =
                engine_research::research_inputs::walk_country_buffer_with_status(
                    memory,
                    base,
                    country.pointer,
                    country.id,
                    self.research_context,
                    engine_native_memory::walk::Buffer::Growing(&mut self.inputs)
                        .suffix(input_start),
                    engine_native_memory::walk::Buffer::Growing(&mut self.bonuses)
                        .suffix(bonus_start),
                );
            let mut modifiers = Outcome::Rows { len: 0 };
            if self.enabled_modifiers {
                modifiers = match inputs {
                    Outcome::Rows { len } if self.take_available || self.force_full => {
                        engine_research::research_modifiers::grants::walk_country_with_applied_certified_with_witnesses(
                            memory,
                            base,
                            &countries,
                            country,
                            self.modifier_context,
                            &self.inputs[input_start..input_start + len],
                            status_pointer,
                            &self.bonuses[bonus_start..bonus_start + bonuses.len()],
                            engine_native_memory::walk::Buffer::Growing(&mut self.modifiers)
                                .suffix(modifier_start),
                            self.take_available,
                            &mut witnesses,
                        )
                    }
                    Outcome::Rows { len } => {
                        engine_research::research_modifiers::walk_country_buffer_certified_with_witnesses(
                            memory,
                            base,
                            &countries,
                            country,
                            self.modifier_context,
                            &self.inputs[input_start..input_start + len],
                            engine_native_memory::walk::Buffer::Growing(&mut self.modifiers)
                                .suffix(modifier_start),
                            self.take_available,
                            &mut witnesses,
                        )
                    }
                    _ => Outcome::Unavailable {
                        reason: "research modifier assignments incomplete",
                    },
                };
            }
            let i_written = inputs.len().min(self.inputs.len().saturating_sub(input_start));
            let b_written = bonuses.len().min(self.bonuses.len().saturating_sub(bonus_start));
            let m_written = modifiers
                .len()
                .min(self.modifiers.len().saturating_sub(modifier_start));
            input_len = input_start + i_written;
            bonus_len = bonus_start + b_written;
            modifier_len = modifier_start + m_written;
            self.input_ranges.push(input_start..input_len);
            self.bonus_ranges.push(bonus_start..bonus_len);
            self.modifier_ranges.push(modifier_start..modifier_len);
            self.outcomes.push([inputs, bonuses, modifiers]);
            let hold_meta = if self.enabled_modifiers
                && matches!(inputs, Outcome::Rows { .. })
                && matches!(bonuses, Outcome::Rows { .. })
                && matches!(modifiers, Outcome::Rows { .. })
                && crate::country_input_changes::drifts(memory, country.pointer)
            {
                crate::drift::read_research_meta(memory, base, country.pointer, Some(status_pointer))
            } else {
                None
            };
            self.hold_metas.push(hold_meta);
        }
        self.complete = true;
    }
}

pub(super) struct PreparedResearch {
    parts: Vec<ResearchChunk>,
    cursor: usize,
}

impl PreparedResearch {
    pub(super) fn take(
        &mut self,
        country: engine_native_memory::country_identity::Country,
        inputs_out: &mut Vec<engine_research::research_inputs::Row>,
        inputs_first: usize,
        bonuses_out: &mut Vec<engine_research::research_inputs::BonusRow>,
        bonuses_first: usize,
        modifiers_out: &mut Vec<engine_research::research_modifiers::Row>,
        modifiers_first: usize,
    ) -> Option<([Outcome; 3], Option<crate::drift::ResearchMeta>)> {
        let count = self.parts.len();
        if count == 0 {
            return None;
        }
        let part_idx = self.cursor % count;
        let country_idx = self.cursor / count;
        let part = self.parts.get_mut(part_idx)?;
        if *part.countries.get(country_idx)? != country {
            return None;
        }
        let outcomes = part.outcomes[country_idx];
        let i_range = part.input_ranges[country_idx].clone();
        let b_range = part.bonus_ranges[country_idx].clone();
        let m_range = part.modifier_ranges[country_idx].clone();
        let i_end = inputs_first + i_range.len();
        let b_end = bonuses_first + b_range.len();
        let m_end = modifiers_first + m_range.len();
        if engine_native_memory::walk::Buffer::Growing(inputs_out)
            .ensure(i_end)
            .is_err()
            || engine_native_memory::walk::Buffer::Growing(bonuses_out)
                .ensure(b_end)
                .is_err()
            || engine_native_memory::walk::Buffer::Growing(modifiers_out)
                .ensure(m_end)
                .is_err()
        {
            return None;
        }
        for (dst, src) in inputs_out[inputs_first..i_end]
            .iter_mut()
            .zip(&mut part.inputs[i_range])
        {
            std::mem::swap(dst, src);
        }
        for (dst, src) in bonuses_out[bonuses_first..b_end]
            .iter_mut()
            .zip(&mut part.bonuses[b_range])
        {
            std::mem::swap(dst, src);
        }
        for (dst, src) in modifiers_out[modifiers_first..m_end]
            .iter_mut()
            .zip(&mut part.modifiers[m_range])
        {
            std::mem::swap(dst, src);
        }
        let hold_meta = part.hold_metas[country_idx].take();
        self.cursor += 1;
        Some((outcomes, hold_meta))
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "research partitioning threads the read-only research and modifier contexts into worker chunks"
)]
pub(super) fn prepare_research(
    countries: &ccountry::Reader<'_, impl Memory>,
    game_state: usize,
    enabled_modifiers: bool,
    take_available: bool,
    force_full: bool,
    research_context: Result<engine_research::research_inputs::Context, &'static str>,
    modifier_context: Result<engine_research::research_modifiers::Context, &'static str>,
    lanes: usize,
    acquire: &mut dyn FnMut(Vec<ResearchChunk>) -> Result<Vec<ResearchChunk>, &'static str>,
    mut needs_fresh: impl FnMut(engine_native_memory::country_identity::Country) -> bool,
) -> Option<PreparedResearch> {
    let lanes = lanes.min(8);
    if lanes <= 1 {
        return None;
    }
    let parts = engine_allocation::advisory(|| {
        let mut live = engine_allocation::vec(countries.count() as usize).ok()?;
        for slot in 1..countries.count() {
            match countries.at(slot) {
                Ok(Some(country)) if needs_fresh(country) => live.push(country),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
        if live.len() < 4 {
            return None;
        }
        let chunk_count = lanes.min(live.len());
        let width = live.len().div_ceil(chunk_count);
        let mut parts = engine_allocation::vec(chunk_count).ok()?;
        for ordinal in 0..chunk_count {
            parts.push(ResearchChunk {
                ordinal,
                game_state,
                countries: engine_allocation::vec(width).ok()?,
                enabled_modifiers,
                take_available,
                force_full,
                research_context,
                modifier_context,
                inputs: Vec::new(),
                bonuses: Vec::new(),
                modifiers: Vec::new(),
                input_ranges: engine_allocation::vec(width).ok()?,
                bonus_ranges: engine_allocation::vec(width).ok()?,
                modifier_ranges: engine_allocation::vec(width).ok()?,
                outcomes: engine_allocation::vec(width).ok()?,
                hold_metas: engine_allocation::vec(width).ok()?,
                complete: false,
            });
        }
        for (idx, &country) in live.iter().enumerate() {
            parts[idx % chunk_count].countries.push(country);
        }
        Some(parts)
    })?;
    let expected = parts.len();
    let mut parts = acquire(parts).ok()?;
    parts.sort_unstable_by_key(|p| p.ordinal);
    if parts.len() != expected
        || parts
            .iter()
            .enumerate()
            .any(|(i, p)| p.ordinal != i || !p.complete)
    {
        return None;
    }
    Some(PreparedResearch { parts, cursor: 0 })
}

pub struct TechnologyPart {
    ordinal: usize,
    countries: Vec<engine_native_memory::country_identity::Country>,
    rows: Vec<ctechnology::Row>,
    pointers: Vec<usize>,
    ranges: Vec<std::ops::Range<usize>>,
    entries: Vec<ctechnology_template::Entry>,
    names: Vec<u8>,
    complete: bool,
    outcomes: Vec<Outcome>,
    admissions: Vec<ctechnology_template::Admission>,
}
impl TechnologyPart {
    pub fn capture(&mut self, memory: &impl Memory, base: usize) {
        let _reads = read_accounting::table(TABLES[2]);
        self.complete = false;
        self.ranges.clear();
        self.outcomes.clear();
        let mut dictionary = ctechnology_template::Dictionary::instances(
            &mut self.entries,
            &mut self.names,
            &mut self.admissions,
        );
        let mut end = 0;
        for country in &self.countries {
            let outcome = ctechnology_status::walk_technologies(
                memory,
                base,
                country.pointer,
                country.id,
                (&mut self.rows, &mut self.pointers),
                end,
                &mut dictionary,
            );
            let len = outcome.len();
            self.outcomes.push(outcome);
            self.ranges.push(end..end + len);
            end += len;
        }
        self.complete = true;
    }
}
pub(super) struct Prepared {
    parts: Vec<TechnologyPart>,
    part: usize,
    country: usize,
    failure: Option<&'static str>,
}
impl Prepared {
    fn refused(reason: &'static str) -> Self {
        Self {
            parts: Vec::new(),
            part: 0,
            country: 0,
            failure: Some(reason),
        }
    }
    pub(super) fn copy_country(
        &mut self,
        country: u32,
        rows: &mut Vec<ctechnology::Row>,
        pointers: &mut Vec<usize>,
        first: usize,
    ) -> Option<Outcome> {
        if let Some(reason) = self.failure {
            return Some(Outcome::Unavailable { reason });
        }
        let part = self.parts.get(self.part)?;
        if part.countries.get(self.country)?.id != country {
            return None;
        }
        let outcome = part.outcomes[self.country];
        let range = part.ranges[self.country].clone();
        let len = range.len();
        let end = first + len;
        let grown = grow_vec(rows, end) && grow_vec(pointers, end);
        if grown {
            rows[first..end].copy_from_slice(&part.rows[range.clone()]);
            pointers[first..end].copy_from_slice(&part.pointers[range]);
        }
        self.country += 1;
        if self.country == part.countries.len() {
            self.part += 1;
            self.country = 0;
        }
        Some(if grown {
            outcome
        } else {
            Outcome::Unavailable {
                reason: "technology row allocation failed",
            }
        })
    }
}
pub(super) struct Preparation {
    pub(super) definition_ticks: u64,
    pub(super) roster: Vec<Result<Option<engine_native_memory::country_identity::Country>, &'static str>>,
    pub(super) prepared: Option<Prepared>,
    pub(super) scanned: bool,
}
pub(super) fn prepare(
    memory: &impl Memory,
    countries: &ccountry::Reader<'_, impl Memory>,
    lanes: usize,
    acquire: &mut dyn FnMut(Vec<TechnologyPart>) -> Result<Vec<TechnologyPart>, &'static str>,
    dictionary: &mut ctechnology_template::Dictionary<'_>,
    needs_read: impl FnMut(engine_native_memory::country_identity::Country) -> bool,
) -> Option<Preparation> {
    if lanes <= 1 {
        return None;
    }
    let mut roster =
        engine_allocation::advisory(|| engine_allocation::vec(countries.count() as usize).ok())?;
    for slot in 1..countries.count() {
        let country = countries.at(slot);
        roster.push(country);
        if country.is_err() {
            break;
        }
    }
    let mut definition_ticks = 0;
    let mut scanned = false;
    let prepared = if roster.last().is_some_and(Result::is_err) {
        None
    } else {
        prepare_roster(
            memory,
            &roster,
            lanes,
            acquire,
            dictionary,
            &mut definition_ticks,
            &mut scanned,
            needs_read,
        )
    };
    Some(Preparation {
        roster,
        prepared,
        definition_ticks,
        scanned,
    })
}
#[expect(
    clippy::too_many_arguments,
    reason = "technology partitioning threads roster, dispatch, dictionary and scan state together"
)]
fn prepare_roster(
    memory: &impl Memory,
    roster: &[Result<Option<engine_native_memory::country_identity::Country>, &'static str>],
    lanes: usize,
    acquire: &mut dyn FnMut(Vec<TechnologyPart>) -> Result<Vec<TechnologyPart>, &'static str>,
    dictionary: &mut ctechnology_template::Dictionary<'_>,
    definition_ticks: &mut u64,
    scanned: &mut bool,
    mut needs_read: impl FnMut(engine_native_memory::country_identity::Country) -> bool,
) -> Option<Prepared> {
    let parts = engine_allocation::advisory(|| {
        let mut live = engine_allocation::vec(roster.len()).ok()?;
        for country in roster.iter().filter_map(|country| country.ok().flatten()) {
            if needs_read(country) {
                live.push(country);
            }
        }
        *scanned = true;
        if live.len() < 4 {
            return None;
        }
        let width = live.len().div_ceil(lanes);
        let mut parts = engine_allocation::vec(live.len().div_ceil(width)).ok()?;
        for (ordinal, countries) in live.chunks(width).enumerate() {
            parts.push(TechnologyPart {
                ordinal,
                countries: copy_vec(countries).ok()?,
                rows: Vec::new(),
                pointers: Vec::new(),
                ranges: engine_allocation::vec(countries.len()).ok()?,
                entries: Vec::new(),
                names: Vec::new(),
                complete: false,
                outcomes: engine_allocation::vec(countries.len()).ok()?,
                admissions: Vec::new(),
            });
        }
        Some(parts)
    })?;
    let expected = parts.len();
    let mut parts = match acquire(parts) {
        Ok(parts) => parts,
        Err(reason) => {
            dictionary.refuse(reason);
            return Some(Prepared::refused(reason));
        }
    };
    parts.sort_unstable_by_key(|part| part.ordinal);
    if parts.len() != expected
        || parts
            .iter()
            .enumerate()
            .any(|(i, part)| part.ordinal != i || !part.complete)
    {
        let reason = "technology partition acquisition incomplete";
        dictionary.refuse(reason);
        return Some(Prepared::refused(reason));
    }
    let _reads = read_accounting::table(TABLES[2]);
    let begin = qpc();
    for part in &parts {
        if let Err(reason) = dictionary.merge_attempts(memory, &part.admissions) {
            *definition_ticks = elapsed(begin);
            dictionary.refuse(reason);
            return Some(Prepared::refused(reason));
        }
    }
    *definition_ticks = elapsed(begin);
    Some(Prepared {
        parts,
        part: 0,
        country: 0,
        failure: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_native::cgame_state;
    use engine_native_memory::memory::SliceMemory;
    const BASE: usize = 0x1400_0000;
    const MEM: usize = 0x10000;
    struct World {
        bytes: Vec<u8>,
        count: usize,
        objects: usize,
        templates: usize,
    }
    impl World {
        fn new(count: usize) -> Self {
            let objects = (MEM + 0x1000 + (count + 1) * 12).next_multiple_of(0x1000);
            let templates = objects + count * 0x2000;
            let mut this = Self {
                bytes: vec![0; templates + 0x2000 - MEM],
                count,
                objects,
                templates,
            };
            let countries = MEM + 0x1000;
            let links = countries + (count + 1) * 8;
            this.array(MEM + cgame_state::COUNTRIES, countries, count + 1);
            this.array(MEM + cgame_state::COUNTRY_LINKS, links, count + 1);
            for owner in 1..=count {
                let country = this.country(owner);
                let status = country + 0x1000;
                let roster = country + 0x1200;
                this.u64(countries + owner * 8, country as u64);
                this.u32(links + owner * 4, owner as u32);
                this.u64(country, (BASE + ccountry::VTABLE_RVA.0) as u64);
                this.u32(country + ccountry::ID, owner as u32);
                this.u32(country + ccountry::OWNED_STATE_COUNT, 1);
                this.u64(country + ccountry::TECHNOLOGY_STATUS, status as u64);
                this.u64(status, (BASE + ctechnology_status::VTABLE_RVA.0) as u64);
                this.u64(status + ctechnology_status::COUNTRY, country as u64);
                this.array(
                    status + ctechnology_status::TECHNOLOGIES_DATA,
                    roster,
                    owner % 3 + 1,
                );
                for index in 0..owner % 3 + 1 {
                    let technology = country + 0x1400 + index * 0x200;
                    this.u64(roster + index * 8, technology as u64);
                    this.u64(technology, (BASE + ctechnology::VTABLE_RVA.0) as u64);
                    this.u32(technology + ctechnology::DEFINITION_INDEX, 0x80000001);
                    this.u64(technology + ctechnology::STATUS, status as u64);
                    this.u64(
                        technology + ctechnology::TEMPLATE,
                        (templates + index * 0x600) as u64,
                    );
                }
            }
            for index in 0..3 {
                let template = templates + index * 0x600;
                this.u64(
                    template + ctechnology_template::ID,
                    u32::from_le_bytes(*b"tech") as u64,
                );
                this.u64(template + ctechnology_template::ID + 16, 4);
                this.u64(template + ctechnology_template::ID + 24, 15);
                this.u32(
                    template + ctechnology_template::DATABASE_INDEX,
                    index as u32 + 1,
                );
                this.u32(
                    template + ctechnology_template::TECHNOLOGY_HANDLE,
                    0x80000001,
                );
            }
            this
        }
        fn country(&self, owner: usize) -> usize {
            self.objects + (owner - 1) * 0x2000
        }
        fn u64(&mut self, at: usize, value: u64) {
            self.bytes[at - MEM..at - MEM + 8].copy_from_slice(&value.to_le_bytes());
        }
        fn u32(&mut self, at: usize, value: u32) {
            self.bytes[at - MEM..at - MEM + 4].copy_from_slice(&value.to_le_bytes());
        }
        fn array(&mut self, at: usize, data: usize, count: usize) {
            self.u64(at, data as u64);
            self.u32(at + 8, count as u32);
            self.u32(at + 12, count as u32);
        }
        fn memory(&self) -> SliceMemory<'_> {
            SliceMemory {
                base: MEM,
                bytes: &self.bytes,
            }
        }
    }
    fn capture(
        world: &World,
        lanes: usize,
        fault: Option<usize>,
    ) -> Vec<([TableView; N], Vec<(bool, bool)>, bool)> {
        struct Fault<'a> {
            inner: SliceMemory<'a>,
            fault: Option<usize>,
        }
        impl Memory for Fault<'_> {
            fn copy(&self, at: usize, out: &mut [u8]) -> bool {
                !self
                    .fault
                    .is_some_and(|fault| at <= fault && fault < at.saturating_add(out.len()))
                    && self.inner.copy(at, out)
            }
        }
        let memory = Fault {
            inner: world.memory(),
            fault,
        };
        capture_memory(world, &memory, lanes, &[1, 2, 25])
    }
    fn capture_memory(
        world: &World,
        memory: &(impl Memory + Sync),
        lanes: usize,
        hours: &[i32],
    ) -> Vec<([TableView; N], Vec<(bool, bool)>, bool)> {
        let changes = crate::country_input_changes::Domain::enabled(world.count + 1);
        let mut store = SliceFingerprints::new();
        let mut captured = Captured::vacant();
        captured.left_out = std::array::from_fn(|i| ![2, 4].contains(&i));
        let mut output = Vec::new();
        for &hour in hours {
            let mut acquire = |parts: Vec<TechnologyPart>| {
                Ok(std::thread::scope(|scope| {
                    let jobs: Vec<_> = parts
                        .into_iter()
                        .map(|mut part| {
                            scope.spawn(move || {
                                part.capture(memory, BASE);
                                part
                            })
                        })
                        .collect();
                    jobs.into_iter()
                        .rev()
                        .map(|job| job.join().unwrap())
                        .collect()
                }))
            };
            captured.capture_sliced_impl(
                memory,
                BASE,
                MEM,
                hour,
                hour == 1,
                Slices {
                    technologies: &mut store,
                    focus: &mut SliceFingerprints::new(),
                    changes: &changes,
                },
                None,
                true,
                (lanes > 1).then_some(TechnologyDispatch {
                    lanes,
                    acquire: &mut acquire,
                    acquire_focus: None,
                    acquire_delayed: None,
                }),
            );
            captured.decode_owned();
            output.push((
                captured.tables(),
                (1..=world.count as u32 + 1)
                    .map(|id| {
                        (
                            captured.technology_selection.live(id),
                            captured.technology_selection.contains(id),
                        )
                    })
                    .collect(),
                captured.technology_changed.certified,
            ));
        }
        output
    }
    #[test]
    fn uneven_and_fifteen_hundred_country_parts_match_serial_rows_and_certificates() {
        for count in [35, 67, 1500] {
            let world = World::new(count);
            let expected = capture(&world, 1, None);
            assert!(matches!(expected[0].0[2], TableView::Complete(_)));
            for lanes in [2, 3, 15] {
                assert_eq!(capture(&world, lanes, None), expected);
            }
        }
    }
    #[test]
    fn cold_parts_keep_serial_first_refusal_and_cross_partition_definition_checks() {
        let mut world = World::new(67);
        for fault in [
            world.country(3),
            world.country(36) + 0x1400,
            world.templates + ctechnology_template::ID,
        ] {
            assert_eq!(
                capture(&world, 15, Some(fault)),
                capture(&world, 1, Some(fault))
            );
        }
        let other = world.templates + 0x1200;
        let original = world.templates - MEM;
        let copy = world.bytes[original..original + 0x600].to_vec();
        world.bytes[other - MEM..other - MEM + 0x600].copy_from_slice(&copy);
        world.u64(
            world.country(66) + 0x1400 + ctechnology::TEMPLATE,
            other as u64,
        );
        let expected = capture(&world, 1, None);
        assert!(matches!(expected[0].0[4], TableView::Unavailable { .. }));
        assert_eq!(capture(&world, 15, None), expected);
    }
    #[test]
    fn one_shot_definition_failure_is_settled_at_its_first_serial_occurrence() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct OneShot<'a> {
            inner: SliceMemory<'a>,
            at: usize,
            reads: AtomicUsize,
            fail: usize,
        }
        impl Memory for OneShot<'_> {
            fn copy(&self, at: usize, out: &mut [u8]) -> bool {
                if at <= self.at
                    && self.at < at.saturating_add(out.len())
                    && self.reads.fetch_add(1, Ordering::Relaxed) == self.fail
                {
                    return false;
                }
                self.inner.copy(at, out)
            }
        }
        let world = World::new(67);
        let memory = |fail| OneShot {
            inner: world.memory(),
            at: world.templates + ctechnology_template::ID + 24,
            reads: AtomicUsize::new(0),
            fail,
        };
        let serial = memory(0);
        let expected = capture_memory(&world, &serial, 1, &[1]);
        for lanes in [2, 3, 15] {
            let parallel = memory(0);
            let actual = capture_memory(&world, &parallel, lanes, &[1]);
            assert_eq!(actual, expected);
            assert!(
                matches!(&actual[0].0[4], TableView::Unavailable { reason } if reason == "technology template fields unreadable")
            );
            assert_eq!(parallel.reads.load(Ordering::Relaxed), 1);
        }
        let country_fault = OneShot {
            inner: world.memory(),
            at: world.country(3),
            reads: AtomicUsize::new(0),
            fail: 0,
        };
        let serial_country_fault = OneShot {
            inner: world.memory(),
            at: world.country(3),
            reads: AtomicUsize::new(0),
            fail: 0,
        };
        assert_eq!(
            capture_memory(&world, &country_fault, 15, &[1]),
            capture_memory(&world, &serial_country_fault, 1, &[1])
        );
        assert_eq!(country_fault.reads.load(Ordering::Relaxed), 1);
        let redundant = memory(1);
        assert_eq!(
            capture_memory(&world, &redundant, 15, &[1])[0],
            capture(&world, 1, None)[0]
        );
    }
    #[test]
    fn required_technology_part_allocation_denial_is_terminal() {
        const NAME: &str = "required_technology_part_allocation_denial_is_terminal";
        const ENV: &str = "BATTLEPLAN_COLD_TECHNOLOGY_TEST";
        if std::env::var(ENV).ok().as_deref() != Some(NAME) {
            assert!(
                std::process::Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        &format!("governance::technology_parts::tests::{NAME}")
                    ])
                    .env(ENV, NAME)
                    .status()
                    .unwrap()
                    .success()
            );
            return;
        }
        fn failed() {
            crate::allocation::record_failure(
                crate::allocation::Phase::Extended,
                crate::allocation::Code::Reserve,
            );
        }
        let world = World::new(1);
        let mut part = TechnologyPart {
            ordinal: 0,
            countries: vec![engine_native_memory::country_identity::Country {
                id: 1,
                canonical_slot: 1,
                pointer: world.country(1),
            }],
            rows: Vec::new(),
            pointers: Vec::new(),
            ranges: Vec::with_capacity(1),
            entries: Vec::new(),
            names: Vec::new(),
            complete: false,
            outcomes: Vec::with_capacity(1),
            admissions: Vec::new(),
        };
        crate::allocation::reset();
        engine_allocation::set_hooks(None, Some(failed));
        engine_allocation::set_stop_hook(Some(crate::allocation::failed));
        collector_test_support::with_allocations_denied(|| part.capture(&world.memory(), BASE));
        assert!(
            part.outcomes
                .iter()
                .any(|outcome| matches!(outcome, Outcome::Unavailable { .. }))
        );
        assert!(engine_allocation::capture_stopped());
        assert!(crate::allocation::failed());
    }
}
