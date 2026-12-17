
use viewer_gpu::camera::MapDefines;
use viewer_native_gui::native_resources::Context;

use super::*;
use viewer_gpu::icon_tracks::{IconAnchor, IconFamily};
use viewer_native_gui::gui_resources::count_refused;
use viewer_native_gui::gui_resources::hit_rectangle;
use viewer_native_gui::gui_resources::viewport as gui_resources_viewport;
use viewer_native_gui::icon_windows::PoolView;

const BUTTON_CONTAINER: &str = "raid_map_icon_button_container";
const FRAME: &str = "raid_map_icon_frame";
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FrameState {
    Own,
    Hovered,
    Selected,
}

impl FrameState {
    fn frame(self, own: u32) -> u32 {
        match self {
            Self::Own => own,
            Self::Hovered => 2,
            Self::Selected => 1,
        }
    }
}
const GLYPH: &str = "raid_map_icon_button";
const PLUS: &str = "plus_icon";

#[derive(Default)]
pub struct PreparedRaids {
    placed: Vec<Placed>,
    pub report: RaidReport,
}

struct Placed {
    screen: [f32; 2],
    icon: RaidIcon,
    anchor: IconAnchor,
}

pub fn reach(defines: &MapDefines, reach: Option<RaidReach>) -> Option<std::ops::RangeInclusive<f32>> {
    let [near, far] = defines.raid_icons;
    match reach? {
        RaidReach::Normal => Some(near..=far),
        RaidReach::RaidMode => Some(near..=defines.raid_icons_raid_mode),
    }
}

pub fn prepare(inputs: &RaidInputs<'_>, icons: &RaidIcons) -> PreparedRaids {
    let defines = &inputs.camera.defines;
    let near = defines.raid_icons[0];
    let span = reach(defines, inputs.reach);
    let free = inputs.camera.free().is_some();
    let shown = span.as_ref().is_some_and(|span| free || span.contains(&inputs.camera.height));
    let far = span.map_or(near, |span| *span.end());
    if !shown {
        return PreparedRaids {
            report: icons.report.clone(),
            ..Default::default()
        };
    }
    let viewport = gui_resources_viewport(inputs.viewport, inputs.ui_scale);
    let mut placed: Vec<_> = icons
        .icons
        .iter()
        .filter_map(|icon| {
            let world = (inputs.anchor)(icon.province)?;
            if free && inputs.camera.icon_distance(world) < near {
                return None;
            }
            let projection = inputs
                .camera
                .project_map_icon(world, inputs.viewport, viewport)?;
            Some((
                projection.depth,
                Placed {
                    screen: projection.position,
                    icon: icon.clone(),
                    anchor: IconAnchor {
                        world,
                        cutoff: far,
                        family: IconFamily::Raids,
                        moves: None,
                    },
                },
            ))
        })
        .collect();
    placed.sort_by(|a, b| b.0.total_cmp(&a.0));
    PreparedRaids {
        placed: placed.into_iter().map(|(_, placed)| placed).collect(),
        report: icons.report.clone(),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Controls<'a> {
    frame: &'a native::Element,
    glyph: &'a native::Element,
    plus: &'a native::Element,
}

pub(crate) fn controls(root: &native::Element) -> Result<Controls<'_>, String> {
    let container = root
        .find_recursive(native::Kind::Container, BUTTON_CONTAINER.as_bytes())
        .ok_or_else(|| format!("no container named {BUTTON_CONTAINER}"))?;
    Ok(Controls {
        frame: container
            .find_recursive(native::Kind::Button, FRAME.as_bytes())
            .ok_or_else(|| format!("no button named {FRAME}"))?,
        glyph: container
            .find_recursive(native::Kind::Button, GLYPH.as_bytes())
            .ok_or_else(|| format!("no button named {GLYPH}"))?,
        plus: container
            .find_recursive(native::Kind::Icon, PLUS.as_bytes())
            .ok_or_else(|| format!("no icon named {PLUS}"))?,
    })
}

pub(crate) fn update(
    instance: &mut native_gui::lifecycle::Instance,
    root: &native::Element,
    icon: &RaidIcon,
    state: FrameState,
    controls: Controls<'_>,
    resources: &dyn native_gui::Resources,
) -> Result<(), String> {
    instance.set_sprite(
        root,
        controls.frame,
        FRAME_SPRITE,
        SpriteSetter::ButtonStandard,
    )?;
    let frame = state.frame(icon.frame);
    instance.set_frame(root, controls.frame, frame.wrapping_add(1) as i32)?;
    if icon.frame == 0 {
        instance.control(root, controls.frame)?.enabled = Some(icon.enabled);
    } else {
        instance.control(root, controls.glyph)?.enabled = Some(true);
    }
    let glyph = icon
        .glyph
        .as_deref()
        .ok_or_else(|| format!("{} has no decided raid glyph", controls.glyph.path))?;
    if native_gui::sprite_resolves(glyph.as_bytes(), resources) {
        instance.set_sprite(
            root,
            controls.glyph,
            glyph.as_bytes(),
            SpriteSetter::ButtonStandard,
        )?;
    }
    if icon.plus {
        instance.set_hide_flag(root, controls.plus, false)?;
        instance.show(root, controls.plus)?;
    } else {
        instance.hide(root, controls.plus)?;
        instance.set_hide_flag(root, controls.plus, true)?;
    }
    Ok(())
}

