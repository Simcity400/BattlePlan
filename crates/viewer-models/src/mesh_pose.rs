use content_reader_mesh::mesh::{Animation, JointPose, NativeJoint};
use std::io;
use std::sync::Arc;

mod locators;
pub use locators::{
    Binding, Locator, LookupMode, binary as binary_locators, entity as entity_locators, lookup,
};

pub type Matrix = [[f32; 4]; 4];
pub const IDENTITY: Matrix = [
    [1., 0., 0., 0.],
    [0., 1., 0., 0.],
    [0., 0., 1., 0.],
    [0., 0., 0., 1.],
];

pub fn multiply(parent: Matrix, local: Matrix) -> Matrix {
    std::array::from_fn(|column| {
        std::array::from_fn(|row| {
            local[column][1] * parent[1][row]
                + local[column][0] * parent[0][row]
                + local[column][2] * parent[2][row]
                + local[column][3] * parent[3][row]
        })
    })
}

pub fn scale(value: f32) -> Matrix {
    [
        [value, 0., 0., 0.],
        [0., value, 0., 0.],
        [0., 0., value, 0.],
        [0., 0., 0., 1.],
    ]
}

#[derive(Debug, Clone)]
pub struct Source {
    pub pdxmesh: bool,
    pub skeleton: Vec<NativeJoint>,
    pub entity_locators: Vec<Locator>,
    pub binary_locators: Vec<Locator>,
    pub mesh_scale: f32,
    pub entity_scale: f32,
    pub frozen: Option<Arc<Animation>>,
    pub game_data: Option<Result<content_reader_mesh::mesh::EntityGameData, String>>,
}

pub struct Locals {
    pub poses: Vec<JointPose>,
    pub crossfade: bool,
}

pub struct Actor {
    pub world: Result<Matrix, String>,
    pub pose: Result<Pose, String>,
}

fn parent_world(
    rig: &super::entity_animation::Rig,
    actors: &[Actor],
    node: &super::entity_animation::Node,
) -> Result<Matrix, String> {
    let Some((parent, joint, _)) = &node.parent else {
        return Ok(IDENTITY);
    };
    let actor = &actors[*parent];
    let source = rig.nodes[*parent]
        .native
        .as_ref()
        .ok_or_else(|| "native parent actor source unavailable".to_owned())?;
    let mode = if node.native.as_ref().is_some_and(|child| child.pdxmesh) {
        LookupMode::Attachment
    } else {
        LookupMode::AttachmentDummy
    };
    let local = lookup(source, joint, mode).map_or(Ok(IDENTITY), |binding| {
        binding.local(
            actor
                .pose
                .as_ref()
                .map(|pose| Some(pose.joints.as_slice()))
                .map_err(Clone::clone),
        )
    })?;
    Ok(multiply(
        *actor.world.as_ref().map_err(Clone::clone)?,
        local,
    ))
}

pub fn actors(
    rig: &super::entity_animation::Rig,
    player: Option<&super::entity_animation::Player>,
    frozen_animation: bool,
) -> Arc<[Actor]> {
    match player {
        Some(player) => player.native_actors(rig),
        None => actors_uncached(rig, None, frozen_animation).into(),
    }
}

pub(super) fn actors_at(
    rig: &super::entity_animation::Rig,
    samples: &[Option<super::entity_animation::NativeSample>],
) -> Vec<Actor> {
    actors_with(rig, false, Some(&|index| {
        super::entity_animation::locals_at(samples, rig, index)
    }))
}

pub(super) fn actors_uncached(
    rig: &super::entity_animation::Rig,
    player: Option<&super::entity_animation::Player>,
    frozen_animation: bool,
) -> Vec<Actor> {
    match player {
        Some(player) => actors_with(rig, frozen_animation, Some(&|index| player.native_locals(rig, index))),
        None => actors_with(rig, frozen_animation, None),
    }
}

pub(super) fn actors_with(
    rig: &super::entity_animation::Rig,
    frozen_animation: bool,
    locals: Option<&dyn Fn(usize) -> io::Result<Option<Locals>>>,
) -> Vec<Actor> {
    let mut actors: Vec<Actor> = Vec::with_capacity(rig.nodes.len());
    for (index, node) in rig.nodes.iter().enumerate() {
        let Some(source) = node.native.as_ref() else {
            let why = "native actor source unavailable".to_owned();
            actors.push(Actor {
                world: Err(why.clone()),
                pose: Err(why),
            });
            continue;
        };
        let world = parent_world(rig, &actors, node)
            .map(|parent| multiply(parent, scale(source.entity_scale)));
        let pose = if source.skeleton.is_empty() {
            Ok(Pose::default())
        } else {
            let locals = match locals {
                Some(played) => played(index),
                None => source
                    .frozen
                    .as_ref()
                    .filter(|_| frozen_animation)
                    .map(|a| {
                        sample(a, 0., false).map(|poses| Locals {
                            poses,
                            crossfade: false,
                        })
                    })
                    .transpose(),
            };
            locals
                .and_then(|locals| {
                    let locals = locals.ok_or_else(|| {
                        io::Error::other(
                            "native skeleton has no played animation; its palette is uninitialized",
                        )
                    })?;
                    assemble(
                        &source.skeleton,
                        &locals.poses,
                        source.mesh_scale,
                        locals.crossfade,
                    )
                })
                .map_err(|e| e.to_string())
        };
        actors.push(Actor { world, pose });
    }
    actors
}

