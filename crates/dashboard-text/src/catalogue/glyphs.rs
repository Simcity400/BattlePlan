use super::*;
use content_reader_gui::gui::native::resources::Registry;
use content_reader_gui::gui::native::{Icon, TextBox, TextFormat, VerticalAlignment, fonts, kept_container_window};

const PAGE_EDGE: u32 = 4096;

pub fn gui_badge(catalogue: &Catalogue, window: &str, icon: &str, text_box: &str, text: &str, base: &Rgba8Image) -> io::Result<Rgba8Image> {
    let guis = catalogue.guis()?;
    let mut warnings = Vec::new();
    let (path, found) = kept_container_window(guis, window, &mut warnings)?;
    let child = |name: &str| found.children.iter().find(|child| child.is_named(name)).ok_or_else(|| invalid(format!("{window} in {path} has no {name}")));
    let placed = child(icon)?.icon().ok_or_else(|| invalid(format!("{icon} in {window} ({path}) is not an iconType")))?;
    let boxed = child(text_box)?.text_box().ok_or_else(|| invalid(format!("{text_box} in {window} ({path}) is not an instantTextBoxType")))?;
    if boxed.vertical_alignment != VerticalAlignment::Top {
        return Err(invalid(format!("{text_box} in {window} ({path}) aligns its text other than to the top, which the badge does not lay out")));
    }
    let font = std::str::from_utf8(&boxed.font).map_err(|_| invalid(format!("{text_box} in {window} ({path}) names a font that is not text")))?;
    let run = text_run(catalogue, font, text)?;
    let (size, at) = layout(placed, boxed, (base.width, base.height), (run.left, run.top, run.advance));
    let mut out = content_reader_image::resample::resample(base, size.0, size.1);
    over(&mut out, &run.image, at.0, at.1);
    Ok(out)
}

fn layout(icon: &Icon, boxed: &TextBox, (width, height): (u32, u32), (left, top, advance): (i32, i32, i32)) -> ((u32, u32), (i32, i32)) {
    let (sw, sh) = ((width as f32 * icon.scale).round().max(1.0) as u32, (height as f32 * icon.scale).round().max(1.0) as u32);
    let [px, py] = icon.position;
    let (sx, sy) = if icon.center_position { ((px - sw as f32 / 2.0).round() as i32, (py - sh as f32 / 2.0).round() as i32) } else { (px.round() as i32, py.round() as i32) };
    let room = i32::try_from(boxed.max_width).unwrap_or(i32::MAX);
    let pen = match boxed.format {
        TextFormat::Left => boxed.position[0],
        TextFormat::Center => boxed.position[0] + (room - advance) / 2,
        TextFormat::Right => boxed.position[0] + room - advance,
    };
    ((sw, sh), (pen + left - sx, boxed.position[1] + top - sy))
}

struct Run {
    image: Rgba8Image,
    left: i32,
    top: i32,
    advance: i32,
}

