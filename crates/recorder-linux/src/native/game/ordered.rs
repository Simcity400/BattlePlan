use super::{Block, Result};
use engine_native_memory::{Memory, read};

const PARENT: usize = 8;
const LEFT: usize = 16;
const RIGHT: usize = 24;
const COUNT: usize = 32;
const HEADER: usize = COUNT + 8;

pub(super) fn walk<const N: usize, F>(
    memory: &impl Memory,
    sentinel: usize,
    header: &[u8],
    mut visit: F,
) -> Result<()>
where
    F: FnMut(usize, usize, &Block<N>) -> Result<()>,
{
    let header = Block::<HEADER>(
        header
            .first_chunk()
            .copied()
            .ok_or("native map header incomplete")?,
    );
    let count = header.field::<u64>(COUNT)? as usize;
    let mut current = header.pointer(PARENT)?;
    let first = header.pointer(LEFT)?;
    let last = header.pointer(RIGHT)?;
    if count == 0 && (first != sentinel || last != sentinel) {
        return Err("native empty map retains stale links");
    }
    let mut parent = sentinel;
    let mut stack = Vec::new();
    let mut ordinal = 0;
    loop {
        while current != 0 {
            if current == sentinel || ordinal + stack.len() >= count {
                return Err("native map has excess nodes");
            }
            let node = Block::<N>(read(memory, current).ok_or("native map node unreadable")?);
            if node.pointer(PARENT)? != parent {
                return Err("native map parent link mismatch");
            }
            parent = current;
            current = node.pointer(LEFT)?;
            stack.push((parent, node));
        }
        let Some((address, node)) = stack.pop() else {
            break;
        };
        if (ordinal == 0 && address != first) || (ordinal + 1 == count && address != last) {
            return Err("native map endpoints disagree with traversal");
        }
        visit(ordinal, address, &node)?;
        ordinal += 1;
        parent = address;
        current = node.pointer(RIGHT)?;
    }
    if ordinal != count {
        return Err("native map node count mismatch");
    }
    Ok(())
}