impl RaidAssets {
    pub fn gui_assets(&self) -> native_gui::Assets {
        let mut assets = native_gui::Assets::default();
        assets
            .sprites
            .extend(self.glyphs.iter().map(|name| name.as_bytes().to_vec()));
        assets.sprites.insert(FRAME_SPRITE.to_vec());
        assets
    }
}

impl PreparedRaids {
    pub fn draw(
        &self,
        context: &Context<'_, impl native_gui::Resources + native_gui::Sheets>,
        priority: i8,
        view: &mut PoolView,
        batch: &mut Batch,
        hits: &mut Vec<tooltips::Hit>,
        report: &mut RaidReport,
        details: Option<&(u32, std::sync::Arc<tooltips::Details>)>,
        hovered: Option<u32>,
    ) -> usize {
        use viewer_native_gui::icon_windows::{Owner, Plan};
        hits.clear();
        let owners: Vec<_> = self
            .placed
            .iter()
            .map(|placed| Owner {
                id: placed.icon.group,
                screen: placed.screen,
                dirty: false,
            })
            .collect();
        let placed: HashMap<_, _> = self
            .placed
            .iter()
            .enumerate()
            .map(|(ordinal, placed)| (placed.icon.group, (ordinal, placed)))
            .collect();
        let bindings = context.windows.gui_type(WINDOW.as_bytes()).map(controls);
        let state = |icon: &RaidIcon| {
            if !matches!(icon.tooltip, Some(tooltips::Key::Offer(_))) {
                FrameState::Own
            } else if details.is_some_and(|(province, _)| *province == icon.province) {
                FrameState::Selected
            } else if hovered == Some(icon.province) {
                FrameState::Hovered
            } else {
                FrameState::Own
            }
        };
        let frame = bindings
            .as_ref()
            .and_then(|bound| bound.as_ref().ok())
            .map(|bound| bound.frame);
        view.present_recorded(
            context,
            &Plan {
                name: WINDOW,
                kind: MapIconPool::Raid,
                alignment: 0x0A,
                owners: &owners,
            },
            Box::new(|instance, root| {
                let plus = controls(root)?.plus;
                instance.hide(root, plus)?;
                instance.set_hide_flag(root, plus, true)
            }),
            |owner, _, instance, root| {
                let controls = *bindings
                    .as_ref()
                    .expect("the helper found the template")
                    .as_ref()
                    .map_err(Clone::clone)?;
                let icon = &placed[&owner].1.icon;
                update(instance, root, icon, state(icon), controls, context.resources)
            },
            |owner| {
                let icon = &placed[owner].1.icon;
                (icon.frame, state(icon), icon.enabled, icon.glyph.clone(), icon.plus)
            },
            false,
            &mut report.reasons,
        );
        if view.quiet() {
            return 0;
        }
        let (mut drawn, painted) = view.painted();
        drawn.sort_by_key(|(drawn, _)| placed[&drawn.owner].0);
        let mut count = 0;
        for (drawn, generation) in drawn {
            let (ordinal, placed) = placed[&drawn.owner];
            let key = sprites::layer(priority, ordinal as u32, 0);
            batch.at_layer(key);
            batch.at_anchor(Some(placed.anchor));
            let draw = |batch: &mut Batch| native_gui::draw(&drawn.layout, drawn.origin, context.resources, batch);
            if let Err(why) =
                painted.paint(
                    sprites::WindowKey::new(sprites::WindowPool::Raid, 0, drawn.owner),
                    drawn.owner, generation, drawn.origin, key, Some(placed.anchor), batch, draw)
            {
                count_refused(&mut report.reasons, WINDOW, &[why]);
                continue;
            }
            count += 1;
            if let (Some(key), Some(frame)) = (&placed.icon.tooltip, frame)
                && let Some(hit) = hit_rectangle(
                    frame,
                    &drawn.layout,
                    drawn.origin,
                    context.resources,
                    &mut report.reasons,
                )
            {
                hits.push(tooltips::Hit {
                    origin: [hit.rect[0], hit.rect[1]],
                    size: [hit.rect[2], hit.rect[3]],
                    key: key.clone(),
                    province: placed.icon.province,
                    layer: sprites::layer(priority, ordinal as u32, 0),
                    supported: hit.supported,
                });
            }
            if let Some((province, shown)) = details
                && placed.icon.province == *province
                && let Some(key @ tooltips::Key::Offer(_)) = &placed.icon.tooltip
            {
                let layer = sprites::layer(priority, ordinal as u32, 1);
                batch.at_layer(layer);
                if let Some((panels, buttons)) = super::details::draw(context, shown, drawn.origin, batch, &mut report.reasons) {
                    for rect in panels {
                        hits.push(tooltips::Hit {
                            origin: [rect[0], rect[1]],
                            size: [rect[2], rect[3]],
                            key: key.clone(),
                            province: *province,
                            layer,
                            supported: false,
                        });
                    }
                    for button in buttons {
                        let Some(target) = button.target(shown) else { continue };
                        hits.push(tooltips::Hit {
                            origin: [button.rect[0], button.rect[1]],
                            size: [button.rect[2], button.rect[3]],
                            key: tooltips::Key::Type(std::sync::Arc::new(target)),
                            province: *province,
                            layer,
                            supported: button.supported,
                        });
                    }
                }
            }
        }
        batch.at_anchor(None);
        painted.finish();
        count
    }
}

