use replay_frame::frame::DecodedFrame;
use viewer_foundation::perspective::Choice;
use viewer_gpu::camera::{Camera, MapSize};

use super::Viewer;
use crate::document::Document;

pub(crate) fn followed_east(document: &Document, frame: &DecodedFrame, choice: &Choice) -> Option<f32> {
    let ours = viewer_layers_forces::intel_icons::ours(frame, choice).ok()?;
    let capital = super::find_view::viewing_capital(frame, ours).ok().flatten()?;
    document.radar_centers.get(capital).ok().map(|[east, _]| east as f32)
}

impl Viewer {
    pub(super) fn opening_camera(&mut self, document: &Document, defines: viewer_gpu::camera::MapDefines, viewport: [u32; 2]) -> Camera {
        if self.opening_east.is_none()
            && let Ok(frame) = document.frame()
        {
            self.opening_east = Some(followed_east(document, frame, &self.perspective));
        }
        Camera::opening(MapSize::of(&document.map), defines, viewport, self.opening_east.flatten())
    }
}
