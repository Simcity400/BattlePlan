use engine_native_memory::{Memory, cpdx_array::Array, msvc_string, read};
use engine_native_parts::modifier_accumulator;

pub use game_base::modifier_breakdown::{Node, SourceValue, SourceNode};

pub fn source_nodes(
    memory: &impl Memory,
    root: usize,
    mut visit: impl FnMut(u32, SourceNode) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let mut stack: Vec<(usize, Array, u32)> = Vec::new();
    let mut address = root;
    let mut ordinal = 0u32;
    loop {
        if address == 0 || stack.iter().any(|&(active, ..)| active == address) {
            return Err("division modifier source null node or ancestor cycle");
        }
        let children = Array::read(
            memory,
            address
                .checked_add(CHILDREN)
                .ok_or("division modifier source address overflow")?,
            8,
        )
        .ok_or("division modifier source children unreadable")?;
        let mut values = Vec::new();
        let mut failure = false;
        modifier_accumulator::entries_at(memory, address, &mut |key, raw| {
            if engine_allocation::reserve(&mut values, 1).is_err() {
                failure = true;
            } else {
                values.push(SourceValue { key, raw });
            }
        })?;
        if failure {
            return Err("division modifier source values allocation failed");
        }
        values.sort_unstable_by_key(|value| value.key);
        let name = text(
            memory,
            address
                .checked_add(DISPLAY)
                .ok_or("division modifier source display overflow")?,
        )?;
        visit(
            ordinal,
            SourceNode {
                children: children.count,
                name,
                values,
            },
        )?;
        ordinal = ordinal
            .checked_add(1)
            .ok_or("division modifier source ordinal overflow")?;
        engine_allocation::reserve(&mut stack, 1)
            .map_err(|_| "division modifier source stack allocation failed")?;
        stack.push((address, children, 0));
        loop {
            let Some((_, children, next)) = stack.last_mut() else {
                return Ok(());
            };
            if *next == children.count {
                stack.pop();
                continue;
            }
            let pointer = children
                .element(*next, 8)
                .and_then(|slot| read::<u64>(memory, slot))
                .filter(|&pointer| pointer != 0)
                .ok_or("division modifier source child unreadable")?;
            *next += 1;
            address = (pointer as usize)
                .checked_add(CHILD_ACCUMULATOR)
                .ok_or("division modifier source child overflow")?;
            break;
        }
    }
}

const CHILDREN: usize = 0x18;
const DISPLAY: usize = 0x48;

fn text(memory: &impl Memory, address: usize) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::new();
    let mut used = 0;
    msvc_string::append(memory, address, &mut bytes, &mut used)?;
    bytes.truncate(used);
    Ok(bytes)
}

pub fn tree(
    memory: &impl Memory,
    base: usize,
    root: usize,
    key: u32,
) -> Result<Vec<Node>, &'static str> {
    walk(memory, base, root, key, Names::Every)
}

pub fn printed_nodes(
    memory: &impl Memory,
    base: usize,
    root: usize,
    key: u32,
) -> Result<Vec<Node>, &'static str> {
    walk(memory, base, root, key, Names::NonzeroLeaves)
}

pub type PrintedTree = Result<Vec<Node>, &'static str>;

