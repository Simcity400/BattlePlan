use crate::table_capture::{grow_capacity, grow_vec};
use engine_allocation::{copy_vec, default_vec, filled, owned_vec};
use engine_fuel::fuel_demand as native;
use engine_native_memory::{Memory, walk::Outcome};
use engine_native::corders_group as group;
use replay_data::{rows, rows::Recorded};
use std::{collections::HashSet, io, mem::size_of};

const N: usize = 12;
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    pub rows: [usize; N],
}

collector_primitives::capacity_max!(Capacities { rows });
impl Capacities {
    pub fn raise(&mut self, rows: [usize; N]) {
        for (available, required) in self.rows.iter_mut().zip(rows) {
            crate::country_scale::raise(available, required);
        }
    }
    pub fn raise_for_countries(&mut self, slots: usize) {
        crate::country_scale::raise(&mut self.rows[0], slots);
    }
}

pub struct Captured {
    countries: Vec<native::Country>,
    divisions: Vec<native::CachedUnit>,
    fleets: Vec<native::Fleet>,
    tasks: Vec<native::CachedUnit>,
    sites: Vec<native::Site>,
    wings: Vec<native::Wing>,
    weather: Vec<native::Weather>,
    contexts: Vec<native::Context>,
    context_slots: Vec<usize>,
    names: Vec<u8>,
    roots: Vec<group::Root>,
    groups: Vec<group::GroupRow>,
    members: Vec<group::MemberRow>,
    children: Vec<group::ChildRow>,
    scratch: Vec<group::RosterEntry>,
    group_names: Vec<native::Name>,
    group_countries: Vec<Option<u32>>,
    group_owner_reason: Option<&'static str>,
    lengths: [usize; N],
    required: [usize; N],
    root_outcome: Option<Outcome>,
    group_outcomes: Option<[Outcome; 3]>,
    hour: Option<i32>,
    reason: Option<&'static str>,
    navy_reason: Option<&'static str>,
    daily_released: bool,
    last_capacity: Capacities,
}
impl Captured {
    pub fn with_capacities(capacity: &Capacities) -> Self {
        let [
            countries,
            divisions,
            fleets,
            tasks,
            sites,
            wings,
            weather,
            contexts,
            names,
            groups,
            members,
            children,
        ] = capacity.rows;
        Self {
            countries: owned_vec(default_vec(countries)),
            divisions: owned_vec(default_vec(divisions)),
            fleets: owned_vec(default_vec(fleets)),
            tasks: owned_vec(default_vec(tasks)),
            sites: owned_vec(default_vec(sites)),
            wings: owned_vec(default_vec(wings)),
            weather: owned_vec(default_vec(weather)),
            contexts: owned_vec(default_vec(contexts)),
            context_slots: owned_vec(context_slots(contexts).and_then(|slots| filled(slots, 0))),
            names: owned_vec(filled(names, 0)),
            roots: owned_vec(default_vec(groups)),
            groups: owned_vec(default_vec(groups)),
            members: owned_vec(default_vec(members)),
            children: owned_vec(default_vec(children)),
            scratch: owned_vec(default_vec(groups)),
            group_names: owned_vec(default_vec(groups)),
            group_countries: owned_vec(filled(groups, None)),
            group_owner_reason: None,
            lengths: [0; N],
            required: [0; N],
            root_outcome: None,
            group_outcomes: None,
            hour: None,
            reason: None,
            navy_reason: None,
            daily_released: false,
            last_capacity: *capacity,
        }
    }
    pub fn reset(&mut self) {
        self.lengths = [0; N];
        self.required = [0; N];
        self.root_outcome = None;
        self.group_outcomes = None;
        self.hour = None;
        self.reason = None;
        self.navy_reason = None;
        self.group_owner_reason = None;
    }
    pub fn fail_capture(&mut self, hour: i32, reason: &'static str) {
        self.reset();
        self.hour = Some(hour);
        self.reason = Some(reason);
    }
    pub fn allocated_bytes(&self) -> usize {
        self.countries.capacity() * size_of::<native::Country>()
            + self.divisions.capacity() * size_of::<native::CachedUnit>()
            + self.fleets.capacity() * size_of::<native::Fleet>()
            + self.tasks.capacity() * size_of::<native::CachedUnit>()
            + self.sites.capacity() * size_of::<native::Site>()
            + self.wings.capacity() * size_of::<native::Wing>()
            + self.weather.capacity() * size_of::<native::Weather>()
            + self.contexts.capacity() * size_of::<native::Context>()
            + self.context_slots.capacity() * size_of::<usize>()
            + self.names.capacity()
            + self.roots.capacity() * size_of::<group::Root>()
            + self.groups.capacity() * size_of::<group::GroupRow>()
            + self.members.capacity() * size_of::<group::MemberRow>()
            + self.children.capacity() * size_of::<group::ChildRow>()
            + self.scratch.capacity() * size_of::<group::RosterEntry>()
            + self.group_names.capacity() * size_of::<native::Name>()
            + self.group_countries.capacity() * size_of::<Option<u32>>()
    }
    pub fn release_daily(&mut self) {
        let current = [
            self.countries.len(),
            self.divisions.len(),
            self.fleets.len(),
            self.tasks.len(),
            self.sites.len(),
            self.wings.len(),
            self.weather.len(),
            self.contexts.len(),
            self.names.len(),
            self.groups.len(),
            self.members.len(),
            self.children.len(),
        ];
        for (saved, len) in self.last_capacity.rows.iter_mut().zip(current) {
            *saved = (*saved).max(len);
        }
        self.countries = Vec::new();
        self.divisions = Vec::new();
        self.fleets = Vec::new();
        self.tasks = Vec::new();
        self.sites = Vec::new();
        self.wings = Vec::new();
        self.weather = Vec::new();
        self.contexts = Vec::new();
        self.context_slots = Vec::new();
        self.names = Vec::new();
        self.roots = Vec::new();
        self.groups = Vec::new();
        self.members = Vec::new();
        self.children = Vec::new();
        self.scratch = Vec::new();
        self.group_names = Vec::new();
        self.group_countries = Vec::new();
        self.daily_released = true;
    }
    fn allocate_rows(&mut self, rows: [usize; N]) {
        let [
            countries,
            divisions,
            fleets,
            tasks,
            sites,
            wings,
            weather,
            contexts,
            names,
            groups,
            members,
            children,
        ] = rows;
        grow_vec(&mut self.countries, countries);
        grow_vec(&mut self.divisions, divisions);
        grow_vec(&mut self.fleets, fleets);
        grow_vec(&mut self.tasks, tasks);
        grow_vec(&mut self.sites, sites);
        grow_vec(&mut self.wings, wings);
        grow_vec(&mut self.weather, weather);
        grow_vec(&mut self.contexts, contexts);
        match context_slots(contexts) {
            Ok(slots) => {
                grow_vec(&mut self.context_slots, slots);
            }
            Err(error) => {
                let _ = owned_vec::<usize>(Err(error));
            }
        }
        grow_vec(&mut self.names, names);
        grow_vec(&mut self.roots, groups);
        grow_vec(&mut self.groups, groups);
        grow_vec(&mut self.members, members);
        grow_vec(&mut self.children, children);
        grow_vec(&mut self.scratch, groups);
        grow_vec(&mut self.group_names, groups);
        grow_vec(&mut self.group_countries, groups);
    }
    pub fn rehydrate_daily(&mut self) {
        if self.daily_released {
            self.daily_released = false;
            self.allocate_rows(self.last_capacity.rows);
        }
    }
    pub fn grow(&mut self, capacity: &mut Capacities) {
        for (available, required) in capacity.rows.iter_mut().zip(self.required) {
            grow_capacity(available, required);
        }
        self.last_capacity = *capacity;
        if self.daily_released {
            return;
        }
        self.allocate_rows(capacity.rows);
    }
    pub fn capture(&mut self, memory: &impl Memory, base: usize, state: usize, hour: i32) {
        self.capture_buffers(memory, base, state, hour);
    }
    pub fn capture_partitioned(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        hour: i32,
        lanes: usize,
        mut run: impl FnMut(Vec<FuelWork>) -> Result<Vec<FuelWork>, &'static str>,
    ) {
        if lanes <= 1 {
            self.capture_buffers(memory, base, state, hour);
            return;
        }
        let count = match engine_native::ccountry::Reader::new(memory, base, state) {
            Ok(reader) => reader.count(),
            Err(reason) => {
                self.fail_capture(hour, reason);
                return;
            }
        };
        if count <= 2 {
            self.capture_buffers(memory, base, state, hour);
            return;
        }
        let country_lanes = lanes.saturating_sub(2).clamp(1, 6).min((count - 1) as usize);
        let prepared = engine_allocation::advisory(|| {
            let mut works = engine_allocation::vec(country_lanes + 2).ok()?;
            let mut buckets = engine_allocation::vec(country_lanes).ok()?;
            let total_slots = (count - 1) as usize;
            let width = total_slots.div_ceil(country_lanes);
            for ordinal in 0..country_lanes {
                let start = 1 + ordinal * width;
                let end = (start + width).min(count as usize);
                let mut bucket = engine_allocation::vec(end.saturating_sub(start)).ok()?;
                for slot in start..end {
                    bucket.push(slot as u32);
                }
                buckets.push(bucket);
            }
            for (ordinal, slots) in buckets.into_iter().enumerate() {
                works.push(FuelWork::Countries(FuelCountriesPart::new(ordinal, slots)));
            }
            works.push(FuelWork::Navy(FuelNavyPart::default()));
            works.push(FuelWork::Topology(FuelTopologyPart::default()));
            Some(works)
        });
        let Some(works) = prepared else {
            self.capture_buffers(memory, base, state, hour);
            return;
        };
        let returned = match run(works) {
            Ok(returned) => returned,
            Err(reason) => {
                self.fail_capture(hour, reason);
                return;
            }
        };
        self.reset();
        self.rehydrate_daily();
        self.hour = Some(hour);
        if let Err(reason) = self.merge_partitioned(returned) {
            self.reason = Some(reason);
        }
    }
    fn merge_partitioned(&mut self, returned: Vec<FuelWork>) -> Result<(), &'static str> {
        let mut country_parts = Vec::new();
        let mut navy_part = None;
        let mut topo_part = None;
        for work in returned {
            match work {
                FuelWork::Countries(part) => {
                    engine_allocation::reserve(&mut country_parts, 1)
                        .map_err(|_| "fuel demand merge allocation failed")?;
                    country_parts.push(part);
                }
                FuelWork::Navy(part) => navy_part = Some(part),
                FuelWork::Topology(part) => topo_part = Some(part),
            }
        }
        country_parts.sort_unstable_by_key(|p| p.ordinal);
        for part in &country_parts {
            if let Some(reason) = part.reason {
                return Err(reason);
            }
        }
        let Some(navy) = navy_part else {
            return Err("fuel demand navy worker missing");
        };
        if let Some(reason) = navy.reason {
            return Err(reason);
        }
        let Some(topo) = topo_part else {
            return Err("fuel demand topology worker missing");
        };
        if let Some(reason) = topo.reason {
            return Err(reason);
        }

