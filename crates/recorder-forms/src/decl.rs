use std::sync::LazyLock;

use dataset::Registration;
use dataset::form::{Form, Served};
use recording_format::Carry;

pub use dataset::form::Shape;

#[derive(Clone, Copy, Debug)]
pub struct Decl {
    pub name: &'static str,
    pub shape: Shape,
    pub carry: Carry,
    pub served: Served,
    pub display: &'static [&'static str],
    pub not_live: Option<&'static str>,
    pub walked: bool,
}

const fn carry(kept: dataset::form::Carry) -> Carry {
    match kept {
        dataset::form::Carry::None => Carry::None,
        dataset::form::Carry::Local => Carry::Local,
        dataset::form::Carry::Union => Carry::Union,
        dataset::form::Carry::Concatenate => Carry::Concatenate,
    }
}

fn decl(name: &'static str, form: Form) -> Decl {
    Decl { name, shape: form.shape, carry: carry(form.carry), served: form.served, display: form.display, not_live: form.walked, walked: form.walked.is_some() }
}

static WRITTEN: LazyLock<Vec<(Decl, Registration)>> = LazyLock::new(|| {
    let mut written: Vec<(Decl, Registration)> = Vec::new();
    for registration in catalogue::datasets() {
        if let Some(form) = registration.form()
            && written.iter().all(|(known, _)| known.name != registration.name())
        {
            written.push((decl(registration.name(), form), registration));
        }
    }
    written.sort_by_key(|(decl, _)| decl.name);
    written
});

pub fn written() -> impl Iterator<Item = (&'static Decl, Registration)> {
    WRITTEN.iter().map(|(decl, registration)| (decl, *registration))
}

pub fn written_of(name: &str) -> Option<&'static Decl> {
    written().find(|(decl, _)| decl.name == name).map(|(decl, _)| decl)
}

pub(crate) fn decl_of(name: &str) -> Option<&'static Decl> {
    written_of(name).filter(|decl| decl.served == Served::Hours)
}

pub fn kept(decl: &Decl, column: &dataset::ColumnSpec) -> bool {
    !matches!(column.kind, dataset::CellKind::Paint | dataset::CellKind::Art) && column.key != "name" && !decl.display.contains(&column.key)
}
