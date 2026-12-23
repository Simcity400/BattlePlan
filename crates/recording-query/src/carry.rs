use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use crate::batch::{Ctx, Needs, Placed, has_values, plane};
use crate::plane::{Plane, VALUE};
use crate::reader::unreadable;
use crate::source::{RunInfo, TableInfo};
use crate::{AMENDED, AMENDED_CELLS, AMENDED_ROW, AMENDED_RUN, At, Carried, CarriedAt, Carry, Cell, Field, FormId, GONE, Hour, Join, Key, LogAt, Reason, Refusal, RunId, SPAN_BEGAN, SPAN_FROM, Scalar, Standing, Stretch, TableId};

pub fn not_carried(title: &str) -> String {
    format!("{title} counts from the start of this session, not of the branch: what the branch held before the load is not carried into it")
}

fn unseeded(standing: &Standing) -> Option<Reason> {
    match standing {
        Standing::Complete => None,
        Standing::NotRecorded(reason) | Standing::Unavailable(reason) | Standing::Withheld(reason) => Some(Arc::clone(reason)),
        Standing::Truncated { .. } => Some(Arc::from("its carry table stands cut short")),
    }
}

fn companion<'r>(run: &'r RunInfo, title: &str, suffix: &str) -> Option<&'r TableInfo> {
    run.tables.iter().find(|held| matches!(held.table, TableId::Form(_)) && held.title.len() == title.len() + suffix.len() && held.title.starts_with(title) && held.title.ends_with(suffix))
}

fn seeded<'r>(ctx: &Ctx<'r>, join: &Join, title: &str, suffix: &str) -> Result<Option<&'r TableInfo>, Refusal> {
    if !join.carried {
        return Ok(None);
    }
    Ok(companion(ctx.run(join.child)?, title, suffix))
}

fn dataset_of(title: &str) -> &str {
    title.split('#').next().unwrap_or(title)
}

fn carry_table<'r>(run: &'r RunInfo, title: &str) -> Option<&'r TableInfo> {
    let dataset = dataset_of(title);
    run.tables.iter().find(|held| matches!(held.table, TableId::Carry(_)) && *held.title == *dataset)
}

fn seeds<'r>(ctx: &Ctx<'r>, run: RunId, title: &str) -> Result<Option<(&'r RunInfo, &'r TableInfo)>, Refusal> {
    let held = ctx.run(run)?;
    match carry_table(held, title) {
        None => Ok(None),
        Some(info) => match &info.refused {
            Some(refused) => Err(refused.clone().into()),
            None => Ok(Some((held, info))),
        },
    }
}

fn stopped(ctx: &Ctx<'_>, join: &Join, title: &str) -> Result<Reason, Refusal> {
    if join.carried
        && let Some((child, seeds)) = seeds(ctx, join.child, title)?
        && let Some(reason) = unseeded(&seeds.standing_at(child.first))
    {
        return Ok(Arc::from(format!("{}: {reason}", not_carried(title))));
    }
    Ok(Arc::from(not_carried(title)))
}

fn form_of(table: TableId) -> Result<FormId, Refusal> {
    match table {
        TableId::Form(form) => Ok(form),
        other => Err(Refusal::refused("not a form", format!("{other:?} is not a form, so it is not read across a line"))),
    }
}

pub(crate) struct Walk {
    pub stretches: Vec<usize>,
    pub note: Option<Reason>,
}

