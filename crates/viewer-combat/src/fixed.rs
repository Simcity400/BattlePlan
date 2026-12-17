
pub(super) const ONE: i64 = 100_000;
pub(super) const EXCEPTIONAL: i64 = 0xffff_ffff;

pub(super) fn mul(a: i64, b: i64) -> i64 {
    a.wrapping_mul(b) / ONE
}

pub(super) const TRAP: &str =
    "the native fixed5 division traps on this quotient (a wrapped product of i64::MIN over -1)";

pub(super) fn exceptional(value: i64) -> bool {
    (value as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd
}

pub(super) fn ratio(numerator: i64, denominator: i64, zero: i64) -> Option<i64> {
    if denominator == 0 {
        return Some(zero);
    }
    if exceptional(numerator) {
        return Some(EXCEPTIONAL);
    }
    numerator.wrapping_mul(ONE).checked_div(denominator)
}

pub(super) fn fraction(value: i64, maximum: i64) -> Option<i64> {
    ratio(value, maximum, EXCEPTIONAL)
}

pub(super) fn round(value: i64) -> i32 {
    (value.wrapping_add(if value < 0 { -50_000 } else { 50_000 }) / ONE) as i32
}
