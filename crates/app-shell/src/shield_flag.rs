use std::sync::Arc;

use content_reader_image::Rgba8Image;
use dashboard_base::catalogue::Catalogue;
use dashboard_base::flags::{Flags, Image, Unavailable};
use dashboard_base::world::country_flags::ShieldStyle;
use serde_json::{Value, json};

pub const SHIELD: &str = "Header flag shield";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shield {
    pub texture: egui::TextureId,
    pub size: egui::Vec2,
}

pub fn style(catalogue: &Catalogue) -> Result<ShieldStyle, String> {
    let style = ShieldStyle::load(catalogue).map_err(|error| error.to_string())?;
    let shield = style.shield();
    if !shield.has_overlay() {
        return Err(format!("{} has no readable overlay (textureFile1)", shield.name()));
    }
    Ok(style)
}

pub fn compose(style: &ShieldStyle, layers: &content_reader_layers::ResolvedLayers, flags: &Flags, handle: &str) -> Result<Image, Unavailable> {
    let refused = |reason: String| Unavailable { reason };
    let flag = flags.load_in(handle, style.sets())?;
    let plain = Rgba8Image { width: flag.width, height: flag.height, pixels: flag.rgba };
    let drawn = style.draw(layers, &[&plain], false).map_err(|error| refused(error.to_string()))?;
    let name = format!("{} {}", style.shield().name(), flag.name);
    let drawn = drawn.into_iter().next().ok_or_else(|| refused(format!("{name}: the shield drew nothing")))?;
    Ok(Image { name, width: drawn.width, height: drawn.height, rgba: drawn.pixels, fallback: None })
}

pub fn fit(image: Image, [width, height]: scene_marks::ArtSize) -> Image {
    if image.width == 0 || image.height == 0 {
        return image;
    }
    let scale = (f64::from(width) / f64::from(image.width)).min(f64::from(height) / f64::from(image.height));
    let size = [(f64::from(image.width) * scale).round().max(1.0) as u32, (f64::from(image.height) * scale).round().max(1.0) as u32];
    image.sized(size)
}

pub fn fitted(rect: egui::Rect, size: egui::Vec2) -> egui::Rect {
    if size.x <= 0.0 || size.y <= 0.0 {
        return rect;
    }
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    egui::Rect::from_center_size(rect.center(), size * scale)
}

pub fn paint(painter: &egui::Painter, rect: egui::Rect, shield: Shield) {
    let whole = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    painter.add(egui::epaint::RectShape::filled(fitted(rect, shield.size), egui::CornerRadius::ZERO, egui::Color32::WHITE).with_texture(shield.texture, whole));
}

struct Drawn {
    texture: egui::TextureHandle,
    width: u32,
    height: u32,
    bytes: usize,
}

#[derive(Default)]
pub struct HeaderShield {
    key: Option<(u64, Arc<str>, scene_marks::ArtSize)>,
    shown: Option<Result<Drawn, String>>,
    pub composed: u64,
}

impl HeaderShield {
    pub fn want(&mut self, source: u64, art: &Arc<str>, size: scene_marks::ArtSize) -> bool {
        if self.key.as_ref().is_some_and(|(from, held, at)| *from == source && held == art && *at == size) {
            return false;
        }
        self.key = Some((source, Arc::clone(art), size));
        self.shown = None;
        true
    }

    pub fn clear(&mut self) {
        self.key = None;
        self.shown = None;
    }

