use super::*;
use std::ffi::c_void;

const PAGE: usize = 4096;
const READWRITE: u32 = 4;
const NOACCESS: u32 = 1;
const GUARD: u32 = 0x100;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(address: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    fn VirtualProtect(address: *mut c_void, size: usize, protect: u32, old: *mut u32) -> i32;
    fn VirtualFree(address: *mut c_void, size: usize, kind: u32) -> i32;
}

unsafe extern "C" {
    fn seh_guarded_copy_records(
        pointers: *const usize,
        source_base: usize,
        source_stride: usize,
        validated_field_count: usize,
        fields: *const RecordField,
        field_count: usize,
        row_stride: usize,
        destination: *mut u8,
    ) -> usize;
}

struct Pages {
    address: *mut c_void,
    count: usize,
}

impl Pages {
    fn new(count: usize) -> Self {
        let address =
            unsafe { VirtualAlloc(std::ptr::null_mut(), count * PAGE, 0x3000, READWRITE) };
        assert!(!address.is_null());
        let pages = Self { address, count };
        for page in 0..count {
            unsafe { std::ptr::write_bytes(pages.at(page) as *mut u8, 0x20 + page as u8, PAGE) };
        }
        pages
    }

    fn at(&self, page: usize) -> usize {
        assert!(page < self.count);
        self.address as usize + page * PAGE
    }

    fn protect(&self, page: usize, protection: u32) -> u32 {
        let mut previous = 0;
        assert_ne!(
            unsafe {
                VirtualProtect(
                    self.at(page) as *mut c_void,
                    PAGE,
                    protection,
                    &raw mut previous,
                )
            },
            0
        );
        previous
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        unsafe { VirtualFree(self.address, 0, 0x8000) };
    }
}

#[test]
fn guard_page_reads_are_unreadable_and_leave_the_guard_armed() {
    let pages = Pages::new(1);
    let guarded = pages.at(0);
    let memory = unsafe { LiveMemory::new() };
    let layout = RecordLayout::new(&POINTER_FIELDS, 8).expect("valid record layout");
    let reads: [(&str, &dyn Fn() -> bool); 7] = [
        ("copy 4", &|| memory.copy(guarded, &mut [0; 4])),
        ("copy 8", &|| memory.copy(guarded, &mut [0; 8])),
        ("copy 13", &|| memory.copy(guarded, &mut [0; 13])),
        ("read u32", &|| read::<u32>(&memory, guarded).is_some()),
        ("read u64", &|| read::<u64>(&memory, guarded).is_some()),
        ("scattered", &|| {
            memory.copy_scattered([guarded], &mut [&mut [0; 8]]) != 0
        }),
        ("records", &|| {
            memory.copy_records(RecordSources::Pointers(&[guarded]), &layout, &mut [0; 8]) != 0
        }),
    ];
    pages.protect(0, READWRITE | GUARD);
    for (name, attempt) in reads {
        assert!(!attempt(), "{name} read a guard page");
        assert_eq!(
            pages.protect(0, READWRITE | GUARD),
            READWRITE | GUARD,
            "{name} disarmed the guard page"
        );
    }
}

#[test]
fn prefetched_scattered_future_hints_leave_guard_pages_armed() {
    let pages = Pages::new(9);
    let addresses = std::array::from_fn::<_, 9, _>(|row| pages.at(row) + 61);
    let memory = unsafe { LiveMemory::new() };
    for (failed, guarded) in [(0, 1), (0, 4), (1, 5), (4, 8)] {
        pages.protect(failed, NOACCESS);
        pages.protect(guarded, READWRITE | GUARD);
        let mut output = [[0xa5; 8]; 9];
        assert_eq!(
            memory.copy_scattered_prefetched(
                addresses,
                &mut output.each_mut().map(|bytes| bytes.as_mut_slice())
            ),
            failed,
        );
        for (row, bytes) in output[..failed].iter().enumerate() {
            assert_eq!(*bytes, [0x20 + row as u8; 8]);
        }
        assert!(output[failed..].iter().flatten().all(|&byte| byte == 0xa5));
        assert_eq!(pages.protect(failed, READWRITE), NOACCESS);
        assert_eq!(pages.protect(guarded, READWRITE), READWRITE | GUARD);
    }
}

