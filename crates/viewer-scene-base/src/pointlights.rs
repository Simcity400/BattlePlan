
pub struct PointLightMaps {
    pub indices: Bound,
    pub data: Bound,
    written: Written,
}

#[derive(Default)]
struct Written {
    indices: Vec<u8>,
    data: Vec<[f32; 4]>,
}

impl Written {
    fn take(&mut self, tiles: &Tiles) -> [bool; 2] {
        let indices = self.indices != tiles.indices;
        if indices {
            self.indices.clone_from(&tiles.indices);
        }
        let data = bytemuck::cast_slice::<_, u8>(self.data.as_slice())
            != bytemuck::cast_slice::<_, u8>(tiles.data.as_slice());
        if data {
            self.data.clear();
            self.data.extend_from_slice(&tiles.data);
        }
        [indices, data]
    }
}

impl PointLightMaps {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> io::Result<Self> {
        use self::{DATA_WIDTH, INDEX_SIZE, Tiles};
        let tiles = Tiles::default();
        let mut written = Written::default();
        written.take(&tiles);
        Ok(Self {
            written,
            indices: data_texture(
                device,
                queue,
                "LightIndexMap",
                [INDEX_SIZE, INDEX_SIZE],
                wgpu::TextureFormat::Rgba8Unorm,
                &tiles.indices,
            )?,
            data: data_texture(
                device,
                queue,
                "LightDataMap",
                [DATA_WIDTH, 1],
                wgpu::TextureFormat::Rgba32Float,
                bytemuck::cast_slice(&tiles.data),
            )?,
        })
    }

    pub fn write(&mut self, queue: &wgpu::Queue, tiles: &Tiles) {
        use self::{DATA_WIDTH, INDEX_SIZE};
        let [indices, data] = self.written.take(tiles);
        if indices {
            self.indices
                .write(queue, [INDEX_SIZE, INDEX_SIZE], 4, &tiles.indices);
        }
        if data {
            self.data.write(
                queue,
                [DATA_WIDTH, 1],
                16,
                bytemuck::cast_slice(&tiles.data),
            );
        }
    }
}

use wgpu;
use std::io;
use viewer_gpu::camera::Camera;
use viewer_gpu::textures::{Bound, data_texture};

pub(crate) const INDEX_SIZE: u32 = 64;
pub(crate) const DATA_WIDTH: u32 = 128;
const CELL: f32 = 8.0;
const MAX_LIGHTS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub position: [f32; 3],
    pub radius: f32,
    pub color: [f32; 3],
    pub intensity: f32,
    pub falloff: f32,
}

pub struct Tiles {
    pub grid: [f32; 4],
    pub indices: Vec<u8>,
    pub data: [[f32; 4]; DATA_WIDTH as usize],
    pub count: usize,
    laid: Option<([i32; 2], Vec<Light>)>,
}

impl Default for Tiles {
    fn default() -> Self {
        Self {
            grid: [0.0, 0.0, 0.125, 0.125],
            indices: vec![255; (INDEX_SIZE * INDEX_SIZE * 4) as usize],
            data: [[0.0; 4]; DATA_WIDTH as usize],
            count: 0,
            laid: None,
        }
    }
}

impl Tiles {
    pub fn rebuild(&mut self, camera: Camera, lights: &[Light]) {
        let eye = camera.eye();
        let forward = camera.look_direction();
        let origin = |eye: f32, forward: f32, size: u32| {
            (((eye + forward * 256.0) / CELL) as i32 - 32)
                .max(0)
                .min((size as f32 * 0.125).ceil() as i32 - 64)
        };
        self.rebuild_at(
            [
                origin(eye[0], forward[0], camera.map.width),
                origin(eye[2], forward[2], camera.map.height),
            ],
            lights,
        );
    }

    fn rebuild_at(&mut self, origin: [i32; 2], lights: &[Light]) {
        if self.laid.as_ref().is_some_and(|(laid, was)| *laid == origin && was == lights) {
            return;
        }
        self.laid = Some((origin, lights.to_vec()));
        self.grid = [
            origin[0] as f32 * CELL,
            origin[1] as f32 * CELL,
            0.125,
            0.125,
        ];
        self.indices.fill(255);
        self.count = 0;
        for light in lights {
            let [x, _, z] = light.position;
            let r = light.radius;
            let start = [((x - r) / CELL) as i32, ((z - r) / CELL) as i32];
            let end = [1 - ((x + r) * -0.125) as i32, 1 - ((z + r) * -0.125) as i32];
            let mut admitted = false;
            for cz in start[1].max(origin[1])..end[1].min(origin[1] + 64) {
                for cx in start[0].max(origin[0])..end[0].min(origin[0] + 64) {
                    let offset = (((cz - origin[1]) * 64 + cx - origin[0]) * 4) as usize;
                    let cell = &mut self.indices[offset..offset + 4];
                    if cell[3] != 255 {
                        continue;
                    }
                    let dx = cx as f32 * CELL + 4.0 - x;
                    let dz = cz as f32 * CELL + 4.0 - z;
                    if (dx * dx + dz * dz).sqrt() - 32.0_f32.sqrt() <= r {
                        *cell
                            .iter_mut()
                            .find(|v| **v == 255)
                            .expect("free fourth slot") = self.count as u8;
                        admitted = true;
                    }
                }
            }
            if admitted {
                self.data[self.count * 2] = [x, light.position[1], z, r];
                self.data[self.count * 2 + 1] = [
                    light.color[0] * light.intensity,
                    light.color[1] * light.intensity,
                    light.color[2] * light.intensity,
                    light.falloff,
                ];
                self.count += 1;
                if self.count == MAX_LIGHTS {
                    break;
                }
            }
        }
    }
}
