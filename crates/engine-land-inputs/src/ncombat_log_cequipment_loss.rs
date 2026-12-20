
use engine_sites::Rva;
pub const VTABLE_RVA: Rva = Rva(0x029d_9ef0);
pub const REASON: usize = 0x08;
pub const DATE: usize = 0x18;
pub const POOL: usize = 0x28;
pub const SIZE: usize = 0x68;

pub use game_values::calendar::{month_bucket, month_zero_based};

#[cfg(test)]
mod tests {
    use super::*;
    use game_values::calendar::{DAYS_PER_YEAR, HOUR_EPOCH, HOURS_PER_DAY, MONTH_LENGTHS};

    fn hour(year: i32, month: usize, day: i32, hour: i32) -> i32 {
        let days: i32 = MONTH_LENGTHS[..month - 1].iter().sum::<i32>() + day - 1;
        HOUR_EPOCH + year * DAYS_PER_YEAR * HOURS_PER_DAY + days * HOURS_PER_DAY + hour
    }

    #[test]
    fn month_bucket_follows_the_games_calendar() {
        assert_eq!(hour(1943, 11, 1, 18), 60_827_994);
        assert_eq!(month_zero_based(60_827_994), 10);
        assert_eq!(month_bucket(60_827_994), 1943 * 12 + 10);
        assert_eq!(month_bucket(hour(1943, 10, 31, 23)), 1943 * 12 + 9);
        assert_eq!(month_bucket(hour(1943, 11, 1, 0)), 1943 * 12 + 10);
        assert_eq!(month_bucket(hour(1943, 12, 31, 23)), 1943 * 12 + 11);
        assert_eq!(month_bucket(hour(1944, 1, 1, 0)), 1944 * 12);
        assert_eq!(month_bucket(hour(1942, 2, 14, 5)), 23_305);
    }
}