pub(crate) fn log_walk(ctx: &Ctx<'_>, placed: &Placed, info: &TableInfo) -> Result<Walk, Refusal> {
    form_of(info.table)?;
    let line = &placed.line.line;
    let mut walk = Walk { stretches: vec![placed.index], note: None };
    let mut index = placed.index;
    while index > 0 {
        let run = line.stretches[index].run;
        let before = index - 1;
        if line.stretches[before].run != run {
            let Some(join) = line.joins.iter().find(|join| join.child == run) else { break };
            let goes_on = match info.carry {
                Carry::Local => false,
                Carry::None => seeded(ctx, join, dataset_of(&info.title), AMENDED)?.is_some(),
                Carry::Union | Carry::Add | Carry::Continue | Carry::Concatenate => true,
            };
            if !goes_on {
                if info.carry == Carry::None {
                    walk.note = Some(stopped(ctx, join, &info.title)?);
                }
                break;
            }
        }
        walk.stretches.push(before);
        index = before;
    }
    walk.stretches.reverse();
    let tip = line.stretches.len() - 1;
    let empty = |at: usize| line.stretches[at].first > line.stretches[at].last;
    if placed.index + 1 == tip
        && empty(tip)
        && line.shown_from(tip) <= placed.hour
        && let Some(join) = line.joins.iter().find(|join| join.child == line.stretches[tip].run)
    {
        let goes_on = match info.carry {
            Carry::Local => false,
            Carry::None => seeded(ctx, join, dataset_of(&info.title), AMENDED)?.is_some(),
            Carry::Union | Carry::Add | Carry::Continue | Carry::Concatenate => true,
        };
        if goes_on {
            walk.stretches.push(tip);
        }
    }
    Ok(walk)
}

struct Group {
    run: RunId,
    first: Hour,
    alive: Option<usize>,
    columns: Vec<usize>,
    gone: Option<(TableId, usize)>,
    seeded: bool,
}

pub(crate) struct Plan {
    placed: Placed,
    form: FormId,
    carry: Carry,
    standing: Standing,
    log: Option<Walk>,
    width: usize,
    added: Vec<u16>,
    note: Option<Reason>,
    groups: Vec<Group>,
    prior_key: Option<(crate::LineId, FormId, usize)>,
    cached_prior: Option<Arc<Table>>,
}

fn group_first(placed: &Placed, run: RunId) -> Hour {
    let line = &placed.line.line;
    line.stretches.iter().position(|stretch| stretch.run == run).map_or(Hour::MIN, |index| line.readings_from(index))
}

fn readable(standing: &Standing, through_dark: bool, held: &TableInfo) -> bool {
    held.years > 0 && (has_values(standing) || (through_dark && !matches!(standing, Standing::Withheld(_))))
}

pub(crate) fn plan(ctx: &Ctx<'_>, needs: &mut Needs, placed: Placed, form: FormId) -> Result<Plan, Refusal> {
    let table = TableId::Form(form);
    let (_, info) = ctx.table(placed.stretch.run, table)?;
    let carry = info.carry;
    let standing = info.standing_at(placed.hour);
    let log = if info.log { Some(log_walk(ctx, &placed, info)?) } else { None };
    let note = log.as_ref().and_then(|walk| walk.note.clone());
    let mut plan = Plan { form, carry, standing, log, width: info.kinds.len(), added: info.added.clone(), note, groups: Vec::new(), placed, prior_key: None, cached_prior: None };
    if plan.log.is_some() {
        return Ok(plan);
    }
    let stretches = Arc::clone(&plan.placed.line.line.stretches);
    let line_id = plan.placed.line.line.id;
    let mut index = plan.placed.index;
    let mut hour = plan.placed.hour;
    let through_dark = carry_table(ctx.run(plan.placed.stretch.run)?, &info.title).is_some();
    loop {
        let run = stretches[index].run;
        let (_, held) = match ctx.table_if_held(run, table)? {
            Some(found) => found,
            None => {
                plan.note = Some(Arc::from(not_carried(&info.title)));
                break;
            }
        };
        let standing = held.standing_at(hour);
        let (alive, columns) = if readable(&standing, through_dark, held) {
            let alive = needs.need(run, held, Field::Alive, hour)?;
            let columns = (0..held.kinds.len() as u16).map(|column| needs.need(run, held, Field::Value(column), hour)).collect::<Result<Vec<_>, _>>()?;
            (Some(alive), columns)
        } else {
            (None, Vec::new())
        };
        let mut group = Group { run, first: group_first(&plan.placed, run), alive, columns, gone: None, seeded: false };
        let start = stretches[..=index].iter().rposition(|stretch| stretch.run != run);
        let join = plan.placed.line.line.joins.iter().find(|join| join.child == run).copied();
        let (Some(parent_index), Some(join)) = (start, join) else {
            plan.groups.push(group);
            break;
        };
        if let Some(gone) = seeded(ctx, &join, &info.title, GONE)? {
            group.seeded = true;
            if gone.years > 0 {
                group.gone = Some((gone.table, needs.need(run, gone, Field::Alive, hour)?));
            }
            plan.groups.push(group);
            if plan.groups.len() == 1 && take_cached_prior(ctx, &mut plan, (line_id, form, parent_index)) {
                break;
            }
            index = parent_index;
            hour = stretches[parent_index].last;
            continue;
        }
        plan.groups.push(group);
        if join.carried
            && let Some((child, seeds)) = seeds(ctx, run, &info.title)?
        {
            if let Some(reason) = unseeded(&seeds.standing_at(child.first)) {
                plan.note = Some(Arc::from(format!("{}: {reason}", not_carried(&info.title))));
            }
            break;
        }
        match carry {
            Carry::Local => break,
            Carry::None => {
                plan.note = Some(Arc::from(not_carried(&info.title)));
                break;
            }
            Carry::Union | Carry::Add | Carry::Continue | Carry::Concatenate => {}
        }
        if plan.groups.len() == 1 && take_cached_prior(ctx, &mut plan, (line_id, form, parent_index)) {
            break;
        }
        index = parent_index;
        hour = stretches[parent_index].last;
    }
    plan.groups.reverse();
    Ok(plan)
}

