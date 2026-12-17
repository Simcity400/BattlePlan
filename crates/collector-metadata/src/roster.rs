
use engine_allocation as allocation;
use engine_dlc::cdlc_manager::{self, Folders, MountDifference, mount_difference, mount_folder, mount_notation};
use engine_native_memory::{Memory, capture_text::Owned, walk::Outcome};
use replay_data::{identity::Identity, identity::Loaded, identity::Roster as IdentityRoster, identity::Verification};
use serde::{
    Serialize, Serializer,
    ser::{SerializeMap, SerializeSeq},
};
use std::{
    fmt::{self, Write as _},
    io,
    mem::size_of,
};
use windows_sys::Win32::System::Performance::QueryPerformanceCounter;

const NAMES: [&str; 5] = [
    "DLC filter strings",
    "requested mods",
    "DLC map",
    "mod map",
    "successful content mounts",
];

struct Pass {
    dlc_filter_strings: Vec<Owned>,
    requested_mods: Vec<Owned>,
    dlcs: Vec<cdlc_manager::Entry<Owned, Owned>>,
    mods: Vec<cdlc_manager::Entry<Owned, Owned>>,
    observation: cdlc_manager::Observation,
    mounts: Vec<Owned>,
    mount_outcome: Outcome,
}

fn buffer<T: Default>(count: usize) -> Vec<T> {
    allocation::owned_vec(allocation::default_vec(count))
}

impl Pass {
    fn new(counts: cdlc_manager::Counts) -> Self {
        let unavailable = Outcome::Unavailable {
            reason: "not sampled",
        };
        Self {
            dlc_filter_strings: buffer(counts.dlc_filter_strings),
            requested_mods: buffer(counts.requested_mods),
            dlcs: buffer(counts.dlcs),
            mods: buffer(counts.mods),
            mounts: buffer(counts.mounts),
            mount_outcome: unavailable,
            observation: cdlc_manager::Observation {
                dlc_filter_strings: unavailable,
                requested_mods: unavailable,
                dlcs: unavailable,
                mods: unavailable,
            },
        }
    }

    fn allocated_bytes(&self) -> usize {
        (self.dlc_filter_strings.capacity()
            + self.requested_mods.capacity()
            + self.mounts.capacity())
            * size_of::<Owned>()
            + (self.dlcs.capacity() + self.mods.capacity())
                * size_of::<cdlc_manager::Entry<Owned, Owned>>()
            + self
                .dlc_filter_strings
                .iter()
                .chain(&self.requested_mods)
                .chain(&self.mounts)
                .map(Owned::allocated_bytes)
                .sum::<usize>()
            + self
                .dlcs
                .iter()
                .chain(&self.mods)
                .map(|row| row.name.allocated_bytes() + row.descriptor.allocated_bytes())
                .sum::<usize>()
    }

    fn capacities(&self) -> [usize; 5] {
        [
            self.dlc_filter_strings.len(),
            self.requested_mods.len(),
            self.dlcs.len(),
            self.mods.len(),
            self.mounts.len(),
        ]
    }

    fn outcomes(&self) -> [Outcome; 5] {
        let o = self.observation;
        [
            o.dlc_filter_strings,
            o.requested_mods,
            o.dlcs,
            o.mods,
            self.mount_outcome,
        ]
    }
}

pub struct Roster {
    pass: Pass,
    sampled: bool,
    hour: Option<i32>,
    pub ticks: i64,
}

impl Roster {
    pub fn with_counts(counts: cdlc_manager::Counts) -> Self {
        Self {
            pass: Pass::new(counts),
            sampled: false,
            hour: None,
            ticks: 0,
        }
    }

    pub fn prepare(&mut self, memory: &impl Memory, base: usize) {
        allocation::advisory(|| {
            let pass = &mut self.pass;
            let _ = cdlc_manager::prepare(
                memory,
                base,
                cdlc_manager::Buffers {
                    dlc_filter_strings: &mut pass.dlc_filter_strings,
                    requested_mods: &mut pass.requested_mods,
                    dlcs: &mut pass.dlcs,
                    mods: &mut pass.mods,
                },
            );
            let _ = cdlc_manager::observe_search_path_owned(memory, base, &mut pass.mounts, true);
        });
    }

