use super::Store;
use replay_data::rows::TableId;
use std::{cell::RefCell, collections::BTreeSet, fmt};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub enum Identity {
    Input {
        table: TableId,
        field: String,
        scope: Option<Store>,
    },
    Unsupported(String),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct Failure {
    message: String,
    identities: BTreeSet<Identity>,
}

thread_local! {
    static CAPTURES: RefCell<Vec<BTreeSet<Identity>>> = const { RefCell::new(Vec::new()) };
    static DEFERRED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static RESOLUTIONS: RefCell<Vec<BTreeSet<Identity>>> = const { RefCell::new(Vec::new()) };
}

fn record_resolutions(identities: &BTreeSet<Identity>) {
    record(identities);
    RESOLUTIONS.with(|captures| {
        for capture in captures.borrow_mut().iter_mut() {
            capture.extend(identities.iter().cloned());
        }
    });
}

pub(crate) fn resolutions<T>(run: impl FnOnce() -> T) -> (T, BTreeSet<Identity>) {
    RESOLUTIONS.with(|captures| captures.borrow_mut().push(BTreeSet::new()));
    struct Pop;
    impl Drop for Pop {
        fn drop(&mut self) {
            RESOLUTIONS.with(|captures| {
                captures.borrow_mut().pop();
            });
        }
    }
    let pop = Pop;
    let value = run();
    let failures =
        RESOLUTIONS.with(|captures| std::mem::take(captures.borrow_mut().last_mut().unwrap()));
    drop(pop);
    (value, failures)
}

#[derive(Clone, Debug)]
pub(crate) struct Resolved<T> {
    value: T,
    failures: BTreeSet<Identity>,
}
impl<T> Resolved<T> {
    pub(crate) fn new(run: impl FnOnce() -> T) -> Self {
        let (value, failures) = resolutions(run);
        Self { value, failures }
    }

    pub(crate) fn value(&self) -> &T {
        record_resolutions(&self.failures);
        &self.value
    }
}

pub(crate) fn reference<T>(
    value: Option<T>,
    positive: bool,
    missing: impl FnOnce() -> Failure,
) -> Option<T> {
    if value.is_none() && positive {
        missing().resolution_failed();
    }
    value
}

pub(crate) fn missing_reference(table: TableId, scope: Option<Store>) -> Failure {
    Failure::input(
        table,
        "",
        scope,
        format!("{}: the object it refers to is not recorded", table.words()),
    )
}

pub(crate) fn membership(found: bool, complete: bool, missing: impl FnOnce() -> Failure) -> bool {
    if !found && !complete {
        missing().resolution_failed();
    }
    found
}

fn record(identities: &BTreeSet<Identity>) {
    if DEFERRED.with(|depth| depth.get()) != 0 {
        return;
    }
    CAPTURES.with(|captures| {
        for capture in captures.borrow_mut().iter_mut() {
            capture.extend(identities.iter().cloned());
        }
    });
}

impl Failure {
    pub(crate) fn input(
        table: TableId,
        field: impl Into<String>,
        scope: Option<Store>,
        message: impl Into<String>,
    ) -> Self {
        let identities = BTreeSet::from([Identity::Input {
            table,
            field: field.into(),
            scope,
        }]);
        record_resolutions(&identities);
        Self {
            message: message.into(),
            identities,
        }
    }

    pub fn context(self, context: impl FnOnce(&str) -> String) -> Self {
        Self {
            message: context(&self.message),
            ..self
        }
    }

    pub fn merge(failures: impl IntoIterator<Item = Self>) -> Self {
        let mut identities = BTreeSet::new();
        let mut messages = Vec::new();
        for failure in failures {
            identities.extend(failure.identities);
            messages.push(failure.message);
        }
        Self {
            message: messages.join("; "),
            identities,
        }
    }

    pub(crate) fn reached(&self) {
        record(&self.identities);
    }

    pub(crate) fn resolution_failed(&self) {
        record_resolutions(&self.identities);
    }

    pub(crate) fn input_tables(&self) -> impl Iterator<Item = TableId> + '_ {
        self.identities.iter().filter_map(|identity| match identity {
            Identity::Input { table, .. } => Some(*table),
            Identity::Unsupported(_) => None,
        })
    }

    pub(crate) fn consumed(&self) {
        self.reached();
    }

    fn canonical(identity: Identity) -> Self {
        let message = match &identity {
            Identity::Input {
                table,
                field,
                scope,
            } => format!("{}: not available or refused", subject(*table, field, *scope)),
            Identity::Unsupported(why) => why.clone(),
        };
        Self {
            message,
            identities: BTreeSet::from([identity]),
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        let identities = BTreeSet::from([Identity::Unsupported(message.clone())]);
        record(&identities);
        Self {
            message,
            identities,
        }
    }
}
impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}
impl std::ops::Deref for Failure {
    type Target = str;
    fn deref(&self) -> &str {
        &self.message
    }
}
impl std::borrow::Borrow<str> for Failure {
    fn borrow(&self) -> &str {
        &self.message
    }
}
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Failure {}
impl PartialEq<str> for Failure {
    fn eq(&self, other: &str) -> bool {
        self.message == other
    }
}
impl PartialEq<&str> for Failure {
    fn eq(&self, other: &&str) -> bool {
        self.message == *other
    }
}
impl PartialEq<String> for Failure {
    fn eq(&self, other: &String) -> bool {
        self.message == *other
    }
}

