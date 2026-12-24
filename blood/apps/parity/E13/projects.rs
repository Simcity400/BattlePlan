use super::{Every, Put, Text, count_of, digest, done, text};
use engine_characters::{advisor_tokens, ccharacter_portraits, character_inputs as inputs, scientist_roster, unit_leader_visibility};
use engine_native::{ccharacter, ccountry, cequipment_variant::pool::DivisionSource, cgame_state, cname_group_member, creference_registry, cstate, ccountry_raid_status::TypeTokens, modifier_accumulator};
use engine_native_memory::{Memory, country_identity::Country, cpdx_array::Array, modifier_cache::Value, read, walk::{Buffer, Outcome}};
use engine_occupation::{ccountry_occupation_status as occupation, cresistance::{self, changes, hover, map_icons}};
use engine_projects::{nproject_cbreakthrough_progress as breakthrough, nproject_cprogram as program, nproject_cproject as project, nproject_sproject_history as history, program_details, special_facility_flags};
use engine_visibility::{cplayer_status_cache, unit_viewer_entry, visibility_inputs};

impl Put for cname_group_member::Inputs { fn put(&self, out: &mut String) { self.kind.put(out); self.order.put(out); (self.ordered, self.programmatic).put(out); self.custom.put(out); self.group.put(out); self.template.put(out) } }
impl Put for inputs::Role {
    fn put(&self, out: &mut String) {
        match *self {
            Self::CountryLeader(ideology) => (1_u32, ideology).put(out),
            Self::Advisor(ordinal) => (2_u32, ordinal).put(out),
            Self::Scientist => 3_u32.put(out),
        }
    }
}
impl Put for hover::EffectExtra { fn put(&self, out: &mut String) { self.child_sources.put(out); self.custom_tooltips.put(out) } }
impl Put for map_icons::Markers {
    fn put(&self, out: &mut String) {
        self.stored_target.put(out);
        self.core_country.put(out);
        for names in [&self.resistance, &self.compliance] { names.len().put(out); for name in names { Text(name).put(out) } }
    }
}


fn project_lines(out: &mut String, tag: &str, outcomes: (Outcome, Outcome), rows: &[project::Row], done: &[history::Row]) {
    line!(out, tag, outcomes);
    for r in &rows[..count_of(outcomes.0)] { line!(out, tag, r) }
    for r in &done[..count_of(outcomes.1)] { line!(out, "project history", r) }
}

