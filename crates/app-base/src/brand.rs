pub fn mark() -> Option<egui::ColorImage> {
    const ICON: &[u8] = include_bytes!("../../../packaging/windows/assets/icon.ico");
    let count = usize::from(u16::from_le_bytes([*ICON.get(4)?, *ICON.get(5)?]));
    let entries: Vec<&[u8]> = (0..count).filter_map(|at| ICON.get(6 + 16 * at..22 + 16 * at)).collect();
    let side = |entry: &[u8]| if entry[0] == 0 { 256 } else { u32::from(entry[0]) };
    let entry = entries.iter().filter(|entry| side(entry) >= 64).min_by_key(|entry| side(entry)).or_else(|| entries.iter().max_by_key(|entry| side(entry)))?;
    let word = |at: usize| entry.get(at..at + 4).and_then(|bytes| bytes.try_into().ok()).map(u32::from_le_bytes);
    let (size, offset) = (usize::try_from(word(8)?).ok()?, usize::try_from(word(12)?).ok()?);
    let mut decoder = png::Decoder::new(std::io::Cursor::new(ICON.get(offset..offset + size)?));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut rgba = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut rgba).ok()?;
    rgba.truncate(info.buffer_size());
    (info.color_type == png::ColorType::Rgba && info.bit_depth == png::BitDepth::Eight).then(|| egui::ColorImage::from_rgba_unmultiplied([info.width as usize, info.height as usize], &rgba))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_brand_mark_is_the_packaged_icon_at_sixty_four_pixels_or_more() {
        let mark = super::mark().expect("the packaged icon holds a PNG the shell decodes");
        assert!(mark.size[0] >= 64 && mark.size[0] == mark.size[1], "a square mark sharp at twice its 30 px: {:?}", mark.size);
    }
}
