use super::*;
use crate::kit::codec::{put_varint_u32, put_varint_usize, put_zigzag_i64, varint_len, zigzag_i64_len};
pub use game_values::modifier_breakdown::Node as ModifierBreakdownNode;

crate::kit::checkpoint::values::structure!(ModifierBreakdownNode {
    children: u32,
    value: i64,
    name: Vec<u8>,
});

impl Value for ModifierBreakdownNode {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 3;
    const MINIMUM_ENCODED_BYTES: usize = 3;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.name)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let name_len =
            u32::try_from(self.name.len()).map_err(|_| invalid("nested byte field exceeds u32"))?;
        allocation::add(
            varint_len(u128::from(self.children))
                + zigzag_i64_len(self.value)
                + varint_len(u128::from(name_len)),
            self.name.len(),
        )
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            children: self.children,
            value: self.value,
            name: Value::try_clone(&self.name)?,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        put_varint_u32(output, self.children);
        put_zigzag_i64(output, self.value);
        put_varint_usize(output, self.name.len())?;
        output.extend_from_slice(&self.name);
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let children = input.varint_u32()?;
        let value = input.zigzag_i64()?;
        let name_len = input.varint_count(1)?;
        let name = allocation::copy_vec(input.take(name_len)?)?;
        Ok(Self {
            children,
            value,
            name,
        })
    }
}
opaque_value!(Vec<ModifierBreakdownNode>);
opaque_value!(Option<Vec<ModifierBreakdownNode>>);
opaque_value!(Option<std::sync::Arc<Vec<ModifierBreakdownNode>>>);
opaque_value!(Vec<Vec<u8>>);

pub fn printed_tree(nodes: &[ModifierBreakdownNode]) -> io::Result<Vec<ModifierBreakdownNode>> {
    check_tree(nodes)?;
    let mut output = Vec::new();
    let mut cursor = 0;
    copy_printed(nodes, &mut cursor, true, &mut output)?;
    let root = &nodes[0];
    if root.children != 0 && output[0].children == 0 {
        output[0].children = 1;
        engine_allocation::reserve(&mut output, 1)?;
        output.push(ModifierBreakdownNode::default());
    }
    Ok(output)
}

fn copy_printed(
    nodes: &[ModifierBreakdownNode],
    cursor: &mut usize,
    root: bool,
    output: &mut Vec<ModifierBreakdownNode>,
) -> io::Result<bool> {
    let node = &nodes[*cursor];
    *cursor += 1;
    let start = output.len();
    engine_allocation::reserve(output, 1)?;
    output.push(ModifierBreakdownNode::default());
    let mut kept = 0_u32;
    for _ in 0..node.children {
        if copy_printed(nodes, cursor, false, output)? {
            kept += 1;
        }
    }
    if !root && (node.children != 0 || node.value == 0) && kept == 0 {
        output.truncate(start);
        return Ok(false);
    }
    let name = if node.children == 0 && node.value != 0 {
        engine_allocation::copy_vec(&node.name)?
    } else {
        Vec::new()
    };
    output[start] = ModifierBreakdownNode {
        children: kept,
        value: node.value,
        name,
    };
    Ok(true)
}

pub fn check_tree(nodes: &[ModifierBreakdownNode]) -> io::Result<()> {
    let mut pending = 1_usize;
    for node in nodes {
        if pending == 0 {
            return Err(invalid("modifier breakdown has extra roots"));
        }
        pending = (pending - 1)
            .checked_add(node.children as usize)
            .ok_or_else(|| invalid("modifier breakdown child count overflow"))?;
    }
    if pending != 0 {
        return Err(invalid("modifier breakdown is incomplete"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_breakdown_node_compact_round_trip() {
        let node = ModifierBreakdownNode {
            children: 2,
            value: -15_000,
            name: b"factory_output".to_vec(),
        };
        let mut out = Vec::new();
        node.encode(&mut out).unwrap();
        assert_eq!(out.len(), Value::encoded_bytes(&node).unwrap());
        let mut dec = Decoder::new(&out);
        assert_eq!(ModifierBreakdownNode::decode(&mut dec).unwrap(), node);
        dec.finish().unwrap();
    }
}
