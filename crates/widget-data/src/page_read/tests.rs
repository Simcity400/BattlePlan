use super::*;

fn hour() -> i32 {
    crate::date::engine_hour(crate::date::GameDate { year: 1941, month: 1, day: 1, hour: 12 }).expect("a game hour")
}

fn at(track: u32, hour: i32, dataset: usize) -> Waiting {
    Waiting { read: Read { track, hour }, dataset, long: false }
}

fn long(wait: Waiting) -> Waiting {
    Waiting { long: true, ..wait }
}

#[test]
fn a_tile_awaits_a_read_only_while_it_has_nothing_drawn_and_its_chip_spins() {
    assert_eq!(awaits(true, Some(TimeChip::Reading { hour: hour(), spinner: true })), Some(hour()));
    assert_eq!(awaits(true, Some(TimeChip::Reading { hour: hour(), spinner: true }.as_static())), Some(hour()));
    assert_eq!(awaits(true, Some(TimeChip::Reading { hour: hour(), spinner: false })), None, "a chip that stopped spinning has its answer");
    assert_eq!(awaits(true, Some(TimeChip::Held { hour: hour() - 1 })), None, "a held picture is not a tile saying Reading");
    assert_eq!(awaits(false, Some(TimeChip::Reading { hour: hour(), spinner: true })), None, "a tile keeping its picture says no words");
    assert_eq!(awaits(true, None), None);
}

#[test]
fn the_page_says_a_read_once_only_while_more_than_one_tile_waits_on_it() {
    assert_eq!(PageRead::step(None, &[long(at(0, hour(), 1))]), None, "a tile waiting alone keeps its own words");
    assert_eq!(PageRead::step(None, &[long(at(0, hour(), 1)), long(at(0, hour() + 1, 2))]), None, "two tiles reading two hours are two reads");
    assert_eq!(PageRead::step(None, &[long(at(0, hour(), 1)), long(at(1, hour(), 2))]), None, "two campaigns reading one hour are two reads");
    let started = PageRead::step(None, &[at(0, hour(), 1), at(0, hour(), 2), at(0, hour() + 9, 3)]).expect("two tiles wait on one read");
    assert!(started.quiets(Read { track: 0, hour: hour() }));
    assert!(!started.quiets(Read { track: 0, hour: hour() + 9 }), "a tile reading another hour keeps its own words");
    assert_eq!(started.note(&[at(0, hour(), 1), at(0, hour(), 2)]), None, "a read no tile would yet name is not named by the page either");
    let named = PageRead::step(Some(started), &[at(0, hour(), 1), long(at(0, hour(), 2))]).expect("still reading");
    assert_eq!(named.note(&[at(0, hour(), 1), long(at(0, hour(), 2))]).map(|note| note.title), Some("Reading · 1 Jan 1941".to_owned()), "named in the words the tiles would have used, once they would have");
}

#[test]
fn the_page_read_takes_the_read_most_tiles_wait_on_and_keeps_it_to_its_end() {
    let waiting = [at(0, hour() + 5, 1), at(0, hour() + 5, 2), at(0, hour(), 3), at(0, hour(), 4), long(at(0, hour(), 5))];
    let read = PageRead::step(None, &waiting).expect("a shared read");
    assert_eq!(read.read(), Read { track: 0, hour: hour() });
    let left = [at(0, hour(), 5), at(0, hour() + 5, 1), at(0, hour() + 5, 2)];
    let kept = PageRead::step(Some(read), &left).expect("one tile of the read still waits");
    assert_eq!(kept.read(), Read { track: 0, hour: hour() }, "the read the page names does not jump while it lasts");
    assert!(kept.quiets(Read { track: 0, hour: hour() }), "its last tile stays quiet: the page still speaks for it");
    let note = kept.note(&left).expect("named once a tile waited long");
    assert_eq!(note.title, "Reading · 1 Jan 1941");
    assert_eq!(note.progress, Some((2, 3)), "datasets read of datasets asked");
    assert_eq!(note.value().as_deref(), Some("2 of 3 datasets read"));
    assert_eq!(PageRead::step(Some(kept), &[at(0, hour() + 5, 1), at(0, hour() + 5, 2)]).map(|r| r.read()), Some(Read { track: 0, hour: hour() + 5 }), "a finished read gives way to the next shared one");
}

#[test]
fn a_dataset_two_tiles_share_is_asked_once_and_a_tile_that_joins_is_counted() {
    let read = PageRead::step(None, &[long(at(0, hour(), 7)), at(0, hour(), 7)]).expect("two tiles wait on one dataset");
    let joined = PageRead::step(Some(read), &[at(0, hour(), 7), at(0, hour(), 8)]).expect("still reading");
    let note = joined.note(&[at(0, hour(), 8)]).expect("named");
    assert_eq!(note.progress, Some((1, 2)));
    assert_eq!(note.value().as_deref(), Some("1 of 2 datasets read"));
    assert_eq!(note.fraction(), Some(0.5));
}

#[test]
fn a_read_that_ends_in_a_refusal_leaves_the_page_saying_nothing() {
    let read = PageRead::step(None, &[long(at(0, hour(), 1)), long(at(0, hour(), 2))]);
    assert_eq!(PageRead::step(read, &[]), None, "refused tiles no longer wait, so the page names no read and each tile says its own reason");
}

#[test]
fn tiles_sharing_a_read_stay_quiet_while_another_message_holds_the_bar() {
    let waiting = [long(at(0, hour(), 1)), long(at(0, hour(), 2))];
    let (read, note) = settle(None, &waiting, true);
    assert!(read.as_ref().is_some_and(|read| read.quiets(Read { track: 0, hour: hour() })), "the tiles sharing the read are quiet whichever message the bar shows");
    assert_eq!(note, None, "the bar shows the other message");
    let (read, note) = settle(read, &waiting, false);
    assert!(read.is_some() && note.is_some(), "once the bar is free it names the read");
    assert_eq!(settle(None, &[long(at(0, hour(), 1))], true).0, None, "a tile waiting alone keeps its words");
}