    pub fn allocated_bytes(&self) -> usize {
        size_of::<Self>() + self.pass.allocated_bytes()
    }

    pub fn sampled(&self) -> bool {
        self.sampled
    }

    pub fn sample(&mut self, memory: &impl Memory, base: usize, hour: Option<i32>) {
        if self.sampled {
            return;
        }
        let start = qpc();
        self.hour = hour;
        let pass = &mut self.pass;
        pass.observation = cdlc_manager::observe_prepared(
            memory,
            base,
            cdlc_manager::Buffers {
                dlc_filter_strings: &mut pass.dlc_filter_strings,
                requested_mods: &mut pass.requested_mods,
                dlcs: &mut pass.dlcs,
                mods: &mut pass.mods,
            },
        );
        pass.mount_outcome =
            cdlc_manager::observe_search_path_owned(memory, base, &mut pass.mounts, false);
        self.sampled = true;
        self.ticks = qpc() - start;
    }

    pub fn verify(
        &self,
        identity: &mut Identity,
        expected_mounts: &[String],
        mount_layers: &[Option<MountLayer>],
        mod_descriptors: &[String],
        content_order_notes: &[OrderNote],
    ) -> io::Result<()> {
        let launcher = identity.try_roster()?;
        let mut reasons = String::new();
        if !self.sampled {
            add_reason(&mut reasons, format_args!("content roster was not sampled"))?;
        } else if self.hour.is_none() {
            add_reason(
                &mut reasons,
                format_args!("content roster sample had no readable hour"),
            )?;
        }
        let pass = &self.pass;
        for (name, outcome) in NAMES.into_iter().zip(pass.outcomes()) {
            match outcome {
                Outcome::Rows { .. } => {}
                Outcome::Truncated { len, unread_rows } => add_reason(
                    &mut reasons,
                    format_args!("{name} truncated after {len} rows; {unread_rows} rows unread",),
                )?,
                Outcome::Unavailable { reason } => {
                    add_reason(&mut reasons, format_args!("{name} unavailable: {reason}",))?
                }
            }
        }
        let excluded = &pass.dlc_filter_strings[..pass.observation.dlc_filter_strings.len()];
        let mut memory = IdentityRoster {
            dlc: observed_ids(
                &pass.dlcs,
                pass.observation.dlcs,
                dlc_id,
                "DLC",
                true,
                |row| {
                    row.reported_active
                        && !excluded
                            .iter()
                            .any(|filter| filter.as_bytes() == row.descriptor.as_bytes())
                },
                &mut reasons,
            )?,
            mods: observed_ids(
                &pass.mods,
                pass.observation.mods,
                mod_id,
                "mod",
                false,
                |row| row.reported_active,
                &mut reasons,
            )?,
        };
        let mut layered = String::new();
        let mut loaded = Loaded::default();
        if mod_descriptors.len() != launcher.mods.len() {
            add_reason(
                &mut reasons,
                format_args!(
                    "{} mod descriptor files supplied for {} recorded mods",
                    mod_descriptors.len(),
                    launcher.mods.len(),
                ),
            )?;
        }
        let launcher_mods = if mod_descriptors.len() == launcher.mods.len() {
            &launcher.mods[..]
        } else {
            &[]
        };
        membership(
            "DLC",
            &launcher.dlc,
            &launcher.dlc,
            &memory.dlc,
            &mut reasons,
            &mut layered,
        )?;
        membership(
            "mod",
            mod_descriptors,
            launcher_mods,
            &memory.mods,
            &mut reasons,
            &mut layered,
        )?;
        let observed = &pass.mounts[..pass.mount_outcome.len()];
        let differing = differing_mounts(observed, expected_mounts, mount_layers)?;
        if let Some(whole) = differing.whole {
            add_reason(
                &mut reasons,
                format_args!(
                    "successful content mounts differ in membership or priority order (observed {}, expected {}): {}",
                    observed.len(),
                    expected_mounts.len(),
                    whole,
                ),
            )?;
        }
        for (layer, missing) in &differing.layers {
            let (kind, id) = layer.named();
            add_reason(
                &mut layered,
                format_args!(
                    "{kind} {id} {}",
                    if *missing {
                        "was not loaded by the game, so the recording leaves its files out as the game did"
                    } else {
                        "was mounted in another order than its descriptors give, so the recording follows the game's order"
                    }
                ),
            )?;
            if *missing {
                push_unique(loaded.absent.list(layer), id)?;
            }
        }
        if differing.layers.iter().any(|(_, missing)| !missing) {
            for layer in &differing.order {
                push_unique(loaded.order.list(layer), layer.named().1)?;
            }
        }
        for (layer, why) in &differing.unsettled {
            let (kind, id) = layer.named();
            add_reason(&mut layered, format_args!("{kind} {id} is withheld: {why}"))?;
            push_unique(loaded.unproven.list(layer), id)?;
        }
        for note in content_order_notes {
            if note.whole {
                add_reason(
                    &mut reasons,
                    format_args!("content loading order is unverified: {}", note.text),
                )?;
                continue;
            }
            add_reason(&mut layered, format_args!("{}", note.text))?;
        }
        if reasons.is_empty() && layered.is_empty() {
            memory.dlc = copy_strings(&launcher.dlc)?;
            memory.mods = copy_strings(&launcher.mods)?;
            identity.verification = Verification::Verified { launcher, memory };
            Ok(())
        } else if reasons.is_empty() {
            identity.verification = Verification::Partial {
                reason: layered,
                launcher,
                memory,
                loaded,
            };
            Ok(())
        } else {
            if !layered.is_empty() {
                add_reason(&mut reasons, format_args!("{layered}"))?;
            }
            identity.verification = Verification::Unverified {
                reason: reasons,
                launcher,
                memory,
            };
            Err(io::ErrorKind::InvalidData.into())
        }
    }

