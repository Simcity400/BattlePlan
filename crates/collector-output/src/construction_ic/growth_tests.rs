use super::*;


fn assert_burst(output: &[Entry], count: usize) {
    assert!(
        output[..count]
            .iter()
            .enumerate()
            .all(|(index, entry)| entry.line == index as u64 + 1 && entry.amount == index as i64)
    );
}

fn append_burst(count: usize) {
    let _writer = OBSERVATION.enter();
    for index in 0..count {
        append(Entry {
            line: index as u64 + 1,
            amount: index as i64,
            ..Entry::default()
        });
    }
}

#[test]
fn a_burst_past_the_log_is_kept_whole_and_its_demand_survives_consumption() {
    let _lock = test_lock();
    observe_for_test(true, 0);
    // SAFETY: Test holds `test_lock()` with construction-IC hooks quiescent.
    unsafe { reset_log_for_test(5_000) };
    append_burst(70_003);
    let mut output = Vec::new();
    let loss = drain(&mut output).unwrap();
    assert_eq!((loss.copied, loss.pending), (70_003, 70_003));
    assert_burst(&output, 70_003);
    assert_eq!(OBSERVATION.required.load(Ordering::Acquire), 70_003);
    presize(1);
    unsafe { install_offered() };
    collect();
    assert_eq!(capacity(), 70_003);
    let after = drain(&mut output).unwrap();
    assert_eq!((after.epoch, after.first), (loss.epoch, loss.cursor));
    observe_for_test(false, 0);
}
