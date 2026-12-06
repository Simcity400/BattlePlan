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
                Carry::None => seeded(ctx, join, &info.title, AMENDED)?.is_some(),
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
}

fn group_first(placed: &Placed, run: RunId) -> Hour {
    placed.line.line.stretches.iter().find(|stretch| stretch.run == run).map_or(Hour::MIN, |stretch| stretch.first)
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
    let mut plan = Plan { form, carry, standing, log, width: info.kinds.len(), added: info.added.clone(), note, groups: Vec::new(), placed };
    if plan.log.is_some() {
        return Ok(plan);
    }
    let stretches = Arc::clone(&plan.placed.line.line.stretches);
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

fn add(before: &Cell<'static>, now: &Cell<'static>) -> Cell<'static> {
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
    if let [group] = plan.groups.as_slice() {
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
    let carried = answer(ctx, at, plan, planes)?;
    let body = match carried.body {
        Carried::Table { columns, keys, cells } => crate::CarriedViewBody::Table { columns, keys, cells },
        Carried::Log { .. } => crate::CarriedViewBody::Log,
    };
    Ok(crate::CarriedView { at: carried.at, form: carried.form, carry: carried.carry, standing: carried.standing, note: carried.note, body })
}

pub(crate) fn answer(ctx: &Ctx<'_>, at: &At, plan: Plan, planes: &[Result<Arc<Plane>, Refusal>]) -> Result<CarriedAt, Refusal> {
    if let Some(walk) = &plan.log {
        let table = TableId::Form(plan.form);
        let stretches = &plan.placed.line.line.stretches;
        let mut rows = Vec::with_capacity(walk.stretches.len());
        for &index in &walk.stretches {
            let stretch = stretches[index];
            let last = stretch.last.min(at.hour);
            if stretch.first > last {
                continue;
            }
            ctx.admit()?;
            let born = ctx.inner.source.births(stretch.run, table, stretch.first..=last).map_err(|error| Refusal::from(unreadable(&error)))?;
            rows.push((stretch, born));
        }
        return Ok(CarriedAt { at: *at, form: plan.form, carry: plan.carry, standing: plan.standing, note: plan.note, body: Carried::Log { rows } });
    }
    let mut held: Option<Table> = None;
    for group in &plan.groups {
        let local = read(ctx, plan.form, group, plan.width, planes)?;
        held = Some(match held {
            None => local,
            Some(prior) if group.seeded => continued(prior, &gone(ctx, group, planes)?, local),
            Some(prior) => combine(plan.carry, &plan.added, prior, local, group.first),
        });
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

fn page(ctx: &Ctx<'_>, run: RunId, table: TableId, rows: Range<u64>, through: Hour) -> Result<(Vec<crate::LogRow>, Vec<Cell<'static>>, usize), Refusal> {
    ctx.admit()?;
    let read = ctx.inner.source.log(run, table, rows).map_err(|error| Refusal::from(unreadable(&error)))?;
    let columns = read.columns;
    let mut cells = read.cells;
    for amendment in read.amendments.iter().take_while(|amendment| amendment.hour <= through) {
        if let Ok(index) = read.rows.binary_search_by_key(&amendment.row, |row| row.row)
            && let Some(cell) = cells.get_mut(index * columns + usize::from(amendment.column))
        {
            *cell = amendment.cell.clone();
        }
    }
    let mut kept_rows = Vec::with_capacity(read.rows.len());
    let mut kept_cells = Vec::with_capacity(cells.len());
    for (index, row) in read.rows.iter().enumerate() {
        if row.born > through {
            continue;
        }
        kept_rows.push(*row);
        kept_cells.extend(cells[index * columns..(index + 1) * columns].iter().cloned());
    }
    Ok((kept_rows, kept_cells, columns))
}

fn number(cell: Option<&Cell<'static>>) -> Option<u64> {
    match cell? {
        Cell::Value(Scalar::Int(value)) => u64::try_from(*value).ok(),
        Cell::Value(Scalar::Uint(value)) => Some(*value),
        _ => None,
    }
}

pub(crate) fn line_log(ctx: &Ctx<'_>, at: &At, table: TableId, stretch: usize, rows: Range<u64>) -> Result<LogAt, Refusal> {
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
    let (rows, mut cells, columns) = page(ctx, run, table, rows, through)?;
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
        let born = ctx.inner.source.births(other, amended.table, first..=through).map_err(|error| Refusal::from(unreadable(&error)))?;
        let (made, made_cells, width) = page(ctx, other, amended.table, born, through)?;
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
