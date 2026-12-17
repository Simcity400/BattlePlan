
use engine_sites::Rva;
pub const VTABLE_RVA: Rva = Rva(0x2a4ba28);
pub const PERSISTENT_SUBOBJECT: usize = 0x18;
pub const PERSISTENT_VTABLE_RVA: Rva = Rva(0x2a4ba60);
pub const GROUPS_COUNT: usize = 0x2c;

use engine_native_memory::{Memory, cpdx_array::Array, read, walk::{Buffer, Outcome}};
use crate::{army_upgrade_request_row, carmy_upgrades_requests, cupgrade_delivery};
use engine_native_parts::equipment_entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcomes {
    pub groups: Outcome,
    pub requests: Outcome,
    pub deliveries: Outcome,
    pub produced: Outcome,
}

impl Outcomes {
    pub fn unavailable(reason: &'static str) -> Self {
        Self {
            groups: Outcome::Unavailable { reason },
            requests: Outcome::Unavailable { reason },
            deliveries: Outcome::Unavailable { reason },
            produced: Outcome::Unavailable { reason },
        }
    }
}

pub fn count(memory: &impl Memory, base: usize, sources: &[engine_native::cequipment_variant::pool::DivisionSource]) -> Outcomes {
    walk_buffer(memory, base, sources, Buffer::Count, Buffer::Count, Buffer::Count, Buffer::Count)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    sources: &[engine_native::cequipment_variant::pool::DivisionSource],
    groups: &mut Vec<carmy_upgrades_requests::Row>,
    requests: &mut Vec<army_upgrade_request_row::Row>,
    deliveries: &mut Vec<cupgrade_delivery::Row>,
    produced: &mut Vec<cupgrade_delivery::ProducedRow>,
) -> Outcomes {
    walk_buffer(
        memory,
        base,
        sources,
        Buffer::Growing(groups),
        Buffer::Growing(requests),
        Buffer::Growing(deliveries),
        Buffer::Growing(produced),
    )
}

fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    sources: &[engine_native::cequipment_variant::pool::DivisionSource],
    groups: Buffer<'_, carmy_upgrades_requests::Row>,
    requests: Buffer<'_, army_upgrade_request_row::Row>,
    deliveries: Buffer<'_, cupgrade_delivery::Row>,
    produced: Buffer<'_, cupgrade_delivery::ProducedRow>,
) -> Outcomes {
    let mut groups = Sink::new(groups);
    let mut requests = Sink::new(requests);
    let mut deliveries = Sink::new(deliveries);
    let mut produced = Sink::new(produced);
    let result = (|| {
        for source in sources {
            let outer = source
                .pointer
                .checked_add(engine_native::carmy::REQUESTS)
                .and_then(|address| read::<u64>(memory, address))
                .and_then(|pointer| usize::try_from(pointer).ok())
                .filter(|&pointer| pointer != 0)
                .ok_or("army requests pointer unreadable or null")?;
            let group_pointer = outer
                .checked_add(carmy_upgrades_requests::IN_ARMY_REQUESTS)
                .ok_or("army upgrade group address overflow")?;
            let group = carmy_upgrades_requests::row(memory, base, group_pointer, source)?;
            groups.push(|| Ok(group));
            if !requests.failed() {
                match vector(
                    memory,
                    group_pointer,
                    carmy_upgrades_requests::REQUESTS_DATA,
                    army_upgrade_request_row::STRIDE,
                    "army upgrade request vector unreadable or invalid",
                ) {
                    Ok(rows) => {
                        requests.rows(rows, army_upgrade_request_row::STRIDE, |address, index| {
                            army_upgrade_request_row::row(
                                memory,
                                base,
                                address,
                                source.country,
                                group.army,
                                index,
                            )
                        });
                    }
                    Err(reason) => requests.fail(reason),
                }
            }
            if deliveries.failed() && produced.failed() {
                continue;
            }
            let child_deliveries = match vector(
                memory,
                group_pointer,
                carmy_upgrades_requests::DELIVERIES_DATA,
                carmy_upgrades_requests::DELIVERY_ENTRY_STRIDE,
                "army upgrade delivery vector unreadable or invalid",
            ) {
                Ok(rows) => {
                    deliveries.prepare(rows.count as usize);
                    rows
                }
                Err(reason) => {
                    deliveries.fail(reason);
                    produced.fail(reason);
                    continue;
                }
            };
            for delivery_ordinal in 0..child_deliveries.count {
                if deliveries.failed() && produced.failed() {
                    break;
                }
                let header = (|| {
                    let address = child_deliveries
                        .element(
                            delivery_ordinal,
                            carmy_upgrades_requests::DELIVERY_ENTRY_STRIDE,
                        )
                        .ok_or("army upgrade delivery slot overflow")?;
                    let pointer = carmy_upgrades_requests::pointer(memory, address)?;
                    cupgrade_delivery::authenticate(memory, base, pointer)
                })();
                let header = match header {
                    Ok(header) => header,
                    Err(reason) => {
                        deliveries.fail(reason);
                        produced.fail(reason);
                        break;
                    }
                };
                deliveries.push(|| {
                    cupgrade_delivery::row(
                        memory,
                        &header,
                        source.country,
                        group.army,
                        delivery_ordinal,
                    )
                });
                if !produced.failed() {
                    match cupgrade_delivery::produced(memory, &header) {
                        Ok(rows) => {
                            produced.rows(rows, equipment_entry::STRIDE, |address, index| {
                                cupgrade_delivery::produced_row(
                                    memory,
                                    base,
                                    address,
                                    (source.country, group.army, delivery_ordinal),
                                    index,
                                )
                            })
                        }
                        Err(reason) => produced.fail(reason),
                    }
                }
            }
        }
        Ok::<_, &'static str>(())
    })();
    match result {
        Err(reason) => Outcomes::unavailable(reason),
        Ok(()) => Outcomes {
            groups: groups.finish(),
            requests: requests.finish(),
            deliveries: deliveries.finish(),
            produced: produced.finish(),
        },
    }
}