        let total_countries: usize = country_parts.iter().map(|p| p.countries_len).sum();
        let total_divisions: usize = country_parts.iter().map(|p| p.divisions_len).sum();
        let total_sites: usize = country_parts.iter().map(|p| p.sites_len).sum();
        let total_wings: usize = country_parts.iter().map(|p| p.wings_len).sum();
        let total_part_contexts: usize = country_parts.iter().map(|p| p.contexts_len).sum();
        let total_names: usize = country_parts.iter().map(|p| p.name_len).sum::<usize>()
            + navy.name_len
            + topo.name_len;

        grow_vec(&mut self.countries, total_countries);
        grow_vec(&mut self.divisions, total_divisions);
        grow_vec(&mut self.sites, total_sites);
        grow_vec(&mut self.wings, total_wings);
        grow_vec(&mut self.contexts, total_part_contexts);
        grow_vec(&mut self.fleets, navy.fleets_len);
        grow_vec(&mut self.tasks, navy.tasks_len);
        grow_vec(&mut self.names, total_names);
        if self.countries.len() < total_countries
            || self.divisions.len() < total_divisions
            || self.sites.len() < total_sites
            || self.wings.len() < total_wings
            || self.contexts.len() < total_part_contexts
            || self.fleets.len() < navy.fleets_len
            || self.tasks.len() < navy.tasks_len
            || self.names.len() < total_names
        {
            return Err("fuel demand merge arena capacity exceeded");
        }

