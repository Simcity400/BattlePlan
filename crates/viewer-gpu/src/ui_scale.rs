
use dashboard_core::protocol::MAP_UI_SCALE_RANGE;

pub fn valid(scale: f32) -> bool {
    scale.is_finite() && MAP_UI_SCALE_RANGE.contains(&scale)
}

pub fn to_interface(point: [f32; 2], scale: f32) -> [f32; 2] {
    [point[0] / scale, point[1] / scale]
}

pub fn project(
    camera: &super::camera::Camera,
    world: [f32; 3],
    viewport: [u32; 2],
    scale: f32,
) -> Option<[f32; 2]> {
    Some(to_interface(
        camera.project_wrapped(world, viewport)?,
        scale,
    ))
}

pub fn points(interface: f32, ui_scale: f32, pixels_per_point: f32) -> f32 {
    interface * ui_scale / pixels_per_point
}

pub fn extent(viewport: [u32; 2], scale: f32) -> [f32; 2] {
    to_interface([viewport[0] as f32, viewport[1] as f32], scale)
}

pub fn device_corners(rect: [f32; 4], ui_scale: f32) -> [f32; 4] {
    let x0 = rect[0].round();
    let y0 = rect[1].round();
    let corners = [x0, y0, x0 + rect[2].round(), y0 + rect[3].round()];
    corners.map(|value| (value * ui_scale).round())
}
