use content_reader_mesh::mesh::Transform;

#[derive(Clone, Copy)]
pub(super) struct Space {
    pub world: Transform,
    pub scale: f32,
}

impl Space {
    pub fn new(local: bool, any_local: bool, authored: f32, world: Transform) -> Self {
        if local {
            Self {
                world: Transform::IDENTITY,
                scale: 1.,
            }
        } else {
            let scale = authored
                * if any_local {
                    viewer_scene_base::particle_shader::world_scale(world.basis)
                } else {
                    1.
                };
            Self { world, scale }
        }
    }

    pub fn vector(self, value: [f32; 3]) -> [f32; 3] {
        super::transform(self.world.basis, value)
    }

    pub fn birth(
        self,
        previous: [f32; 3],
        origin: [f32; 3],
        shape: [f32; 3],
        ordinal: usize,
        count: usize,
    ) -> [f32; 3] {
        let shape = self.vector(shape);
        let fraction = ordinal as f32 / count as f32;
        std::array::from_fn(|i| {
            (self.world.translation[i] - previous[i]) * fraction
                + previous[i]
                + origin[i]
                + shape[i]
        })
    }

    pub(crate) fn integrate(
        self,
        position: &mut [f32; 3],
        velocity: &mut [f32; 3],
        force: [f32; 3],
        mass: f32,
        dt: f32,
    ) {
        let motion_dt = self.scale * dt;
        let force_dt = dt / mass;
        for i in 0..3 {
            velocity[i] += force[i] * force_dt;
            position[i] += velocity[i] * motion_dt;
        }
    }
}