pub fn printed_keys(
    memory: &impl Memory,
    base: usize,
    root: usize,
    keys: &[u32],
) -> Result<Vec<PrintedTree>, &'static str> {
    let definitions = engine_native_parts::modifier_definition::DefinitionMemo::default();
    let mut output =
        engine_allocation::vec(keys.len()).map_err(|_| "modifier breakdown allocation failed")?;
    output.resize_with(keys.len(), || Ok(Vec::new()));
    if keys.is_empty() {
        return Ok(output);
    }
    let mut values = engine_allocation::default_vec::<i64>(keys.len())
        .map_err(|_| "modifier breakdown allocation failed")?;
    let mut stack: Vec<(usize, Array, u32)> = Vec::new();
    let mut address = root;
    loop {
        if address == 0 || stack.iter().any(|&(active, ..)| active == address) {
            return Err("modifier breakdown null node or ancestor cycle");
        }
        let children = address
            .checked_add(CHILDREN)
            .and_then(|p| Array::read(memory, p, 8))
            .ok_or("modifier breakdown children unreadable or invalid")?;
        for ((&key, value), nodes) in keys.iter().zip(&mut values).zip(&mut output) {
            *value = 0;
            if nodes.is_ok() {
                match modifier_accumulator::requested_effective_memo(
                    memory,
                    base,
                    address,
                    key,
                    &definitions,
                ) {
                    Ok(current) => *value = current,
                    Err(reason) => *nodes = Err(reason),
                }
            }
        }
        let name = if children.count == 0 && values.iter().any(|&v| v != 0) {
            text(
                memory,
                address
                    .checked_add(DISPLAY)
                    .ok_or("modifier breakdown display address overflow")?,
            )
        } else {
            Ok(Vec::new())
        };
        for (output, &value) in output.iter_mut().zip(&values) {
            if output.is_err() {
                continue;
            }
            let name = if children.count == 0 && value != 0 {
                match &name {
                    Ok(name) => engine_allocation::copy_vec(name)
                        .map_err(|_| "modifier breakdown allocation failed")?,
                    Err(reason) => {
                        *output = Err(*reason);
                        continue;
                    }
                }
            } else {
                Vec::new()
            };
            let nodes = output.as_mut().unwrap();
            engine_allocation::reserve(nodes, 1)
                .map_err(|_| "modifier breakdown allocation failed")?;
            nodes.push(Node {
                children: children.count,
                value,
                name,
            });
        }
        engine_allocation::reserve(&mut stack, 1)
            .map_err(|_| "modifier breakdown allocation failed")?;
        stack.push((address, children, 0));
        loop {
            let Some((_, children, ordinal)) = stack.last_mut() else {
                return Ok(output);
            };
            if *ordinal == children.count {
                stack.pop();
                continue;
            }
            let pointer = children
                .element(*ordinal, 8)
                .and_then(|p| read::<u64>(memory, p))
                .and_then(|p| usize::try_from(p).ok())
                .filter(|&p| p != 0)
                .ok_or("modifier breakdown child pointer unreadable or null")?;
            *ordinal += 1;
            address = pointer
                .checked_add(CHILD_ACCUMULATOR)
                .ok_or("modifier breakdown child address overflow")?;
            break;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Names {
    Every,
    NonzeroLeaves,
}

const CHILD_ACCUMULATOR: usize = 0x10;

fn walk(
    memory: &impl Memory,
    base: usize,
    root: usize,
    key: u32,
    names: Names,
) -> Result<Vec<Node>, &'static str> {
    let definitions = engine_native_parts::modifier_definition::DefinitionMemo::default();
    let mut nodes = Vec::new();
    let mut stack: Vec<(usize, Array, u32)> = Vec::new();
    let mut address = root;
    loop {
        if address == 0 || stack.iter().any(|&(active, ..)| active == address) {
            return Err("modifier breakdown null node or ancestor cycle");
        }
        let children = address
            .checked_add(CHILDREN)
            .and_then(|p| Array::read(memory, p, 8))
            .ok_or("modifier breakdown children unreadable or invalid")?;
        let raw = modifier_accumulator::lookup_at(memory, address, key)?;
        let value = if raw.present {
            engine_native_parts::modifier_definition::effective_memo(memory, base, key, raw.raw, &definitions)?
        } else {
            0
        };
        let name = if names == Names::Every || (children.count == 0 && value != 0) {
            text(
                memory,
                address
                    .checked_add(DISPLAY)
                    .ok_or("modifier breakdown display address overflow")?,
            )?
        } else {
            Vec::new()
        };
        engine_allocation::reserve(&mut nodes, 1)
            .map_err(|_| "modifier breakdown allocation failed")?;
        engine_allocation::reserve(&mut stack, 1)
            .map_err(|_| "modifier breakdown allocation failed")?;
        nodes.push(Node {
            children: children.count,
            value,
            name,
        });
        stack.push((address, children, 0));
        loop {
            let Some((_, children, ordinal)) = stack.last_mut() else {
                return Ok(nodes);
            };
            if *ordinal == children.count {
                stack.pop();
                continue;
            }
            let pointer = children
                .element(*ordinal, 8)
                .and_then(|p| read::<u64>(memory, p))
                .and_then(|p| usize::try_from(p).ok())
                .filter(|&p| p != 0)
                .ok_or("modifier breakdown child pointer unreadable or null")?;
            *ordinal += 1;
            address = pointer
                .checked_add(CHILD_ACCUMULATOR)
                .ok_or("modifier breakdown child address overflow")?;
            break;
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Balance {
    pub sources: Vec<Vec<u8>>,
    pub daily: Vec<Node>,
    pub weekly: Vec<Node>,
}

pub fn balance_sources(memory: &impl Memory, record: usize) -> Result<Vec<Vec<u8>>, &'static str> {
    let sources = record
        .checked_add(0x50)
        .and_then(|p| Array::read(memory, p, 8))
        .ok_or("power balance modifier sources unreadable or invalid")?;
    let mut names = Vec::new();
    engine_allocation::reserve_push_batch(&mut names, sources.count as usize)
        .map_err(|_| "power balance source allocation failed")?;
    for ordinal in 0..sources.count {
        let source = sources
            .element(ordinal, 8)
            .and_then(|p| read::<u64>(memory, p))
            .and_then(|p| usize::try_from(p).ok())
            .filter(|&p| p != 0)
            .ok_or("power balance static modifier unreadable or null")?;
        names.push(text(
            memory,
            source
                .checked_add(0x1a8)
                .ok_or("power balance modifier name address overflow")?,
        )?);
    }
    Ok(names)
}

pub fn balance(memory: &impl Memory, base: usize, record: usize) -> Result<Balance, &'static str> {
    let sources = record
        .checked_add(0x50)
        .and_then(|p| Array::read(memory, p, 8))
        .ok_or("power balance modifier sources unreadable or invalid")?;
    let mut output = Balance::default();
    let mut names = engine_allocation::vec(sources.count as usize)
        .map_err(|_| "power balance source allocation failed")?;
    engine_allocation::reserve_push_batch(&mut output.sources, sources.count as usize)
        .map_err(|_| "power balance source allocation failed")?;
    for ordinal in 0..sources.count {
        let source = sources
            .element(ordinal, 8)
            .and_then(|p| read::<u64>(memory, p))
            .and_then(|p| usize::try_from(p).ok())
            .filter(|&p| p != 0)
            .ok_or("power balance static modifier unreadable or null")?;
        let name = text(
            memory,
            source
                .checked_add(0x1a8)
                .ok_or("power balance modifier name address overflow")?,
        )?;
        let accumulator = source
            .checked_add(0x10)
            .ok_or("power balance source accumulator address overflow")?;
        let entries = Array::read(memory, accumulator, 16)
            .ok_or("power balance source accumulator unreadable or invalid")?;
        let tooltips = read::<i32>(memory, accumulator + 0x78)
            .ok_or("power balance source tooltip count unreadable")?;
        let children = read::<i32>(memory, accumulator + 0x24)
            .ok_or("power balance source child count unreadable")?;
        let mut nonempty = tooltips > 0 || children != 0;
        if !nonempty {
            for i in 0..entries.count {
                let key = entries
                    .element(i, 16)
                    .and_then(|p| read::<u32>(memory, p))
                    .ok_or("power balance source modifier key unreadable")?;
                if engine_native_parts::modifier_definition::enabled(memory, base, key)? {
                    nonempty = true;
                    break;
                }
            }
        }
        if nonempty {
            names.push(output.sources.len());
        }
        output.sources.push(name);
    }
    let root = record
        .checked_add(0xc8)
        .ok_or("power balance accumulator address overflow")?;
    output.daily = tree(
        memory,
        base,
        root,
        engine_executable::modifier_keys::POWER_BALANCE_DAILY,
    )?;
    output.weekly = tree(
        memory,
        base,
        root,
        engine_executable::modifier_keys::POWER_BALANCE_WEEKLY,
    )?;
    for nodes in [&mut output.daily, &mut output.weekly] {
        if nodes[0].children as usize != names.len()
            || nodes.len() != names.len() + 1
            || nodes[1..].iter().any(|n| n.children != 0)
        {
            return Err("power balance cached modifier children do not match static source order");
        }
        nodes[0].name.clear();
        for (node, &source) in nodes[1..].iter_mut().zip(&names) {
            let name = &output.sources[source];
            let additional = name.len().saturating_sub(node.name.len());
            engine_allocation::reserve(&mut node.name, additional)
                .map_err(|_| "power balance name allocation failed")?;
            node.name.clear();
            node.name.extend_from_slice(name);
        }
    }
    Ok(output)
}
