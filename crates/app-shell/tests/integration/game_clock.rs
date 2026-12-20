use widget_core::date::{HOUR_EPOCH, format_date_time, format_day, game_date};
use widget_core::date_axis::{Step, Unit, label};

const HOURS_PER_YEAR: i32 = 8760;

#[test]
fn every_hour_of_a_day_reads_as_the_games_top_bar_clock_with_the_last_hour_as_24_00_on_the_same_day() {
    let new_year = HOUR_EPOCH + 1936 * HOURS_PER_YEAR;
    let hourly = Step { unit: Unit::Hour, every: 1 };
    for raw in new_year..new_year + 48 {
        let game = format!("{:02}:00", (raw - HOUR_EPOCH) % 24 + 1);
        let day = if raw - new_year < 24 { "1 Jan 1936" } else { "2 Jan 1936" };
        assert_eq!(format_date_time(raw), format!("{day} · {game}"), "hour {raw}: the game's top bar shows {game} on {day}");
        assert_eq!(format_day(raw), day, "hour {raw}: the game shows {game} on {day}");
        let date = game_date(raw).expect("a hour after the epoch has a date");
        assert_eq!(label(hourly, date, false, false), game, "hour {raw}: an hourly timeline tick reads as the game's clock");
    }
    assert_eq!(format_date_time(new_year + 11), "1 Jan 1936 · 12:00", "the campaign start, 1936.1.1.12, reads as the game's 12:00, 1 January 1936");
}
