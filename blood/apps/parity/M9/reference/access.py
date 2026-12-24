"""Lets the example read what the Rust app keeps to itself: a module at the end of viewer-models that calls the crate's own functions, and
fields that become public. Nothing that the app does is changed."""

MODELS = r'''
pub mod m9 {
    use crate::{entity_animation::{self as play, Clock, Event, Phase, Player, Request, Rig}, mesh_pose, ModelInstance, ModelLibrary, PickShape};
    use std::sync::Arc;

    pub struct Sum(pub u64);
    impl Sum {
        pub fn new() -> Self { Self(0xcbf2_9ce4_8422_2325) }
        pub fn word(&mut self, word: u32) { self.0 = (self.0 ^ u64::from(word)).wrapping_mul(0x100_0000_01b3); self.0 ^= self.0 >> 32 }
        pub fn floats(&mut self, values: &[f32]) { for value in values { self.word(value.to_bits()) } }
        pub fn text(&mut self, text: &str) { for byte in text.bytes() { self.word(u32::from(byte)) } self.word(0xffff_ffff) }
        pub fn bytes(&mut self, bytes: &[u8]) { for word in bytes.chunks_exact(4) { self.word(u32::from_le_bytes(word.try_into().unwrap())) } }
    }
    impl std::fmt::Display for Sum { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{:016x}", self.0) } }
    fn hex(values: &[f32]) -> String { values.iter().map(|value| format!("{:08x}", value.to_bits())).collect::<Vec<_>>().join(",") }
    fn some(value: Option<&str>) -> String { value.map_or_else(|| "-".to_owned(), |own| format!("'{own}'")) }
    pub fn full() -> bool { std::env::var_os("M9_FULL").is_some() }

    pub fn describe(library: &ModelLibrary, slot: usize, out: &mut Vec<String>) {
        let (mesh, rig) = (&library.meshes[slot], &library.rigs[slot]);
        out.push(format!("model {} path={} scale={} lods={} radius={} height={} bound={} own={} convoy={} attached={} cull={} visual={} instead={}", mesh.name, mesh.path, hex(&[mesh.scale]), hex(&mesh.lod_distances), hex(&[mesh.radius]), hex(&[mesh.height]), hex(&[mesh.bound]), hex(&[mesh.own_radius]),
            mesh.convoy_radius.map_or_else(|| "-".into(), |own| hex(&[own])), mesh.attachments, hex(&[mesh.cull_distance_squared]), mesh.visual, library.alternatives.get(&slot).map_or(-1, |own| *own as i64)));
        out.push(match mesh.pick_shape.as_deref() {
            None => "pick -".into(),
            Some(PickShape::Bounds { min, max }) => format!("pick {} {}", hex(min), hex(max)),
            Some(PickShape::Triangles { positions, indices }) => { let mut sum = Sum::new(); for own in positions { sum.floats(own) } for own in indices { sum.word(u32::from(*own)) } format!("pick {} {} {sum}", positions.len(), indices.len()) }
        });
        for body in &mesh.native {
            out.push(format!("body {} node={} distances={} levels={}", body.name, body.node, hex(&body.distances), body.lods.len()));
            let mut decoded = None;
            for (level, pieces) in body.lods.iter().enumerate() { for piece in pieces {
                let geometry = match (piece.geometry.load)(&mut decoded) { Ok(own) => own, Err(why) => { out.push(format!("piece {level} refused {why}")); continue } };
                let packed = match geometry.packed(geometry.uv1) { Ok(own) => own, Err(why) => { out.push(format!("piece {level} refused {why}")); continue } };
                let (mut vertices, mut skin, mut corners) = (Sum::new(), Sum::new(), Sum::new());
                vertices.floats(&packed);
                skin.bytes(bytemuck::cast_slice(&geometry.skin));
                for own in &geometry.indices { corners.word(*own) }
                let bones = geometry.skin.iter().flat_map(|own| own.indices).map(|own| u32::from(own) + 1).max().unwrap_or(0);
                let paint = &library.materials[piece.material_index];
                let picture = |at: usize| format!("{}{}", some(library.textures[at].path()), if library.spaces[at] == super::ColorSpace::Srgb { "s" } else { "l" });
                out.push(format!("piece {level} shader={} file={} diffuse={} second={} skinned={} vertices={} {vertices} skin={skin} corners={} {corners} bones={bones} pictures={} {} {}", some(piece.material.shader.as_deref()), some(piece.material.shader_file.as_deref()), !piece.material.diffuse.is_empty(),
                    piece.geometry.format.uv1, piece.geometry.format.skinned, packed.len(), geometry.indices.len(), picture(paint.diffuse), picture(paint.specular), picture(paint.normal)));
            } }
        }
        for (at, node) in rig.nodes.iter().enumerate() {
            let source = node.native.as_ref().unwrap();
            let mut joints = Sum::new();
            for own in &source.skeleton { joints.text(&own.name); joints.word(u32::from(own.parent)); joints.floats(&own.inverse_bind) }
            let places = |list: &[mesh_pose::Locator]| { let mut sum = Sum::new(); for own in list { sum.text(&own.name); for column in &own.local { sum.floats(column) } sum.word(own.parent.map_or(u32::MAX, |own| own as u32)); sum.text(own.error.as_deref().unwrap_or("")) } format!("{} {sum}", list.len()) };
            out.push(format!("node {at} mesh={} default={} follows={} parent={} scale={} mesh_scale={} entity_scale={} joints={} {joints} entity={} file={} frozen={} data={}", source.pdxmesh, node.default, node.follows_parent,
                node.parent.as_ref().map_or_else(|| "-".into(), |(parent, joint, handle)| format!("{parent} '{joint}' '{handle}'")), hex(&[node.scale]), hex(&[node.mesh_scale]), hex(&[source.entity_scale]), source.skeleton.len(), places(&source.entity_locators), places(&source.binary_locators), source.frozen.is_some(),
                match &source.game_data { None => "-".into(), Some(Ok(own)) => format!("{} {:?}", hex(&[own.texture_anim_speed]), own.atlas_size), Some(Err(why)) => why.clone() }));
            for clip in &node.clips {
                let state = &clip.state;
                let mut events = Sum::new();
                for own in &state.events { for text in [own.id.as_deref(), Some(own.node.as_str()), own.light.as_deref(), own.particle.as_deref(), own.sound.as_deref()] { events.text(text.unwrap_or("\0")) } events.floats(&[own.time]); events.word(u32::from(own.keep_particle) * 2 + u32::from(own.trigger_once)) }
                out.push(format!("state {} looping={} next={} chance={} blend={} speed={} start={} random={} length={} events={} {events}", state.name, state.looping, some(state.next_state.as_deref()), hex(&[state.chance]), hex(&[state.blend]), hex(&[state.speed]), hex(&[state.start]), hex(&[state.random_start]),
                    clip.animation.as_ref().map_or_else(|| "-".into(), |own| hex(&[own.duration()])), state.events.len()));
            }
        }
        if let Some((node, state, count)) = super::drawn_variants(rig) { out.push(format!("lots {node} {state} {count}")) }
    }

    fn bent(actors: &[mesh_pose::Actor]) -> String {
        actors.iter().map(|actor| {
            let world = match &actor.world { Ok(own) => { let mut sum = Sum::new(); for column in own { sum.floats(column) } if full() { hex(own.as_flattened()) } else { sum.to_string() } } Err(why) => format!("[{why}]") };
            let pose = match &actor.pose {
                Ok(own) => { let (mut joints, mut bones) = (Sum::new(), Sum::new()); for (list, sum) in [(&own.joints, &mut joints), (&own.bones, &mut bones)] { for matrix in list { for column in matrix { sum.floats(column) } } }
                    if full() { format!("{joints} {bones} {}", own.joints.iter().map(|own| hex(own.as_flattened())).collect::<Vec<_>>().join(" ")) } else { format!("{joints} {bones}") } }
                Err(why) => format!("[{why}]"),
            };
            format!("{world} {pose}")
        }).collect::<Vec<_>>().join(" / ")
    }

    fn happens(events: &[Event], player: &Player, model: usize) -> String {
        let mut sum = Sum::new();
        for own in events {
            for text in [own.definition.particle.as_deref(), own.definition.light.as_deref(), own.definition.sound.as_deref()] { sum.text(text.unwrap_or("\0")) }
            for column in &own.transform.basis { sum.floats(column) }
            sum.floats(&own.transform.translation);
            sum.floats(&[own.age]);
            sum.word(own.seed);
            sum.word(own.emission_end.map_or(u32::MAX, f32::to_bits));
            let key = &own.key;
            for word in [model as u32, key.actor.0, key.actor.1, key.node as u32, key.state.0 as u32, key.state.1, key.event as u32, u32::from(own.in_combat())] { sum.word(word) }
        }
        let lost = player.event_refusals().iter().map(|(why, count)| format!("{count} {why}")).collect::<Vec<_>>().join("; ");
        if full() { return format!("{} {sum} {}", events.len(), events.iter().map(|own| format!("{:?} {:?} age={} seed={:08x} end={:?} key={:?} t={} {}", own.definition.particle, own.definition.sound, hex(&[own.age]), own.seed, own.emission_end, (key_of(own)), hex(own.transform.basis.as_flattened()), hex(&own.transform.translation))).collect::<Vec<_>>().join(" | ")) }
        format!("{} {sum} [{lost}]", events.len())
    }
    fn key_of(own: &Event) -> (usize, usize, u32, usize) { (own.key.node, own.key.state.0, own.key.state.1, own.key.event) }

    pub const TIMES: [f32; 6] = [0.016, 0.7, 3.3, 11.9, 64.2, 1000.5];

    fn standing(slot: usize, animation: u32) -> ModelInstance {
        ModelInstance { position: [100.5, 11.25, 2000.75 - slot as f32], rotation: 0.7, scale: 0.9, pitch: -0.2, animation, animation_seed: 0x1234_5678 ^ slot as u32, animation_phase: 0.25, animation_identity: slot as u32 % 3, ..Default::default() }
    }

    fn told(what: &str, time: f32, rig: &Rig, player: &Player, events: &[Event], slot: usize, out: &mut Vec<String>) {
        out.push(format!("{what} {time} {} events={} at={:?} phase={:016x} moves={}", bent(&player.native_actors(rig)), happens(events, player, slot), player.root_play_position(rig).map(|(a, b)| (a.to_bits(), b.to_bits())), player.root_clip_phase(rig).to_bits(), player.animating(rig)));
    }

    pub fn poses(library: &ModelLibrary, slot: usize, out: &mut Vec<String>) {
        let rig = &library.rigs[slot];
        out.push(format!("poses {}", library.meshes[slot].name));
        for frozen in [true, false] { out.push(format!("still {frozen} {}", bent(&mesh_pose::actors(rig, None, frozen)))) }
        if rig.nodes.iter().all(|node| node.clips.is_empty()) { return }
        let mut names: Vec<String> = Vec::new();
        for clip in &rig.nodes[0].clips { if !names.contains(&clip.state.name) { names.push(clip.state.name.clone()) } }
        names.truncate(6);
        names.push("no such state".into());
        let mut plain = vec![("idle".to_owned(), play::IDLE, 0), ("attack".to_owned(), play::ATTACK, 0), ("attack later".to_owned(), play::ATTACK, 5), ("place".to_owned(), play::BUILDING_IDLE, 0), ("train".to_owned(), play::TRAIN, 0)];
        for name in &names { plain.push((format!("direct {name}"), play::named_request(name), 9)) }
        for (label, animation, epoch) in plain {
            let mut player = Player::new(rig);
            for time in TIMES {
                let mut events = Vec::new();
                player.evaluate(rig, ModelInstance { animation_epoch: epoch, animation_identity: if epoch == 5 { 0 } else { slot as u32 % 3 }, ..standing(slot, animation) }, time, &mut [], &mut events);
                told(&label, time, rig, &player, &events, slot, out);
            }
        }
        let mut player = Player::new(rig);
        for (turn, time) in TIMES.into_iter().enumerate() {
            let mut events = Vec::new();
            let name = &names[turn % names.len()];
            let before = &names[(turn + 1) % names.len()];
            player.evaluate(rig, standing(slot, play::named_stage(name, (turn % 2 == 1).then_some(before.as_str()))), time, &mut [], &mut events);
            told("stages", time, rig, &player, &events, slot, out);
        }
        let mut player = Player::native_choice(rig);
        let requests = Arc::new(vec![Request { time: 0.0, phase_time: None, state: rig.nodes[0].default.clone() }]);
        for time in TIMES {
            let mut events = Vec::new();
            player.evaluate_clock(rig, standing(slot, play::named_request(&rig.nodes[0].default)), &Clock { time, phase: None, requests: Arc::clone(&requests) }, &mut [], &mut events);
            told("default", time, rig, &player, &events, slot, out);
        }
        for phased in [false, true] {
            let mut player = Player::new(rig);
            let requests: Arc<Vec<Request>> = Arc::new((0..5).map(|at| Request { time: at as f32 * 1.7, phase_time: (at % 2 == 1).then_some(at as f32 * 0.9), state: names[(at + 1) % names.len()].clone() }).collect());
            for (turn, time) in TIMES.into_iter().chain([2.0]).enumerate() {
                let mut events = Vec::new();
                let instance = ModelInstance { native_flags: 8, ..standing(slot, play::IDLE) };
                let phase = phased.then_some(Phase { time: time * 0.75, root_advances_hidden: turn % 2 == 0, instance });
                let clock = Clock { time, phase, requests: Arc::clone(&requests) };
                if phased && turn == 3 { player.advance_hidden(rig, &clock) } else { player.evaluate_clock(rig, instance, &clock, &mut [], &mut events) }
                told(if phased { "clock with phase" } else { "clock" }, time, rig, &player, &events, slot, out);
            }
        }
    }
}
'''


def open_up(crates):
    models = crates / "viewer-models/src/lib.rs"
    text = models.read_text(encoding="utf-8")
    if "pub mod m9 {" in text:
        text = text[:text.index("\npub mod m9 {")]
    models.write_text(text.rstrip("\n") + "\n" + MODELS, encoding="utf-8", newline="\n")
    play = crates / "viewer-models/src/entity_animation.rs"
    text = play.read_text(encoding="utf-8")
    text = text.replace("    actor: (u32, u32),\n    node: usize,\n    state: (usize, u32),\n    event: usize,\n}", "    pub actor: (u32, u32),\n    pub node: usize,\n    pub state: (usize, u32),\n    pub event: usize,\n}")
    play.write_text(text, encoding="utf-8", newline="\n")
