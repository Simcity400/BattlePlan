use std::io;
use std::path::Path;
use std::sync::Arc;

use content_reader_layers::ResolveOptions;
use playback_reader::Campaign;
use viewer_playback::document::{Document, InitialHour, ScenePrebuild};
use viewer_playback::on_reader::OnReader;

pub type OpenCampaign = fn(&Path) -> io::Result<Arc<dyn Campaign>>;

impl crate::Options {
    pub(crate) fn opener(&self) -> io::Result<OpenCampaign> {
        self.open_campaign.ok_or_else(|| io::Error::other("The map needs its preloaded recording"))
    }

    pub(crate) fn load(
        &self,
        path: &Path,
        options: &ResolveOptions,
        initial: &InitialHour,
        visual_mods: Option<&[content_reader_layers::content::visual::Choice]>,
        texture_quality: u8,
    ) -> io::Result<Document> {
        let path = path.canonicalize()?;
        let open = self.opener()?;
        let reader = OnReader::from_campaign(open(&path)?, initial.branch)?;
        Document::load_reading(&path, &reader, options, self.allow_unverified, initial, visual_mods, texture_quality, None)
    }

    pub(crate) fn load_with_gpu(
        &self,
        path: &Path,
        options: &ResolveOptions,
        initial: &InitialHour,
        visual_mods: Option<&[content_reader_layers::content::visual::Choice]>,
        texture_quality: u8,
        prebuild_gpu: Option<ScenePrebuild>,
    ) -> io::Result<Document> {
        let path = path.canonicalize()?;
        let open = self.opener()?;
        let reader = OnReader::from_campaign(open(&path)?, initial.branch)?;
        Document::load_reading_with_gpu(
            &path,
            &reader,
            options,
            self.allow_unverified,
            initial,
            visual_mods,
            texture_quality,
            None,
            prebuild_gpu,
        )
    }
}