fn gather(
    pointers: &[usize],
    fields: &[RecordField],
    prefix: usize,
    stride: usize,
    destination: &mut [u8],
) -> usize {
    assert!(
        prefix
            <= RecordLayout::new(fields, stride)
                .and_then(
                    |layout| layout.count(RecordSources::Pointers(pointers), destination.len())
                )
                .unwrap()
    );
    assert!(
        prefix
            <= record_source_prefix(
                RecordSources::Pointers(pointers),
                &RecordLayout::new(fields, usize::MAX).unwrap()
            )
    );
    unsafe {
        seh_guarded_copy_records(
            pointers.as_ptr(),
            0,
            0,
            prefix,
            fields.as_ptr(),
            fields.len(),
            stride,
            destination.as_mut_ptr(),
        )
    }
}

const POINTER_FIELDS: [RecordField; 1] = [RecordField {
    source_offset: 0,
    destination_offset: 0,
    len: 8,
}];

#[test]
fn pointer_layout_future_hints_preserve_guards_after_an_earlier_fault() {
    let pages = Pages::new(9);
    let pointers: [usize; 9] = std::array::from_fn(|row| pages.at(row) + 61);
    for (failed_row, guarded_row) in [(0, 1), (0, 4), (1, 5), (4, 8)] {
        pages.protect(failed_row, NOACCESS);
        pages.protect(guarded_row, READWRITE | GUARD);
        let mut output = [0xa5; 9 * 8];
        assert_eq!(
            gather(&pointers, &POINTER_FIELDS, 9, 8, &mut output),
            failed_row
        );
        for row in 0..failed_row {
            assert_eq!(&output[row * 8..row * 8 + 8], &[0x20 + row as u8; 8]);
        }
        assert!(output[failed_row * 8..].iter().all(|&byte| byte == 0xa5));
        assert_eq!(pages.protect(failed_row, READWRITE), NOACCESS);
        assert_eq!(pages.protect(guarded_row, READWRITE), READWRITE | GUARD);
        pages.protect(guarded_row, READWRITE | GUARD);
        let memory = unsafe { LiveMemory::new() };
        let mut actual = [0xa5; 8];
        assert!(!memory.copy(pointers[guarded_row], &mut actual));
        assert_eq!(actual, [0xa5; 8]);
        assert_eq!(pages.protect(guarded_row, READWRITE), READWRITE | GUARD);
    }
}

#[test]
fn pointer_layout_duplicates_and_empty_prefix_never_read_metadata_suffixes() {
    const ROWS: usize = 9;
    let metadata = Pages::new(2);
    metadata.protect(1, NOACCESS);
    let layout_metadata = Pages::new(2);
    layout_metadata.protect(1, NOACCESS);
    let field_start = layout_metadata.at(1) - size_of::<RecordField>();
    unsafe { (field_start as *mut RecordField).write(POINTER_FIELDS[0]) };
    let fields = unsafe { std::slice::from_raw_parts(field_start as *const RecordField, 1) };
    let source: [u8; 160] = std::array::from_fn(|index| index as u8);
    let offsets = [61, 4, 61, 127, 4, 61, 0, 63, 61];
    for prefix in 0..=ROWS {
        let pointer_start = metadata.at(1) - prefix * size_of::<usize>();
        for (row, offset) in offsets[..prefix].iter().enumerate() {
            unsafe {
                (pointer_start as *mut usize)
                    .add(row)
                    .write(source.as_ptr() as usize + offset)
            };
        }
        let pointers = unsafe { std::slice::from_raw_parts(pointer_start as *const usize, prefix) };
        let mut output = [0xa5; ROWS * 8 + 2];
        assert_eq!(
            gather(pointers, fields, prefix, 8, &mut output[1..1 + ROWS * 8]),
            prefix
        );
        let mut expected = [0xa5; ROWS * 8 + 2];
        for (row, &offset) in offsets[..prefix].iter().enumerate() {
            expected[1 + row * 8..1 + row * 8 + 8].copy_from_slice(&source[offset..offset + 8]);
        }
        assert_eq!(output, expected, "prefix={prefix}");
    }
    assert_eq!(
        unsafe {
            seh_guarded_copy_records(
                metadata.at(1) as *const usize,
                0,
                0,
                0,
                layout_metadata.at(1) as *const RecordField,
                1,
                8,
                metadata.at(1) as *mut u8,
            )
        },
        0
    );
}