        let mut name_len = 0usize;
        let mut part_name_offsets = engine_allocation::vec(country_parts.len())
            .map_err(|_| "fuel demand merge allocation failed")?;
        let mut part_ctx_maps = engine_allocation::vec(country_parts.len())
            .map_err(|_| "fuel demand merge allocation failed")?;
        let mut ctx_by_ptr = std::collections::HashMap::<usize, usize>::new();
        engine_allocation::reserve_map(&mut ctx_by_ptr, total_part_contexts)
            .map_err(|_| "fuel demand context merge allocation failed")?;
        let mut contexts_len = 0usize;

        for part in &country_parts {
            part_name_offsets.push(name_len);
            self.names[name_len..name_len + part.name_len]
                .copy_from_slice(&part.names[..part.name_len]);
            name_len += part.name_len;

            let mut map = engine_allocation::vec(part.contexts_len)
                .map_err(|_| "fuel demand context merge allocation failed")?;
            for ctx in &part.contexts[..part.contexts_len] {
                let global_idx = if let Some(&existing) = ctx_by_ptr.get(&ctx.pointer)
                    && self.contexts[existing] == *ctx
                {
                    existing
                } else {
                    let idx = contexts_len;
                    self.contexts[idx] = *ctx;
                    contexts_len += 1;
                    if ctx.reason.is_none() {
                        ctx_by_ptr.insert(ctx.pointer, idx);
                    }
                    idx
                };
                map.push(global_idx);
            }
            part_ctx_maps.push(map);
        }

        let rebase_name = |mut n: native::Name, offset: usize| -> native::Name {
            if let Some(span) = &mut n.bytes {
                span.start += offset;
            }
            n
        };

        let mut order = engine_allocation::vec(total_countries)
            .map_err(|_| "fuel demand merge allocation failed")?;
        for (part_idx, part) in country_parts.iter().enumerate() {
            for (c_idx, &slot) in part.slot_indices[..part.countries_len].iter().enumerate() {
                order.push((slot, part_idx, c_idx));
            }
        }
        order.sort_unstable_by_key(|&(slot, _, _)| slot);

        let mut out_countries = 0usize;
        let mut out_divisions = 0usize;
        let mut out_sites = 0usize;
        let mut out_wings = 0usize;

        for (_, part_idx, c_idx) in order {
            let part = &country_parts[part_idx];
            let name_off = part_name_offsets[part_idx];
            let ctx_map = &part_ctx_maps[part_idx];
            let mut country = part.countries[c_idx];

            let div_start = out_divisions;
            for div in &part.divisions[country.divisions.start..country.divisions.start + country.divisions.len] {
                let mut d = *div;
                d.name = rebase_name(d.name, name_off);
                self.divisions[out_divisions] = d;
                out_divisions += 1;
            }
            country.divisions = native::Span {
                start: div_start,
                len: out_divisions - div_start,
            };

            let site_start = out_sites;
            for site in &part.sites[country.sites.start..country.sites.start + country.sites.len] {
                let mut s = *site;
                let wing_start = out_wings;
                for wing in &part.wings[s.wings.start..s.wings.start + s.wings.len] {
                    let mut w = *wing;
                    w.name = rebase_name(w.name, name_off);
                    w.context = w.context.map(|idx| ctx_map[idx]);
                    self.wings[out_wings] = w;
                    out_wings += 1;
                }
                s.wings = native::Span {
                    start: wing_start,
                    len: out_wings - wing_start,
                };
                self.sites[out_sites] = s;
                out_sites += 1;
            }
            country.sites = native::Span {
                start: site_start,
                len: out_sites - site_start,
            };

            self.countries[out_countries] = country;
            out_countries += 1;
        }