    pub fn finish(&mut self, ctx: &egui::Context, source: u64, art: &Arc<str>, size: scene_marks::ArtSize, result: Result<Image, String>) -> Option<String> {
        if !self.key.as_ref().is_some_and(|(from, held, at)| *from == source && held == art && *at == size) {
            return None;
        }
        match result {
            Ok(image) => {
                let pixels = egui::ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.rgba);
                let texture = ctx.load_texture(format!("header shield {art}"), pixels, egui::TextureOptions::LINEAR);
                self.shown = Some(Ok(Drawn { texture, width: image.width, height: image.height, bytes: image.rgba.len() }));
                self.composed += 1;
                None
            }
            Err(why) => {
                let reason = format!("{SHIELD}: {why}");
                self.shown = Some(Err(reason.clone()));
                Some(reason)
            }
        }
    }

    pub fn shown(&self) -> Option<Shield> {
        match &self.shown {
            Some(Ok(drawn)) => Some(Shield { texture: drawn.texture.id(), size: egui::vec2(drawn.width as f32, drawn.height as f32) }),
            _ => None,
        }
    }

    pub fn snapshot(&self) -> Value {
        let art = self.key.as_ref().map(|(_, art, _)| art.as_ref());
        match &self.shown {
            Some(Ok(drawn)) => json!({ "art": art, "state": "drawn", "width": drawn.width, "height": drawn.height, "bytes": drawn.bytes, "composed": self.composed }),
            Some(Err(why)) => json!({ "art": art, "state": "refused", "reason": why, "composed": self.composed }),
            None if art.is_some() => json!({ "art": art, "state": "pending", "composed": self.composed }),
            None => json!({ "art": art, "state": "none", "composed": self.composed }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use super::*;
    use crate::chrome::{HeaderShown, header_country, header_country_popover_id};
    use crate::components::Kit;

    fn image(width: u32, height: u32) -> Image {
        Image { name: "made-up shield".into(), width, height, rgba: vec![255; (width * height * 4) as usize], fallback: None }
    }

    #[test]
    fn the_header_keeps_one_shield_texture_and_names_every_refusal() {
        let ctx = egui::Context::default();
        let allocated = || ctx.tex_manager().read().num_allocated();
        let before = allocated();
        let mut slot = HeaderShield::default();
        let first: Arc<str> = Arc::from("flag-chain/1/ZZA_red;ZZA");
        let second: Arc<str> = Arc::from("flag-chain/1/ZZA_blue;ZZA");
        let size = [4, 2];
        assert!(slot.want(1, &first, size), "a new flag asks for its shield");
        assert!(!slot.want(1, &first, size), "the same flag asks once");
        assert_eq!(slot.snapshot()["state"], "pending");
        assert_eq!(slot.finish(&ctx, 1, &second, size, Ok(image(4, 2))), None, "a shield for another flag is dropped");
        assert_eq!(slot.finish(&ctx, 0, &first, size, Ok(image(4, 2))), None, "a shield from an older installation is dropped");
        assert_eq!(slot.finish(&ctx, 1, &first, [8, 4], Ok(image(8, 4))), None, "a shield for another box size is dropped");
        assert_eq!(slot.shown(), None);
        assert_eq!(slot.finish(&ctx, 1, &first, size, Ok(image(4, 2))), None);
        let shown = slot.shown().expect("the shield is drawn");
        assert_eq!(shown.size, egui::vec2(4.0, 2.0));
        assert_eq!(allocated(), before + 1);
        assert_eq!(slot.snapshot()["bytes"], 32);
        assert!(slot.want(1, &second, size), "the flag changed");
        assert_eq!(slot.shown(), None, "the old country's shield is not shown for the new flag");
        assert_eq!(allocated(), before, "the old shield's texture is freed");
        let why = slot.finish(&ctx, 1, &second, size, Err("GFX_zz_shield has no readable overlay (textureFile1)".into())).expect("a refusal is named");
        assert!(why.starts_with(SHIELD) && why.contains("GFX_zz_shield"), "{why}");
        assert_eq!(slot.shown(), None, "a refused shield leaves the plain flag");
        assert_eq!(slot.snapshot()["state"], "refused");
        assert!(slot.want(1, &second, [8, 4]), "a new box size asks again");
        assert!(slot.want(2, &second, [8, 4]), "a new installation asks again");
        slot.clear();
        assert_eq!(slot.snapshot()["state"], "none");
        assert_eq!(allocated(), before);
    }

    #[test]
    fn a_shield_fits_inside_the_flag_box_without_changing_its_aspect() {
        let resampled = fit(image(164, 52), [82, 52]);
        assert_eq!((resampled.width, resampled.height, resampled.rgba.len()), (82, 26, 82 * 26 * 4), "the composite is resampled to its fitted box");
        assert_eq!((fit(image(26, 104), [82, 52]).width, fit(image(26, 104), [82, 52]).height), (13, 52));
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(82.0, 52.0));
        assert_eq!(fitted(rect, egui::vec2(82.0, 52.0)), rect);
        let wide = fitted(rect, egui::vec2(164.0, 52.0));
        assert_eq!(wide.width(), 82.0);
        assert_eq!(wide.height(), 26.0);
        assert_eq!(wide.center(), rect.center());
        let tall = fitted(rect, egui::vec2(26.0, 104.0));
        assert_eq!(tall.height(), 52.0);
        assert_eq!(tall.width(), 13.0);
        assert_eq!(fitted(rect, egui::Vec2::ZERO), rect);
    }

    fn textures(shape: &egui::Shape, out: &mut Vec<(egui::TextureId, egui::Rect)>) {
        match shape {
            egui::Shape::Rect(rect) if rect.fill_texture_id() != egui::TextureId::default() => out.push((rect.fill_texture_id(), rect.rect)),
            egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => out.push((mesh.texture_id, mesh.calc_bounds())),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| textures(shape, out)),
            _ => {}
        }
    }

    #[test]
    fn the_header_draws_the_shield_and_the_picker_rows_keep_the_plain_flag() {
        let settings = app_state::settings::Settings::default();
        let styled = crate::style::styled(&crate::style::theme(&settings, scene_style::Mode::Dark).unwrap(), 1.0).unwrap();
        let kit = Kit::new(&styled.tokens, &styled.styles, false);
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&styled.tokens, &styled.styles, false));
        let (plain, shield) = (egui::TextureId::Managed(1), egui::TextureId::Managed(2));
        let art: Arc<str> = Arc::from("flag-chain/1/ZZA");
        let country = crate::header::Country { tag: "ZZA".into(), slot: 0, name: Some("Zedland".into()), name_missing: None, art: Some(Arc::clone(&art)) };
        let header = |size: egui::Vec2| HeaderShown {
            role: app_state::session::Role(0),
            chosen: None,
            player: Some(country.clone()),
            gone: false,
            pending: false,
            error: None,
            flag: Some(Ok(plain)),
            campaign_flag: None,
            shield: Some(Shield { texture: shield, size }),
            flag_reasons: BTreeMap::new(),
            list: Arc::from([country.clone()]),
        };
        let flags = BTreeMap::from([(crate::components::art_key(&art, egui::vec2(kit.c.picker_row_flag_width, kit.c.picker_row_flag_height), 1.0), plain)]);
        let mut time = 0.0;
        let mut drawn = |header: &HeaderShown| {
            let mut found = Vec::new();
            for _ in 0..3 {
                time += 1.0;
                let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0))), time: Some(time), ..Default::default() };
                let mut output = ctx.run_ui(raw, |ui| header_country(ui, &kit, header, &flags, 1000.0, &mut Vec::new()));
                output.textures_delta.clear();
                found.clear();
                output.shapes.iter().for_each(|clipped| textures(&clipped.shape, &mut found));
            }
            found
        };
        let closed = drawn(&header(egui::vec2(82.0, 52.0)));
        let boxes: Vec<egui::Rect> = closed.iter().filter(|(id, _)| *id == shield).map(|(_, rect)| *rect).collect();
        assert_eq!(boxes.len(), 1, "the header draws the shield once: {closed:?}");
        assert!(closed.iter().all(|(id, _)| *id != plain), "the header does not also draw the plain flag: {closed:?}");
        let flag_box = boxes[0];
        assert!((flag_box.width() - kit.c.header_flag_width).abs() < 0.05 && (flag_box.height() - kit.c.header_flag_height).abs() < 0.05, "a shield of the box's aspect fills the flag box {flag_box:?}");
        let wide = drawn(&header(egui::vec2(164.0, 52.0)));
        let wide = wide.iter().find(|(id, _)| *id == shield).expect("the wide shield is drawn").1;
        assert!((wide.width() - flag_box.width()).abs() < 0.05 && (wide.height() - flag_box.height() * 0.5).abs() < 0.05, "a wider shield is fitted, not stretched: {wide:?}");
        assert!((wide.center() - flag_box.center()).length() < 0.05, "the fitted shield stays centred in the flag box");
        let _ = crate::components::popover_toggle(&ctx, header_country_popover_id(app_state::session::Role(0)), None);
        let open = drawn(&header(egui::vec2(82.0, 52.0)));
        assert_eq!(open.iter().filter(|(id, _)| *id == shield).count(), 1, "only the header trigger draws the shield: {open:?}");
        assert!(open.iter().any(|(id, _)| *id == plain), "the picker's row draws the plain flag: {open:?}");
    }

    #[test]
    fn the_installation_composes_the_top_bar_shield_or_names_why_and_the_small_flags_stay_plain() {
        use dashboard_base::catalogue::texture_tests::{png_bytes, shield_programs, write_sprite_program};
        dashboard_base::test_fixtures::game::enter();
        let root = std::env::temp_dir().join(format!("bp-header-shield-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let square = |width: u32, height: u32, pixel: &dyn Fn(u32) -> [u8; 4]| Rgba8Image { width, height, pixels: (0..width * height).flat_map(|at| pixel(at % width)).collect() };
        let mask = square(4, 2, &|x| [255, 255, 255, if x < 2 { 255 } else { 0 }]);
        let overlay = square(6, 4, &|_| [0, 0, 0, 128]);
        let flag_tga: [u8; 26] = [0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 0, 32, 0x28, 0, 0, 200, 90, 200, 0, 0, 90];
        let defines = concat!(
            "NDefines = { NGraphics = {\n",
            "  COUNTRY_FLAG_TEX_WIDTH = 2, COUNTRY_FLAG_TEX_HEIGHT = 1, COUNTRY_FLAG_TEX_MAX_SIZE = 2,\n",
            "  COUNTRY_FLAG_MEDIUM_TEX_WIDTH = 1, COUNTRY_FLAG_MEDIUM_TEX_HEIGHT = 1, COUNTRY_FLAG_MEDIUM_TEX_MAX_SIZE = 1,\n",
            "  COUNTRY_FLAG_SMALL_TEX_WIDTH = 1, COUNTRY_FLAG_SMALL_TEX_HEIGHT = 1, COUNTRY_FLAG_SMALL_TEX_MAX_SIZE = 1,\n",
            "} }\n",
        );
        let topbar = "guiTypes = { containerWindowType = { name = topbar buttonType = { name = player_flag spriteType = GFX_zz_shield } } }";
        let shield = |overlay: &str, mask: &str| format!("spriteTypes = {{ maskedShieldType = {{ name = GFX_zz_shield textureFile1 = {overlay} textureFile2 = {mask} effectFile = gfx/FX/shield_flag.lua }} }}");
        let has_dxc = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join(if cfg!(windows) { "dxcompiler.dll" } else { "libdxcompiler.so" }).is_file()))
            .unwrap_or(false);
        let handle = dataset::art::flag(["ZZA"], "ZZA").handle;
        let cases = [
            ("drawn", Some(topbar), shield("gfx/interface/zz_overlay.png", "gfx/interface/zz_mask.png"), None),
            ("no overlay", Some(topbar), shield("gfx/interface/zz_absent.png", "gfx/interface/zz_mask.png"), Some(&["GFX_zz_shield", "overlay"][..])),
            ("no mask", Some(topbar), shield("gfx/interface/zz_overlay.png", "gfx/interface/zz_absent.png"), Some(&["GFX_zz_shield", "zz_absent.png"][..])),
            ("no top bar", None, shield("gfx/interface/zz_overlay.png", "gfx/interface/zz_mask.png"), Some(&["topbar"][..])),
        ];
        for (at, (case, gui, gfx, refused)) in cases.into_iter().enumerate() {
            let folder = root.join(at.to_string());
            std::fs::create_dir_all(&folder).unwrap();
            write_sprite_program(&folder);
            for (program, text) in shield_programs() {
                std::fs::write(folder.join(program), text).unwrap();
            }
            let mut files = vec![("interface/zz_shield.gfx", gfx.as_str()), ("common/defines/00_graphics.lua", defines)];
            files.extend(gui.map(|gui| ("interface/topbar.gui", gui)));
            let (path, options) = dashboard_base::test_fixtures::recording_with_facts(&folder, &files);
            let native = dashboard_base::test_fixtures::native_recording_with_facts(&folder, &files);
            for (file, bytes) in [("gfx/flags/ZZA.tga", flag_tga.to_vec()), ("gfx/interface/zz_mask.png", png_bytes(&mask)), ("gfx/interface/zz_overlay.png", png_bytes(&overlay))] {
                let file = folder.join(file);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, bytes).unwrap();
            }
            let loader = crate::art::read(&path, &BTreeMap::new(), &options.options.game_dir, &options.options.user_dir, &folder.join("art-cache")).unwrap();
            let small = crate::art::dispatch(&*loader, &handle, [2, 1]).expect("the plain flag never goes through the shield");
            assert_eq!((small.width, small.height, small.rgba.as_slice()), (2, 1, &[200, 0, 0, 90, 0, 0, 200, 90][..]), "{case}");
            let composed = loader.shield(&handle);
            let recorded = replay::campaign::recorded::Recorded::open_path(&native).unwrap();
            let on_reader = crate::art::read_native(&recorded, &options.options.game_dir, &options.options.user_dir, &folder.join("art-cache"));
            let native_small = crate::art::dispatch(&*on_reader, &handle, [2, 1]).expect("the plain flag never goes through the shield on a new-format recording");
            assert_eq!((native_small.name, native_small.width, native_small.height, native_small.rgba), (small.name.clone(), small.width, small.height, small.rgba.clone()), "{case}: the small flag is the same on both formats");
            match (&composed, on_reader.shield(&handle)) {
                (Ok(old), Ok(new)) => assert_eq!((&new.name, new.width, new.height, &new.rgba), (&old.name, old.width, old.height, &old.rgba), "{case}: the new format composes the old format's shield"),
                (Err(old), Err(new)) => assert_eq!(new.reason, old.reason, "{case}: the new format names the old format's refusal"),
                (old, new) => panic!("{case}: the old format gives {:?}, the new {:?}", old.as_ref().map(|image| &image.name), new.map(|image| image.name)),
            }
            match refused {
                Some(names) => {
                    let why = composed.expect_err(case).reason;
                    assert!(names.iter().all(|name| why.contains(name)), "{case}: {why}");
                }
                None if has_dxc => {
                    let drawn = composed.expect(case);
                    assert_eq!([drawn.width, drawn.height], [6, 4], "the shield is its overlay's size");
                    for y in 0..4 {
                        for x in 0..6 {
                            let offset = ((y * 6 + x) * 4) as usize;
                            let pixel = &drawn.rgba[offset..offset + 4];
                            let expected = if (1..3).contains(&x) && (1..3).contains(&y) { [100, 0, 0, 255] } else { [0, 0, 0, 128] };
                            assert!(pixel.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1), "({x}, {y}): {pixel:?}");
                        }
                    }
                }
                None => {
                    let why = composed.expect_err("without staged DXC the shield names its compiler").reason;
                    assert!(why.contains("GFX_zz_shield"), "{why}");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
