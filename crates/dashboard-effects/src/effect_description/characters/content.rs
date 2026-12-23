use super::*;

impl Renderer<'_, '_, '_> {
    pub(in crate::effect_description) fn char_country_traits(
        &self,
    ) -> Result<&content_reader_military::leader_traits::LeaderTraits, String> {
        self.context.text.content().environment()?.leader_traits()
    }

    pub(super) fn char_terrain(
        &self,
    ) -> Result<&content_reader_key_names::terrain::TerrainDefinitions, String> {
        self.context.text.content().environment()?.terrain()
    }

    pub(super) fn char_defines(&self) -> Result<&content_reader_defines::defines::Defines, String> {
        Ok(self.context.text.content().environment()?.defines())
    }
}