fn packed_two_fields(offsets: [usize; 2]) -> [RecordField; 2] {
    [
        RecordField {
            source_offset: offsets[0],
            destination_offset: 0,
            len: 2,
        },
        RecordField {
            source_offset: offsets[1],
            destination_offset: 8,
            len: 8,
        },
    ]
}

#[test]
fn packed_two_dynamic_offsets_duplicates_and_every_metadata_prefix() {
    const ROWS: usize = 65;
    let metadata = Pages::new(2);
    metadata.protect(1, NOACCESS);
    let layouts = Pages::new(2);
    layouts.protect(1, NOACCESS);
    let layout_start = layouts.at(1) - 2 * size_of::<RecordField>();
    let row_offsets = [61, 4, 61, 127, 4, 61, 0, 63, 61];
    let memory = unsafe { LiveMemory::new() };
    for epoch in 0..2 {
        let source: [u8; 1024] = std::array::from_fn(|index| (index * 37 + epoch * 73) as u8);
        for offsets in [[7, 74], [7, 7], [7, 8], [31, 3], [0x158, 8]] {
            let layout = packed_two_fields(offsets);
            for (index, field) in layout.iter().enumerate() {
                unsafe { (layout_start as *mut RecordField).add(index).write(*field) };
            }
            let fields =
                unsafe { std::slice::from_raw_parts(layout_start as *const RecordField, 2) };
            for prefix in 0..=ROWS * 2 {
                let rows = prefix.div_ceil(2);
                let pointer_start = metadata.at(1) - rows * size_of::<usize>();
                for row in 0..rows {
                    unsafe {
                        (pointer_start as *mut usize)
                            .add(row)
                            .write(source.as_ptr() as usize + row_offsets[row % row_offsets.len()]);
                    }
                }
                let pointers =
                    unsafe { std::slice::from_raw_parts(pointer_start as *const usize, rows) };
                let mut output = [0xa5; ROWS * 16 + 2];
                assert_eq!(
                    gather(pointers, fields, prefix, 16, &mut output[1..1 + ROWS * 16]),
                    prefix
                );
                let mut expected = [0xa5; ROWS * 16 + 2];
                for index in 0..prefix {
                    let row = index / 2;
                    let field = fields[index % 2];
                    let source_start = row_offsets[row % row_offsets.len()] + field.source_offset;
                    let start = 1 + row * 16 + field.destination_offset;
                    expected[start..start + field.len]
                        .copy_from_slice(&source[source_start..source_start + field.len]);
                }
                assert_eq!(
                    output, expected,
                    "epoch={epoch} offsets={offsets:?} prefix={prefix}"
                );
            }
            for count in [0, 1, 2, 3, 4, 5, 63, 64, 65] {
                let mut output = [0xa5; ROWS * 16 + 2];
                assert_eq!(
                    memory.copy_records(
                        RecordSources::Strided {
                            base: source.as_ptr() as usize + 1,
                            stride: 7,
                            count,
                        },
                        &RecordLayout::new(fields, 16).unwrap(),
                        &mut output[1..1 + ROWS * 16],
                    ),
                    count * 2
                );
                let mut expected = [0xa5; ROWS * 16 + 2];
                for row in 0..count {
                    for field in fields {
                        let source_start = 1 + row * 7 + field.source_offset;
                        let start = 1 + row * 16 + field.destination_offset;
                        expected[start..start + field.len]
                            .copy_from_slice(&source[source_start..source_start + field.len]);
                    }
                }
                assert_eq!(
                    output, expected,
                    "epoch={epoch} offsets={offsets:?} count={count}"
                );
            }
        }
    }
    assert_eq!(
        unsafe {
            seh_guarded_copy_records(
                metadata.at(1) as *const usize,
                0,
                0,
                0,
                layouts.at(1) as *const RecordField,
                2,
                16,
                metadata.at(1) as *mut u8,
            )
        },
        0
    );
}

