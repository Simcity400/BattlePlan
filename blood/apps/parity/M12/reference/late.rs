use super::{Read, VIEW, chosen};
use crate::tell::word;
use content_reader_gui::gui::native::resources::Registry;
use content_reader_layers::content;
use std::{io, sync::Arc};
use viewer_native_gui::{lazy_icons::LazyTextures, native_gui::Assets, native_windows::WindowCache, sprites::Interface, text};

/// What the app says of window art that comes behind the first pictures.
pub fn late(read: &Read, out: &mut Vec<String>) -> io::Result<()> {
    let mut assets = Assets::default();
    assets.sprites.extend(chosen(read, 12));
    assets.fonts.extend(read.registry.fonts.fonts().iter().map(|font| font.facts.name.clone()));
    assets.fonts.insert(b"no_such_font".to_vec());
    assets.textures.extend([b"gfx/interface/no_such.dds".to_vec(), b"gfx/interface/tooltip_bg.dds".to_vec()]);
    for (kind, names) in [("s", &assets.sprites), ("f", &assets.fonts), ("t", &assets.textures)] { out.extend(names.iter().map(|name| format!("want {kind} {}", word(name)))) }
    let lazy = LazyTextures::new();
    lazy.set_background(false);
    let (mut gui, _) = read.load(&Assets::default())?;
    gui.defer_window_art(&read.layers, &assets, &lazy);
    for name in &assets.sprites { let _ = gui.sprite(name); }
    for name in &assets.fonts { let _ = gui.font(name); }
    for name in &assets.textures { let _ = gui.texture_file(name); }
    lazy.settle_all();
    out.extend(gui.window_warnings().iter().map(|line| format!("late {}", word(line.as_bytes()))));
    Ok(())
}

/// Which files the map takes its interface from, and the fonts of its texts: document.rs around map_icons.rs, `load_core_with_products`, as far
/// as they decide it.
pub fn opened(read: &Read, out: &mut Vec<String>) -> io::Result<()> {
    let (loaded, fallbacks) = content::observe_overlay_refusals_isolated(|| {
        read.mounted.artwork("map icons and interface", |stack| {
            let arrow = viewer_gpu::ribbon_content::arrow_text_font(stack)?;
            let windows = WindowCache::new(Arc::new(stack.clone())).at(VIEW.map(|side| side as u32))?;
            let registry = Registry::load_object_layers_kept(stack)?;
            let interface = Interface { registry: Arc::clone(&registry), ..Interface::load(stack, read.decode)? };
            let (mut images, mut warnings) = (Vec::new(), Vec::new());
            let fonts = text::Fonts::load(stack, &interface, "english", &text::DeclaredFonts { counter: None, arrow: arrow.as_deref() }, &mut images, &mut warnings)?;
            let mut own = vec![format!("shown {}", stack.shows_visual_mods()), format!("declares {} {}", registry.sprite(b"GFX_m12_missing").is_some(), windows.guis.template(b"m12_window").is_some())];
            own.extend(fonts.summary().iter().map(|line| format!("fonts {}", word(line.as_bytes()))));
            own.push(format!("arrow {}", fonts.arrow().map_or("-".into(), |font| word(font.name.as_bytes()))));
            own.extend(warnings.iter().map(|line| format!("warning {}", word(line.as_bytes()))));
            Ok(own)
        })
    });
    out.extend(loaded?.into_iter().map(|line| format!("opened {line}")));
    out.extend(fallbacks.iter().filter(|line| line.starts_with("map icons and interface")).map(|line| format!("opened fallback {}", word(line.as_bytes()))));
    Ok(())
}
