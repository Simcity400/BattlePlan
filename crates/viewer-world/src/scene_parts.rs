use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Rivers,
    Orders,
    Trees,
    Weather,
    Trains,
    Railways,
}

impl Part {
    pub const AFTER_FIRST_PICTURE: [Self; 3] = [Self::Rivers, Self::Orders, Self::Trees];

    pub fn name(self) -> &'static str {
        match self {
            Self::Rivers => "rivers",
            Self::Orders => "orders and arrows",
            Self::Trees => "trees",
            Self::Weather => "weather",
            Self::Trains => "supply train assets",
            Self::Railways => "railway rendering",
        }
    }
}

pub enum Late<'a> {
    Rivers {
        assets: &'a RiverAssets,
        mesh: &'a RiverBuffers,
    },
    Orders(&'a OrderAssets),
    Weather(Arc<viewer_weather_effects::weather_effects::Assets>),
    Trains(Arc<viewer_rail::trains::TrainAssets>),
    Railways(&'a RailAssets),
    Trees {
        assets: &'a TreeAssets,
        geometry: TreeGeometry,
        field: &'a TreeField,
    },
}

impl Late<'_> {
    pub fn part(&self) -> Part {
        match self {
            Self::Rivers { .. } => Part::Rivers,
            Self::Orders(_) => Part::Orders,
            Self::Trees { .. } => Part::Trees,
            Self::Weather(_) => Part::Weather,
            Self::Trains(_) => Part::Trains,
            Self::Railways(_) => Part::Railways,
        }
    }
}

type Radar = (Option<viewer_aircraft::radar_symbols::Pass>, Option<String>);

pub struct Prepared(Made);

enum Made {
    Rivers(RiverPass),
    Orders(OrderPass, [Radar; 3]),
    Trees(TreePass),
    Weather(viewer_weather_effects::weather_effects::Pass),
    Trains(ModelPass, Arc<viewer_rail::trains::TrainAssets>),
    Railways(RailPass),
}

impl Prepared {
    pub fn part(&self) -> Part {
        match &self.0 {
            Made::Rivers(_) => Part::Rivers,
            Made::Orders(..) => Part::Orders,
            Made::Trees(_) => Part::Trees,
            Made::Weather(_) => Part::Weather,
            Made::Trains(..) => Part::Trains,
            Made::Railways(_) => Part::Railways,
        }
    }
}

#[derive(Clone)]
pub struct Maker {
    graphics: dashboard_core::protocol::MapGraphics,
    arrow_effect: Arc<shader_pipeline::library::Effect>,
    tree_effect: Arc<shader_pipeline::library::Effect>,
}

impl Maker {
    pub fn prepare(&self, device: &wgpu::Device, queue: &wgpu::Queue, late: Late<'_>) -> io::Result<Prepared> {
        let (samples, high) = (self.graphics.samples, self.graphics.high_gfx_shaders);
        Ok(Prepared(match late {
            Late::Rivers { assets, mesh } => {
                let mut pass = RiverPass::new(device, samples, queue, SCENE_FORMAT, assets)?;
                pass.upload_buffers(device, mesh)?;
                if self.graphics.rivers {
                    pass.warm(device, high);
                }
                Made::Rivers(pass)
            }
            Late::Orders(assets) => {
                let mut radar: [Radar; 3] = Default::default();
                let [(radar_pass, radar_refusal), (ranges, ranges_refusal), (transfers, transfers_refusal)] = &mut radar;
                Scene::warm_radar_parts(
                    [(radar_pass, radar_refusal), (ranges, ranges_refusal), (transfers, transfers_refusal)],
                    (device, queue),
                    (samples, &self.arrow_effect),
                    assets,
                );
                Made::Orders(OrderPass::new(device, samples, queue, assets, &self.arrow_effect)?, radar)
            }
            Late::Railways(assets) => {
                let pass = RailPass::new(device, samples, queue, SCENE_FORMAT, assets)?;
                pass.warm(device);
                Made::Railways(pass)
            }
            Late::Trains(assets) => {
                let mut pass = ModelPass::new(&assets.library, "supply trains");
                pass.make_all_resident(device, queue)?;
                Made::Trains(pass, assets)
            }
            Late::Weather(assets) => {
                let mut pass = viewer_weather_effects::weather_effects::Pass::new(device, samples, queue, assets)?;
                pass.warm(device);
                Made::Weather(pass)
            }
            Late::Trees { assets, geometry, field } => {
                let mut pass = TreePass::new(device, samples, queue, SCENE_FORMAT, assets, &self.tree_effect)?;
                pass.upload(device, geometry, field)?;
                pass.warm(device, high);
                Made::Trees(pass)
            }
        }))
    }
}

