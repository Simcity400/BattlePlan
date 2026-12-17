
use std::cell::Cell;

use crate::{
    Memory,
    memory::{RecordLayout, RecordSources},
};

pub struct ReadCensus<'a, M> {
    source: &'a M,
    calls: Cell<usize>,
    spans: Cell<usize>,
    bytes: Cell<usize>,
}

impl<'a, M: Memory> ReadCensus<'a, M> {
    pub fn new(source: &'a M) -> Self {
        Self {
            source,
            calls: Cell::new(0),
            spans: Cell::new(0),
            bytes: Cell::new(0),
        }
    }

    pub fn calls(&self) -> usize {
        self.calls.get()
    }

    pub fn spans(&self) -> usize {
        self.spans.get()
    }

    pub fn bytes(&self) -> usize {
        self.bytes.get()
    }

    pub fn reset(&self) {
        self.calls.set(0);
        self.spans.set(0);
        self.bytes.set(0);
    }

    fn observe(&self, spans: usize, bytes: usize) {
        self.calls.set(self.calls.get() + 1);
        self.spans.set(self.spans.get() + spans);
        self.bytes.set(self.bytes.get() + bytes);
    }
}

impl<M: Memory> Memory for ReadCensus<'_, M> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        let len = destination.len();
        let copied = self.source.copy(address, destination);
        self.observe(
            usize::from(copied && len != 0),
            if copied { len } else { 0 },
        );
        copied
    }

    fn copy_scattered<const N: usize>(
        &self,
        addresses: [usize; N],
        destinations: &mut [&mut [u8]; N],
    ) -> usize {
        let lengths = destinations.each_ref().map(|destination| destination.len());
        let copied = self.source.copy_scattered(addresses, destinations);
        let completed = &lengths[..copied.min(N)];
        self.observe(
            completed.iter().filter(|&&len| len != 0).count(),
            completed.iter().sum(),
        );
        copied
    }

    fn copy_records(
        &self,
        sources: RecordSources<'_>,
        layout: &RecordLayout<'_>,
        destination: &mut [u8],
    ) -> usize {
        let completed = self.source.copy_records(sources, layout, destination);
        let fields = layout.fields();
        let mut spans = 0;
        let mut bytes = 0;
        for index in 0..completed {
            let len = fields[index % fields.len()].len;
            spans += usize::from(len != 0);
            bytes += len;
        }
        self.observe(spans, bytes);
        completed
    }
}
