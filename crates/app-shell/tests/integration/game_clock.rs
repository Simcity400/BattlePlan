use widget_core::date::{HOUR_EPOCH, format_date_time, format_day, game_date};

const HOURS_PER_YEAR: i32 = 8760;

fn the_games_clock(raw: i32) -> String {
    let elapsed = raw - HOUR_EPOCH;
    let date = game_date(raw).expect("a hour after the epoch has a date");
    format!(" {}:00, {} {}, {}", elapsed % 24 + 1, date.day, date.month, elapsed / HOURS_PER_YEAR)
}

#[test]
fn every_hour_of_a_day_reads_as_the_games_top_bar_clock_with_the_last_hour_as_24_00_on_the_same_day() {
    let new_year = HOUR_EPOCH + 1936 * HOURS_PER_YEAR;
    for raw in new_year..new_year + 48 {
        let game = the_games_clock(raw);
        let hour: u32 = game.trim_start().split(':').next().and_then(|hour| hour.parse().ok()).expect("the game's clock leads with its hour");
        let ours = format_date_time(raw);
        assert!(ours.ends_with(&format!("{hour:02}:00")), "hour {raw}: the game shows{game}, BattlePlan shows {ours}");
        assert_eq!(format_day(raw), if raw - new_year < 24 { "1 Jan 1936" } else { "2 Jan 1936" }, "hour {raw}: the game shows{game}");
    }
    assert_eq!(format_date_time(new_year + 11), "1 Jan 1936 · 12:00", "the campaign start, 1936.1.1.12, reads as the game's 12:00, 1 January 1936");
    assert_eq!(format_date_time(new_year + 23), "1 Jan 1936 · 24:00", "the game's last hour of 1 January is 24:00 on 1 January, not 00:00 on 2 January");
}
