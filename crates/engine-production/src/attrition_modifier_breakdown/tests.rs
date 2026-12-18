use super::*;
use engine_native_memory::memory::SliceMemory;
use crate::modifier_keys;

struct Fixture(Vec<u8>);

impl Memory for Fixture {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        if address == modifier_definition::TABLE_RVA.0 && output.len() == 8 {
            output.copy_from_slice(&0x3000_0000_u64.to_le_bytes());
            return true;
        }
        if (0x3000_0000..0x3004_0000).contains(&address) {
            output.fill(0);
            return true;
        }
        SliceMemory {
            base: 0,
            bytes: &self.0,
        }
        .copy(address, output)
    }
}

impl Fixture {
    fn new() -> Self {
        Self(vec![0; 0x2000])
    }
    fn alloc(&mut self, size: usize) -> usize {
        let first = (self.0.len() + 7) & !7;
        self.0.resize(first + size, 0);
        first
    }
    fn put(&mut self, address: usize, bytes: &[u8]) {
        self.0[address..address + bytes.len()].copy_from_slice(bytes);
    }
    fn word(&mut self, address: usize, value: u64) {
        self.put(address, &value.to_le_bytes());
    }
    fn array(&mut self, address: usize, data: usize, count: usize) {
        self.word(address, data as u64);
        self.word(address + 8, (count as u64) * 0x1_0000_0001);
    }
    fn node(&mut self, name: &[u8], values: &[(u32, i64)], children: &[usize]) -> usize {
        let address = self.alloc(0xb0);
        let entries = self.alloc(values.len() * 16);
        self.array(address, entries, values.len());
        for (index, &(key, value)) in values.iter().enumerate() {
            self.put(entries + index * 16, &key.to_le_bytes());
            self.word(entries + index * 16 + 8, value as u64);
        }
        let data = self.alloc(children.len() * 8);
        self.array(address + 0x18, data, children.len());
        for (index, child) in children.iter().enumerate() {
            self.word(data + index * 8, (*child - 0x10) as u64);
        }
        self.word(address + 0x48 + 16, name.len() as u64);
        if name.len() < 16 {
            self.put(address + 0x48, name);
            self.word(address + 0x48 + 24, 15);
        } else {
            let data = self.alloc(name.len() + 1);
            self.put(data, name);
            self.word(address + 0x48, data as u64);
            self.word(address + 0x48 + 24, name.len() as u64);
        }
        address
    }
}

fn buffers<'a>(
    requests: &'a mut Vec<Request>,
    roots: &'a mut Vec<Root>,
    nodes: &'a mut Vec<RawNode>,
    text: &'a mut Vec<u8>,
    stack: &'a mut Vec<Frame>,
) -> Buffers<'a> {
    let request_len = requests.len();
    Buffers {
        requests: engine_native_memory::walk::Buffer::Growing(requests),
        request_len,
        request_required: request_len,
        roots: engine_native_memory::walk::Buffer::Growing(roots),
        root_len: 0,
        root_required: 0,
        nodes: engine_native_memory::walk::Buffer::Growing(nodes),
        node_len: 0,
        node_required: 0,
        text: engine_native_memory::walk::Buffer::Growing(text),
        text_len: 0,
        text_required: 0,
        stack: engine_native_memory::walk::Buffer::Growing(stack),
        stack_required: 0,
        repeats: None,
    }
}