pub fn capture<T>(run: impl FnOnce() -> T) -> (T, BTreeSet<Failure>) {
    CAPTURES.with(|captures| captures.borrow_mut().push(BTreeSet::new()));
    struct Pop;
    impl Drop for Pop {
        fn drop(&mut self) {
            CAPTURES.with(|captures| {
                captures.borrow_mut().pop();
            });
        }
    }
    let pop = Pop;
    let value = run();
    let failures =
        CAPTURES.with(|captures| std::mem::take(captures.borrow_mut().last_mut().unwrap()));
    drop(pop);
    (
        value,
        failures.into_iter().map(Failure::canonical).collect(),
    )
}

pub(crate) trait FrameInputs {
    fn trigger_table<T: replay_data::rows::TableSchema>(&self) -> Result<&[T::Row], Failure>;
}

pub(crate) fn input_error(table: TableId, why: std::io::Error) -> Failure {
    let failure = Failure::input(table, "", None, why.to_string());
    failure.resolution_failed();
    failure
}
pub(crate) fn complete_table<F, T>(
    frame: &F,
    mask: u64,
) -> Result<replay_frame::frame::Rowset<'_, T::Row>, Failure>
where
    F: replay_frame::frame::Tables + ?Sized,
    T: replay_data::rows::TableSchema,
{
    frame.complete_rows::<T>(mask).map_err(|why| {
        let failure = Failure::input(T::ID, "", None, why.to_string());
        failure.resolution_failed();
        failure
    })
}

impl FrameInputs for replay_frame::frame::DecodedFrame {
    fn trigger_table<T: replay_data::rows::TableSchema>(&self) -> Result<&[T::Row], Failure> {
        self.complete::<T>().map_err(|why| {
            let failure = Failure::input(T::ID, "", None, why.to_string());
            failure.resolution_failed();
            failure
        })
    }
}

impl FrameInputs for dyn replay_frame::frame::DecodedSource + '_ {
    fn trigger_table<T: replay_data::rows::TableSchema>(&self) -> Result<&[T::Row], Failure> {
        self.complete::<T>().map_err(|why| {
            let failure = Failure::input(T::ID, "", None, why.to_string());
            failure.resolution_failed();
            failure
        })
    }
}

pub(crate) fn optional<'a, T>(
    value: &'a replay_data::rows::Recorded<Option<T>>,
    table: TableId,
    field: &str,
    scope: Option<Store>,
) -> Result<&'a T, Failure> {
    let name = subject(table, field, scope);
    value
        .require(&name)
        .map_err(|why| Failure::input(table, field, scope, why))?
        .as_ref()
        .ok_or_else(|| Failure::input(table, field, scope, format!("{name}: not captured")))
}

fn subject(table: TableId, field: &str, scope: Option<Store>) -> String {
    let mut out = table.words();
    if !field.is_empty() {
        out.push_str(", ");
        out.push_str(&field.replace('_', " "));
    }
    let whose = match scope {
        None | Some(Store::Global) => None,
        Some(Store::Country(id)) => Some(format!("country {id}")),
        Some(Store::State(id)) => Some(format!("state {id}")),
        Some(Store::Character(id)) => Some(format!("character {id}")),
        Some(Store::Project { id, .. }) => Some(format!("project {id}")),
        Some(Store::IndustrialOrganisation(id)) => Some(format!("industrial organisation {id}")),
    };
    if let Some(whose) = whose {
        out.push_str(" of ");
        out.push_str(&whose);
    }
    out
}

pub(crate) fn deferred<T>(run: impl FnOnce() -> T) -> T {
    DEFERRED.with(|depth| depth.set(depth.get() + 1));
    struct Resume;
    impl Drop for Resume {
        fn drop(&mut self) {
            DEFERRED.with(|depth| depth.set(depth.get() - 1));
        }
    }
    let _resume = Resume;
    run()
}

pub(crate) fn refused(reason: impl Into<Failure>) -> Failure {
    reason
        .into()
        .context(|reason| format!("{}{}", super::REFUSED, reason))
}
