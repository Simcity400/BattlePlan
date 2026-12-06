# 0807. Shader pipeline

How the shader pipeline compiles content effects, stages uploads, keeps native draw state and adapts D3D sampling, so a translated draw renders what the game's renderer would.

## Compile content-selected effects through the pinned pipeline
Effect source is assembled from the recorded mod stack and the viewer's presentation layers, parsed once in its content scope, and its techniques compiled lazily. A visual replacement must supply every technique the recorded effect compiles, with the same define set. A caller variant keeps library globals before caller defines and passes the same acceptance check. Stable variant handles reuse pipelines across frames. A missing technique keeps native state; a declared technique that fails to compile is refused. Offline verification may supply precompiled programs.

The DXC shipped beside the executable is part of the persistent cache ABI, since other builds differ in SPIR-V support or output. The effect name never chooses a substitute program. Compile with HLSL 2016 semantics for legacy D3D compatibility. DXC and naga keep the renderer's clip-space orientation so the vertical axis is not flipped twice. Vertex outputs and pixel inputs must match in declaration order, with an input prefix allowed. Stage interfaces and native register namespaces stay separate. A consumable register the content did not declare is refused, because a previous draw could have left it bound.

Map-derived global defines follow the renderer's texture decode setting. With power-of-two decoding their order differs, and dimension scaling uses the renderer's texture limit and native truncation before taking the next power of two. Decimals print three digits with round-to-even. This is compilation input for GUI effects as well as map effects. The GUI sweep selects effect families that use the GUI renderer's constant and geometry interface.

[Shader compiler](../../crates/shader-pipeline/src/lib.rs) · [Effect library](../../crates/shader-pipeline/src/library.rs) · [Compiler tests](../../crates/shader-pipeline/src/tests.rs)

## Track only the constant bytes a program uses
Change detection follows the values used after dead-code elimination. It excludes padding, tracks projected components when those are the only uses, and includes all uniform bytes when pointer parameters can alias them. Bytes outside a bound buffer read zero; consumed in-range bytes that were never initialized are refused. Settlement analysis runs before numeric lowering so it can recognise authored time intrinsics, tell clamped elapsed time from continuing clock dependence, and combine both stages conservatively. Numeric lowering tests NaN with integer predicates, because finite-math optimisation can break floating-point self-inequality.

[Constant read analysis](../../crates/shader-pipeline/src/reads.rs)

## Raw shader text never reaches the filesystem
The content resolver owns includes. A defensive scan rejects or neutralises raw include directives and path-probing builtins without flattening conditional branches. It reads a compiler-compatible logical view of line splices but submits the original bytes to DXC and restores original line numbers after its prologue. If lexer state could diverge across a raw diagnostic directive or uncertain input, refuse the source rather than guess. The persistent-cache regression runs cold first and warm second, and the warm run must not discover a compiler.

[Source admission](../../crates/shader-pipeline/src/source.rs)

## Stage uploads in frame order and keep their submission lifetime
Repeated draws still go through arena placement and byte comparison, so a pipeline or binding cache hit cannot skip a needed upload. Comparisons are per reflected slot, over the full supplied blocks, as exact bytes (signed zeros and NaN payloads included). Native geometry scratch is copied before it can be reused. Constant blocks are zero-padded to the reflected size to keep D3D's out-of-binding behaviour. A compatible empty vertex stream binds a zero word no attribute reads.

The arena stages constant and vertex data into reusable chunks and restarts placement each frame, so an identical frame writes nothing. It writes only changed spans and new suffixes against bytes known to be at the destination. It keeps chunks in use plus one spare; retired chunks expire the bind groups that refer to them. The staging belt copies through fixed-size reusable pieces instead of per-upload queue staging. An allocation refusal leaves the chunk and dedup offsets consistent so later draws in the frame can proceed.

Caller-owned buffers are written before arena suffixes. A checkpoint freezes their content and order at a flush boundary without running GPU work or borrowing the arena; it owns its source bytes and destination handles, but the destination bytes are still shared. Submit all dependent commands before resetting or reusing an arena. A reached prefix still executes if a later frame segment fails. Caller writes outside a reached checkpoint can carry into the next frame; an abandoned chunk suffix is discarded.

A binding session holds successful resolutions within one invocation on one arena, and passes every constant block through ordinary placement before using an immutable resource group. Cache keys name effective programs; retained groups own their resources. Arena reset starts a fresh session. Retirement and last-use reads share a total order with touch and revision updates, so a stale warm lookup cannot revive an evicted group. Clearing the general wrapper's last-view hint still lets locked resolution find an existing group.

The readback oracle checks bytes and offsets without using checkpoint construction as its reference, and normalises buffer identity by handle equality so an alias stays an alias. Staging counters separate preparation from writes that reach the GPU. The timing harness charges compiles and pipeline builds to the threads that paid for them and counts render-pass creation for the map.