type Table = BTreeMap<Key, Vec<Cell<'static>>>;

fn read(ctx: &Ctx<'_>, form: FormId, group: &Group, width: usize, planes: &[Result<Arc<Plane>, Refusal>]) -> Result<Table, Refusal> {
    let mut table = Table::new();
    let Some(alive) = plane(planes, group.alive)? else { return Ok(table) };
    let columns = group.columns.iter().map(|&at| plane(planes, Some(at)).and_then(|held| held.ok_or(Refusal::Late))).collect::<Result<Vec<_>, _>>()?;
    let keys = ctx.keys(group.run, TableId::Form(form))?;
    for ordinal in 0..alive.len() {
        if alive.state(ordinal) != VALUE {
            continue;
        }
        let Some(key) = keys.key(ordinal) else { continue };
        let mut cells: Vec<Cell<'static>> = columns.iter().map(|column| column.cell(ordinal).into_owned()).collect();
        cells.resize(width, Cell::Unrecorded);
        table.insert(key, cells);
    }
    Ok(table)
}

fn gone(ctx: &Ctx<'_>, group: &Group, planes: &[Result<Arc<Plane>, Refusal>]) -> Result<HashSet<Key>, Refusal> {
    let Some((table, at)) = group.gone else { return Ok(HashSet::new()) };
    let Some(alive) = plane(planes, Some(at))? else { return Ok(HashSet::new()) };
    let keys = ctx.keys(group.run, table)?;
    Ok((0..alive.len()).filter(|&ordinal| alive.state(ordinal) == VALUE).filter_map(|ordinal| keys.key(ordinal)).collect())
}

const CARRY_PRIORS_BYTES: usize = 2 << 20;

fn take_cached_prior(ctx: &Ctx<'_>, plan: &mut Plan, key: (crate::LineId, FormId, usize)) -> bool {
    plan.prior_key = Some(key);
    let mut guard = ctx.inner.carry_priors.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let cache = &mut *guard;
    if let Some(entry) = cache.entries.iter_mut().find(|entry| entry.key == key) {
        cache.tick += 1;
        entry.tick = cache.tick;
        plan.cached_prior = Some(Arc::clone(&entry.rows));
        if plan.note.is_none() {
            plan.note = entry.note.clone();
        }
        return true;
    }
    false
}

fn table_bytes(table: &Table) -> usize {
    let mut bytes = 64usize;
    for row in table.values() {
        bytes += 72 + row.len() * size_of::<Cell<'static>>();
        for cell in row {
            if let Cell::Value(Scalar::Bytes(data)) = cell {
                bytes += data.len();
            }
        }
    }
    bytes
}

