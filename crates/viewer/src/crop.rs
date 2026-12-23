use viewer_gpu::camera::{Camera, Placement, Pose};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CropRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Default for CropRect {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        }
    }
}

impl CropRect {
    pub fn normalized(self) -> Self {
        let w = self.width.clamp(0.05, 1.0);
        let h = self.height.clamp(0.05, 1.0);
        let x = self.x.clamp(0.0, 1.0 - w);
        let y = self.y.clamp(0.0, 1.0 - h);
        Self { x, y, width: w, height: h }
    }

    pub fn is_full(self) -> bool {
        self.x.abs() < 1e-4
            && self.y.abs() < 1e-4
            && (self.width - 1.0).abs() < 1e-4
            && (self.height - 1.0).abs() < 1e-4
    }
}

pub(crate) fn cropped_placement(camera: &Camera, source_viewport: [u32; 2], crop: CropRect) -> Placement {
    let crop = crop.normalized();
    if crop.is_full() || source_viewport[0] == 0 || source_viewport[1] == 0 {
        return camera.placement();
    }
    let cx = (crop.x + crop.width * 0.5) * source_viewport[0] as f32;
    let cy = (crop.y + crop.height * 0.5) * source_viewport[1] as f32;
    match camera.pose {
        Pose::Map => {
            let center = ray_ground_hit(camera, source_viewport, [cx, cy]).unwrap_or(camera.center);
            let [min_h, max_h] = camera.defines.heights;
            let height = (camera.height * crop.height).clamp(min_h, max_h);
            Placement {
                center,
                height,
                pose: Pose::Map,
            }
        }
        Pose::Free(mut free) => {
            let half_fov = (free.lens.fov_y * 0.5).tan();
            let dir = camera.ray([cx, cy], source_viewport);
            let horiz = dir[0].hypot(dir[2]);
            if dir.iter().all(|v| v.is_finite()) && horiz.hypot(dir[1]) > 1e-6 {
                free.yaw = dir[0].atan2(dir[2]);
                free.pitch = dir[1]
                    .atan2(horiz)
                    .clamp(-viewer_gpu::camera::PITCH_LIMIT, viewer_gpu::camera::PITCH_LIMIT);
            }
            free.lens.fov_y = (2.0 * (half_fov * crop.height).atan()).clamp(0.05, 3.0);
            Placement {
                center: camera.center,
                height: camera.height,
                pose: Pose::Free(free),
            }
        }
    }
}

fn ray_ground_hit(camera: &Camera, viewport: [u32; 2], pixel: [f32; 2]) -> Option<[f32; 2]> {
    let inv = camera.inverse(viewport)?;
    let ndc_x = (pixel[0] / viewport[0] as f32) * 2.0 - 1.0;
    let ndc_y = 1.0 - (pixel[1] / viewport[1] as f32) * 2.0;
    let unproject = |z: f32| -> Option<[f32; 3]> {
        let mut out = [0.0f32; 4];
        for col in 0..4 {
            out[col] = ndc_x * inv[0][col] + ndc_y * inv[1][col] + z * inv[2][col] + inv[3][col];
        }
        (out[3].abs() > 1e-6).then_some([out[0] / out[3], out[1] / out[3], out[2] / out[3]])
    };
    let near = unproject(0.0)?;
    let far = unproject(1.0)?;
    let dy = far[1] - near[1];
    if dy.abs() < 1e-6 {
        return None;
    }
    let t = (viewer_gpu::camera::WATER_HEIGHT - near[1]) / dy;
    if !(0.0..1e6).contains(&t) {
        return None;
    }
    let hit_x = (near[0] + (far[0] - near[0]) * t).rem_euclid(camera.map.width as f32);
    let hit_z = (near[2] + (far[2] - near[2]) * t).clamp(0.0, camera.map.height as f32);
    Some([hit_x, hit_z])
}