    pub fn diagnostics<'a>(
        &'a self,
        expected_mounts: &'a [String],
        verification: &'a Verification,
    ) -> impl Serialize + 'a {
        Diagnostics {
            roster: self,
            expected_mounts,
            verification,
        }
    }
}

fn qpc() -> i64 {
    let mut ticks = 0;
    unsafe { QueryPerformanceCounter(&raw mut ticks) };
    ticks
}

struct Unlike<'a>(MountDifference<'a>);
impl fmt::Display for Unlike<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (position, what) = match self.0 {
            MountDifference::NoneExpected => return out.write_str("no mounts were expected"),
            MountDifference::Missing { position, .. } => (position, "was not mounted"),
            MountDifference::Extra { position, .. } => (position, "was not expected"),
            MountDifference::Differs {
                position, folders, ..
            } => (position, differs(folders)),
        };
        write!(
            out,
            "mount {}, highest priority first, {what} (paths in content.json)",
            position + 1
        )
    }
}

fn differs(folders: Folders) -> &'static str {
    match folders {
        Folders::Unreadable => "differs as written and one of the two is no path",
        Folders::Unopened {
            observed: false,
            expected: false,
        } => "differs as written and neither path opens as a folder",
        Folders::Unopened {
            observed: false, ..
        } => "differs as written and the game's path does not open as a folder",
        Folders::Unopened { .. } => {
            "differs as written and the expected path does not open as a folder"
        }
        Folders::Different => "differs as written and names a different folder",
    }
}