pub fn slerp(a: [f32; 4], mut b: [f32; 4], t: f32) -> [f32; 4] {
    let mut dot = b[1] * a[1] + b[0] * a[0] + b[2] * a[2] + b[3] * a[3];
    if dot < 0. {
        b = b.map(|v| -v);
        dot = -dot;
    }
    if dot <= 0.9995 {
        let theta = dot.acos();
        let angle = theta * t;
        let b_weight = angle.sin() / theta.sin();
        let a_weight = angle.cos() - b_weight * dot;
        std::array::from_fn(|i| a[i] * a_weight + b[i] * b_weight)
    } else {
        let q: [f32; 4] = std::array::from_fn(|i| (b[i] - a[i]) * t + a[i]);
        let length = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
        if length == 0. {
            [0.; 4]
        } else {
            q.map(|v| v / length)
        }
    }
}

pub fn sample(animation: &Animation, seconds: f32, looping: bool) -> io::Result<Vec<JointPose>> {
    if !animation.fps.is_finite()
        || animation.fps <= 0.
        || animation.samples == 0
        || !seconds.is_finite()
    {
        return Err(io::Error::other(
            "native animation requires finite positive fps, samples and playback time",
        ));
    }
    let interval = 1. / f64::from(animation.fps);
    let duration = f64::from(animation.samples.saturating_sub(1).max(1)) * interval;
    let time = if looping {
        f64::from(seconds).rem_euclid(duration)
    } else {
        f64::from(seconds).clamp(0., duration)
    };
    let index = (time / interval) as u32;
    let t = ((time - f64::from(index) * interval) / interval).clamp(0., 1.) as f32;
    let first = if index == animation.samples { 0 } else { index };
    let next = if first + 1 == animation.samples {
        0
    } else {
        first + 1
    };
    Ok(animation
        .frame_trs_iter(first)
        .zip(animation.frame_trs_iter(next))
        .zip(&animation.joints)
        .map(|((a, b), joint)| {
            let mut result = a;
            if joint.channels.contains('t') {
                result.translation = [
                    (1. - t) * a.translation[0] + t * b.translation[0],
                    t * b.translation[1] + (1. - t) * a.translation[1],
                    t * b.translation[2] + (1. - t) * a.translation[2],
                ];
            }
            if joint.channels.contains('q') {
                result.rotation = slerp(a.rotation, b.rotation, t);
            }
            if joint.channels.contains('s') {
                result.scale = (1. - t) * a.scale + t * b.scale;
            }
            result
        })
        .collect())
}

pub fn blend(a: JointPose, b: JointPose, t: f32) -> JointPose {
    JointPose {
        translation: std::array::from_fn(|i| (1. - t) * a.translation[i] + t * b.translation[i]),
        rotation: slerp(a.rotation, b.rotation, t),
        scale: (1. - t) * a.scale + t * b.scale,
    }
}

pub(super) fn local(pose: JointPose, mesh_scale: f32) -> Matrix {
    let [x, y, z, w] = pose.rotation;
    let twice = |value: f32| value + value;
    let basis = [
        [
            1. - twice(y * y + z * z),
            twice(w * z + y * x),
            twice(x * z - y * w),
        ],
        [
            twice(y * x - w * z),
            1. - twice(x * x + z * z),
            twice(w * x + y * z),
        ],
        [
            twice(y * w + x * z),
            twice(y * z - w * x),
            1. - twice(x * x + y * y),
        ],
    ];
    [
        [
            basis[0][0] * pose.scale,
            basis[0][1] * pose.scale,
            basis[0][2] * pose.scale,
            0.,
        ],
        [
            basis[1][0] * pose.scale,
            basis[1][1] * pose.scale,
            basis[1][2] * pose.scale,
            0.,
        ],
        [
            basis[2][0] * pose.scale,
            basis[2][1] * pose.scale,
            basis[2][2] * pose.scale,
            0.,
        ],
        [
            mesh_scale * pose.translation[0],
            mesh_scale * pose.translation[1],
            mesh_scale * pose.translation[2],
            1.,
        ],
    ]
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose {
    pub joints: Vec<Matrix>,
    pub bones: Vec<Matrix>,
}

pub fn assemble(
    skeleton: &[NativeJoint],
    locals: &[JointPose],
    mesh_scale: f32,
    crossfade: bool,
) -> io::Result<Pose> {
    if locals.len() < skeleton.len() {
        return Err(io::Error::other(format!(
            "native animation has {} local records for {} skeleton records",
            locals.len(),
            skeleton.len()
        )));
    }
    let mut joints: Vec<_> = locals
        .iter()
        .take(skeleton.len())
        .map(|v| local(*v, if crossfade { v.scale } else { mesh_scale }))
        .collect();
    let mut bones = Vec::with_capacity(joints.len());
    for (index, joint) in skeleton.iter().enumerate() {
        if joint.parent != 255 {
            let parent = joints
                .get(usize::from(joint.parent))
                .copied()
                .ok_or_else(|| {
                    io::Error::other(format!(
                        "native skeleton joint{} parent{} leaves allocated palette",
                        index, joint.parent
                    ))
                })?;
            joints[index] = multiply(parent, joints[index]);
        }
        let b = joint.inverse_bind;
        bones.push(multiply(
            joints[index],
            [
                [b[0], b[1], b[2], 0.],
                [b[3], b[4], b[5], 0.],
                [b[6], b[7], b[8], 0.],
                [b[9], b[10], b[11], 1.],
            ],
        ));
    }
    Ok(Pose { joints, bones })
}
