# 0806. Shader runtime and sprites

The shader pipeline's compile cache, device-owned pipelines and pass bindings, sprite clock settling, and sprite isolation with the atlas for dashboard artwork.

## Version compiled shaders separately from GPU objects

The persistent shader cache stores CPU artifacts. GPU pipelines, layouts and bind groups belong to a specific device and are never loaded from the disk cache. The persistent key and entry both include the compatibility version. A change to source assembly, compile flags, the bundled compiler, translation or reflection requires a new version. The emitted source also contributes to the key because callers can construct a program directly.

The runtime finds the bundled compiler on the first cache miss, checks its product version and resolves its companion DLL beside it. It keeps the compiler module for the process lifetime. A missing compiler or a refused compile is cached with the effect and technique. Retrying clears those failures and discovers a newly repaired installation while keeping successful compilations. A cache without a disk path still compiles. The aggregate counters are process-wide.

`product_version` provides a NUL-terminated path and a live version-information block of the size Windows requested. It reads values borrowed from that block only after the API reports success and a sufficient length. `Library::load` passes a NUL-terminated path and uses the documented `DxcCreateInstance` signature. A module that supplies the export remains loaded for every use of its function pointer. `Library::compiler` requests `IDxcCompiler3`, which the export writes on success.

`Com::from_raw` accepts null or a live interface pointer with the `V` vtable layout and transfers one owned reference. `Com::vtbl` reads the first word of that live pointer. Each supported vtable begins with `IUnknown`, so `Com::drop` can release the owned reference. `blob_bytes` copies the byte range owned by the blob while the interface is still live. In `Library::compile`, the source buffer and terminated arguments outlive the compile call. The source names no files, so it needs no include handler. Status, result and error methods are called on the live operation result, and returned blobs transfer their references to `Com`.

[CPU cache](../../crates/shader-pipeline/src/cache.rs) · [DXC adapter](../../crates/shader-pipeline/src/dxc.rs) · [Pinned translator](../../crates/shader-pipeline/Cargo.toml)

## Share shader pipelines without sharing draw ownership

The process uses one wgpu instance because its device registry supplies the IDs used by the device caches. Two instances could assign the same ID to unrelated devices. Creation and release of devices are serialized through the lifecycle guard. The guard never nests another lock. Cache entries holding devices are dropped after the cache lock is released and under the lifecycle guard.

A device can share a compiled pipeline core between users with the same effect, technique, sampler state and immutable pass. Cores are held weakly so releasing the last user can reclaim one. Each user keeps its own bind groups and frames stamp them against retirement in that user's arena. An unused entry drops the resources it holds. Constant groups follow arena buffer identity. Texture groups follow the full view list, using a hash and last-hit lookup to avoid cloning views on a hit. Once encoding is complete, submitted commands own their handles and the cache may release its copies.

Builds run outside the device cache lock. Concurrent waiters share one result and the render thread skips the draw while it is being prepared. A build that panics or cannot start refuses by name. Validation failures are retained per caller and are never shared as device cores. Device sampler features are known only when views are bound, so a pipeline can have shader-filtered variants keyed by the affected native bindings. Each variant has its own build handling. A captured binding records only the successful effective program and its immutable resources. The caller still applies its ordered selection and state checks. Reuse verifies the live view list even when a captured group retired. All constant bytes and arena offsets are restaged.

[GPU pipeline cache](../../crates/shader-pipeline/src/gpu.rs)

## Lower pass state and register uploads independently

Draws receive native register bytes and vertex semantics. Buffer names do not control the uploads. Vertex and pixel slots are separate, and lowering validates register bounds. Stage constants in ascending binding order. A caller-owned constant buffer must hold the full reflected block, zero-filled beyond supplied bytes and positioned at the device's dynamic-uniform alignment. A caller providing a partly initialized allocation validates the reflected reads before binding. Slots the compiled program cannot read need no bytes. The compiler reports actual byte and texture reads after dead-code elimination, allowing callers to invalidate on precisely those inputs.

For per-instance draws, the row selector holds base indices in binding order with the optional vertex stream last. The row array is bound whole and reads are indexed by instance. Rewritten streams are read from storage and are no longer vertex bindings. If the rewrite is refused, the pass retains its plain pipeline and the caller can draw separately. Normal staging retains the existing arena allocation and failure order. Differential buffer writes compare fixed-size blocks, including short tails, and bridge limited unchanged runs to reduce write calls. Identical input writes nothing.