pub fn projects<M: Memory>(memory: &M, base: usize, state: usize, every: &[Country], out: &mut String) {
    let (mut candidates, mut rows, mut names) = (Vec::new(), Vec::new(), Vec::new());
    let walk = program::walk(memory, base, state, &mut candidates, &mut rows, &mut names);
    line!(out, "programs", walk.outcome);
    for r in &rows[..count_of(walk.outcome)] {
        line!(out, "program", r.id, r.owner, r.province, r.active_project, r.scientist, r.unread_rewards, text(&names, r.building_start, r.building_len), r.assignments_known, r.details_known);
        for bytes in names[r.assignments_start..r.assignments_start + r.assignments_count as usize * program::ASSIGNMENT_BYTES].chunks_exact(program::ASSIGNMENT_BYTES) {
            line!(out, "assignment", program::Assignment { scientist: u64::from_le_bytes(bytes[..8].try_into().unwrap()), target: i32::from_le_bytes(bytes[8..12].try_into().unwrap()), current: i32::from_le_bytes(bytes[12..16].try_into().unwrap()), timed: bytes[16] });
        }
        for bytes in names[r.details_start..r.details_start + r.details_count as usize * program_details::BYTES].chunks_exact(program_details::BYTES) { line!(out, "operand", program_details::Operand::decode(bytes)) }
    }

    let mut rows = Vec::new();
    let outcome = breakthrough::walk(memory, base, state, &mut rows);
    line!(out, "breakthroughs", outcome);
    for r in &rows[..count_of(outcome)] { line!(out, "breakthrough", r) }
    let mut rows = Vec::new();
    let outcome = special_facility_flags::walk(memory, base, state, &mut rows);
    line!(out, "facility flags", outcome);
    for r in &rows[..count_of(outcome)] { line!(out, "facility flag", r) }

    let (mut rows, mut found) = (Vec::new(), Vec::new());
    let outcomes = project::walk_with_history_selected(memory, base, state, Buffer::Growing(&mut rows), Buffer::Growing(&mut found), &mut |_| true);
    project_lines(out, "project", outcomes, &rows, &found);
    for (i, r) in rows[..count_of(outcomes.0)].iter().enumerate() {
        let pending = read::<u64>(memory, r.source_pointer + project::PENDING_REWARD).unwrap_or(0) as usize;
        if pending != 0 { line!(out, "reward", pending, project::pending_reward_ordinal(memory, base, r.source_pointer, pending)) }
        if i % 20 == 0 { line!(out, "no reward", project::pending_reward_ordinal(memory, base, r.source_pointer, 12_345)) }
    }
    let (mut rows, mut found) = (Vec::new(), Vec::new());
    let outcomes = project::walk_with_history_selected(memory, base, state, Buffer::Growing(&mut rows), Buffer::Growing(&mut found), &mut |id| id % 3 == 0);
    project_lines(out, "some project", outcomes, &rows, &found);
    let some = &every[every.len().min(10)..every.len().min(40)];
    let (mut rows, mut found) = (Vec::new(), Vec::new());
    let outcomes = project::walk_with_history_countries(memory, base, state, some, Buffer::Growing(&mut rows), Buffer::Growing(&mut found));
    project_lines(out, "project of some", outcomes, &rows, &found);
    let (mut rows, mut found) = (Vec::new(), Vec::new());
    let report = project::walk_partition(memory, base, state, Buffer::Growing(&mut rows), Buffer::Growing(&mut found), &mut |id| id % 2 == 0);
    line!(out, "part", report.census_error);
    project_lines(out, "project of a part", report.outcomes, &rows, &found);
    let (mut rows, mut found) = (Vec::new(), Vec::new());
    let report = project::walk_partition_countries(memory, base, state, some, Buffer::Growing(&mut rows), Buffer::Growing(&mut found));
    line!(out, "part", report.census_error);
    project_lines(out, "project of a part of some", report.outcomes, &rows, &found);
}


pub fn occupation<M: Memory>(memory: &M, base: usize, state: usize, every: &[Country], out: &mut String) {
    let (mut settings, mut laws, mut group_laws, mut garrisons, mut manpower, mut reserve, mut names, mut equipment, mut occupied) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let walk = occupation::walk_with_occupied_buffer(memory, base, state, occupation::BuffersBuffer {
        settings: Buffer::Growing(&mut settings), laws: Buffer::Growing(&mut laws), group_laws: Buffer::Growing(&mut group_laws), garrisons: Buffer::Growing(&mut garrisons), manpower: Buffer::Growing(&mut manpower),
        reserve_manpower: Buffer::Growing(&mut reserve), names: Buffer::Growing(&mut names), equipment: Buffer::Growing(&mut equipment),
    }, Buffer::Growing(&mut occupied));
    line!(out, "occupation", walk.settings, walk.laws, walk.group_laws, walk.garrisons, walk.manpower, walk.reserve_manpower, walk.fallback_law.map(|(start, len)| text(&names, start, len)));
    for r in &settings[..count_of(walk.settings)] { line!(out, "rule", r, text(&names, r.law_start, r.law_len), r.occupied.map(|span| Every(&occupied[span.start..span.start + span.count]))) }
    for r in &laws[..count_of(walk.laws)] { line!(out, "law", r, text(&names, r.name_start, r.name_len)) }
    for r in &group_laws[..count_of(walk.group_laws)] { line!(out, "group law", r, text(&names, r.name_start, r.name_len)) }
    for r in &garrisons[..count_of(walk.garrisons)] { line!(out, "garrison", r, r.equipment.map(|(start, count)| Every(&equipment[start..start + count]))) }
    for r in &manpower[..count_of(walk.manpower)] { line!(out, "garrison manpower", r) }
    for r in &reserve[..count_of(walk.reserve_manpower)] { line!(out, "reserve manpower", r) }

    let Ok(reader) = ccountry::Reader::new(memory, base, state) else { return };
    for &country in every {
        let mut rows = Vec::new();
        let visited = occupation::visit_template_selections(memory, base, country, &reader, |row| { rows.push(row); Ok(()) });
        line!(out, "garrison templates", occupation::template_priority(memory, base, country.pointer), done(visited));
        if visited.is_ok() { for r in &rows { line!(out, "garrison template", r) } }
    }
    let Some(states) = Array::read(memory, state + cgame_state::STATES, 8) else { return };
    for id in 1..states.count.min(3_000) {
        let Some(pointer) = states.element(id, 8).and_then(|at| read::<u64>(memory, at)).filter(|&at| at != 0) else { continue };
        let source = cstate::Source { pointer: pointer as usize, id };
        let row = cresistance::read_state(memory, base, source.pointer, id);
        line!(out, "resistance", hover::read_inputs(memory, base, state, source));
        match row {
            Err(why) => line!(out, "resistance row", Err::<u8, _>(why)),
            Ok(row) => line!(out, "resistance icons", row, map_icons::read_inputs(memory, base, state, source, row)),
        }
    }
    for site in &changes::SITES { line!(out, "resistance site", Text(site.name.as_bytes()), site.rva.0, site.receiver as u32) }
}


