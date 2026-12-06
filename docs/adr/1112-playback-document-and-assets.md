# 1112. Playback document, content and assets

How the desktop map and dashboard admit a recording's content, read its facts in place, and take art from the visual mod stack without letting art change a recorded fact.

## Admit one verified content snapshot per document
The desktop map and native analytics share the immutable recording handle. Resolve content identity from the recording's layer IDs and hashes, and run its work with the recording's executable tables in scope. Open and seek on a loading thread; the initial seek overlaps content IO and produces the first frame in memory. A coordinator that already has that frame creates presentation state directly, and a second map of the campaign reuses its content. Shared prefork hours use the main timeline.

The admitted content owns everything invariant over a recorded hour: the movement map, GPU buffers and texture inputs. Device GPU resources are weakly cached on that device. A rebuild creates new immutable combat and raid identities, so old asynchronous results cannot enter a new snapshot. Shared helper consumers use the same settled buildings, ideology, resource, terrain and trigger registries. Missing movement content leaves units at their province and withholds movement placement, animation and ETA; the document still opens with a named limitation.

[Document admission](../../crates/viewer-playback/src/document.rs)

## Visual mods supply artwork only
Visual mods mount above the recording for artwork only. Static geometry and simulation inputs, including city-sprawl placement, come from recorded layers. An artwork reader may resolve that placement's mesh from the visual stack, with a named fallback to the recorded art. Graphics defines merge with the recorded defines; an ill-typed override or a failing script keeps the recorded value and warns.

Map placement, terrain assignment, sampled heights, rivers and tree positions are recorded facts; content paths under `map/` are checked against the recording where they supply them. A nonzero tree bitmap pixel places a tree independently of terrain assignment. Terrain, water and city-light textures, the world normal map, shaders and the matching graphics defines are presentation assets: the selected visual stack supplies them when it can, and if it cannot supply or decode one (including its required color space) the viewer names the failure and falls back to the recording. The arrow effect, movement arrows and order label follow one arrow definition from one stack. The reflection texture keeps its DDS view type so a cube lookup on a 2D texture reproduces the native hardware result.

[World assets](../../crates/viewer-world/src/map_assets.rs)

## Visual-mod fallback is keyed to recording and revision
Fallback belongs to the exact recording source, recording revision and visual-mod revision. Content may be shown or reused only while its build stamp agrees with that key's current decision. Load again whenever the selection's files change during admission; a refused revision cannot stand for a later revision or another recording.

A new refusal with mods starts a probe without them. The probe measures as many settled frames as the modded view reached, counting only frames that drew the requested hour without errors or queued decoding. If the recording alone shows every failure, the mods return and those failures are treated as intrinsic to the recording. Otherwise the unmodded view stays after the exposure and keeps watching; a later observation of every failure still restores the mods. All reports from one frame reduce together, so the same failure observed on one map wins over another map finishing the probe that frame. Reports from an older content build, another recording or another revision have no effect.

[Visual fallback](../../crates/viewer-playback/src/visual_fallback.rs)

## Local settings are presentation preferences
Local settings govern interface scale, rendering, map options and audio. Unreadable client display operands warn and use a neutral scale of 1.0. Half resolution affects the HDR scene while output and interface stay full-size. The power-of-two texture setting affects texture decode and its global defines. Initial asset discovery uses the client's settings viewport; each map then reads windows at its own viewport from the same asset set. Window, dump and picker start from the same map options. Missing optional assets and unloaded sections are named limitations in window and dump.

## Static geometry is shared across hours
Static borders start in the province bucket and are rebucketed by the hour's regions. The strategic region filing feeds borders, counters and aircraft, and its membership is validated before rebuilding battle-name candidates. Region icons can anchor faction-theatre pins. Static railway geometry is shared across hours; each hour supplies its own graph. Land unit models and buildings use the viewer's visibility, with the native model threshold distinct from the counter threshold.

## The map reads the recording in place
The map opens on the main timeline. A recording shares its opened native runs between map readers; each reader owns a cursor for its branch and hour. Index preparation starts on the first map read. Presentation can take an already decoded frame without decoding again and keeps that frame's identity after releasing the load-time cursor. Once a playhead reader supplies an air-roster sampler, every reader on that recording and timeline shares it; before that, the opened native map source supplies it.

A seek to an exact hour distinguishes a recorded gap from a read error or a missing binding. Some row frames leave their map tables out of the native capture; a map that needs them is refused by name until bound, then re-reads its held hour. An interrupted read can be retried. The row decoder can reuse a decompressed block and pass earlier hours on the way; a native map cursor reads each requested hour on its own, so a caller that needs an earlier hour asks for it. Native frame reads validate a complete campaign row against the replay header. The viewer's range includes explicitly lost hours at either end of a timeline.

Background native reads use below-normal-priority workers, leaving capacity for rendering, the driver and the game. The regular playback source may apply deltas in place once it no longer owns a previous frame; other owners of displayed data keep immutable frames.

[Playback](../../crates/viewer-playback/src/playback.rs) · [Map binding](../../crates/viewer-playback/src/map_binding.rs) · [Native map source](../../crates/viewer-playback/src/map_source.rs)

## Map icon resources load before windows
Map icon resources load before native GUI windows are placed, and the initial set does not depend on a view's viewport. `WindowCache` places each window at its own viewport. Shared GUI registries let later font and color overrides affect both GUI and map text. Static icon pages have stable indices; the localisation pass adds GUI resources after all other static pages, drawing both registries' extra labels and keycaps from one harvest. Flags and portraits decode on first draw from retained content layers. A refused sprite, font or window resource names why.

[Map icon assets](../../crates/viewer-playback/src/map_icons.rs)

## Window and dump draw one scene
Window frames and headless dumps draw the same scene and negotiate the same adapter features. A dump checks adapter support before loading the document, uses complete placed models and the hour's own rows, and writes an RGBA PNG from the rendered texture. The unverified-content banner follows the resulting picture. Demilitarized zones are a named dump option because their flag is absent from the recording. The headless path warms pipeline caches before measuring steady-state work, and measures command encoding separately from the drain to GPU completion because it has no swap chain. Allocation retries leave the requested clocks unchanged. Settling may advance effects before capture; profiling and model-history diagnostics run after the PNG because some effects cannot be rewound. Parity diagnostics may inspect ungraded output before PNG quantization.

The viewer and dashboard maps share an affinity-sized worker pool that reserves threads for the game, driver and display. A full queue is an admission refusal; the caller retries next frame. Retired allocations are freed off the display path. Display warnings come from the drawn layers and the recording tables, with named refusals for missing layers. A nested ship warning shows only while the units layer draws it.

[Rendering](../../crates/viewer-playback/src/render.rs) · [Worker pool](../../crates/viewer-playback/src/worker_pool.rs) · [Presentation warnings](../../crates/viewer-playback/src/presentation.rs)