#[test]
fn packed_two_future_endpoint_hints_do_not_consume_guards() {
    const ROWS: usize = 9;
    let pages = Pages::new(ROWS * 2);
    let pointers: [usize; ROWS] = std::array::from_fn(|row| pages.at(row * 2));
    let fields = packed_two_fields([63, PAGE + 61]);
    for (failed_row, future_row) in [(0, 1), (0, 4), (1, 5), (4, 8)] {
        for failed_field in 0..2 {
            for future_field in 0..2 {
                let failed_page = failed_row * 2 + failed_field;
                let future_page = future_row * 2 + future_field;
                pages.protect(failed_page, NOACCESS);
                pages.protect(future_page, READWRITE | GUARD);
                let mut output = [0xa5; ROWS * 16];
                assert_eq!(
                    gather(&pointers, &fields, ROWS * 2, 16, &mut output),
                    failed_row * 2 + failed_field
                );
                assert_eq!(pages.protect(failed_page, READWRITE), NOACCESS);
                assert_eq!(pages.protect(future_page, READWRITE), READWRITE | GUARD);
                pages.protect(future_page, READWRITE | GUARD);
                let memory = unsafe { LiveMemory::new() };
                let mut bytes = [0xa5; 8];
                assert!(!memory.copy(
                    pointers[future_row] + fields[future_field].source_offset,
                    &mut bytes[..fields[future_field].len],
                ));
                assert_eq!(bytes, [0xa5; 8]);
                assert_eq!(pages.protect(future_page, READWRITE), READWRITE | GUARD);
            }
        }
    }
}

fn packed_five_fields(offsets: [usize; 5]) -> [RecordField; 5] {
    let widths = [12, 16, 8, 8, 8];
    let destinations = [0, 12, 28, 36, 44];
    std::array::from_fn(|index| RecordField {
        source_offset: offsets[index],
        destination_offset: destinations[index],
        len: widths[index],
    })
}

#[test]
fn packed_five_dynamic_offsets_duplicates_and_every_metadata_prefix() {
    const ROWS: usize = 9;
    let metadata = Pages::new(2);
    metadata.protect(1, NOACCESS);
    let layouts = Pages::new(2);
    layouts.protect(1, NOACCESS);
    let layout_start = layouts.at(1) - 5 * size_of::<RecordField>();
    for epoch in 0..2 {
        let source: [u8; 1024] = std::array::from_fn(|index| (index * 37 + epoch * 73) as u8);
        for offsets in [[0, 0x158, 0x170, 0x198, 0x1c0], [7, 74, 11, 259, 31]] {
            let layout = packed_five_fields(offsets);
            for (index, field) in layout.iter().enumerate() {
                unsafe { (layout_start as *mut RecordField).add(index).write(*field) };
            }
            let fields =
                unsafe { std::slice::from_raw_parts(layout_start as *const RecordField, 5) };
            let offsets = [61, 4, 61, 127, 4, 61, 0, 63, 61];
            for prefix in 0..=ROWS * 5 {
                let rows = prefix.div_ceil(5);
                let pointer_start = metadata.at(1) - rows * size_of::<usize>();
                for (row, offset) in offsets[..rows].iter().enumerate() {
                    unsafe {
                        (pointer_start as *mut usize)
                            .add(row)
                            .write(source.as_ptr() as usize + offset);
                    }
                }
                let pointers =
                    unsafe { std::slice::from_raw_parts(pointer_start as *const usize, rows) };
                let mut output = [0xa5; ROWS * 52 + 2];
                assert_eq!(
                    gather(pointers, fields, prefix, 52, &mut output[1..1 + ROWS * 52]),
                    prefix
                );
                let mut expected = [0xa5; ROWS * 52 + 2];
                for index in 0..prefix {
                    let row = index / 5;
                    let field = fields[index % 5];
                    let source_start = offsets[row] + field.source_offset;
                    let start = 1 + row * 52 + field.destination_offset;
                    expected[start..start + field.len]
                        .copy_from_slice(&source[source_start..source_start + field.len]);
                }
                assert_eq!(output, expected, "epoch={epoch} prefix={prefix}");
            }
        }
    }
    assert_eq!(
        unsafe {
            seh_guarded_copy_records(
                metadata.at(1) as *const usize,
                0,
                0,
                0,
                layouts.at(1) as *const RecordField,
                5,
                52,
                metadata.at(1) as *mut u8,
            )
        },
        0
    );
}