[Upload arena](../../crates/shader-pipeline/src/gpu/arena.rs) · [Upload checkpoint](../../crates/shader-pipeline/src/gpu/uploads.rs) · [Binding session](../../crates/shader-pipeline/src/gpu/session.rs) · [GPU counters](../../crates/shader-pipeline/src/gpu/stats.rs)

## Keep native draw state through refusals
Commands arrive after layer sorting, in submission order, and each binding changes independently. A null technique keeps the previous program and input declaration and selects the default blend. A failed program or unavailable texture invalidates that binding, because the game would have bound a new value; draws needing it are refused by name. Explicit null textures get zero views; an absent binding is unknown. Pixel null samplers keep their previous state; vertex null samplers use D3D defaults. The sampler cache keys on the bits of the physically retained sampler, since native equality can leave an equal signed-zero command unapplied. A null constant buffer keeps its physical extent and known bytes. A new frame or foreign pass invalidates native binding state but may keep compiled pipelines.

The retained program owns the input declaration; geometry commands give offsets, strides and counts, and a geometry change must leave the previous declaration usable under a null technique. Repacking keeps native fetches: overlapping and zero strides, missing component defaults, raw format conversion. A fetch outside the allocation reads zero in the format's present components; an in-allocation byte the recording does not know is a named refusal. Do not reserve as if a short buffer supplied later fetches. Strips keep their original vertex ID sequence.

A program can bind when blend admission fails. A visual mod's replacement that compiles but cannot build a native pass reports the replacement by effect and technique, then tries the same technique of the recorded effect, on every attempted draw; layout and packing follow the effective program. An installed effect outside a visual replacement has no fallback. Refusal identities are stable so presentations compare without message text or install paths.

The native-pass cache owns immutable resources from complete successful draws. A hit still checks the ordered pass key and every initialised constant byte, and never reuses earlier arena offsets. Publish cache bindings only once the whole draw succeeds, since geometry staging can fail after pipeline resolution; texture maps are snapshotted then. A deferred pipeline build that cannot start or panics records a refusal so draws never wait forever; a legitimate deferred draw still applies its native binds. Scoped render-to-texture inherits caller state without later scoped writes mutating it.

The caller owns attachments, topology, sample count, geometry and viewport. The stream uses native blend, depth and rasterizer handles, with rasterizer bias independent of depth state. Alpha accumulation into a premultiplied intermediate keeps native colour operations, accumulates alpha and writes all channels; the next effect bind selects its own state.

[Native drawing stream](../../crates/shader-pipeline/src/stream.rs) · [Native vertices](../../crates/shader-pipeline/src/vertices/native.rs)

## Batch only draws that keep their invocation-local inputs
Batch metadata selects constant-buffer rows and texture-array layers; the fragment stage applies per-draw clipping. Instanced rewriting selects only the masked constant bindings plus any per-instance vertex stream, keeps other bindings and pixel work, and relays the instance index to the fragment stage only when needed. A program already reading the native instance index cannot be rewritten. Packed and normalised vertex formats are refused when the rewrite cannot reproduce the native fetch bits. Ordinary drawing keeps its own input path.

[Batched packets](../../crates/shader-pipeline/src/gpu/batch.rs) · [Instanced stage rewriting](../../crates/shader-pipeline/src/gpu/batch_shader.rs)

## Preserve D3D sampling where WGSL differs
Adaptation runs on translated WGSL after authored code is parsed and validated. The active program's texture dimension controls addressing, since a retained sampler may come from another dimension. Use native GPU sampling where it can express the behaviour. Mirrored sampling keeps the original coordinate derivatives; folding first would pick a different mip across the seam.

For a mirror-once texel offset or an unfilterable texture, address the taps explicitly: match D3D gather order and its rule of applying offsets before addressing at each mip. Border reads are transparent black. Reproduce isotropic filtering from the integer texel footprint and the selected mip, or two adjacent mips and fraction under linear mip filtering. Apply native LOD bounds and bias even with an explicit shader LOD, and scale explicit gradients for bias. Derivative and filter precision stays device-dependent. An anisotropic mirror-once footprint cannot be one folded lookup and is refused where it would change the result.

Only normalised-coordinate sampling is independent of texel count; queries, gathers, offsets and integer reads depend on it. A stage the analysis cannot inspect, or a texture it cannot trace to its declaration, is treated conservatively when deciding whether downscaling preserves the draw. Test footprints away from interpolation ties and exact texel boundaries where an oracle would depend on device rounding.

[Sampling adaptation](../../crates/shader-pipeline/src/sampling.rs) · [Texel-dependence analysis](../../crates/shader-pipeline/src/texel.rs) · [Sampler tests](../../crates/shader-pipeline/src/tests/samplers.rs)
