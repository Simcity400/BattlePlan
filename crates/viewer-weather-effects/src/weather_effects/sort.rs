use super::{LiveParticle, Simulation};
use content_reader_mesh::particles::{RenderDescriptor, Sort};
use viewer_gpu::camera::Camera;

const GAPS: [usize; 6] = [1, 4, 1, 16, 1, 64];

#[derive(Clone, Copy)]
pub(super) struct Eye {
    position: [f32; 3],
    forward: [f32; 3],
}

impl Eye {
    pub fn of(camera: Camera) -> Self {
        Self {
            position: camera.eye(),
            forward: camera.look_direction(),
        }
    }
}

#[derive(Clone)]
pub(super) struct Order {
    sort: Sort,
    invert: bool,
    phase: u8,
}

impl Order {
    pub fn new(render: &RenderDescriptor) -> Self {
        Self {
            sort: render.sort,
            invert: render.invert,
            phase: 1,
        }
    }

    fn pass(&mut self, particles: &mut [LiveParticle], eye: Eye) {
        let count = particles.len();
        if self.sort == Sort::None || count == 0 {
            return;
        }
        let gap = GAPS[usize::from(self.phase)];
        self.phase = (self.phase + 1) % GAPS.len() as u8;
        let (sort, invert) = (self.sort, self.invert);
        let key = |p: &LiveParticle| {
            let [dx, dy, dz] = std::array::from_fn(|axis| p.position[axis] - eye.position[axis]);
            match sort {
                Sort::Depth => dx * eye.forward[0] + dy * eye.forward[1] + dz * eye.forward[2],
                Sort::Distance => dy * dy + dx * dx + dz * dz,
                Sort::Age | Sort::None => p.age,
            }
        };
        for mut start in [0, gap] {
            while start + 2 * gap < count {
                for j in start..start + gap {
                    let (near, far) = (key(&particles[j]), key(&particles[j + gap]));
                    if if invert { far < near } else { near < far } {
                        particles.swap(j, j + gap);
                    }
                }
                start += 2 * gap;
            }
        }
    }
}

impl Simulation {
    pub(super) fn sort(&mut self, eye: Eye) {
        self.order.pass(&mut self.particles, eye);
    }
}