        let navy_name_off = name_len;
        self.names[name_len..name_len + navy.name_len]
            .copy_from_slice(&navy.names[..navy.name_len]);
        name_len += navy.name_len;
        for (i, fleet) in navy.fleets[..navy.fleets_len].iter().enumerate() {
            let mut f = *fleet;
            f.name = rebase_name(f.name, navy_name_off);
            self.fleets[i] = f;
        }
        for (i, task) in navy.tasks[..navy.tasks_len].iter().enumerate() {
            let mut t = *task;
            t.name = rebase_name(t.name, navy_name_off);
            self.tasks[i] = t;
        }
        self.navy_reason = navy.navy_reason;

        let topo_name_off = name_len;
        self.names[name_len..name_len + topo.name_len]
            .copy_from_slice(&topo.names[..topo.name_len]);
        name_len += topo.name_len;

        let mut topo_group_names = topo.group_names;
        let groups_len = topo.group_outcomes.map_or(0, |v| v[0].len());
        let name_limit = groups_len.min(topo_group_names.len());
        for gn in &mut topo_group_names[..name_limit] {
            *gn = rebase_name(*gn, topo_name_off);
        }
        self.roots = topo.roots;
        self.groups = topo.groups;
        self.members = topo.members;
        self.children = topo.children;
        self.scratch = topo.scratch;
        self.group_names = topo_group_names;
        self.group_countries = topo.group_countries;
        self.root_outcome = topo.roots_outcome;
        self.group_outcomes = topo.group_outcomes;
        self.group_owner_reason = topo.group_owner_reason;