#[test]
fn attrition_trees_deduplicate_pairs_and_keep_aliases_interior_labels_and_zero_nodes() {
    let mut fixture = Fixture::new();
    let keys = [modifier_keys::ATTRITION, modifier_keys::HEAT_ATTRITION];
    let leaf = fixture.node(b"literal label", &[(keys[0], -700), (keys[1], 300)], &[]);
    let zero = fixture.node(b"unused", &[(keys[0], 0), (keys[1], 0)], &[]);
    let branch = fixture.node(
        b"interior cutoff",
        &[(keys[0], 100), (keys[1], 400)],
        &[leaf, zero, leaf],
    );
    let root = fixture.node(b"root", &[], &[branch]);
    let mut requests = vec![
        Request {
            accumulator: root,
            key: keys[1],
        },
        Request {
            accumulator: root,
            key: keys[0],
        },
        Request {
            accumulator: root,
            key: keys[0],
        },
    ];
    let mut roots = vec![Root::default(); 2];
    let mut nodes = vec![RawNode::default(); 10];
    let mut text = vec![0; 256];
    let mut stack = vec![Frame::default(); 3];
    let mut buffers = buffers(&mut requests, &mut roots, &mut nodes, &mut text, &mut stack);
    capture(&fixture, 0, &mut buffers).unwrap();
    assert_eq!(
        (
            buffers.request_required,
            buffers.request_len,
            buffers.root_len
        ),
        (3, 2, 2)
    );
    assert_eq!(
        (
            buffers.node_len,
            buffers.node_required,
            buffers.stack_required
        ),
        (10, 10, 3)
    );
    assert!(buffers.roots.iter().all(|root| root.failure.is_none()));
    assert_eq!(buffers.roots[0].nodes, [0, 5]);
    assert_eq!(
        buffers.nodes[..5]
            .iter()
            .map(|node| (node.children, node.value))
            .collect::<Vec<_>>(),
        [(1, 0), (3, 100), (0, -700), (0, 0), (0, -700)]
    );
    let [first, length] = buffers.nodes[1].name;
    assert_eq!(&buffers.text[first..first + length], b"interior cutoff");
    assert_eq!(buffers.nodes[3].name[1], 0);
}

#[test]
fn attrition_failed_tree_releases_storage_and_preserves_other_root() {
    let mut fixture = Fixture::new();
    let key = modifier_keys::ATTRITION;
    let bad = fixture.node(b"bad", &[(key, 1)], &[]);
    let cycle = fixture.alloc(8);
    fixture.word(cycle, (bad - 0x10) as u64);
    fixture.array(bad + 0x18, cycle, 1);
    let good = fixture.node(b"good", &[(key, 2)], &[]);
    let mut requests = vec![
        Request {
            accumulator: bad,
            key,
        },
        Request {
            accumulator: good,
            key,
        },
    ];
    let mut roots = vec![Root::default(); 2];
    let mut nodes = vec![RawNode::default(); 2];
    let mut text = vec![0; 16];
    let mut stack = vec![Frame::default(); 2];
    let mut buffers = buffers(&mut requests, &mut roots, &mut nodes, &mut text, &mut stack);
    capture(&fixture, 0, &mut buffers).unwrap();
    assert_eq!(
        buffers.roots[0].failure,
        Some("attrition modifier null node or ancestor cycle")
    );
    assert_eq!(buffers.roots[0].nodes, [0, 0]);
    assert_eq!(buffers.roots[1].failure, None);
    assert_eq!(buffers.roots[1].nodes, [0, 1]);
    assert_eq!(buffers.nodes[0].value, 2);
    assert_eq!(&buffers.text[..buffers.text_len], b"good");
    assert_eq!(buffers.node_required, 2);
    assert_eq!(buffers.text_required, 7);
}

#[test]
fn attrition_request_shortage_never_certifies_a_partial_identity_census() {
    let mut fixture = Fixture::new();
    let key = modifier_keys::ATTRITION;
    let first = fixture.node(b"", &[], &[]);
    let second = fixture.node(b"", &[], &[]);
    let mut requests = vec![
        Request {
            accumulator: first,
            key,
        },
        Request {
            accumulator: second,
            key,
        },
    ];
    let mut roots = Vec::new();
    let mut nodes = Vec::new();
    let mut text = Vec::new();
    let mut stack = Vec::new();
    let mut buffers = buffers(&mut requests, &mut roots, &mut nodes, &mut text, &mut stack);
    buffers.request_len = 1;
    buffers.request_required = 2;
    assert_eq!(capture(&fixture, 0, &mut buffers), Err(REQUEST_CAPACITY));
}