#[test]
fn packed_five_future_endpoint_hints_do_not_consume_guards() {
    const ROWS: usize = 9;
    let pages = Pages::new(ROWS * 5);
    let pointers: [usize; ROWS] = std::array::from_fn(|row| pages.at(row * 5));
    let fields = packed_five_fields(std::array::from_fn(|field| field * PAGE + 61));
    for (failed_row, future_row) in [(0, 4), (1, 5), (4, 8)] {
        for failed_field in 0..5 {
            for future_field in 0..5 {
                let failed_page = failed_row * 5 + failed_field;
                let future_page = future_row * 5 + future_field;
                pages.protect(failed_page, NOACCESS);
                pages.protect(future_page, READWRITE | GUARD);
                let mut output = [0xa5; ROWS * 52];
                assert_eq!(
                    gather(&pointers, &fields, ROWS * 5, 52, &mut output),
                    failed_row * 5 + failed_field
                );
                assert_eq!(pages.protect(failed_page, READWRITE), NOACCESS);
                assert_eq!(pages.protect(future_page, READWRITE), READWRITE | GUARD);
                pages.protect(future_page, READWRITE | GUARD);
                let memory = unsafe { LiveMemory::new() };
                let mut bytes = [0xa5; 16];
                assert!(!memory.copy(
                    pointers[future_row] + fields[future_field].source_offset,
                    &mut bytes[..fields[future_field].len]
                ));
                assert_eq!(bytes, [0xa5; 16]);
                assert_eq!(pages.protect(future_page, READWRITE), READWRITE | GUARD);
            }
        }
    }
}

#[test]
fn packed_five_canonical_preflight_and_native_minus_one_containment() {
    const NONCANONICAL: usize = 0x0000_8000_0000_0000;
    let source: [u8; 128] = std::array::from_fn(|index| (index * 37) as u8);
    let fields = packed_five_fields([0, 16, 32, 40, 48]);
    let valid = source.as_ptr() as usize;
    let memory = unsafe { LiveMemory::new() };
    for invalid in [0, NONCANONICAL, usize::MAX] {
        let pointers = [valid, invalid, valid];
        let mut output = [0xa5; 3 * 52];
        assert_eq!(
            record_source_prefix(
                RecordSources::Pointers(&pointers),
                &RecordLayout::new(&fields, usize::MAX).unwrap()
            ),
            5
        );
        assert_eq!(
            memory.copy_records(
                RecordSources::Pointers(&pointers),
                &RecordLayout::new(&fields, 52).expect("valid record layout"),
                &mut output
            ),
            5
        );
        let mut expected = [0xa5; 3 * 52];
        for field in fields {
            expected[field.destination_offset..field.destination_offset + field.len]
                .copy_from_slice(&source[field.source_offset..field.source_offset + field.len]);
        }
        assert_eq!(output, expected);
    }
    for invalid_field in 0..5 {
        let mut layout = fields;
        layout[invalid_field].source_offset = usize::MAX;
        let mut output = [0xa5; 52];
        assert_eq!(
            record_source_prefix(
                RecordSources::Pointers(&[valid]),
                &RecordLayout::new(&layout, usize::MAX).unwrap()
            ),
            invalid_field
        );
        assert_eq!(
            memory.copy_records(
                RecordSources::Pointers(&[valid]),
                &RecordLayout::new(&layout, 52).expect("valid record layout"),
                &mut output
            ),
            invalid_field
        );
        let mut expected = [0xa5; 52];
        for field in &fields[..invalid_field] {
            expected[field.destination_offset..field.destination_offset + field.len]
                .copy_from_slice(&source[field.source_offset..field.source_offset + field.len]);
        }
        assert_eq!(output, expected);
    }
    let pages = Pages::new(1);
    pages.protect(0, NOACCESS);
    let mut layout = fields;
    layout[4].source_offset = NONCANONICAL.checked_sub(pages.at(0)).unwrap();
    let mut output = [0xa5; 52];
    assert_eq!(
        record_source_prefix(
            RecordSources::Pointers(&[pages.at(0)]),
            &RecordLayout::new(&layout, usize::MAX).unwrap()
        ),
        4
    );
    assert_eq!(
        memory.copy_records(
            RecordSources::Pointers(&[pages.at(0)]),
            &RecordLayout::new(&layout, 52).expect("valid record layout"),
            &mut output
        ),
        0,
        "earlier owned unreadable field beats a later noncanonical field"
    );
    assert_eq!(output, [0xa5; 52]);
    assert_eq!(pages.protect(0, READWRITE), NOACCESS);
    let bad = [0x0072_6f74_6361_665fusize];
    assert_eq!(
        unsafe {
            seh_guarded_copy_records(
                bad.as_ptr(),
                0,
                0,
                5,
                fields.as_ptr(),
                5,
                52,
                output.as_mut_ptr(),
            )
        },
        0
    );
    assert_eq!(output, [0xa5; 52]);
}
