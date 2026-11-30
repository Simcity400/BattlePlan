mod support;

use std::path::Path;
use support::{Keyed, Profile, Scratch, key, table_states};
use timeline::{Span, Writer};

#[test]
fn a_writer_removes_its_file_from_the_folder_it_was_opened_in() {
    let start = std::env::current_dir().expect("working directory");
    let (first, second) = (Scratch::new("cwd-first"), Scratch::new("cwd-second"));
    let span = Span::new(0, 47).expect("span");
    let states = table_states(1, Profile { rows: 4, columns: 2, change_per_mille: 500, rows_per_change: 1, churn_per_mille: 0 }, 2);
    for resumed in [false, true] {
        std::env::set_current_dir(&first.0).expect("enter the first folder");
        let mut writer = Writer::create(Path::new("t.bptl"), &key("cwd"), span, Keyed::default(), &states[0]).expect("create");
        if resumed {
            drop(writer);
            writer = Writer::resume(Path::new("t.bptl"), &key("cwd"), Keyed::default()).expect("resume");
        }
        std::env::set_current_dir(&second.0).expect("enter the second folder");
        writer.remove_file().expect("remove");
        let left = first.file("t.bptl").exists();
        std::env::set_current_dir(&start).expect("return");
        assert!(!left, "resumed {resumed}: the file is gone from the first folder");
    }
}