Program, blend and sampler selection apply independently, including null fallback selection. Only samplers the compiled pass reads affect its pipeline key. The sampler uses the native maximum anisotropy convention of 16 for anisotropic filtering regardless of the parsed authored value. An explicit null shader-resource view reads zero. A two-dimensional native view sampled as a cube also reads zero. The WebGPU resources used for the null case are zero-initialized.

Depth and stencil bundle flags follow whether any bundled draw writes the attachment aspect. A bundle that reads an aspect can therefore execute in every pass that would accept the draws directly. Immutable pipeline state belongs in the device cache key. The caller still sets viewport, scissor rectangle, stencil reference and blend constant as render-pass commands. It forgets previous bindings whenever other commands may have changed the state. Bundled commands count at execution, independently of encoding.

The native alpha equation inherits the color equation for the `ONE/ZERO/ADD` sentinel, even when authored explicitly. WebGPU requires explicit factors of one for minimum and maximum blending, which ignore factors in D3D11. A null blend constant supplies ones. Depth and stencil indices follow D3D11 enumeration order, with unsupported indices using the first operation. The authored front-face stencil operation applies to both faces and masks use their low bytes. Native rasterizer depth bias lands in WebGPU's depth state. A disabled depth test cannot write. The renderer supplies multisampling and line antialiasing. Rasterizer depth clipping stays enabled and the caller sets the actual scissor rectangle.

[Pass bindings and state](../../crates/shader-pipeline/src/gpu.rs)

## Settle sprite animation only with a conservative clock proof

Determine whether a sprite can stop drawing from the translated stage. The graphics clock can change and the animation restart stays fixed. Track each buffer scalar's influence on stage output. Local and private variables join every store, and calls join their argument and result states. Control-flow conditions influence any conditional store, return or discard, including loop exits. An unsupported instruction or exhausted fixed point conservatively treats every buffer byte as a direct dependency. A dynamic index or unsupported width spreads dependencies over the relevant span.

An affine value carries error bounds for the program's float operations. Rounding error grows with the magnitude of the exact expression and its operands' error. Division uses a larger bound than the correctly rounded arithmetic operations. Propagate error from subnormal flushing, and refuse a settling proof if intermediate values might overflow. For constant multiplication, conservatively include the constant operand's own error and its effect on the other input. For constant division, require a nonzero denominator whose uncertainty stays below its magnitude. Clock-dependent rounding can keep a value changing even when exact algebra cancels the clock.

Only a saturated affine duration since restart can establish a deterministic settle time. The direction must actually reach the bound. An explicit clock moment or unrelated scalar-dependent rounding cannot establish a duration that covers all inputs. The result includes an error margin proportional to the larger magnitude of the clock and restart and is limited to the range where the intermediate values stay finite. When `step` approaches its low result from above, the edge still has the high result, so the caller must draw the edge and settle only at the next representable duration. Conservative bounds distinguish that case from reaching a closed edge.

[Shader clock analysis and boundary tests](../../crates/shader-pipeline/src/clock.rs)

## Isolate sprite rendering from dashboard layout

Dashboard artwork executes content programs with the native sprite layout. The caller lays out and composites the image. A normal sprite sends constants to both stages. A masked shield's flag pass sends constants to the vertex stage. Masked layers compose into a half-float premultiplied target and return straight alpha for the host to blend. This flattening preserves coverage for source-over color passes. Other equations refuse by effect because they cannot be reproduced by compositing the flattened image. Packed textures without a compatible WebGPU format expand to floating components before sampling to keep native normalized precision.

Device creation starts on its own thread so the first request need not wait for it to start. Multiple independent sprite targets share one command submission and one mapped readback. Preparation and submission hold the renderer lock. Wait and copy occur outside it. Resolved programs and failures are retained with their content reads. A new content stack retries failures so that a repaired compiler can serve it. An earlier machine-local draw failure can affect the later answer in the same process. GUI map globals use the province bitmap named by map content and are read once per stack.

A masked flag may render from a standalone texture only if the atlas rectangle is used exclusively to map the flag texture coordinate. Verify this on the translated stages before replacing the authored rectangle. The proof accepts straight-line code and the supported wrapper around one body call. It follows per-component origins through initializers and ordered stores, rejecting unsupported control flow, dynamic indexing and unknown instructions. The vertex output may carry rectangle information only as mapped coordinates. The pixel stage may use them only as the coordinates of an ordinary sample of the flag texture, and every sample of that texture uses those coordinates. Sampling the flag at an unrelated coordinate, putting the rectangle in color, or using it when sampling a mask all refuse. Testing sample atlas rectangles alone cannot prove that this restriction holds.

[Artwork renderer](../../crates/shader-pipeline/src/artwork.rs) · [Atlas proof](../../crates/shader-pipeline/src/atlas.rs)
