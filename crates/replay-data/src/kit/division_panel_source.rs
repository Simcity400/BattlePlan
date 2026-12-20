use std::io;

use engine_allocation as allocation;

use crate::kit::codec::{
    Decoder, invalid_static as invalid, put_varint_u32, put_varint_usize, put_zigzag_i64,
    varint_len, zigzag_i64_len,
};
use crate::kit::value::{Value, value_struct};

pub use game_values::modifier_breakdown::{
    SourceNode as DivisionPanelSourceNode, SourceValue as DivisionPanelSourceValue,
};
value_struct!(DivisionPanelSourceValue { key: u32, raw: i64 });
crate::kit::checkpoint::values::structure!(DivisionPanelSourceNode {
    children: u32,
    name: Vec<u8>,
    values: Vec<DivisionPanelSourceValue>,
});

impl Value for DivisionPanelSourceNode {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 3;
    const MINIMUM_ENCODED_BYTES: usize = 3;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.name) + Value::heap_bytes(&self.values)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let name_len =
            u32::try_from(self.name.len()).map_err(|_| invalid("nested byte field exceeds u32"))?;
        let count = u32::try_from(self.values.len())
            .map_err(|_| invalid("nested collection count exceeds u32"))?;
        let mut size = allocation::add(
            varint_len(u128::from(self.children)) + varint_len(u128::from(name_len)),
            self.name.len(),
        )?;
        size = allocation::add(size, varint_len(u128::from(count)))?;
        let mut prev_key = 0_u32;
        for entry in &self.values {
            let delta = i64::from(entry.key) - i64::from(prev_key);
            prev_key = entry.key;
            size = allocation::add(size, zigzag_i64_len(delta) + zigzag_i64_len(entry.raw))?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            children: self.children,
            name: Value::try_clone(&self.name)?,
            values: Value::try_clone(&self.values)?,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        put_varint_u32(output, self.children);
        put_varint_usize(output, self.name.len())?;
        output.extend_from_slice(&self.name);
        put_varint_usize(output, self.values.len())?;
        let mut prev_key = 0_u32;
        for entry in &self.values {
            let delta = i64::from(entry.key) - i64::from(prev_key);
            prev_key = entry.key;
            put_zigzag_i64(output, delta);
            put_zigzag_i64(output, entry.raw);
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let children = input.varint_u32()?;
        let name_len = input.varint_count(1)?;
        let name = allocation::copy_vec(input.take(name_len)?)?;
        let count = input.varint_count(2)?;
        let mut values = allocation::vec(count)?;
        let mut prev_key = 0_u32;
        for _ in 0..count {
            let delta = input.zigzag_i64()?;
            let key = i64::from(prev_key)
                .checked_add(delta)
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(|| invalid("division panel source key out of range"))?;
            prev_key = key;
            let raw = input.zigzag_i64()?;
            values.push(DivisionPanelSourceValue { key, raw });
        }
        Ok(Self {
            children,
            name,
            values,
        })
    }
}
opaque_value!(Option<DivisionPanelSourceNode>);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn division_panel_source_node_compact_round_trip_and_rejects_hostile_count() {
        let node = DivisionPanelSourceNode {
            children: 3,
            name: b"army_leader".to_vec(),
            values: vec![
                DivisionPanelSourceValue { key: 5, raw: 10_000 },
                DivisionPanelSourceValue { key: 20, raw: -5_000 },
                DivisionPanelSourceValue { key: u32::MAX, raw: i64::MIN },
            ],
        };
        let mut out = Vec::new();
        node.encode(&mut out).unwrap();
        assert_eq!(out.len(), node.encoded_bytes().unwrap());
        let mut dec = Decoder::new(&out);
        assert_eq!(DivisionPanelSourceNode::decode(&mut dec).unwrap(), node);
        dec.finish().unwrap();

        let mut hostile = Vec::new();
        put_varint_u32(&mut hostile, 0);
        put_varint_u32(&mut hostile, 0);
        put_varint_u32(&mut hostile, 10_000);
        assert!(DivisionPanelSourceNode::decode(&mut Decoder::new(&hostile)).is_err());
    }
}