fn membership(
    kind: &str,
    launcher: &[String],
    layer_ids: &[String],
    game: &[String],
    reasons: &mut String,
    layered: &mut String,
) -> io::Result<()> {
    if let Some(id) = launcher
        .iter()
        .enumerate()
        .find_map(|(index, id)| launcher[..index].contains(id).then_some(id))
    {
        add_reason(
            reasons,
            format_args!("launcher lists {kind} {id} more than once"),
        )?;
    }
    let launcher_only = Only {
        ids: launcher,
        absent_from: game,
    };
    let game_only = Only {
        ids: game,
        absent_from: launcher,
    };
    if launcher_only.is_empty() && game_only.is_empty() {
        return Ok(());
    }
    let attributable = game_only.is_empty() && layer_ids.len() == launcher.len();
    add_reason(
        if attributable { layered } else { reasons },
        format_args!(
            "launcher and in-memory {kind} membership differ (launcher only: {launcher_only}; game only: {game_only}); the game's mounts decide which files it used"
        ),
    )?;
    Ok(())
}

fn push_unique(list: &mut Vec<String>, id: &str) -> io::Result<()> {
    if !list.iter().any(|known| known == id) {
        allocation::reserve(list, 1)?;
        list.push(allocation::string(id)?);
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MountLayer {
    Dlc(String),
    Mod(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct OrderNote {
    pub text: String,
    #[serde(default)]
    pub whole: bool,
    #[serde(default)]
    pub dlc: Vec<String>,
    #[serde(default)]
    pub mods: Vec<String>,
}

impl MountLayer {
    fn named(&self) -> (&'static str, &str) {
        match self {
            Self::Dlc(id) => ("DLC", id),
            Self::Mod(id) => ("mod", id),
        }
    }
}

trait Listed {
    fn list(&mut self, layer: &MountLayer) -> &mut Vec<String>;
}

impl Listed for IdentityRoster {
    fn list(&mut self, layer: &MountLayer) -> &mut Vec<String> {
        match layer {
            MountLayer::Dlc(_) => &mut self.dlc,
            MountLayer::Mod(_) => &mut self.mods,
        }
    }
}

#[derive(Default)]
struct Differing<'a> {
    whole: Option<String>,
    layers: Vec<(&'a MountLayer, bool)>,
    order: Vec<&'a MountLayer>,
    unsettled: Vec<(&'a MountLayer, String)>,
}

fn differing_mounts<'a>(
    observed: &[Owned],
    expected: &'a [String],
    layers: &'a [Option<MountLayer>],
) -> io::Result<Differing<'a>> {
    let mut differing = Differing::default();
    let whole = |text: fmt::Arguments<'_>| -> io::Result<Option<String>> {
        let mut reason = String::new();
        add_reason(&mut reason, text)?;
        Ok(Some(reason))
    };
    if layers.len() != expected.len() {
        differing.whole = match mount_difference(observed, expected) {
            Some(difference) => whole(format_args!("{}", Unlike(difference)))?,
            None => whole(format_args!("the expected mounts name no layer for each mount"))?,
        };
        return Ok(differing);
    }
    if expected.is_empty() {
        differing.whole = whole(format_args!("{}", Unlike(MountDifference::NoneExpected)))?;
        return Ok(differing);
    }
    let mut notations: Vec<(String, usize)> = allocation::vec(expected.len())?;
    for (at, entry) in expected.iter().enumerate() {
        for alternative in entry.split('\n').filter(|alternative| !alternative.is_empty()) {
            if let Some(notation) = mount_notation(alternative) {
                allocation::reserve(&mut notations, 1)?;
                notations.push((notation, at));
            }
        }
    }
    notations.sort_unstable();
    let mut folders: Option<Vec<((u32, u64), usize)>> = None;
    let mut candidates: Vec<Vec<usize>> = allocation::vec(observed.len())?;
    for mount in observed {
        let notation = std::str::from_utf8(mount.as_bytes()).ok().and_then(mount_notation);
        let mut found: Vec<usize> = allocation::vec(1)?;
        if let Some(notation) = &notation {
            let start = notations.partition_point(|(held, _)| held < notation);
            for (_, at) in notations[start..].iter().take_while(|(held, _)| held == notation) {
                allocation::reserve(&mut found, 1)?;
                found.push(*at);
            }
        }
        if found.is_empty()
            && notation.is_some()
            && let Some(identity) = std::str::from_utf8(mount.as_bytes()).ok().and_then(mount_folder)
        {
            if folders.is_none() {
                let mut opened: Vec<((u32, u64), usize)> = allocation::vec(notations.len())?;
                for (at, entry) in expected.iter().enumerate() {
                    for alternative in entry.split('\n').filter(|alternative| !alternative.is_empty() && mount_notation(alternative).is_some()) {
                        if let Some(identity) = mount_folder(alternative) {
                            allocation::reserve(&mut opened, 1)?;
                            opened.push((identity, at));
                        }
                    }
                }
                opened.sort_unstable();
                folders = Some(opened);
            }
            let opened = folders.as_deref().unwrap_or_default();
            let start = opened.partition_point(|(held, _)| *held < identity);
            for (_, at) in opened[start..].iter().take_while(|(held, _)| *held == identity) {
                allocation::reserve(&mut found, 1)?;
                found.push(*at);
            }
        }
        found.dedup();
        candidates.push(found);
    }
    let mut owner: Vec<Option<usize>> = allocation::filled(expected.len(), None)?;
    fn place(position: usize, after: Option<usize>, candidates: &[Vec<usize>], owner: &mut [Option<usize>], seen: &mut [bool]) -> Option<usize> {
        let free = |at: &&usize| owner[**at].is_none() && !seen[**at];
        let in_order = candidates[position].iter().filter(free).find(|&&at| after.is_none_or(|after| at > after));
        if let Some(&free) = in_order.or_else(|| candidates[position].iter().find(free)) {
            seen[free] = true;
            owner[free] = Some(position);
            return Some(free);
        }
        for &at in &candidates[position] {
            if std::mem::replace(&mut seen[at], true) {
                continue;
            }
            if owner[at].is_none_or(|holder| place(holder, None, candidates, owner, seen).is_some()) {
                owner[at] = Some(position);
                return Some(at);
            }
        }
        None
    }
    let mut seen = allocation::filled(expected.len(), false)?;
    let mut after = None;
    for position in 0..observed.len() {
        seen.iter_mut().for_each(|seen| *seen = false);
        if let Some(at) = place(position, after, &candidates, &mut owner, &mut seen) {
            after = Some(at);
        }
    }
    let taken: Vec<bool> = allocation::collect_vec(owner.iter().map(Option::is_some))?;
    let mut matched: Vec<Option<usize>> = allocation::filled(observed.len(), None)?;
    for (at, holder) in owner.iter().enumerate() {
        if let Some(position) = holder {
            matched[*position] = Some(at);
        }
    }
    if let Some(position) = matched.iter().position(Option::is_none) {
        differing.whole = whole(format_args!("{}", Unlike(MountDifference::Extra {
            position,
            observed: observed[position].as_bytes(),
        })))?;
        return Ok(differing);
    }
    let mut out_of_order = allocation::filled(expected.len(), false)?;
    let mut highest = None::<usize>;
    for &at in matched.iter().flatten() {
        if highest.is_some_and(|highest| highest > at) {
            out_of_order[at] = true;
        }
        highest = highest.max(Some(at));
    }
    let mut lowest = None::<usize>;
    for &at in matched.iter().rev().flatten() {
        if lowest.is_some_and(|lowest| lowest < at) {
            out_of_order[at] = true;
        }
        lowest = Some(lowest.map_or(at, |lowest| lowest.min(at)));
    }
    allocation::reserve(&mut differing.order, expected.len())?;
    let mut mods_below: Vec<&MountLayer> = allocation::vec(expected.len())?;
    let mut above_a_mod = false;
    for &at in matched.iter().rev().flatten() {
        let Some(layer) = &layers[at] else { continue };
        differing.order.push(layer);
        match layer {
            MountLayer::Mod(_) => {
                above_a_mod = true;
                mods_below.push(layer);
            }
            MountLayer::Dlc(_) if above_a_mod => {
                let mut why = String::new();
                add_reason(&mut why, format_args!("the game mounted it above mods, an order a recording keeps DLC below mods and cannot follow"))?;
                allocation::reserve(&mut differing.unsettled, 1 + mods_below.len())?;
                differing.unsettled.push((layer, why));
                for below in mods_below.drain(..) {
                    let mut why = String::new();
                    add_reason(&mut why, format_args!("the game mounted a DLC above it, an order a recording cannot follow"))?;
                    differing.unsettled.push((below, why));
                }
            }
            MountLayer::Dlc(_) => {}
        }
    }
    for (position, found) in candidates.iter().enumerate() {
        let Some(at) = matched[position] else { continue };
        if found.len() > 1 && out_of_order[at] && let Some(layer) = &layers[at] {
            let mut why = String::new();
            add_reason(&mut why, format_args!("the game mounted one folder that {} layers share, so which of them it placed where is not known", found.len()))?;
            allocation::reserve(&mut differing.unsettled, 1)?;
            differing.unsettled.push((layer, why));
        }
    }
    allocation::reserve(&mut differing.layers, expected.len())?;
    for at in 0..expected.len() {
        let missing = !taken[at];
        if !missing && !out_of_order[at] {
            continue;
        }
        match &layers[at] {
            Some(layer) => differing.layers.push((layer, missing)),
            None => {
                differing.whole = if missing {
                    whole(format_args!("{}", Unlike(MountDifference::Missing { position: at, expected: &expected[at] })))?
                } else {
                    whole(format_args!("mount {}, highest priority first, was mounted out of its expected priority order", at + 1))?
                };
                differing.layers.clear();
                differing.order.clear();
                differing.unsettled.clear();
                return Ok(differing);
            }
        }
    }
    Ok(differing)
}

struct Only<'a> {
    ids: &'a [String],
    absent_from: &'a [String],
}
impl Only<'_> {
    fn iter(&self) -> impl Iterator<Item = &String> {
        self.ids.iter().filter(|id| !self.absent_from.contains(id))
    }
    fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }
}
impl fmt::Display for Only<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return out.write_str("none");
        }
        for (index, id) in self.iter().enumerate() {
            if index > 0 {
                out.write_str(", ")?;
            }
            out.write_str(id)?;
        }
        Ok(())
    }
}