fn text_run(catalogue: &Catalogue, font: &str, text: &str) -> io::Result<Run> {
    let decode = *catalogue.gui_decode.as_ref().map_err(|why| invalid(why.clone()))?;
    let layers = &catalogue.content.layers;
    let registry = Registry::load(layers)?;
    let entry = registry.fonts.get(font.as_bytes()).ok_or_else(|| invalid(format!("interface/*.gfx declares no bitmapfont {font}")))?;
    let set = fonts::load_glyphs(entry.family(format!("l_{}", catalogue.recorded_language).as_bytes()), &|path| layers.read_uncovered_path(path).ok());
    let mut placed = Vec::new();
    let mut pen = 0i32;
    for ch in text.chars() {
        let glyph = set.glyphs.get(&u32::from(ch)).ok_or_else(|| invalid(format!("bitmapfont {font} has no glyph for {ch:?}")))?;
        placed.push((pen + glyph.xoffset, glyph.yoffset, glyph.clone()));
        pen += glyph.xadvance;
    }
    let left = placed.iter().map(|(x, ..)| *x).min().unwrap_or(0);
    let top = placed.iter().map(|(_, y, _)| *y).min().unwrap_or(0);
    let right = placed.iter().map(|(x, _, g)| x + g.width).max().unwrap_or(0);
    let bottom = placed.iter().map(|(_, y, g)| y + g.height).max().unwrap_or(0);
    let (width, height) = (u32::try_from(right - left).unwrap_or(0).max(1), u32::try_from(bottom - top).unwrap_or(0).max(1));
    let mut image = Rgba8Image { width, height, pixels: vec![0; width as usize * height as usize * 4] };
    let mut pages: Vec<Option<Rgba8Image>> = vec![None; set.pages.len()];
    for (x, y, glyph) in &placed {
        let page = usize::try_from(glyph.page).unwrap_or(usize::MAX);
        let source = set.pages.get(page).ok_or_else(|| invalid(format!("bitmapfont {font} names no page {page}")))?;
        if pages[page].is_none() {
            let plain = Plain { texture: source.clone(), frames: 1, ..Plain::default() };
            pages[page] = Some(sprite::frame(layers, &plain, None, decode, 0, PAGE_EDGE)?);
        }
        let sheet = pages[page].as_ref().ok_or_else(|| invalid("a font page did not load"))?;
        let cell = crop(sheet, glyph.x, glyph.y, glyph.width, glyph.height);
        over(&mut image, &cell, x - left, y - top);
    }
    Ok(Run { image, left, top, advance: pen })
}

fn crop(sheet: &Rgba8Image, x: i32, y: i32, width: i32, height: i32) -> Rgba8Image {
    let (w, h) = (u32::try_from(width).unwrap_or(0), u32::try_from(height).unwrap_or(0));
    let mut pixels = vec![0; w as usize * h as usize * 4];
    for row in 0..h as i32 {
        for col in 0..w as i32 {
            let (sx, sy) = (x + col, y + row);
            if sx < 0 || sy < 0 || sx >= sheet.width as i32 || sy >= sheet.height as i32 {
                continue;
            }
            let from = (sy as usize * sheet.width as usize + sx as usize) * 4;
            let to = (row as usize * w as usize + col as usize) * 4;
            pixels[to..to + 4].copy_from_slice(&sheet.pixels[from..from + 4]);
        }
    }
    Rgba8Image { width: w, height: h, pixels }
}

fn over(under: &mut Rgba8Image, top: &Rgba8Image, x: i32, y: i32) {
    for row in 0..top.height as i32 {
        for col in 0..top.width as i32 {
            let (dx, dy) = (x + col, y + row);
            if dx < 0 || dy < 0 || dx >= under.width as i32 || dy >= under.height as i32 {
                continue;
            }
            let from = (row as usize * top.width as usize + col as usize) * 4;
            let to = (dy as usize * under.width as usize + dx as usize) * 4;
            let a = u32::from(top.pixels[from + 3]);
            if a == 0 {
                continue;
            }
            let b = u32::from(under.pixels[to + 3]);
            let out = a + b * (255 - a) / 255;
            for c in 0..3 {
                let mixed = (u32::from(top.pixels[from + c]) * a + u32::from(under.pixels[to + c]) * b * (255 - a) / 255) / out.max(1);
                under.pixels[to + c] = u8::try_from(mixed.min(255)).unwrap_or(u8::MAX);
            }
            under.pixels[to + 3] = u8::try_from(out.min(255)).unwrap_or(u8::MAX);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_commander_window_puts_the_level_on_its_badge_where_the_game_does_centred_on_whole_pixels() {
        let icon = Icon { position: [101.0, 103.0], scale: 1.2, center_position: true, ..Icon::default() };
        let boxed = TextBox { position: [76, 80], max_width: 50, max_height: 18, format: TextFormat::Center, ..TextBox::default() };
        let ((w, h), (x, y)) = layout(&icon, &boxed, (35, 50), (-2, 4, 14));
        assert_eq!((w, h), (42, 60), "the badge is drawn at the window's scale");
        assert_eq!((x, y), (12, 11), "the 8 sits where the window's text box puts it, on the badge's own pixels");
        assert_eq!(x + 9, i32::try_from(w / 2).unwrap(), "the 8's 18 px cell is centred on the badge");
    }
}