struct Asked { keep: bool, heard: Vec<(usize, Vec<u8>)>, was_read: bool }
impl advisor_tokens::TokenCarry for Asked {
    fn plan(&mut self, manager: usize, header: &[u8; advisor_tokens::HEADER]) -> Option<(usize, usize)> {
        self.heard.push((manager, header.to_vec()));
        self.keep.then(|| (u32::from_le_bytes(header[advisor_tokens::COUNT..advisor_tokens::COUNT + 4].try_into().unwrap()) as usize, 0))
    }
    fn carry(&mut self, _rows: &mut [advisor_tokens::Row], _bytes: &mut [u8]) { self.was_read = false }
    fn read(&mut self, _rows: &[advisor_tokens::Row], _bytes: &[u8]) {}
}

#[derive(Default)]
struct Inputs { traits: Vec<inputs::TraitRow>, values: Vec<inputs::Trait>, operatives: Vec<inputs::OperativeRow>, definitions: Vec<u32>, bytes: Vec<u8> }
impl Inputs {
    fn buffers(&mut self) -> inputs::Buffers<'_> { inputs::Buffers { traits: &mut self.traits, trait_values: &mut self.values, operatives: &mut self.operatives, definitions: &mut self.definitions, bytes: &mut self.bytes } }
    fn lines(&self, out: &mut String, tag: &str, walk: inputs::Walk) {
        line!(out, tag, walk.traits, walk.operatives);
        for r in &self.traits[..count_of(walk.traits)] { line!(out, "traits", r, Every(&self.values[r.start..r.start + r.len])) }
        for r in &self.operatives[..count_of(walk.operatives)] { operative_line(out, "operative", r, &self.definitions[r.start..r.start + r.len], &self.bytes) }
    }
}
fn operative_line(out: &mut String, tag: &str, r: &inputs::OperativeRow, definitions: &[u32], bytes: &[u8]) {
    line!(out, tag, r, Every(definitions), r.name.map(|(start, len)| text(bytes, start, len)), r.codename.map(|names| text(bytes, names.group.0, names.group.1)));
}

fn header<M: Memory>(memory: &M, at: usize) -> Option<[u8; 16]> { read::<[u8; 16]>(memory, at) }