        self.lengths = [
            out_countries,
            out_divisions,
            navy.fleets_len,
            navy.tasks_len,
            out_sites,
            out_wings,
            0,
            contexts_len,
            name_len,
            topo.group_outcomes.map_or(0, |values| values[0].len()),
            topo.group_outcomes.map_or(0, |values| values[1].len()),
            topo.group_outcomes.map_or(0, |values| values[2].len()),
        ];
        self.required = [
            out_countries,
            out_divisions,
            navy.fleets_len,
            navy.tasks_len,
            out_sites,
            out_wings,
            0,
            contexts_len,
            name_len,
            topo.roots_outcome
                .map_or(0, demand)
                .max(topo.group_outcomes.map_or(0, |values| demand(values[0]))),
            topo.group_outcomes.map_or(0, |values| demand(values[1])),
            topo.group_outcomes.map_or(0, |values| demand(values[2])),
        ];
        Ok(())
    }
    fn capture_buffers(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        hour: i32,
    ) {
        self.reset();
        self.rehydrate_daily();
        self.hour = Some(hour);
        self.context_slots.fill(0);
        let mut out = native::Buffers {
            countries: rows(&mut self.countries),
            divisions: rows(&mut self.divisions),
            fleets: rows(&mut self.fleets),
            tasks: rows(&mut self.tasks),
            sites: rows(&mut self.sites),
            wings: rows(&mut self.wings),
            weather: rows(&mut self.weather),
            contexts: rows(&mut self.contexts),
            context_slots: engine_native_memory::walk::Buffer::Growing(&mut self.context_slots),
            names: engine_native_memory::walk::Buffer::Growing(&mut self.names),
            name_len: 0,
            name_required: 0,
            roots: engine_native_memory::walk::Buffer::Growing(&mut self.roots),
            groups: engine_native_memory::walk::Buffer::Growing(&mut self.groups),
            members: engine_native_memory::walk::Buffer::Growing(&mut self.members),
            children: engine_native_memory::walk::Buffer::Growing(&mut self.children),
            roster_scratch: engine_native_memory::walk::Buffer::Growing(&mut self.scratch),
            group_names: engine_native_memory::walk::Buffer::Growing(&mut self.group_names),
            group_countries: engine_native_memory::walk::Buffer::Growing(&mut self.group_countries),
            group_owner_reason: None,
            group_outcomes: None,
            roots_outcome: None,
            navy_reason: None,
        };
        self.reason = native::capture(memory, base, state, &mut out).err();
        self.navy_reason = out.navy_reason;
        self.root_outcome = out.roots_outcome;
        self.group_outcomes = out.group_outcomes;
        self.group_owner_reason = out.group_owner_reason;
        self.lengths = [
            out.countries.len,
            out.divisions.len,
            out.fleets.len,
            out.tasks.len,
            out.sites.len,
            out.wings.len,
            out.weather.len,
            out.contexts.len,
            out.name_len,
            out.group_outcomes.map_or(0, |values| values[0].len()),
            out.group_outcomes.map_or(0, |values| values[1].len()),
            out.group_outcomes.map_or(0, |values| values[2].len()),
        ];
        self.required = [
            out.countries.required,
            out.divisions.required,
            out.fleets.required,
            out.tasks.required,
            out.sites.required,
            out.wings.required,
            out.weather.required,
            out.contexts.required,
            out.name_required,
            out.roots_outcome
                .map_or(0, demand)
                .max(out.group_outcomes.map_or(0, |values| demand(values[0]))),
            out.group_outcomes.map_or(0, |values| demand(values[1])),
            out.group_outcomes.map_or(0, |values| demand(values[2])),
        ];
    }

    pub fn owned(&self) -> io::Result<Vec<(u32, rows::FuelDemandRead)>> {
        let mut result = Vec::new();
        engine_allocation::reserve_exact(&mut result, self.lengths[0])?;
        let fleets = index(&self.fleets[..self.lengths[2]], |row| row.country)?;
        let tasks = index(&self.tasks[..self.lengths[3]], |row| row.country)?;
        let groups = index(&self.group_countries[..self.lengths[9]], |country| *country)?;
        let group_refs = index(&self.groups[..self.lengths[9]], |group| group.handle)?;
        let members = index(&self.members[..self.lengths[10]], |row| row.group)?;
        let children = index(&self.children[..self.lengths[11]], |row| row.group)?;
        let mut context_sums = engine_allocation::vec(self.lengths[7])?;
        for context in &self.contexts[..self.lengths[7]] {
            let sums = if context.reason.is_some() {
                None
            } else {
                Some(context.sums)
            };
            context_sums.push(sums);
        }
        let group_reason = self
            .root_outcome
            .and_then(outcome_reason)
            .or_else(|| {
                self.group_outcomes
                    .and_then(|values| values.into_iter().find_map(outcome_reason))
            })
            .or(self.group_owner_reason);
        for country in &self.countries[..self.lengths[0]] {
            let mut pack = rows::FuelDemandRead {
                hour: pack_hour(self.hour),
                country_instance: country.instance,
                reason: reason(self.reason)?,
                army_reason: reason(country.army_reason)?,
                navy_reason: reason(self.navy_reason)?,
                air_reason: reason(country.air_reason)?,
                group_reason: reason(group_reason)?,
                ..Default::default()
            };
            for row in slice(&self.divisions[..self.lengths[1]], country.divisions)? {
                push(&mut pack.divisions, self.unit(row)?)?;
            }
            for (_, index) in keyed(&fleets, country.country) {
                let fleet = &self.fleets[*index];
                let (name, name_reason) = self.name(fleet.name)?;
                push(
                    &mut pack.fleets,
                    rows::FuelDemandFleet {
                        reference: fleet.reference,
                        name,
                        name_reason,
                    },
                )?;
            }
            for (_, index) in keyed(&tasks, country.country) {
                push(&mut pack.task_forces, self.unit(&self.tasks[*index])?)?;
            }
            let mut selected = Vec::new();
            let mut seen = HashSet::new();
            let mut missing = false;
            for (_, index) in keyed(&groups, Some(country.country)) {
                select_group(
                    &group_refs,
                    self.groups[*index].handle,
                    &mut selected,
                    &mut seen,
                    &mut missing,
                )?;
            }
            for division in &pack.divisions {
                if let Some(reference) = division.group {
                    select_group(
                        &group_refs,
                        reference,
                        &mut selected,
                        &mut seen,
                        &mut missing,
                    )?;
                }
            }
            let mut next = 0;
            while next < selected.len() {
                let parent = self.groups[selected[next]].parent;
                select_group(&group_refs, parent, &mut selected, &mut seen, &mut missing)?;
                next += 1;
            }
            if missing && pack.group_reason.is_empty() {
                pack.group_reason = reason(Some(
                    "fuel demand referenced command or ancestor was not captured",
                ))?;
            }
            selected.sort_unstable();
            for index in selected {
                let group = &self.groups[index];
                let (name, name_reason) = self.name(self.group_names[index])?;
                let mut owned = rows::FuelDemandGroup {
                    reference: group.handle,
                    country: group.country,
                    parent: group.parent,
                    army_group: group.is_army_group,
                    name,
                    name_reason,
                    ..Default::default()
                };
                for (_, index) in keyed(&members, group.handle) {
                    push(&mut owned.members, self.members[*index].unit)?;
                }
                for (_, index) in keyed(&children, group.handle) {
                    push(&mut owned.children, self.children[*index].child)?;
                }
                push(&mut pack.groups, owned)?;
            }
            let mut contexts = Vec::<(usize, u32)>::new();
            for site in slice(&self.sites[..self.lengths[4]], country.sites)? {
                let mut owned = rows::FuelDemandSite {
                    list: site.list,
                    ordinal: site.ordinal,
                    base: site.base,
                    container_owner: site.container_owner,
                    capacity_raw: site.capacity,
                    demilitarized: site.demilitarized,
                    reason: reason(site.reason)?,
                    ..Default::default()
                };
                for wing in slice(&self.wings[..self.lengths[5]], site.wings)? {
                    let context = match wing.context {
                        None => None,
                        Some(index) => {
                            let existing =
                                contexts.binary_search_by_key(&index, |&(index, _)| index);
                            let mapped = match existing {
                                Ok(position) => contexts[position].1,
                                Err(position) => {
                                    let context = self.contexts[..self.lengths[7]]
                                        .get(index)
                                        .ok_or_else(|| {
                                            io::Error::other(
                                                "fuel demand context outside owned arena",
                                            )
                                        })?;
                                    let mapped = u32::try_from(pack.contexts.len())
                                        .map_err(|_| engine_allocation::oom())?;
                                    push(
                                        &mut pack.contexts,
                                        rows::FuelDemandContext {
                                            region: context.region,
                                            sums: context_sums[index].ok_or_else(|| {
                                                io::Error::other(
                                                    "fuel demand refused context was referenced",
                                                )
                                            })?,
                                        },
                                    )?;
                                    engine_allocation::reserve(&mut contexts, 1)?;
                                    contexts.insert(position, (index, mapped));
                                    mapped
                                }
                            };
                            Some(mapped)
                        }
                    };
                    let (name, name_reason) = self.name(wing.name)?;
                    push(
                        &mut owned.wings,
                        rows::FuelDemandWing {
                            reference: wing.reference,
                            owner: wing.owner,
                            country_override: wing.country_override,
                            owner_reason: reason(wing.owner_reason)?,
                            pool_ordinal: wing.pool_ordinal,
                            wing_ordinal: wing.wing_ordinal,
                            name,
                            name_reason,
                            inputs: wing.inputs,
                            context,
                            reason: reason(wing.reason)?,
                        },
                    )?;
                }
                push(&mut pack.sites, owned)?;
            }
            result.push((country.country, pack));
        }
        result.sort_unstable_by_key(|(country, _)| *country);
        Ok(result)
    }
    fn name(&self, name: native::Name) -> io::Result<(Option<Vec<u8>>, Vec<u8>)> {
        Ok((
            name.bytes
                .map(|span| copy_vec(slice(&self.names[..self.lengths[8]], span)?))
                .transpose()?,
            reason(name.reason)?,
        ))
    }
    fn unit(&self, row: &native::CachedUnit) -> io::Result<rows::FuelDemandUnit> {
        let (name, name_reason) = self.name(row.name)?;
        Ok(rows::FuelDemandUnit {
            reference: row.reference,
            parent: row.parent,
            ordinal: row.ordinal,
            owners: row.owners,
            rate_raw: row.rate,
            reason: reason(row.reason)?,
            name,
            name_reason,
            group: row.group,
            group_reason: reason(row.group_reason)?,
        })
    }
}

