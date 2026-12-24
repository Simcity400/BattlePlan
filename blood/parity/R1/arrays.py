"""Writes blood/pkg/record/rows/arrays.blood, the nested form of arrays, for the lengths that recorded values have.

    python blood/parity/R1/arrays.py [--check]
"""
from pathlib import Path
import sys

TARGET = Path(__file__).resolve().parents[2] / "pkg" / "record" / "rows" / "arrays.blood"
LENGTHS = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 15, 16, 17, 18, 19, 22, 23, 24, 27, 36, 52, 80]

HEAD = '''/// Arrays inside a nested value. They are written without a count, because every reader knows it. Blood has no constant
/// generics, so each length has an `impl` of its own. Written by blood/parity/R1/arrays.py.
namespace record.rows

pub fn put_array<T: Value>(x: [T], mut out: std.bytes.Bytes) fails { record.Invalid } { for item in x { Value.put(item, mut out)? } }

pub fn round_items<T: Value>(mut x: [T]) { for item in mut x { Value.round(mut item) } }

pub fn all_zero<T: Value>(x: [T]) -> bool {
    if !Value.has_zero<T>() { return false }
    for item in x { if !Value.is_zero(item) { return false } }
    true
}

/// Refuses an array that the bytes left can't hold.
pub fn check_array<T: Value>(bytes: [u8], at: u64, count: u64) fails { record.Invalid } {
    if Value.least<T>() * count > bytes.len() - at { fail record.Invalid { why: "nested array exceeds remaining payload" } }
}
'''


def array(length):
    zeros = ", ".join(["Value.zero()"] * length)
    takes = ", ".join(["Value.take(bytes, mut at)?"] * length)
    return f'''
impl<T: Value> Value for [T; {length}] {{
    fn zero() -> [T; {length}] {{ [{zeros}] }}
    fn has_zero() -> bool {{ Value.has_zero<T>() }}
    fn is_zero(x: [T; {length}]) -> bool {{ all_zero(x) }}
    fn put(x: [T; {length}], mut out: std.bytes.Bytes) fails {{ record.Invalid }} {{ put_array(x, mut out)? }}
    fn take(bytes: [u8], mut at: u64) -> [T; {length}] fails {{ record.Invalid }} {{
        check_array<T>(bytes, at, {length})?
        [{takes}]
    }}
    fn least() -> u64 {{ Value.least<T>() * {length} }}
    fn has_steps() -> bool {{ Value.has_steps<T>() }}
    fn round(mut x: [T; {length}]) {{ round_items(mut x) }}
    fn is_restored() -> bool {{ Value.is_restored<T>() }}
}}
'''


text = HEAD + "".join(array(length) for length in LENGTHS)
if "--check" not in sys.argv[1:]:
    TARGET.write_text(text, encoding="utf-8", newline="\n")
elif TARGET.read_text(encoding="utf-8") != text:
    sys.exit(f"{TARGET} is not what this script writes: run it without --check")
