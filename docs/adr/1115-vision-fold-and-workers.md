# 1115. Vision fold and workers

Vision derived by an ordered fold over recorded sight sources, and the vision and weather worker products that retain only results of the applied frame.

## Preserve vision derivation order while folding changed sources

Vision is shared by fog, intel, counters, unit models and engagement. Rebuild the small global parts on the worker from its own complete inputs: the viewing country, canonical relations, unit modifier, air and naval lanes and definitions. Retain unit intel by unit and province fog per province. Content supplies province topology. Missing data keeps the original reason by name, including undecided unit sight, truncated inputs, relation gaps and visibility gaps. A gap step refuses its hour.

Each visibility source places terms on the provinces it reaches, ordered as the whole derivation visits the source. Term order is semantically significant. Keep the first refusal in derivation order, including source and participant ordering, so incremental results give the same refusal as a complete rebuild. Recompute only the provinces that read a changed controller or pair's cutoff. A source from a removed participant drops its previous terms. The fold also retains the land province an invasion draws its sight from while at sea.

Consumers that copy sight take the entire snapshot on a change to shared inputs and otherwise get changed unit levels and province bytes. The fold maintains reverse dependencies from province bytes to readers. Its output can update province arrays by sharing the previous pages and copying the changed bytes. A perspective change restarts the fold on the applied hour and distinguishes held earlier output until that fold answers. Fog can withhold a frame's display independently of the province bytes computed for a comparison.

[Vision layer](../../crates/viewer-layer-core/src/vision.rs) · [Ordered fold](../../crates/viewer-layer-core/src/vision/fold.rs) · [Global inputs](../../crates/viewer-layer-core/src/vision/global.rs)

## Vision and weather retain only results of the applied frame

The vision worker copies the mirror tables on compose and updates its private copy from each step. Its products carry the step's applied hour and epoch along with changed province bytes, canonical controllers, unit sightings, the limitation notes and any changed global parts. The frame may lend future steps, but cannot publish a result from before a reset or for an hour it has yet to apply. Steps already applied can coalesce to the last product. The frame waits for all required work only for a whole settle. A gap publishes no new visibility until the first recorded step after it triggers a whole refold. Missing content and unnamed tags are named limitations rather than zero visibility or an empty country name.

On a perspective change, the worker restarts from the mirrors at the applied hour with the new choice. It replays steps lent ahead, and the displayed hour remains the previous result until the new product arrives. A pace change invalidates future steps and similarly restarts from the mirrors. A layer receives future steps only in its applied epoch and stops before a step that resets or packs a read table or carries no hours. Those steps arrive at application so the worker does not fold from a stale baseline. A rebuild still names the provinces whose values changed, allowing readers of province bytes or controllers to invalidate selectively. Global inputs rebuild by links, countries, viewing country and admitted slots. Country-link resolution preserves an absent controller as missing.

Weather is derived from recorded flags in priority order, with no region kind in a gap or from a table that supplied no usable row. It stages its region field off the frame thread and installs only after a kind change. The particle pass retains particles belonging to regions whose kind remained the same. The branch and hour supply continuity and seeds, so rerendering a frame or applying an hour with unchanged weather does not restart the field.

[Vision fold](../../crates/viewer-layer-core/src/vision/worker.rs) · [Weather effects](../../crates/viewer-layers-infrastructure/src/weather.rs)