fn context_slots(count: usize) -> io::Result<usize> {
    if count == 0 {
        Ok(0)
    } else {
        count
            .checked_mul(2)
            .and_then(usize::checked_next_power_of_two)
            .ok_or_else(engine_allocation::oom)
    }
}
fn rows<T>(rows: &mut Vec<T>) -> native::BufferRows<'_, T> {
    native::BufferRows {
        rows: engine_native_memory::walk::Buffer::Growing(rows),
        len: 0,
        required: 0,
    }
}

pub enum FuelWork {
    Countries(FuelCountriesPart),
    Navy(FuelNavyPart),
    Topology(FuelTopologyPart),
}

impl FuelWork {
    pub fn capture(&mut self, memory: &impl Memory, base: usize, state: usize) {
        match self {
            Self::Countries(part) => part.capture(memory, base, state),
            Self::Navy(part) => part.capture(memory, base, state),
            Self::Topology(part) => part.capture(memory, base, state),
        }
    }
}

pub struct FuelCountriesPart {
    ordinal: usize,
    slots: Vec<u32>,
    slot_indices: Vec<u32>,
    countries: Vec<native::Country>,
    divisions: Vec<native::CachedUnit>,
    sites: Vec<native::Site>,
    wings: Vec<native::Wing>,
    contexts: Vec<native::Context>,
    context_slots: Vec<usize>,
    names: Vec<u8>,
    countries_len: usize,
    divisions_len: usize,
    sites_len: usize,
    wings_len: usize,
    contexts_len: usize,
    name_len: usize,
    reason: Option<&'static str>,
}

impl FuelCountriesPart {
    fn new(ordinal: usize, slots: Vec<u32>) -> Self {
        Self {
            ordinal,
            slots,
            slot_indices: Vec::new(),
            countries: Vec::new(),
            divisions: Vec::new(),
            sites: Vec::new(),
            wings: Vec::new(),
            contexts: Vec::new(),
            context_slots: Vec::new(),
            names: Vec::new(),
            countries_len: 0,
            divisions_len: 0,
            sites_len: 0,
            wings_len: 0,
            contexts_len: 0,
            name_len: 0,
            reason: None,
        }
    }

    fn capture(&mut self, memory: &impl Memory, base: usize, state: usize) {
        let mut empty_fleets = Vec::new();
        let mut empty_tasks = Vec::new();
        let mut empty_weather = Vec::new();
        let mut empty_roots = Vec::new();
        let mut empty_groups = Vec::new();
        let mut empty_members = Vec::new();
        let mut empty_children = Vec::new();
        let mut empty_scratch = Vec::new();
        let mut empty_group_names = Vec::new();
        let mut empty_group_countries = Vec::new();
        let mut out = native::Buffers {
            countries: rows(&mut self.countries),
            divisions: rows(&mut self.divisions),
            fleets: rows(&mut empty_fleets),
            tasks: rows(&mut empty_tasks),
            sites: rows(&mut self.sites),
            wings: rows(&mut self.wings),
            weather: rows(&mut empty_weather),
            contexts: rows(&mut self.contexts),
            context_slots: engine_native_memory::walk::Buffer::Growing(&mut self.context_slots),
            names: engine_native_memory::walk::Buffer::Growing(&mut self.names),
            name_len: 0,
            name_required: 0,
            roots: engine_native_memory::walk::Buffer::Growing(&mut empty_roots),
            groups: engine_native_memory::walk::Buffer::Growing(&mut empty_groups),
            members: engine_native_memory::walk::Buffer::Growing(&mut empty_members),
            children: engine_native_memory::walk::Buffer::Growing(&mut empty_children),
            roster_scratch: engine_native_memory::walk::Buffer::Growing(&mut empty_scratch),
            group_names: engine_native_memory::walk::Buffer::Growing(&mut empty_group_names),
            group_countries: engine_native_memory::walk::Buffer::Growing(
                &mut empty_group_countries,
            ),
            group_owner_reason: None,
            group_outcomes: None,
            roots_outcome: None,
            navy_reason: None,
        };
        self.reason = native::capture_countries(
            memory,
            base,
            state,
            &self.slots,
            &mut self.slot_indices,
            &mut out,
        )
        .err();
        self.countries_len = out.countries.len;
        self.divisions_len = out.divisions.len;
        self.sites_len = out.sites.len;
        self.wings_len = out.wings.len;
        self.contexts_len = out.contexts.len;
        self.name_len = out.name_len;
    }
}