struct CheckedText<'a>(&'a mut String);
impl fmt::Write for CheckedText<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        allocation::reserve_string(self.0, text.len()).map_err(|_| fmt::Error)?;
        self.0.push_str(text);
        Ok(())
    }
}

pub fn add_reason(reasons: &mut String, args: fmt::Arguments<'_>) -> io::Result<()> {
    if !reasons.is_empty() {
        allocation::reserve_string(reasons, 2)?;
        reasons.push_str("; ");
    }
    CheckedText(reasons)
        .write_fmt(args)
        .map_err(|_| allocation::oom())
}

fn copy_strings(rows: &[String]) -> io::Result<Vec<String>> {
    let mut result = allocation::vec(rows.len())?;
    for row in rows {
        result.push(allocation::string(row)?);
    }
    Ok(result)
}

fn observed_ids(
    rows: &[cdlc_manager::Entry<Owned, Owned>],
    outcome: Outcome,
    normalize: fn(&[u8]) -> Result<&str, &'static str>,
    kind: &str,
    check_inactive: bool,
    runs: impl Fn(&cdlc_manager::Entry<Owned, Owned>) -> bool,
    reasons: &mut String,
) -> io::Result<Vec<String>> {
    let rows = &rows[..outcome.len()];
    let mut ids = allocation::vec(rows.len())?;
    for (index, row) in rows.iter().enumerate() {
        let running = runs(row);
        if !running && !check_inactive {
            continue;
        }
        match normalize(row.descriptor.as_bytes()) {
            Ok(id) => {
                if rows[..index].iter().any(|earlier| {
                    (check_inactive || runs(earlier))
                        && normalize(earlier.descriptor.as_bytes()) == Ok(id)
                }) {
                    add_reason(reasons, format_args!("duplicate in-memory {kind} ID: {id}"))?;
                }
                if running && !ids.iter().any(|known| known == id) {
                    ids.push(allocation::string(id)?);
                }
            }
            Err(reason) => add_reason(
                reasons,
                format_args!(
                    "{kind} descriptor {} has no recordable content ID: {reason}",
                    index + 1,
                ),
            )?,
        }
    }
    Ok(ids)
}

