use std::collections::BTreeSet;

use dataset::form::Carry;
use dataset::{Facts, Registration, Seed, Stored};
use recorder_forms::back::{self, Route};
use recorder_forms::{decl, instances, monthly};

fn load_hour(registration: Registration) -> String {
    let answers: BTreeSet<bool> = instances(registration.descriptor())
        .iter()
        .map(|instance| match registration {
            Registration::Chain(dataset) => (dataset.open)(instance, &Facts::default()).takes_up_load_hour(),
            Registration::Stream(dataset) => (dataset.open)(instance, &Facts::default()).takes_up_load_hour(),
        })
        .collect();
    answers.iter().map(|taken| if *taken { "takes" } else { "leaves" }).collect::<Vec<_>>().join("+")
}

fn kind(registration: Registration) -> &'static str {
    match (registration.chain(), registration.streams()) {
        (true, None) => "table",
        (true, Some(_)) => "table with series",
        (false, Some(dataset::stream::Kind::Series)) => "series",
        (false, Some(dataset::stream::Kind::History)) => "history",
        (false, Some(dataset::stream::Kind::Log)) => "log",
        (false, None) => "stream",
    }
}

fn way(registration: Registration) -> &'static str {
    let from_branch = matches!(registration.seed(), Seed::BranchStart | Seed::RunCarried);
    if monthly::is_monthly(registration.name()) {
        return "every run, by the months";
    }
    match registration.form() {
        Some(form) if form.walked.is_some() && registration.chain() && registration.inputs().is_empty() => {
            if registration.seed() == Seed::BranchStart { "every run, walked in one" } else { "walked within the run" }
        }
        Some(form) if form.walked.is_some() => "refused",
        Some(form) => match form.carry {
            Carry::Union => "every run, united",
            Carry::Concatenate => "every run, one after another",
            Carry::Local => "none, each run its own",
            Carry::None if from_branch => "carried runs, by its state",
            Carry::None => "none, and says so",
        },
        None if registration.seed() == Seed::RunCarried => "carried runs, by run_carry",
        None if matches!(registration.seed(), Seed::Hour | Seed::HourBefore) => "none, the hour tells all",
        None => "refused",
    }
}

fn main() {
    catalogue::install(&catalogue_native::REGISTRY);
    let mut seen = BTreeSet::new();
    let mut rows = Vec::new();
    for registration in catalogue::datasets() {
        if !seen.insert(registration.name()) {
            continue;
        }
        let stored = match registration.stored() {
            Stored::Nothing => "nothing".to_owned(),
            Stored::Rows(_) => "rows".to_owned(),
            Stored::Form(form) => format!("{:?} {:?} {:?}", form.shape, form.carry, form.served),
        };
        let route = match back::route(registration) {
            Route::Rows => "rows",
            Route::Form(_) => "form",
            Route::Walked => "walked",
            Route::Unwritten(_) => "windows only",
        };
        let state = decl::written_of(registration.name()).is_some_and(|decl| recorder_forms::carried(decl, registration));
        rows.push(format!(
            "{}\t{}\t{:?}\t{stored}\t{route}\t{}\t{}\t{}",
            registration.name(),
            kind(registration),
            registration.seed(),
            way(registration),
            load_hour(registration),
            if state { "carry table" } else { "" }
        ));
    }
    rows.sort();
    println!("dataset\tkind\tseed\tstored\troute\tpasses into\tload hour\tstate");
    for row in rows {
        println!("{row}");
    }
}
