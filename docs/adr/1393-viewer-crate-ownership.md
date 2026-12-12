# 1393. Viewer crate ownership

Which viewer crate owns each layer, from foundation data and GPU geometry through render, playback and counter layers, and where cross-layer tests live.

## Viewer foundation crates

### Decision

Viewer consumers depend directly on the crates that own the types and functions
they use. The runtime owns scheduling, frame pacing and diagnostics shared
across the viewer and desktop app. Foundation owns recorded map data, including
perspectives, visibility and movement timing. The GPU crate owns map geometry,
textures, and the coordinate contracts that position icons and define their
tracks. Unit reads build on recorded data and geometry, while engagements own
combat selection and the history of those engagements. The native GUI owns
sprite submission, windows, text, and hit testing where those parts share the
same layout and draw types. Fixtures live with the interfaces they exercise,
and tests that cross layers live with the consumer.

## Viewer render crates

### Decision

The viewer builds each render layer in its own crate, with `viewer-world` composing
the passes and retaining scene state. `viewer-scene-base` owns shared shader
bindings, the world pass, map wrap calculations, the camera margin and the
projection ID allocator. Terrain owns the choice of which terrain modes read
the shadow buffer. The order pass takes the scene's interface flag as a boolean,
and the border passes read `Regions` from `map-display-data`. Unit history owns
the mesh facing offset used by both motion history and model placement. Render
crates depend on the layers they consume, and cross-layer tests live with the
consumer that can exercise both sides of the interface.

## Viewer playback crates

### Decision

Layer implementations compile in the counters, forces, political and infrastructure crates, with their shared playhead host and layer contracts in `viewer-layer-core`.
The core owns the map entry registry, visibility handoff and scene content needed to install a layer's products.
The playback crate assembles the layers from the document and supplies their sources.
An `Overlaying` object lets the host drive the overlay at the existing points in a frame, a whole-hour catch-up and a reset.
The overlay gathers the layer inputs in their existing order, and joins and hands its counter products back before the same layers settle.
The host is generic over the combat reader and overlay products so that layer tests can drive the same host without linking the concrete overlay or combat window.

## Viewer counter crates

### Decision

`viewer-counter-kit` owns the layouts, drawing inputs, reports and shared data used by the counter passes.
`viewer-counters-naval` keeps naval windows, base windows and air counters together because they share preparation and drawing code.
`viewer-counters-land` owns land and railway gun stacks and uses the naval crate when task forces take part in the same counter columns.
`viewer-counters` loads the shared assets and recorded content, builds each hour’s tables and coordinates the passes and their retained state.
Layer readers import their row and product types directly from the crate that owns them.