fn store_cached_prior(ctx: &Ctx<'_>, key: (crate::LineId, FormId, usize), rows: &Arc<Table>, note: &Option<Reason>) {
    let bytes = table_bytes(rows);
    if bytes > CARRY_PRIORS_BYTES {
        return;
    }
    let mut guard = ctx.inner.carry_priors.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let cache = &mut *guard;
    cache.tick += 1;
    let tick = cache.tick;
    if let Some(entry) = cache.entries.iter_mut().find(|entry| entry.key == key) {
        cache.bytes = cache.bytes.saturating_sub(entry.bytes).saturating_add(bytes);
        entry.rows = Arc::clone(rows);
        entry.note = note.clone();
        entry.bytes = bytes;
        entry.tick = tick;
    } else {
        cache.bytes = cache.bytes.saturating_add(bytes);
        cache.entries.push(crate::reader::CarryPrior { key, rows: Arc::clone(rows), note: note.clone(), bytes, tick });
    }
    while cache.bytes > CARRY_PRIORS_BYTES {
        let Some(oldest) = cache.entries.iter().enumerate().filter(|(_, entry)| entry.tick != tick).min_by_key(|(_, entry)| entry.tick).map(|(at, _)| at) else { break };
        let removed = cache.entries.swap_remove(oldest);
        cache.bytes = cache.bytes.saturating_sub(removed.bytes);
    }
}

pub(crate) fn add(before: &Cell<'static>, now: &Cell<'static>) -> Cell<'static> {
    match (before, now) {
        (Cell::Value(Scalar::Int(a)), Cell::Value(Scalar::Int(b))) => Cell::Value(Scalar::Int(a.saturating_add(*b))),
        (Cell::Value(Scalar::Uint(a)), Cell::Value(Scalar::Uint(b))) => Cell::Value(Scalar::Uint(a.saturating_add(*b))),
        _ => now.clone(),
    }
}

fn combine(carry: Carry, added: &[u16], prior: Table, local: Table, first: Hour) -> Table {
    match carry {
        Carry::Union => {
            let mut rows = prior;
            rows.extend(local);
            rows
        }
        Carry::Add => {
            let mut rows = prior;
            for (key, cells) in local {
                let merged = match rows.get(&key) {
                    Some(before) => cells
                        .iter()
                        .enumerate()
                        .map(|(at, cell)| match before.get(at) {
                            Some(held) if added.contains(&(at as u16)) => add(held, cell),
                            _ => cell.clone(),
                        })
                        .collect(),
                    None => cells,
                };
                rows.insert(key, merged);
            }
            rows
        }
        Carry::Continue => {
            let mut rows = local;
            for (key, cells) in rows.iter_mut() {
                let from = usize::from(SPAN_FROM);
                let began = usize::from(SPAN_BEGAN);
                let opened_at_start = matches!(cells.get(from), Some(Cell::Value(Scalar::Int(hour))) if *hour <= i64::from(first));
                if !opened_at_start {
                    continue;
                }
                if let Some(before) = prior.get(key)
                    && before.get(usize::from(crate::SPAN_VALUES)..) == cells.get(usize::from(crate::SPAN_VALUES)..)
                {
                    if let (Some(slot), Some(held)) = (cells.get_mut(from), before.get(from)) {
                        *slot = held.clone();
                    }
                    if let (Some(slot), Some(held)) = (cells.get_mut(began), before.get(began)) {
                        *slot = held.clone();
                    }
                }
            }
            rows
        }
        Carry::None | Carry::Local | Carry::Concatenate => local,
    }
}

fn continued(mut prior: Table, gone: &HashSet<Key>, local: Table) -> Table {
    prior.retain(|key, _| !gone.contains(key));
    prior.extend(local);
    prior
}

