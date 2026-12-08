use std::collections::{BTreeSet, HashMap};

use recording_format::{CUTOVER_FORMAT, FormDecl, FormKind, RecordingFile};

use crate::decl::{self, Shape};
use crate::{CHILDREN, COUNTS, SERIES, TABLE, carried, form_name, instances, kind_of, logs, registration};

pub const RAW_FACT_FORMS: &[&str] = &[
    recording_format::marks::READS,
    recording_format::marks::TIMINGS,
    recording_writer::transpose::STRINGS,
    recording_writer::texts::TEXTS,
];

pub fn is_raw_fact_form(name: &str) -> bool {
    RAW_FACT_FORMS.contains(&name)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormGroup {
    pub name: String,
    pub version: u32,
    pub mandatory: Vec<String>,
    pub optional: Vec<String>,
    pub branch_carried: bool,
}

impl FormGroup {
    pub fn owns(&self, form_name: &str) -> bool {
        self.mandatory.iter().any(|name| name == form_name) || self.optional.iter().any(|name| name == form_name)
    }
}

pub fn expected_groups() -> Vec<FormGroup> {
    let mut groups = Vec::new();
    for decl in decl::written() {
        let Some(registration) = registration(decl.name) else { continue };
        let descriptor = registration.descriptor();
        let version = descriptor.version;
        let kind = kind_of(decl, registration);
        let branch_carried = carried(decl, registration);
        for instance in instances(descriptor) {
            let name = form_name(&instance);
            let mut mandatory = Vec::new();
            let mut optional = Vec::new();
            if decl.shape == Shape::Counts {
                mandatory.push(format!("{name}{COUNTS}"));
            } else if decl.shape == Shape::Series {
                let series = format!("{name}{SERIES}");
                optional.push(format!("{series}{}", recording::GONE));
                mandatory.push(series);
                if decl.not_live.is_none() && decl::marks_version(decl.name) {
                    mandatory.push(decl::version_form(&name, version));
                }
            } else {
                mandatory.push(name.clone());
                if decl.not_live.is_none() {
                    match kind {
                        FormKind::Totals | FormKind::Points if registration.chain() => {
                            mandatory.push(format!("{name}{TABLE}"));
                            if registration.streams().is_some() {
                                let series = format!("{name}{SERIES}");
                                optional.push(format!("{series}{}", recording::GONE));
                                mandatory.push(series);
                            }
                        }
                        FormKind::Totals | FormKind::Points => {
                            optional.push(format!("{name}{}", recording::GONE));
                        }
                        FormKind::Spans => {}
                        FormKind::Log => {
                            mandatory.push(format!("{name}{CHILDREN}"));
                            if logs::indexed(descriptor) {
                                mandatory.push(format!("{name}{COUNTS}"));
                            }
                            optional.push(format!("{name}{}", recording::AMENDED));
                        }
                    }
                    if decl::marks_version(decl.name) {
                        mandatory.push(decl::version_form(&name, version));
                    }
                }
            }
            groups.push(FormGroup { name, version, mandatory, optional, branch_carried });
        }
    }
    groups.push(FormGroup {
        name: engagement_fold::form::NAME.to_owned(),
        version: engagement_fold::form::VERSION,
        mandatory: vec![engagement_fold::form::NAME.to_owned()],
        optional: Vec::new(),
        branch_carried: false,
    });
    groups
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StaleForms {
    pub groups: BTreeSet<String>,
    pub orphans: BTreeSet<String>,
    pub fresh_forms: BTreeSet<String>,
    pub any_branch_carried: bool,
    pub total_groups: usize,
}

impl StaleForms {
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty() && self.orphans.is_empty()
    }

    pub fn keep_form(&self, decl: &FormDecl, legacy_v18: bool) -> bool {
        if legacy_v18 {
            return is_raw_fact_form(&decl.name);
        }
        !decl.derived || self.fresh_forms.contains(&decl.name)
    }
}

pub fn stale_forms(file: &RecordingFile) -> StaleForms {
    stale_forms_with(file, &BTreeSet::new())
}

pub fn stale_forms_with(file: &RecordingFile, force_stale: &BTreeSet<String>) -> StaleForms {
    let expected = expected_groups();
    let total_groups = expected.len();
    if file.runs().is_empty() {
        return StaleForms { total_groups, ..StaleForms::default() };
    }
    let legacy_v18 = file.format() < CUTOVER_FORMAT;
    let present: HashMap<&str, &FormDecl> = file.root().forms.iter().map(|decl| (decl.name.as_str(), decl)).collect();
    let mut known_derived: BTreeSet<&str> = BTreeSet::new();
    let mut stale = StaleForms { total_groups, ..StaleForms::default() };

    for group in &expected {
        for name in group.mandatory.iter().chain(&group.optional) {
            known_derived.insert(name.as_str());
        }
        let forced = force_stale.contains(&group.name);
        let fresh = !legacy_v18
            && !forced
            && group.mandatory.iter().all(|name| {
                present.get(name.as_str()).is_some_and(|decl| decl.derived && decl.version == group.version)
            })
            && group.optional.iter().all(|name| {
                present.get(name.as_str()).is_none_or(|decl| decl.derived && decl.version == group.version)
            });
        if fresh {
            for name in group.mandatory.iter().chain(&group.optional) {
                if present.contains_key(name.as_str()) {
                    stale.fresh_forms.insert(name.clone());
                }
            }
        } else {
            stale.groups.insert(group.name.clone());
            stale.any_branch_carried |= group.branch_carried;
        }
    }

    for decl in &file.root().forms {
        let is_derived = if legacy_v18 { !is_raw_fact_form(&decl.name) } else { decl.derived };
        if is_derived && !known_derived.contains(decl.name.as_str()) {
            stale.orphans.insert(decl.name.clone());
        }
    }

    stale
}