impl Scene {
    pub fn maker(&self) -> Maker {
        Maker {
            graphics: self.graphics,
            arrow_effect: Arc::clone(&self.arrow_effect),
            tree_effect: Arc::clone(&self.tree_effect),
        }
    }

    pub fn expect_parts(&mut self, parts: &[Part]) {
        self.pending.extend(parts);
    }

    pub fn pending_parts(&self) -> impl Iterator<Item = Part> + '_ {
        self.pending.iter().copied()
    }

    pub fn awaits(&self, part: Part) -> bool {
        self.pending.contains(&part)
    }

    pub fn refuse(&mut self, part: Part) {
        self.pending.remove(&part);
    }

    pub fn install(&mut self, prepared: Prepared) {
        self.pending.remove(&prepared.part());
        match prepared.0 {
            Made::Rivers(pass) => {
                self.surface_view = None;
                self.rivers = Some(pass);
            }
            Made::Orders(pass, radar) => {
                self.orders.get_or_insert(pass);
                let [radar_pass, ranges, transfers] = radar;
                for ((pass, refusal), (made, made_refusal)) in [
                    (&mut self.radar, &mut self.radar_refusal),
                    (&mut self.air_ranges, &mut self.air_ranges_refusal),
                    (&mut self.air_transfers, &mut self.air_transfers_refusal),
                ]
                .into_iter()
                .zip([radar_pass, ranges, transfers])
                {
                    if pass.is_none() && refusal.is_none() {
                        (*pass, *refusal) = (made, made_refusal);
                    }
                }
            }
            Made::Trees(pass) => self.trees = Some(pass),
            Made::Weather(pass) => self.weather_effects = Some(pass),
            Made::Railways(pass) => {
                self.railways.get_or_insert(pass);
            }
            Made::Trains(pass, assets) => {
                if self.trains.is_none() {
                    self.trains = Some((pass, assets, Default::default()));
                }
            }
        }
    }
}

pub fn build_in_order<S, P>(
    first: impl FnOnce() -> io::Result<S>,
    show_first: impl FnOnce(S) -> bool,
    late: &[Part],
    mut prepare: impl FnMut(Part) -> io::Result<P>,
    mut show: impl FnMut(P) -> bool,
) -> io::Result<()> {
    if !show_first(first()?) {
        return Ok(());
    }
    for &part in late {
        if !show(prepare(part)?) {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Part, build_in_order};
    use std::cell::RefCell;

    #[test]
    fn the_first_picture_is_shown_before_any_late_part_is_built_and_each_part_follows_in_screen_order() {
        let built = RefCell::new(Vec::new());
        let shown = RefCell::new(Vec::new());
        build_in_order(
            || {
                built.borrow_mut().push("first");
                Ok("first")
            },
            |first| {
                shown.borrow_mut().push((first, built.borrow().len()));
                true
            },
            &Part::AFTER_FIRST_PICTURE,
            |part| {
                built.borrow_mut().push(part.name());
                Ok(part.name())
            },
            |part| {
                shown.borrow_mut().push((part, built.borrow().len()));
                true
            },
        )
        .unwrap();
        assert_eq!(shown.borrow()[0], ("first", 1), "the first picture is shown having built only itself");
        let late: Vec<_> = shown.borrow()[1..].iter().map(|&(part, _)| part).collect();
        assert_eq!(late, ["rivers", "orders and arrows", "trees"]);
        for (at, &(_, built)) in shown.borrow().iter().enumerate() {
            assert_eq!(built, at + 1, "each part is shown as soon as it is built, one at a time");
        }
    }

    #[test]
    fn a_closed_map_stops_building_its_late_parts() {
        let built = RefCell::new(0);
        build_in_order(|| Ok(()), |()| false, &Part::AFTER_FIRST_PICTURE, |_| {
            *built.borrow_mut() += 1;
            Ok(())
        }, |()| true)
        .unwrap();
        assert_eq!(*built.borrow(), 0, "no late part is built for a first picture nobody shows");
        build_in_order(|| Ok(()), |()| true, &Part::AFTER_FIRST_PICTURE, |_| {
            *built.borrow_mut() += 1;
            Ok(())
        }, |()| false)
        .unwrap();
        assert_eq!(*built.borrow(), 1, "a part the map no longer takes ends the build");
    }
}