fn components(bytes: &[u8]) -> Result<impl Iterator<Item = &str>, &'static str> {
    let text = std::str::from_utf8(bytes).map_err(|_| "descriptor is not UTF-8")?;
    if text.chars().any(|c| c.is_control() || c == ':') {
        return Err("descriptor contains a control character or drive separator");
    }
    if text
        .split(['/', '\\'])
        .any(|part| part.is_empty() || matches!(part, "." | ".."))
    {
        return Err("descriptor has an empty or relative path component");
    }
    Ok(text.split(['/', '\\']))
}

fn dlc_id(bytes: &[u8]) -> Result<&str, &'static str> {
    let mut parts = components(bytes)?;
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("dlc"), Some(id), Some(descriptor), None)
            if id.starts_with("dlc") && descriptor.ends_with(".dlc") =>
        {
            Ok(id)
        }
        _ => Err("expected dlc/<DLC folder>/<descriptor>.dlc"),
    }
}

fn mod_id(bytes: &[u8]) -> Result<&str, &'static str> {
    let mut parts = components(bytes)?;
    match (parts.next(), parts.next(), parts.next()) {
        (Some("mod"), Some(descriptor), None) if descriptor.ends_with(".mod") => Ok(descriptor),
        _ => Err("expected mod/<descriptor>.mod; remote file ID is not present in memory"),
    }
}

