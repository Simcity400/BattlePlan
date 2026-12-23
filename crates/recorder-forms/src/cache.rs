use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

use recording::{Reader, Stored};
use recording_format::{FormDecl, FormKind, RecordingFile};

use crate::decl::{self, Shape};
use crate::{CHILDREN, COUNTS, SERIES, TABLE, carried, form_name, instances, kind_of, logs};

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

pub fn expected_groups() -> &'static [FormGroup] {
    static GROUPS: OnceLock<Vec<FormGroup>> = OnceLock::new();
    GROUPS.get_or_init(|| {
        let mut groups = Vec::new();
        for (decl, registration) in decl::written() {
            let descriptor = registration.descriptor();
            let version = crate::version_of_dataset(registration);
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
    })
}

pub(crate) fn is_mandatory(form: &str) -> bool {
    static MANDATORY: OnceLock<HashSet<&'static str>> = OnceLock::new();
    let set = MANDATORY.get_or_init(|| {
        expected_groups()
            .iter()
            .flat_map(|group| group.mandatory.iter().map(String::as_str))
            .collect()
    });
    set.contains(form)
}

pub(crate) fn group_by_name(name: &str) -> Option<&'static FormGroup> {
    static BY_NAME: OnceLock<HashMap<&'static str, &'static FormGroup>> = OnceLock::new();
    let map = BY_NAME.get_or_init(|| {
        expected_groups().iter().map(|group| (group.name.as_str(), group)).collect()
    });
    map.get(name).copied()
}

pub fn version_of(form: &str) -> Option<u32> {
    static VERSIONS: OnceLock<HashMap<&'static str, u32>> = OnceLock::new();
    let versions = VERSIONS.get_or_init(|| {
        expected_groups()
            .iter()
            .flat_map(|group| {
                let version = group.version;
                group.mandatory.iter().chain(&group.optional).map(move |name| (name.as_str(), version))
            })
            .collect()
    });
    versions.get(form).copied()
}

pub fn groups_for_dataset(dataset: &str) -> Vec<String> {
    if dataset == engagement_fold::form::NAME {
        return vec![engagement_fold::form::NAME.to_owned()];
    }
    if dataset == native_land::detail::land_battle::BATTLE_DETAILS.name {
        return groups_for_dataset(native_land::battle_link::BATTLE_LINKS.name);
    }
    let Some((_, registration)) = decl::written().find(|(decl, _)| decl.name == dataset) else {
        return Vec::new();
    };
    instances(registration.descriptor()).into_iter().map(|instance| form_name(&instance)).collect()
}

pub fn group_for_instance(instance: &dataset::Instance) -> Option<String> {
    if instance.name() == engagement_fold::form::NAME {
        return Some(engagement_fold::form::NAME.to_owned());
    }
    if instance.name() == native_land::detail::land_battle::BATTLE_DETAILS.name {
        return groups_for_dataset(native_land::battle_link::BATTLE_LINKS.name).into_iter().next();
    }
    if decl::written_of(instance.name()).is_some() {
        Some(form_name(instance))
    } else {
        None
    }
}

pub fn all_group_names() -> BTreeSet<String> {
    expected_groups().iter().map(|g| g.name.clone()).collect()
}

pub fn stored(reader: &Reader, form: &str) -> Stored {
    version_of(form).map_or(Stored::Absent, |version| reader.form(form, version))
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

    pub fn keep_form(&self, decl: &FormDecl) -> bool {
        !decl.derived || self.fresh_forms.contains(&decl.name)
    }
}

pub fn stale_forms(file: &RecordingFile) -> StaleForms {
    stale_forms_with(file, &BTreeSet::new())
}

pub(crate) fn stale_forms_with(file: &RecordingFile, force_stale: &BTreeSet<String>) -> StaleForms {
    let expected = expected_groups();
    let total_groups = expected.len();
    if file.runs().is_empty() {
        return StaleForms { total_groups, ..StaleForms::default() };
    }
    let present: HashMap<&str, &FormDecl> = file.root().forms.iter().map(|decl| (decl.name.as_str(), decl)).collect();
    let mut known_derived: BTreeSet<&str> = BTreeSet::new();
    let mut stale = StaleForms { total_groups, ..StaleForms::default() };

    for group in expected {
        for name in group.mandatory.iter().chain(&group.optional) {
            known_derived.insert(name.as_str());
        }
        let forced = force_stale.contains(&group.name);
        let fresh = !forced
            && group.mandatory.iter().all(|name| {
                present.get(name.as_str()).is_some_and(|decl| decl.derived && decl.version == group.version)
            })
            && group.optional.iter().all(|name| {
                present.get(name.as_str()).is_none_or(|decl| decl.derived && decl.version == group.version)
            });
        if fresh {
            stale.fresh_forms.extend(group.mandatory.iter().chain(&group.optional).cloned());
        } else {
            stale.groups.insert(group.name.clone());
            stale.any_branch_carried |= group.branch_carried;
        }
    }

    for decl in &file.root().forms {
        if decl.derived && !known_derived.contains(decl.name.as_str()) {
            stale.orphans.insert(decl.name.clone());
        }
    }

    stale
}
