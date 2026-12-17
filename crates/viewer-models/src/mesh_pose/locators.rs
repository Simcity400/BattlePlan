
use std::io;

use content_reader_mesh::mesh::{self, JointPose, NativeJoint};

use super::{Matrix, Source, local, multiply};

#[derive(Debug, Clone, PartialEq)]
pub struct Locator {
    pub name: String,
    pub local: Matrix,
    pub parent: Option<usize>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookupMode {
    Attachment,
    AttachmentDummy,
    Naval,
    Event,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Binding<'a> {
    Locator(&'a Locator),
    Joint(usize),
}

impl Binding<'_> {
    pub fn local(self, joints: Result<Option<&[Matrix]>, String>) -> Result<Matrix, String> {
        match self {
            Self::Locator(locator) => {
                if let Some(why) = &locator.error {
                    return Err(why.clone());
                }
                let Some(parent) = locator.parent else {
                    return Ok(locator.local);
                };
                match joints? {
                    Some(joints) => joints
                        .get(parent)
                        .map(|joint| multiply(*joint, locator.local))
                        .ok_or_else(|| {
                            format!(
                                "native locator {:?}: parent ordinal {parent} is absent from the played palette",
                                locator.name
                            )
                        }),
                    None => Ok(locator.local),
                }
            }
            Self::Joint(index) => match joints? {
                None => Ok(super::IDENTITY),
                Some(joints) => joints.get(index).copied().ok_or_else(|| {
                    format!(
                        "native attachment joint ordinal {index} is absent from the played palette"
                    )
                }),
            },
        }
    }
}

fn latin1_equals_bytes(stored: &str, query: &[u8]) -> bool {
    stored
        .chars()
        .map(u32::from)
        .eq(query.iter().map(|byte| u32::from(*byte)))
}

fn script_parent(skeleton: &[NativeJoint], name: &str) -> Option<usize> {
    let query = content_reader_parser::parser::c_string(name.as_bytes());
    skeleton
        .iter()
        .position(|joint| latin1_equals_bytes(&joint.name, query))
}

fn invalid(name: &str, field: &str, why: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("binary mesh locator {name:?}: 1 refused {field}: {why}"),
    )
}

fn floats<const N: usize>(node: &mesh::Node, field: &str) -> io::Result<[f32; N]> {
    node.property(field)
        .and_then(mesh::Value::floats)
        .and_then(|values| values.get(..N))
        .and_then(|values| values.try_into().ok())
        .ok_or_else(|| {
            invalid(
                &node.name,
                field,
                "missing, nonfloat or short payload would cause a native overread",
            )
        })
}

pub fn binary(
    root: &mesh::Node,
    skeleton: &[NativeJoint],
    mesh_scale: f32,
) -> io::Result<Vec<Locator>> {
    let Some(block) = root.child("locator") else {
        return Ok(Vec::new());
    };
    block
        .children
        .iter()
        .map(|node| {
            if node.name.chars().count() > 63 || node.name.chars().any(|c| u32::from(c) > 255) {
                return Err(invalid(
                    &node.name,
                    "name",
                    "not a terminated native Latin1 name of at most 63 bytes",
                ));
            }
            let position = floats::<3>(node, "p")?;
            let rotation = floats::<4>(node, "q")?;
            let parent = node
                .property("pa")
                .map(|value| {
                    value
                        .strings()
                        .and_then(|values| values.first())
                        .map(|name| skeleton.iter().position(|joint| joint.name == *name))
                        .ok_or_else(|| {
                            invalid(
                                &node.name,
                                "pa",
                                "present but nonstring or empty payload would cause a native overread",
                            )
                        })
                })
                .transpose()?
                .flatten();
            Ok(Locator {
                name: node.name.clone(),
                local: local(
                    JointPose {
                        translation: position,
                        rotation,
                        scale: 1.0,
                    },
                    mesh_scale,
                ),
                parent,
                error: None,
            })
        })
        .collect()
}

pub fn entity(
    entries: &[(String, mesh::Locator)],
    skeleton: &[NativeJoint],
    current_mesh: Option<&str>,
) -> Vec<Locator> {
    entries
        .iter()
        .map(|(name, locator)| {
            let error = (locator.parent_joint.is_some()
                && locator.origin_mesh.as_deref() != current_mesh)
                .then(|| {
                    format!(
                        "native entity locator {name:?}: 1 refused parent ordinal from registration mesh {:?} after pdxmesh changed to {current_mesh:?}",
                        locator.origin_mesh
                    )
                });
            let parent = if error.is_none() {
                locator.parent_joint.as_deref().and_then(|name| script_parent(skeleton, name))
            } else {
                None
            };
            let transform = locator.transform;
            Locator {
                name: name.clone(),
                local: [
                    [transform.basis[0][0], transform.basis[0][1], transform.basis[0][2], 0.0],
                    [transform.basis[1][0], transform.basis[1][1], transform.basis[1][2], 0.0],
                    [transform.basis[2][0], transform.basis[2][1], transform.basis[2][2], 0.0],
                    [transform.translation[0], transform.translation[1], transform.translation[2], 1.0],
                ],
                parent,
                error,
            }
        })
        .collect()
}

pub fn lookup<'a>(source: &'a Source, name: &str, mode: LookupMode) -> Option<Binding<'a>> {
    let name = name.split('\0').next().unwrap_or_default();
    let entity = || {
        match mode {
            LookupMode::Attachment | LookupMode::AttachmentDummy => {
                source.entity_locators.iter().rev().find(|l| l.name == name)
            }
            LookupMode::Naval | LookupMode::Event => {
                source.entity_locators.iter().find(|l| l.name == name)
            }
        }
        .map(Binding::Locator)
    };
    let mesh = || {
        source
            .binary_locators
            .iter()
            .find(|l| latin1_equals_bytes(&l.name, name.as_bytes()))
            .map(Binding::Locator)
            .or_else(|| script_parent(&source.skeleton, name).map(Binding::Joint))
    };
    match mode {
        LookupMode::Attachment | LookupMode::Naval => entity().or_else(mesh),
        LookupMode::AttachmentDummy => entity(),
        LookupMode::Event => mesh().or_else(entity),
    }
}