pub(crate) fn answer_view(ctx: &Ctx<'_>, at: &At, plan: Plan, planes: &[Result<Arc<Plane>, Refusal>]) -> Result<crate::CarriedView, Refusal> {
    if plan.log.is_some() {
        return Ok(crate::CarriedView { at: *at, form: plan.form, carry: plan.carry, standing: plan.standing, note: plan.note, body: crate::CarriedViewBody::Log });
    }
    if plan.cached_prior.is_none()
        && let [group] = plan.groups.as_slice()
    {
        let alive = plane(planes, group.alive)?;
        let columns = if alive.is_some() {
            group.columns.iter().map(|&at| plane(planes, Some(at)).and_then(|held| held.ok_or(Refusal::Late))).collect::<Result<Vec<_>, _>>()?
        } else {
            Vec::new()
        };
        let keys = ctx.keys(group.run, TableId::Form(plan.form))?;
        return Ok(crate::CarriedView {
            at: *at,
            form: plan.form,
            carry: plan.carry,
            standing: plan.standing,
            note: plan.note,
            body: crate::CarriedViewBody::Planes { keys, alive, columns, width: plan.width },
        });
    }
    let Some((last, prior_groups)) = plan.groups.split_last() else {
        return Ok(crate::CarriedView {
            at: *at,
            form: plan.form,
            carry: plan.carry,
            standing: plan.standing,
            note: plan.note,
            body: crate::CarriedViewBody::Table { columns: plan.width, keys: Vec::new(), cells: Vec::new() },
        });
    };
    let prior = match plan.cached_prior {
        Some(cached) => cached,
        None => {
            let mut held: Option<Table> = None;
            for group in prior_groups {
                let local = read(ctx, plan.form, group, plan.width, planes)?;
                held = Some(match held {
                    None => local,
                    Some(prior) if group.seeded => continued(prior, &gone(ctx, group, planes)?, local),
                    Some(prior) => combine(plan.carry, &plan.added, prior, local, group.first),
                });
            }
            let built = Arc::new(held.unwrap_or_default());
            if let Some(pkey) = plan.prior_key {
                store_cached_prior(ctx, pkey, &built, &plan.note);
            }
            built
        }
    };
    let alive = plane(planes, last.alive)?;
    let columns = if alive.is_some() {
        last.columns.iter().map(|&at| plane(planes, Some(at)).and_then(|held| held.ok_or(Refusal::Late))).collect::<Result<Vec<_>, _>>()?
    } else {
        Vec::new()
    };
    let keys = ctx.keys(last.run, TableId::Form(plan.form))?;
    let gone_planes = match last.gone {
        Some((table, idx)) => match plane(planes, Some(idx))? {
            Some(gplane) => Some((ctx.keys(last.run, table)?, gplane)),
            None => None,
        },
        None => None,
    };
    Ok(crate::CarriedView {
        at: *at,
        form: plan.form,
        carry: plan.carry,
        standing: plan.standing,
        note: plan.note,
        body: crate::CarriedViewBody::Merged {
            prior,
            seeded: last.seeded,
            carry: plan.carry,
            added: plan.added,
            first: last.first,
            keys,
            alive,
            columns,
            gone: gone_planes,
            width: plan.width,
        },
    })
}

pub(crate) fn answer(ctx: &Ctx<'_>, at: &At, plan: Plan, planes: &[Result<Arc<Plane>, Refusal>]) -> Result<CarriedAt, Refusal> {
    if let Some(walk) = &plan.log {
        let table = TableId::Form(plan.form);
        let stretches = &plan.placed.line.line.stretches;
        let mut rows = Vec::with_capacity(walk.stretches.len());
        for &index in &walk.stretches {
            let stretch = stretches[index];
            let last = stretch.last.min(at.hour);
            let first = plan.placed.line.line.readings_from(index);
            if first > last {
                continue;
            }
            ctx.admit()?;
            let born = ctx.inner.source.with(|source| source.births(stretch.run, table, first..=last)).map_err(|error| Refusal::from(unreadable(&error)))?;
            rows.push((stretch, born));
        }
        return Ok(CarriedAt { at: *at, form: plan.form, carry: plan.carry, standing: plan.standing, note: plan.note, body: Carried::Log { rows } });
    }
    let mut held: Option<Table> = plan.cached_prior.as_ref().map(|prior| (**prior).clone());
    let prior_count = if plan.cached_prior.is_none() && plan.groups.len() > 1 { plan.groups.len() - 1 } else { 0 };
    for (idx, group) in plan.groups.iter().enumerate() {
        let local = read(ctx, plan.form, group, plan.width, planes)?;
        held = Some(match held {
            None => local,
            Some(prior) if group.seeded => continued(prior, &gone(ctx, group, planes)?, local),
            Some(prior) => combine(plan.carry, &plan.added, prior, local, group.first),
        });
        if prior_count > 0 && idx + 1 == prior_count && let Some(pkey) = plan.prior_key && let Some(ref table) = held {
            store_cached_prior(ctx, pkey, &Arc::new(table.clone()), &plan.note);
        }
    }
    let table = held.unwrap_or_default();
    let mut keys = Vec::with_capacity(table.len());
    let mut cells = Vec::with_capacity(table.len() * plan.width);
    for (key, row) in table {
        keys.push(key);
        cells.extend(row);
    }
    Ok(CarriedAt { at: *at, form: plan.form, carry: plan.carry, standing: plan.standing, note: plan.note, body: Carried::Table { columns: plan.width, keys, cells } })
}