struct Diagnostics<'a> {
    roster: &'a Roster,
    expected_mounts: &'a [String],
    verification: &'a Verification,
}
impl Serialize for Diagnostics<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(7))?;
        map.serialize_entry("sampled", &self.roster.sampled)?;
        map.serialize_entry("hour", &self.roster.hour)?;
        map.serialize_entry("callback_ticks", &self.roster.ticks)?;
        map.serialize_entry("expected_mounts", self.expected_mounts)?;
        map.serialize_entry("sample", &Sample(&self.roster.pass))?;
        map.serialize_entry("verification", &Verified(self.verification))?;
        let pass = &self.roster.pass;
        map.serialize_entry(
            "mount_difference",
            &mount_difference(
                &pass.mounts[..pass.mount_outcome.len()],
                self.expected_mounts,
            )
            .map(Difference),
        )?;
        map.end()
    }
}
struct Verified<'a>(&'a Verification);
impl Serialize for Verified<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        let state = match self.0 {
            Verification::Unchecked => "unchecked",
            Verification::Verified { .. } => "verified",
            Verification::Unverified { reason, .. } => {
                map.serialize_entry("reason", reason)?;
                "unverified"
            }
            Verification::Partial { reason, loaded, .. } => {
                map.serialize_entry("reason", reason)?;
                map.serialize_entry("unproven_dlc", &loaded.unproven.dlc)?;
                map.serialize_entry("unproven_mods", &loaded.unproven.mods)?;
                map.serialize_entry("absent_dlc", &loaded.absent.dlc)?;
                map.serialize_entry("absent_mods", &loaded.absent.mods)?;
                map.serialize_entry("order_dlc", &loaded.order.dlc)?;
                map.serialize_entry("order_mods", &loaded.order.mods)?;
                "partial"
            }
        };
        map.serialize_entry("state", state)?;
        map.end()
    }
}
struct Sample<'a>(&'a Pass);
impl Serialize for Sample<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let pass = self.0;
        let mut map = serializer.serialize_map(Some(7))?;
        map.serialize_entry("outcomes", &NamedOutcomes(pass.outcomes()))?;
        map.serialize_entry("capacities", &NamedCapacities(pass.capacities()))?;
        map.serialize_entry(
            "dlc_filter_strings",
            &Descriptors(&pass.dlc_filter_strings[..pass.observation.dlc_filter_strings.len()]),
        )?;
        map.serialize_entry(
            "mount_paths",
            &Descriptors(&pass.mounts[..pass.mount_outcome.len()]),
        )?;
        map.serialize_entry("dlcs", &Entries(&pass.dlcs[..pass.observation.dlcs.len()]))?;
        map.serialize_entry("mods", &Entries(&pass.mods[..pass.observation.mods.len()]))?;
        map.serialize_entry(
            "requested_mods",
            &Descriptors(&pass.requested_mods[..pass.observation.requested_mods.len()]),
        )?;
        map.end()
    }
}
struct NamedOutcomes([Outcome; 5]);
impl Serialize for NamedOutcomes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(NAMES.len()))?;
        for (name, outcome) in NAMES.into_iter().zip(self.0) {
            map.serialize_entry(name, &Read(outcome))?;
        }
        map.end()
    }
}
struct NamedCapacities([usize; 5]);
impl Serialize for NamedCapacities {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(NAMES.len()))?;
        for (name, capacity) in NAMES.into_iter().zip(self.0) {
            map.serialize_entry(name, &capacity)?;
        }
        map.end()
    }
}
struct Read(Outcome);
impl Serialize for Read {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        match self.0 {
            Outcome::Rows { len } => {
                map.serialize_entry("state", "rows")?;
                map.serialize_entry("rows", &len)?;
            }
            Outcome::Truncated { len, unread_rows } => {
                map.serialize_entry("state", "truncated")?;
                map.serialize_entry("rows", &len)?;
                map.serialize_entry("unread_rows", &unread_rows)?;
            }
            Outcome::Unavailable { reason } => {
                map.serialize_entry("state", "unavailable")?;
                map.serialize_entry("reason", reason)?;
            }
        }
        map.end()
    }
}
struct Difference<'a>(MountDifference<'a>);
impl Serialize for Difference<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        let (position, observed, expected, what) = match self.0 {
            MountDifference::NoneExpected => {
                map.serialize_entry("differs", "no mounts were expected")?;
                return map.end();
            }
            MountDifference::Missing { position, expected } => {
                (position, None, Some(expected), "was not mounted")
            }
            MountDifference::Extra { position, observed } => {
                (position, Some(observed), None, "was not expected")
            }
            MountDifference::Differs {
                position,
                observed,
                expected,
                folders,
            } => (position, Some(observed), Some(expected), differs(folders)),
        };
        map.serialize_entry("mount", &(position + 1))?;
        map.serialize_entry("observed", &observed.map(Bytes))?;
        map.serialize_entry("expected", &expected)?;
        map.serialize_entry("differs", what)?;
        map.end()
    }
}
struct Bytes<'a>(&'a [u8]);
impl Serialize for Bytes<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Ok(text) = std::str::from_utf8(self.0) {
            return serializer.serialize_str(text);
        }
        let mut map = serializer.serialize_map(Some(1))?;
        map.serialize_entry("invalid_utf8_bytes", self.0)?;
        map.end()
    }
}
struct Descriptors<'a>(&'a [Owned]);
impl Serialize for Descriptors<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
        for row in self.0 {
            seq.serialize_element(&Bytes(row.as_bytes()))?;
        }
        seq.end()
    }
}
struct Entry<'a>(&'a cdlc_manager::Entry<Owned, Owned>);
impl Serialize for Entry<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(3))?;
        map.serialize_entry("name", &Bytes(self.0.name.as_bytes()))?;
        map.serialize_entry("descriptor", &Bytes(self.0.descriptor.as_bytes()))?;
        map.serialize_entry("reported_active", &self.0.reported_active)?;
        map.end()
    }
}
struct Entries<'a>(&'a [cdlc_manager::Entry<Owned, Owned>]);
impl Serialize for Entries<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
        for row in self.0 {
            seq.serialize_element(&Entry(row))?;
        }
        seq.end()
    }
}