#[derive(Default)]
pub struct FuelNavyPart {
    fleets: Vec<native::Fleet>,
    tasks: Vec<native::CachedUnit>,
    names: Vec<u8>,
    fleets_len: usize,
    tasks_len: usize,
    name_len: usize,
    reason: Option<&'static str>,
    navy_reason: Option<&'static str>,
}

impl FuelNavyPart {
    fn capture(&mut self, memory: &impl Memory, base: usize, state: usize) {
        let mut empty_countries = Vec::new();
        let mut empty_divisions = Vec::new();
        let mut empty_sites = Vec::new();
        let mut empty_wings = Vec::new();
        let mut empty_weather = Vec::new();
        let mut empty_contexts = Vec::new();
        let mut empty_context_slots = Vec::new();
        let mut empty_roots = Vec::new();
        let mut empty_groups = Vec::new();
        let mut empty_members = Vec::new();
        let mut empty_children = Vec::new();
        let mut empty_scratch = Vec::new();
        let mut empty_group_names = Vec::new();
        let mut empty_group_countries = Vec::new();
        let mut out = native::Buffers {
            countries: rows(&mut empty_countries),
            divisions: rows(&mut empty_divisions),
            fleets: rows(&mut self.fleets),
            tasks: rows(&mut self.tasks),
            sites: rows(&mut empty_sites),
            wings: rows(&mut empty_wings),
            weather: rows(&mut empty_weather),
            contexts: rows(&mut empty_contexts),
            context_slots: engine_native_memory::walk::Buffer::Growing(&mut empty_context_slots),
            names: engine_native_memory::walk::Buffer::Growing(&mut self.names),
            name_len: 0,
            name_required: 0,
            roots: engine_native_memory::walk::Buffer::Growing(&mut empty_roots),
            groups: engine_native_memory::walk::Buffer::Growing(&mut empty_groups),
            members: engine_native_memory::walk::Buffer::Growing(&mut empty_members),
            children: engine_native_memory::walk::Buffer::Growing(&mut empty_children),
            roster_scratch: engine_native_memory::walk::Buffer::Growing(&mut empty_scratch),
            group_names: engine_native_memory::walk::Buffer::Growing(&mut empty_group_names),
            group_countries: engine_native_memory::walk::Buffer::Growing(
                &mut empty_group_countries,
            ),
            group_owner_reason: None,
            group_outcomes: None,
            roots_outcome: None,
            navy_reason: None,
        };
        self.reason = native::capture_navy(memory, base, state, &mut out).err();
        self.navy_reason = out.navy_reason;
        self.fleets_len = out.fleets.len;
        self.tasks_len = out.tasks.len;
        self.name_len = out.name_len;
    }
}

#[derive(Default)]
pub struct FuelTopologyPart {
    roots: Vec<group::Root>,
    groups: Vec<group::GroupRow>,
    members: Vec<group::MemberRow>,
    children: Vec<group::ChildRow>,
    scratch: Vec<group::RosterEntry>,
    group_names: Vec<native::Name>,
    group_countries: Vec<Option<u32>>,
    names: Vec<u8>,
    name_len: usize,
    group_owner_reason: Option<&'static str>,
    group_outcomes: Option<[Outcome; 3]>,
    roots_outcome: Option<Outcome>,
    reason: Option<&'static str>,
}