fn cut(stretches: &[Stretch], walk: &[usize], run: RunId, hour: Hour) -> Hour {
    walk.iter().filter(|&&index| stretches[index].run == run).map(|&index| stretches[index].last).max().unwrap_or(hour).min(hour)
}

fn page(ctx: &Ctx<'_>, run: RunId, table: TableId, rows: Range<u64>, through: Hour, fields: Option<&[u16]>) -> Result<(Vec<crate::LogRow>, Vec<Cell<'static>>, usize), Refusal> {
    ctx.admit()?;
    match fields {
        Some(fields) => ctx.inner.source.with(|source| source.log_through_fields(run, table, rows, through, fields)),
        None => ctx.inner.source.with(|source| source.log_through(run, table, rows, through)),
    }
    .map_err(|error| Refusal::from(unreadable(&error)))
}

fn number(cell: Option<&Cell<'static>>) -> Option<u64> {
    match cell? {
        Cell::Value(Scalar::Int(value)) => u64::try_from(*value).ok(),
        Cell::Value(Scalar::Uint(value)) => Some(*value),
        _ => None,
    }
}

pub(crate) fn line_log_rows(ctx: &Ctx<'_>, at: &At, table: TableId, stretch: usize, rows: &[u64]) -> Result<LogAt, Refusal> {
    let placed = ctx.place(at)?;
    let (_, info) = ctx.table(placed.stretch.run, table)?;
    if !info.log {
        return Err(Refusal::refused("not a log", format!("{} is not a log table", info.title)));
    }
    let walk = log_walk(ctx, &placed, info)?;
    let stretches = &placed.line.line.stretches;
    if !walk.stretches.contains(&stretch) {
        return Err(Refusal::refused("not carried", format!("{}: stretch {stretch} of the line is not carried into hour {}", info.title, at.hour)));
    }
    let run = stretches[stretch].run;
    let (_, held) = ctx.table(run, table)?;
    let through = cut(stretches, &walk.stretches, run, at.hour);
    ctx.admit()?;
    let (rows, mut cells, columns) = ctx.inner.source.with(|source| source.log_through_rows(run, table, rows, through)).map_err(|error| Refusal::from(unreadable(&error)))?;
    if rows.is_empty() {
        return Ok(LogAt { at: *at, run, standing: held.standing_at(through), columns, rows, cells });
    }
    let mut later: Vec<RunId> = Vec::new();
    for &index in walk.stretches.iter().filter(|&&index| index > stretch) {
        let other = stretches[index].run;
        if other != run && !later.contains(&other) {
            later.push(other);
        }
    }
    for other in later {
        let Some(amended) = companion(ctx.run(other)?, &info.title, AMENDED) else { continue };
        let through = cut(stretches, &walk.stretches, other, at.hour);
        let first = ctx.run(other)?.first;
        if first > through {
            continue;
        }
        ctx.admit()?;
        let born = ctx.inner.source.with(|source| source.births(other, amended.table, first..=through)).map_err(|error| Refusal::from(unreadable(&error)))?;
        if born.is_empty() {
            continue;
        }
        let (made, made_cells, width) = page(ctx, other, amended.table, born, through, None)?;
        for at in 0..made.len() {
            let row = &made_cells[at * width..(at + 1) * width];
            if number(row.get(usize::from(AMENDED_RUN))) != Some(u64::from(run.0)) {
                continue;
            }
            let Some(origin) = number(row.get(usize::from(AMENDED_ROW))) else { continue };
            let Ok(index) = rows.binary_search_by_key(&origin, |row| row.row) else { continue };
            for (column, cell) in row[usize::from(AMENDED_CELLS)..].iter().enumerate().take(columns) {
                cells[index * columns + column] = cell.clone();
            }
        }
    }
    Ok(LogAt { at: *at, run, standing: held.standing_at(through), columns, rows, cells })
}