fn vector(
    memory: &impl Memory,
    address: usize,
    offset: usize,
    stride: usize,
    reason: &'static str,
) -> Result<Array, &'static str> {
    address
        .checked_add(offset)
        .and_then(|p| Array::read(memory, p, stride))
        .ok_or(reason)
}

struct Sink<'a, R> {
    rows: Buffer<'a, R>,
    len: usize,
    unread_rows: u32,
    reason: Option<&'static str>,
}

impl<'a, R: Default> Sink<'a, R> {
    fn new(rows: Buffer<'a, R>) -> Self {
        Self {
            rows,
            len: 0,
            unread_rows: 0,
            reason: None,
        }
    }

    fn failed(&self) -> bool {
        self.reason.is_some()
    }

    fn fail(&mut self, reason: &'static str) {
        self.reason.get_or_insert(reason);
    }

    fn omit(&mut self, count: u32) {
        match self.unread_rows.checked_add(count) {
            Some(total) => self.unread_rows = total,
            None => self.fail("army upgrade unread row count overflow"),
        }
    }

    fn prepare(&mut self, count: usize) {
        if self.failed() {
            return;
        }
        let result = self
            .len
            .checked_add(count)
            .ok_or("army upgrade sizing overflow")
            .and_then(|required| self.rows.ensure(required));
        if let Err(reason) = result {
            self.fail(reason);
        }
    }

    fn push(&mut self, read_row: impl FnOnce() -> Result<R, &'static str>) {
        self.prepare(1);
        if self.failed() {
            return;
        }
        if self.len == self.rows.len() {
            self.omit(1);
            return;
        }
        match read_row() {
            Ok(row) => {
                self.rows[self.len] = row;
                self.len += 1;
            }
            Err(reason) => self.fail(reason),
        }
    }

    fn rows(
        &mut self,
        array: Array,
        stride: usize,
        mut read_row: impl FnMut(usize, u32) -> Result<R, &'static str>,
    ) {
        self.prepare(array.count as usize);
        if self.failed() {
            return;
        }
        let take = (self.rows.len() - self.len).min(array.count as usize) as u32;
        for index in 0..take {
            let Some(address) = array.element(index, stride) else {
                self.fail("army upgrade leaf row address overflow");
                return;
            };
            self.push(|| read_row(address, index));
            if self.failed() {
                return;
            }
        }
        self.omit(array.count - take);
    }

    fn finish(self) -> Outcome {
        match (self.reason, self.unread_rows) {
            (Some(reason), _) => Outcome::Unavailable { reason },
            (None, 0) => Outcome::Rows { len: self.len },
            (None, unread_rows) => Outcome::Truncated {
                len: self.len,
                unread_rows,
            },
        }
    }
}
