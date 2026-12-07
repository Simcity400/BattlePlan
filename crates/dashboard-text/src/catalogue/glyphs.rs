use super::*;
use content_reader_gui::gui::native::fonts;
use content_reader_gui::gui::native::resources::Registry;

const PAGE_EDGE: u32 = 4096;
const FACE_LUMINANCE: u32 = 140;
const FACE: [u8; 3] = [255, 255, 255];
const EDGE: [u8; 4] = [20, 20, 22, 230];

pub fn glyph_image(catalogue: &Catalogue, font: &str, text: &str) -> io::Result<Rgba8Image> {
    let decode = *catalogue.gui_decode.as_ref().map_err(|why| invalid(why.clone()))?;
    let layers = &catalogue.content.layers;
    let registry = Registry::load(layers)?;
    let font_entry = registry.fonts.get(font.as_bytes()).ok_or_else(|| invalid(format!("interface/*.gfx declares no bitmapfont {font}")))?;
    let family = font_entry.family(format!("l_{}", catalogue.recorded_language).as_bytes());
    let set = fonts::load_glyphs(family, &|path| layers.read_uncovered_path(path).ok());
    let line = set.line_height.ok_or_else(|| invalid(format!("bitmapfont {font} gives no lineHeight")))?;
    let mut pages: Vec<Option<Rgba8Image>> = vec![None; set.pages.len()];
    let mut placed = Vec::new();
    let mut pen = 0i32;
    for ch in text.chars() {
        let glyph = set.glyphs.get(&u32::from(ch)).ok_or_else(|| invalid(format!("bitmapfont {font} has no glyph for {ch:?}")))?;
        placed.push((pen + glyph.xoffset, glyph.yoffset, glyph.clone()));
        pen += glyph.xadvance;
    }
    let width = placed.iter().map(|(x, _, g)| x + g.width).max().unwrap_or(0).max(pen).max(1);
    let height = line.max(placed.iter().map(|(_, y, g)| y + g.height).max().unwrap_or(0)).max(1);
    let (w, h) = (usize::try_from(width).unwrap_or(1), usize::try_from(height).unwrap_or(1));
    let mut face = vec![0u8; w * h];
    for (x, y, glyph) in &placed {
        let page = usize::try_from(glyph.page).unwrap_or(usize::MAX);
        let path = set.pages.get(page).ok_or_else(|| invalid(format!("bitmapfont {font} names no page {page}")))?;
        if pages[page].is_none() {
            let plain = Plain { texture: path.clone(), frames: 1, ..Plain::default() };
            pages[page] = Some(sprite::frame(layers, &plain, None, decode, 0, PAGE_EDGE)?);
        }
        let image = pages[page].as_ref().ok_or_else(|| invalid("a font page did not load"))?;
        for gy in 0..glyph.height {
            for gx in 0..glyph.width {
                let (sx, sy) = (glyph.x + gx, glyph.y + gy);
                let (dx, dy) = (x + gx, y + gy);
                if sx < 0 || sy < 0 || dx < 0 || dy < 0 || sx >= image.width as i32 || sy >= image.height as i32 || dx >= width || dy >= height {
                    continue;
                }
                let at = (sy as usize * image.width as usize + sx as usize) * 4;
                let [r, g, b, a] = [image.pixels[at], image.pixels[at + 1], image.pixels[at + 2], image.pixels[at + 3]];
                let luminance = (u32::from(r) * 54 + u32::from(g) * 183 + u32::from(b) * 19) / 256;
                if a > 0 && luminance >= FACE_LUMINANCE {
                    let slot = &mut face[dy as usize * w + dx as usize];
                    *slot = (*slot).max(a);
                }
            }
        }
    }
    let pad = 2usize;
    let (ow, oh) = (w + pad + pad, h + pad + pad + 1);
    let mut out = vec![0u8; ow * oh * 4];
    let lit = |x: isize, y: isize| -> u8 {
        if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
            return 0;
        }
        face[y as usize * w + x as usize]
    };
    for y in 0..oh as isize {
        for x in 0..ow as isize {
            let (fx, fy) = (x - pad as isize, y - pad as isize);
            let own = lit(fx, fy);
            let around = [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1), (0, -2), (-1, -2), (1, -2)]
                .iter()
                .map(|(ox, oy)| lit(fx + ox, fy + oy))
                .max()
                .unwrap_or(0);
            let at = (y as usize * ow + x as usize) * 4;
            let edge = (u16::from(around) * u16::from(EDGE[3]) / 255) as u8;
            let alpha = own.max(edge);
            if alpha == 0 {
                continue;
            }
            let t = u16::from(own);
            for c in 0..3 {
                out[at + c] = ((u16::from(FACE[c]) * t + u16::from(EDGE[c]) * (255 - t)) / 255) as u8;
            }
            out[at + 3] = alpha;
        }
    }
    trimmed(out, ow, oh).ok_or_else(|| invalid(format!("bitmapfont {font} draws nothing for {text:?}")))
}

fn trimmed(pixels: Vec<u8>, w: usize, h: usize) -> Option<Rgba8Image> {
    let shown = |x: usize, y: usize| pixels[(y * w + x) * 4 + 3] > 0;
    let xs: Vec<usize> = (0..w).filter(|&x| (0..h).any(|y| shown(x, y))).collect();
    let ys: Vec<usize> = (0..h).filter(|&y| (0..w).any(|x| shown(x, y))).collect();
    let (&x0, &x1, &y0, &y1) = (xs.first()?, xs.last()?, ys.first()?, ys.last()?);
    let (tw, th) = (x1 - x0 + 1, y1 - y0 + 1);
    let mut out = Vec::with_capacity(tw * th * 4);
    for y in y0..=y1 {
        out.extend_from_slice(&pixels[(y * w + x0) * 4..(y * w + x1 + 1) * 4]);
    }
    Some(Rgba8Image { width: u32::try_from(tw).ok()?, height: u32::try_from(th).ok()?, pixels: out })
}