pub(crate) fn line_log(ctx: &Ctx<'_>, at: &At, table: TableId, stretch: usize, rows: Range<u64>, fields: Option<&[u16]>) -> Result<LogAt, Refusal> {
    let placed = ctx.place(at)?;
    let (_, info) = ctx.table(placed.stretch.run, table)?;
    if !info.log {
        return Err(Refusal::refused("not a log", format!("{} is not a log table", info.title)));
    }
    let walk = log_walk(ctx, &placed, info)?;
    let stretches = &placed.line.line.stretches;
    if !walk.stretches.contains(&stretch) {
        return Err(Refusal::refused("not carried", format!("{}: stretch {stretch} of the line is not carried into hour {}", info.title, at.hour)));
    }
    let run = stretches[stretch].run;
    let (_, held) = ctx.table(run, table)?;
    let through = cut(stretches, &walk.stretches, run, at.hour);
    let (rows, mut cells, columns) = page(ctx, run, table, rows, through, fields)?;
    if rows.is_empty() {
        return Ok(LogAt { at: *at, run, standing: held.standing_at(through), columns, rows, cells });
    }
    let mut later: Vec<RunId> = Vec::new();
    for &index in walk.stretches.iter().filter(|&&index| index > stretch) {
        let other = stretches[index].run;
        if other != run && !later.contains(&other) {
            later.push(other);
        }
    }
    let amended_fields: Option<Vec<u16>> = fields.map(|selected| {
        let mut out = Vec::with_capacity(selected.len() + 2);
        out.push(AMENDED_RUN);
        out.push(AMENDED_ROW);
        for &field in selected {
            out.push(AMENDED_CELLS + field);
        }
        out
    });
    for other in later {
        let Some(amended) = companion(ctx.run(other)?, &info.title, AMENDED) else { continue };
        let through = cut(stretches, &walk.stretches, other, at.hour);
        let first = ctx.run(other)?.first;
        if first > through {
            continue;
        }
        ctx.admit()?;
        let born = ctx.inner.source.with(|source| source.births(other, amended.table, first..=through)).map_err(|error| Refusal::from(unreadable(&error)))?;
        if born.is_empty() {
            continue;
        }
        let (made, made_cells, width) = page(ctx, other, amended.table, born, through, amended_fields.as_deref())?;
        for at in 0..made.len() {
            let row = &made_cells[at * width..(at + 1) * width];
            if number(row.get(usize::from(AMENDED_RUN))) != Some(u64::from(run.0)) {
                continue;
            }
            let Some(origin) = number(row.get(usize::from(AMENDED_ROW))) else { continue };
            let Ok(index) = rows.binary_search_by_key(&origin, |row| row.row) else { continue };
            match fields {
                Some(selected) => {
                    for &field in selected {
                        let col = usize::from(field);
                        if col < columns
                            && let Some(cell) = row.get(usize::from(AMENDED_CELLS) + col)
                        {
                            cells[index * columns + col] = cell.clone();
                        }
                    }
                }
                None => {
                    for (column, cell) in row[usize::from(AMENDED_CELLS)..].iter().enumerate().take(columns) {
                        cells[index * columns + column] = cell.clone();
                    }
                }
            }
        }
    }
    Ok(LogAt { at: *at, run, standing: held.standing_at(through), columns, rows, cells })
}