impl FuelTopologyPart {
    fn capture(&mut self, memory: &impl Memory, base: usize, state: usize) {
        let mut empty_countries = Vec::new();
        let mut empty_divisions = Vec::new();
        let mut empty_fleets = Vec::new();
        let mut empty_tasks = Vec::new();
        let mut empty_sites = Vec::new();
        let mut empty_wings = Vec::new();
        let mut empty_weather = Vec::new();
        let mut empty_contexts = Vec::new();
        let mut empty_context_slots = Vec::new();
        let mut out = native::Buffers {
            countries: rows(&mut empty_countries),
            divisions: rows(&mut empty_divisions),
            fleets: rows(&mut empty_fleets),
            tasks: rows(&mut empty_tasks),
            sites: rows(&mut empty_sites),
            wings: rows(&mut empty_wings),
            weather: rows(&mut empty_weather),
            contexts: rows(&mut empty_contexts),
            context_slots: engine_native_memory::walk::Buffer::Growing(&mut empty_context_slots),
            names: engine_native_memory::walk::Buffer::Growing(&mut self.names),
            name_len: 0,
            name_required: 0,
            roots: engine_native_memory::walk::Buffer::Growing(&mut self.roots),
            groups: engine_native_memory::walk::Buffer::Growing(&mut self.groups),
            members: engine_native_memory::walk::Buffer::Growing(&mut self.members),
            children: engine_native_memory::walk::Buffer::Growing(&mut self.children),
            roster_scratch: engine_native_memory::walk::Buffer::Growing(&mut self.scratch),
            group_names: engine_native_memory::walk::Buffer::Growing(&mut self.group_names),
            group_countries: engine_native_memory::walk::Buffer::Growing(&mut self.group_countries),
            group_owner_reason: None,
            group_outcomes: None,
            roots_outcome: None,
            navy_reason: None,
        };
        self.reason = native::capture_topology(memory, base, state, &mut out).err();
        self.group_owner_reason = out.group_owner_reason;
        self.group_outcomes = out.group_outcomes;
        self.roots_outcome = out.roots_outcome;
        self.name_len = out.name_len;
    }
}
fn demand(outcome: Outcome) -> usize {
    match outcome {
        Outcome::Truncated { len, unread_rows } => len.saturating_add(unread_rows as usize),
        _ => outcome.len(),
    }
}
fn outcome_reason(outcome: Outcome) -> Option<&'static str> {
    match outcome {
        Outcome::Unavailable { reason } => Some(reason),
        Outcome::Truncated { .. } => Some("fuel demand command topology truncated"),
        _ => None,
    }
}
fn reason(reason: Option<&'static str>) -> io::Result<Vec<u8>> {
    copy_vec(reason.unwrap_or("").as_bytes())
}
fn slice<T>(values: &[T], span: native::Span) -> io::Result<&[T]> {
    span.start
        .checked_add(span.len)
        .and_then(|end| values.get(span.start..end))
        .ok_or_else(|| io::Error::other("fuel demand span outside owned arena"))
}
fn push<T>(values: &mut Vec<T>, value: T) -> io::Result<()> {
    engine_allocation::reserve(values, 1)?;
    values.push(value);
    Ok(())
}
fn index<T, K: Ord>(values: &[T], key: impl Fn(&T) -> K) -> io::Result<Vec<(K, usize)>> {
    let mut result = engine_allocation::vec(values.len())?;
    result.extend(
        values
            .iter()
            .enumerate()
            .map(|(index, row)| (key(row), index)),
    );
    result.sort_unstable();
    Ok(result)
}
fn keyed<K: Ord + Copy>(values: &[(K, usize)], key: K) -> &[(K, usize)] {
    let start = values.partition_point(|(value, _)| *value < key);
    let end = values.partition_point(|(value, _)| *value <= key);
    &values[start..end]
}
fn select_group(
    groups: &[(u64, usize)],
    reference: u64,
    selected: &mut Vec<usize>,
    seen: &mut HashSet<u64>,
    missing: &mut bool,
) -> io::Result<()> {
    if reference == 0 || seen.contains(&reference) {
        return Ok(());
    }
    engine_allocation::reserve_set(seen, 1)?;
    seen.insert(reference);
    match groups.binary_search_by_key(&reference, |&(reference, _)| reference) {
        Ok(index) => push(selected, groups[index].1)?,
        Err(_) => *missing = true,
    }
    Ok(())
}

fn pack_hour(hour: Option<i32>) -> rows::FuelDemandHour {
    match hour {
        Some(_) => rows::FuelDemandHour::Host,
        None => rows::FuelDemandHour::Stamped(0),
    }
}

const TRUNCATED_PARTS: &str =
    "fuel demand parts are not split from a truncated CountryFuel read, whose packs stay whole";

pub fn attach(
    table: &mut replay_frame::frame::TableInput,
    captured: &Captured,
) -> io::Result<replay_frame::frame::TableView> {
    use replay_data::rows::TableRows;
    use replay_frame::{frame::TableInput, frame::TableView};
    let (rows, complete) = match table {
        TableInput::Sampled(TableView::Complete(TableRows::CountryFuel(rows))) => (rows, true),
        TableInput::Sampled(TableView::Truncated {
            rows: TableRows::CountryFuel(rows),
            ..
        }) => (rows, false),
        TableInput::Sampled(TableView::Unavailable { reason }) => {
            return Ok(TableView::Unavailable {
                reason: reason.clone(),
            });
        }
        _ => {
            return Ok(TableView::Unavailable {
                reason: "fuel demand parts follow a CountryFuel read".into(),
            });
        }
    };
    let mut parts = Vec::new();
    let (mut owned, decode_reason) = match captured.owned() {
        Ok(rows) => (rows, None),
        Err(error) if error.kind() == io::ErrorKind::OutOfMemory => return Err(error),
        Err(_) => (
            Vec::new(),
            Some("fuel current demand owned closure invalid"),
        ),
    };
    for row in rows {
        let pack = owned
            .binary_search_by_key(&row.country, |(country, _)| *country)
            .ok()
            .map(|index| std::mem::take(&mut owned[index].1));
        let pack = pack.unwrap_or(rows::FuelDemandRead {
            hour: pack_hour(captured.hour),
            country_instance: match &row.country_instance {
                Recorded::Value(value) => *value,
                _ => None,
            },
            reason: reason(
                decode_reason
                    .or(captured.reason)
                    .or(Some("fuel current demand country was not captured")),
            )?,
            ..Default::default()
        });
        if !(complete && pack.splittable()) {
            row.demand = Recorded::Value(pack);
            continue;
        }
        let (header, mut owned_parts) = pack.split(row.country)?;
        engine_allocation::reserve(&mut parts, owned_parts.len())?;
        parts.append(&mut owned_parts);
        row.demand = Recorded::Value(header);
    }
    if !complete {
        return Ok(TableView::Unavailable {
            reason: TRUNCATED_PARTS.into(),
        });
    }
    parts.sort_unstable_by_key(replay_data::rows::RowCodec::key);
    Ok(TableView::Complete(TableRows::FuelDemandParts(parts)))
}

#[cfg(test)]
mod tests;