pub fn characters<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let (mut rows, mut bytes) = (Vec::new(), Vec::new());
    let walk = advisor_tokens::walk(memory, base, state, &mut rows, &mut bytes);
    line!(out, "tokens", walk.outcome);
    for r in &rows[..count_of(walk.outcome)] { line!(out, "token", r.start, r.len, text(&bytes, r.start, r.len)) }
    for keep in [true, false] {
        let mut asked = Asked { keep, heard: Vec::new(), was_read: true };
        let walk = advisor_tokens::walk_carried(memory, base, state, &mut Vec::new(), &mut Vec::new(), &mut asked);
        line!(out, "tokens asked", if asked.was_read { walk.outcome } else { Outcome::Rows { len: 0 } }, asked.was_read, asked.heard.len());
        for (manager, header) in &asked.heard { line!(out, "tokens heard", manager, Text(header)) }
    }

    let mut all = Inputs::default();
    let walk = inputs::walk(memory, base, state, all.buffers());
    all.lines(out, "inputs of characters", walk);
    let kept: &[inputs::TraitRow] = &all.traits[..count_of(walk.traits)];

    let mut entries = Vec::new();
    let _ = ccharacter::manager::visit(memory, base, state, |entry| { entries.push(entry); Ok(()) });
    let mut occupants = Vec::new();
    for entry in &entries {
        let Some(leaders) = header(memory, entry.pointer + ccharacter::LEADER_MAP_HEAD) else { continue };
        let Some(advisors) = header(memory, entry.pointer + ccharacter::ADVISOR_MAP_HEAD) else { continue };
        let Some(scientist) = read::<u64>(memory, entry.pointer + ccharacter::SCIENTIST) else { continue };
        let Some(operative) = read::<u64>(memory, entry.pointer + ccharacter::OPERATIVE) else { continue };
        occupants.push(inputs::Occupant { pointer: entry.pointer, character: entry.id, leaders, advisors, scientist, operative });
    }
    let mut held: Vec<Option<(inputs::OperativeRow, Vec<u32>, Vec<u8>)>> = Vec::new();
    for pass in ["read", "carried"] {
        let mut some = Inputs::default();
        let mut walk = inputs::CensusWalk::new(some.buffers());
        let mut at = 0;
        for (i, occupant) in occupants.iter().enumerate() {
            let first = at;
            while at < kept.len() && kept[at].character == occupant.character { at += 1 }
            let roles = kept[first..at].iter().filter(|row| row.role != inputs::Role::Scientist).count();
            let from = walk.stored();
            if i % 3 == 1 && at != first { walk.carry(&kept[first..first + roles], &all.values) } else {
                let mut sentinels = [0; 2 * inputs::MAP_SENTINEL];
                walk.sentinels(memory, &[occupant.leaders, occupant.advisors], &mut sentinels);
                let (leaders, advisors) = sentinels.split_at(inputs::MAP_SENTINEL);
                walk.roles(memory, base, occupant, [leaders.try_into().unwrap(), advisors.try_into().unwrap()]);
            }
            walk.scientist(memory, base, occupant);
            if i % 50 == 0 && walk.traits_complete() { let (rows, _) = walk.stored_since(from); line!(out, "since", from, Every(rows)) }
            if occupant.operative == 0 { continue }
            if pass == "read" {
                let before = walk.operatives_stored();
                walk.operative(memory, base, occupant);
                let mut text = Vec::new();
                held.push(if walk.operatives_stored() == before { None } else { walk.last_operative(&mut text).map(|(row, definitions)| (row, definitions.to_vec())).map(|(row, definitions)| (row, definitions, text)) });
                if let Some(Some((row, definitions, text))) = held.last() { operative_line(out, "held", row, definitions, text) }
            } else if !held.is_empty() {
                match held.remove(0) {
                    Some((row, definitions, text)) if row.name_reason.is_none() && row.codename_reason.is_none() => walk.carry_operative(&row, &definitions, &text),
                    _ => walk.operative(memory, base, occupant),
                }
            }
        }
        let walk = walk.finish();
        some.lines(out, pass, walk);
    }

    for injury in [true, false] {
        let (mut scientists, mut skills, mut names) = (Vec::new(), Vec::new(), Vec::new());
        let walk = scientist_roster::walk_with_injury(memory, base, state, &mut scientist_roster::Buffers { scientists: &mut scientists, skills: &mut skills, names: &mut names }, injury);
        line!(out, "scientists", walk.scientists);
        for r in &scientists[..count_of(walk.scientists)] { line!(out, "scientist", r, r.template_origin.map(|(start, len, _)| text(&names, start, len))) }
        for r in &skills[..count_of(walk.skills)] { line!(out, "skill", r) }
    }
    for entry in &entries {
        let handle = read::<u64>(memory, entry.pointer + ccharacter::UNIT_LEADER).unwrap_or(0);
        if handle == 0 { continue }
        let Ok(Some(leader)) = creference_registry::resolve(memory, base, handle) else { continue };
        let (mut names, mut used) = (Vec::new(), 0);
        let seen = unit_leader_visibility::visibility(memory, base, leader, entry.pointer, &mut Buffer::Growing(&mut names), &mut used);
        line!(out, "commander", handle, seen, Text(&names[..if seen.is_ok() { used } else { 0 }]));
    }
    for site in &ccharacter_portraits::MUTATIONS { line!(out, "portrait site", Text(site.name.as_bytes()), site.rva.0) }
}


