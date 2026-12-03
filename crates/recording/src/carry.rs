use std::collections::BTreeMap;
use std::sync::Arc;

use crate::batch::{Ctx, Needs, Placed, has_values, plane};
use crate::plane::{Plane, VALUE};
use crate::{At, Carried, CarriedAt, Carry, Cell, Field, FormId, Hour, Key, Reason, Refusal, RunId, SPAN_BEGAN, SPAN_FROM, Scalar, Standing, TableId};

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

struct Group {
    run: RunId,
    first: Hour,
    alive: Option<usize>,
    columns: Vec<usize>,
}

pub(crate) struct Plan {
    placed: Placed,
    form: FormId,
    carry: Carry,
    standing: Standing,
    log: bool,
    width: usize,
    added: Vec<u16>,
    note: Option<Reason>,
    groups: Vec<Group>,
}

fn group_first(placed: &Placed, run: RunId) -> Hour {
    placed.line.line.stretches.iter().find(|stretch| stretch.run == run).map_or(Hour::MIN, |stretch| stretch.first)
}

pub(crate) fn plan(ctx: &Ctx<'_>, needs: &mut Needs, placed: Placed, form: FormId) -> Result<Plan, Refusal> {
    let table = TableId::Form(form);
    let (_, info) = ctx.table(placed.stretch.run, table)?;
    let carry = info.carry;
    let standing = info.standing_at(placed.hour);
    let mut plan = Plan { form, carry, standing, log: info.log, width: info.kinds.len(), added: info.added.clone(), note: None, groups: Vec::new(), placed };
    if plan.log {
        return Ok(plan);
    }
    let stretches = Arc::clone(&plan.placed.line.line.stretches);
    let mut index = plan.placed.index;
    let mut hour = plan.placed.hour;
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
        let (alive, columns) = if has_values(&standing) {
            let alive = needs.need(run, held, Field::Alive, hour)?;
            let columns = (0..held.kinds.len() as u16).map(|column| needs.need(run, held, Field::Value(column), hour)).collect::<Result<Vec<_>, _>>()?;
            (Some(alive), columns)
        } else {
            (None, Vec::new())
        };
        plan.groups.push(Group { run, first: group_first(&plan.placed, run), alive, columns });
        let start = stretches[..=index].iter().rposition(|stretch| stretch.run != run);
        let Some(parent_index) = start else { break };
        let join = plan.placed.line.line.joins.iter().find(|join| join.child == run).copied();
        let Some(join) = join else { break };
        if join.carried
            && let Some((child, seeds)) = ctx.table_if_held(run, TableId::Carry(form))?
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

pub(crate) fn answer(ctx: &Ctx<'_>, at: &At, plan: Plan, planes: &[Result<Arc<Plane>, Refusal>]) -> Result<CarriedAt, Refusal> {
    if plan.log {
        let table = TableId::Form(plan.form);
        let mut rows = Vec::new();
        for stretch in plan.placed.line.line.stretches.iter().take(plan.placed.index + 1) {
            let last = stretch.last.min(at.hour);
            if stretch.first > last {
                continue;
            }
            ctx.admit()?;
            let born = ctx.inner.source.births(stretch.run, table, stretch.first..=last).map_err(|error| Refusal::from(crate::reader::unreadable(&error)))?;
            rows.push((*stretch, born));
        }
        return Ok(CarriedAt { at: *at, form: plan.form, carry: plan.carry, standing: plan.standing, note: plan.note, body: Carried::Log { rows } });
    }
    let mut held: Option<Table> = None;
    for group in &plan.groups {
        let local = read(ctx, plan.form, group, plan.width, planes)?;
        held = Some(match held {
            None => local,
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

pub(crate) fn line_log(ctx: &Ctx<'_>, at: &At, table: TableId, stretch: usize, rows: std::ops::Range<u64>) -> Result<crate::LogAt, Refusal> {
    let _ = (ctx, at, table, stretch, rows);
    Err(Refusal::refused("not built", "a line's log page is not read yet"))
}