pub fn visibility<M: Memory>(memory: &M, base: usize, state: usize, armies: &[(DivisionSource, u32)], out: &mut String) {
    let mut rows = Vec::new();
    let (outcome, _) = visibility_inputs::countries(memory, base, state, &mut rows);
    line!(out, "country sight", outcome);
    for r in &rows[..count_of(outcome)] { line!(out, "country sight", r) }
    let mut rows = Vec::new();
    let (outcome, _) = visibility_inputs::countries_buffer_with(memory, base, state, Buffer::Growing(&mut rows), &mut |country, list| {
        let own = modifier_accumulator::lookup_at(memory, list, visibility_inputs::UNIT_MODIFIER)?;
        Ok(Value { raw: own.raw + 1_000, present: country.id % 2 == 0 })
    });
    line!(out, "asked sight", outcome);
    for r in &rows[..count_of(outcome)] { line!(out, "asked sight", r) }
    let (mut rows, mut slots) = (Vec::new(), None);
    let outcome = visibility_inputs::states_buffer_extent(memory, base, state, Buffer::Growing(&mut rows), &mut slots);
    line!(out, "state sight", outcome, slots);
    for r in &rows[..count_of(outcome)] { line!(out, "state sight", r) }
    line!(out, "switches", visibility_inputs::dlc_mask(memory, base), visibility_inputs::human_ai(memory, base), visibility_inputs::instant_decisions(memory, base));

    let seen = |out: &mut String, tag: &str, outcome: Outcome, rows: &[unit_viewer_entry::Row]| {
        line!(out, tag, outcome);
        if count_of(outcome) == 0 { return }
        let rows = &rows[..count_of(outcome)];
        line!(out, tag, digest(rows, |r, to| { to.extend(r.unit.to_le_bytes()); to.extend(r.ordinal.to_le_bytes()); to.extend(r.viewer.to_le_bytes()); to.push(r.level as u8) }));
        for r in rows.iter().step_by(100) { line!(out, tag, r) }
    };
    let mut rows = Vec::new();
    let outcome = unit_viewer_entry::walk(memory, base, state, &mut rows);
    seen(out, "seen", outcome, &rows);
    let mut entries: Vec<_> = armies.iter().map(|(source, slot)| unit_viewer_entry::DivisionSource { pointer: source.pointer, canonical: *slot }).collect();
    for turn in 0..5 {
        if turn == 1 && entries.len() > 1 { entries.pop(); }
        if turn == 2 && entries.len() > 1 { let last = entries.len() - 1; entries.swap(0, last) }
        let mut rows = Vec::new();
        let divisions = unit_viewer_entry::DivisionSources { entries: &entries, outcome: match turn { 3 => Outcome::Unavailable { reason: "no divisions" }, 4 => Outcome::Rows { len: entries.len() + 1 }, _ => Outcome::Rows { len: entries.len() } } };
        let outcome = unit_viewer_entry::walk_with_divisions_buffer(memory, base, state, Buffer::Growing(&mut rows), Some(divisions));
        seen(out, "seen with", outcome, &rows);
    }

    let (mut rows, mut tokens) = (Vec::new(), Vec::new());
    let walk = cplayer_status_cache::walk(memory, base, state, &mut rows, &mut tokens, &mut TypeTokens::empty());
    match walk.outcome {
        Outcome::Rows { .. } => line!(out, "player", rows[0].country, Every(&tokens[..rows[0].allowed_len])),
        other => line!(out, "player", other),
    }
}
