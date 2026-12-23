# 1305. Terrain and tree cover

Terrain block detail, coasts and map copies, and the tree canopy instances drawn over them.

## Draw terrain at the recorded game's block detail

The viewer runs the terrain effects through the compiled content pipeline. A map whose dimensions cannot be tiled by the shader's 64-cell blocks is refused by name. The terrain cover is also the source of the map copies drawn by the other world layers.

### Cover and coasts

Select the coarsest block step allowed by the distance to the group's nearest corner at the top of the height range. Each group can coarsen only when all of its constituent blocks are far enough. The squared distance separates by axis, so each axis is evaluated once and the block distances are reduced in a pyramid. The map size limits how coarse the step gets, as in the game. A side whose block count divides by 16 allows step 16, by 8 step 8, by 4 step 4, and otherwise step 2; the map takes the smaller of its two sides. The squared distance is compared with the squares of 150, 350, 750 and 1600, only up to that limit. So vanilla (88 by 32 blocks) and TNO (80 by 40) reach step 8 at the whole-map view, and Old World Blues (88 by 36) reaches step 4. At lower views the camera height, as well as horizontal distance, affects the step.

Only a side with an odd block count leaves a partial group at the map edge. The game then reduces the finer level with a row stride of twice the whole groups, not the real width, so with an odd width each row's groups take distances from shifted cells. An odd height drops the last row. The edge block then reads a neighbouring group's distance, or past the end of the level for the last row. The viewer differs here on purpose: each group reduces only its own cells, and the partial group follows its own distance.

Cull map copies by intersecting their band of ground and object heights with the view volume. The far-plane reach alone includes copies that the view never touches. Keep the eye's own copy when no copy intersects so the frame has a scene block. Cull individual blocks against the same view and include the terrain-height margin needed by the lowest permitted map camera.

At a coarse step, one land sample could lift a whole sea cell above the water plane. Use the highest stored sample below the water plane as a cap for vertices that touch a cell containing water. The water effect then controls the per-pixel coast. Keep the finest blocks unchanged. Every drawn block touching a rim vertex uses the rule of the coarsest incident step, unless a finest block touches it. Shared vertices consequently have the same height. The east-west wrap keeps the sampled height because the original renderer does not snap across that edge. The cap follows the effect actually drawn, including when a visual substitution is refused.

### Shader and buffer contract

The content vertex stream uses signed 16-bit components for position, edge and direction. Height samples are signed 16-bit pairs, with the heightmap's top-down rows converted to the bottom-up terrain grid and the byte scaled by ten. The second height gives the vertex reached by an odd vertex on a snapped edge. The constant block starts with the shadow matrix and carries the origin, step and edge switches in south, north, west, east order. Overlay passes use the same draw's height stream and base vertex so they stand at its rendered height.

A terrain program is given only the constant blocks it reads. A mod's shader may leave any of them out, so no block has a place, and nothing is written for it, unless the compiled program reads it.

Prepare CPU height samples and GPU index shapes at load. A slab is bound as vertex data and as storage so a draw can instance patches that share both an index buffer and a slab. Group slab fill work into batches while builders are available. At a new cover, retain coast rims whose local neighborhoods did not change and reuse their slots before writing missing rims. Reuse a wrap view's bindings across cuts only when the block list and the identities of all reached rim slots in the same stream agree. Terrain cut retention.

### Render reuse

Build each terrain technique's pipeline for its attachment formats and sample count. The receiver writes the shadow screen buffer, and applicable lit and underwater techniques sample it. If a visual replacement compiles but cannot be rendered, refuse it by name and rebuild all terrain modes against the recorded effect so their outputs belong together.

For recurring draws, retain bindings against persistent buffers and update the changed constant ranges. A render bundle is built only after the same draw list stays still long enough to amortize recording it. The pass supplies the blend constant before replaying a bundle.

The retained sea-bed target can be reused only when the compiled program's read constant bytes, sampled texture contents, block cover and destination match the last submitted pass. A texture with no described writer leaves the key unformed and causes a draw on every frame with a named reason. Commit the key after submission so a lost frame cannot certify the target. A skipped draw still counts as using its bindings, preventing an idle period from evicting the resources needed by the first changed frame.

### Leave land unlit where opaque water hides it

The game lights every pixel of sea floor and then covers it with water whose alpha is exactly 1. The viewer splits each block of land into 64 tiles. A tile that such water hides is drawn with the same vertices and depth, but by a pixel program that only writes black and no glow. Nothing else changes, so whatever reads the depth afterwards finds what it always found.

A tile counts as hidden when every height texel around it is below the depth at which the checked water program stops being transparent. "Around it" covers the nine heights the water averages, one step of the block's own detail, and eight map pixels for a slanted view. The ground picture must hold no city light there, because the glow reads that. Nothing of this starts before the first picture with water has been submitted, so a map load never waits for it. The tiles are then worked out once per map, at low priority, from the heights and from the ground picture, which is read again and dropped. If that reading finds no picture, or comes from other mods than the picture on the graphics card, the land stays lit. The scan and the building of the small program belong to the map: closing it stops them between two steps, and its graphics device waits for them. Until both are ready, land is lit as before.

Land is also lit as before when:

- the land or water program is not the checked one, or the low-detail shaders are chosen, because at night their land writes glow without asking for city light;
- the water did not draw over every copy of the map in the last frame, its program was replaced since, or something it needs has already been refused in this frame. If the water is refused only afterwards, that one frame shows black sea floor, and the next one is drawn at once and never skipped as a repeat;
- the map draws for an export, also while the export still waits for its picture, or for a dump, so that neither ever depends on whether the tiles were ready;
- the installed mods give the water other heights than the land;
- a pixel reaches further than eight map pixels under the water, because the view is slanted or the picture is very small, or the camera is so low that the water in front of it is cut away;
- trees or railways are drawn. A tree is drawn before the water, keeps the water off its pixels and has see-through edges, so the ground behind it shows even over sea. In the unmodded game trees are gone above a camera height of 350.

Borders and rivers are drawn before the water too, but they leave no depth behind, so the water covers them.

A second pixel program, not a branch in the first, keeps the land that can be seen exact. A branch can make the driver round code beside it differently.

### Skip country colours where their amount is zero

The game's shaders work out both country-colour layers (nine texture reads each) for every pixel of land and water, then multiply them by an amount that is zero over much of the map. When the land and water programs are loaded, the viewer edits these functions to test the amount first. Both amounts are read before any branch, and every read inside one names its detail level, so no read needs derivatives where Vulkan leaves them undefined. The colour maps have one detail level, so naming it changes nothing.

The edit belongs to one checked program and technique, not to a function. A program is recognised by the identity that covers its source, every include and the shader header. When a mod or a later game version changes any of them, even a constant or a sampler, the program runs as written. The log names it once, because a game update that turns the gain off is otherwise invisible. The repository holds only the edit, never the game's text. When a graphics card refuses the edited program, its pipeline or its bindings, the viewer goes back to the game's own program before any other fallback.

On an integrated AMD GPU with two RDNA2 compute units, at 1920x1080 in December 1941, the frame's GPU time fell from 32.0 to 29.5 ms over the front and from 51.7 to 44.7 ms with the whole world in view.

These were measured on the same GPU and rejected, so they need no second try without a new idea:

- **The same test for mud and snow.** Both read textures behind the branch, where Vulkan leaves their derivatives undefined. With the gradients of the mud reads taken before it, 71 or more pixels in 921,600 move by one step of 255. Snow moves one or two pixels even without that, because the driver rounds the untouched code differently. Mud would save another 0.7 ms over the front and 1.8 ms with the whole world in view, snow 1.4 and 1.9 ms.
- **Leaving the sea-bed shader early under land or in deep water.** No gain. The game's clip keeps ground up to 3 units above the water, and the shallow sea bed is lit everywhere.
- **Skipping the day and night geometry while the night is off.** 1.2 to 1.5 ms slower.
- **A depth sheet over covered sea bed.** From far out the sea bed lies only about seven depth steps under the water, less than the sheet's safety margin, so it hid nothing there.

[Edits and the programs they were checked with](../../crates/viewer-gpu/src/zero_work.rs) · [Edited effects and their fallback](../../crates/shader-pipeline/src/library.rs)

[Hidden tiles](../../crates/viewer-terrain/src/sea_cover.rs)

[Terrain cover](../../crates/viewer-terrain/src/terrain.rs) · [Coastal caps](../../crates/viewer-terrain/src/terrain_coast.rs) · [Terrain pipeline](../../crates/viewer-terrain/src/terrain_shader.rs)

## Share authored tree geometry across the lit and shadow passes

Generate one canopy instance for each nonzero tree bitmap pixel. Walk north to south and west to east so only placed trees consume the rotation stream. Tile assignment happens before the alternate north-first row's half-cell offset. Position uses bottom-up world rows, independent bitmap pitch on both axes, and bilinear terrain samples whose fractional coordinates follow the clamped base. Scale is baked into canopy positions, while the instance record keeps position, rotation and terrain slope. Preserve the native linear partition behavior at an x or z remainder: a pixel past the last whole tile takes the next linear partition, so it joins the next row's first tile, or a tile past the grid on the last row. The game's tile view cache never writes a tile past the grid, so whether it draws those trees depends on memory it never set; the viewer culls them as the tile their partition names, so one edge pixel never refuses the forest.

Resolve used palette meshes from the complete descriptor roster. Keep the first usable material and geometry record for each authored LOD, with geometry uploaded together and indices absolute. The mesh's declared shade inputs include tangent handedness and a second UV pair. The declaration still fetches that pair from the next packed vertex when an LOD omits it, and gives zero at the allocation edge. Resolve the global texture index before mesh-relative lookup. Use the recorded content geometry and installed artwork. The coverage policy verifies covered bitmaps and names limitations for uncovered entities, meshes and textures. Refuse a broken visual overlay by name and fall back to the recorded layers. One tree kind unavailable in both does not prevent the replay opening.

Choose the closest visible wrap copy per bucket, changing the choice only for a strictly smaller squared distance. Compare to squared authored LOD thresholds and clamp to the available shape count. The distance is to the tile's nearest point at water height, evaluated in native axis order. Admit against the four expanded side planes. Preserve generator order before the native palette-and-distance sort, including its equal-key partition and heap permutations. Lit, caster and receiver passes share the admitted walk for the camera, so there is no distinct light-frustum walk. The caster uses the light matrix and has its own scene gates. The receiver runs before terrain and can still write depth at exactly the far fade height even with zero alpha.

The three techniques share the fixed tree vertex declaration. The caster replaces only the first scene matrix and does not copy a lit inverse matrix. Receiver constants contain their wrap matrix and fade. Lit constants clear the matrix and both modes write the known season fields, leaving unknown padding outside written ranges. The scene supplies shared physical texture slots. The tree pass owns its diffuse, normal, tint, season and river textures, with the river mask at slot 14. The renderer preserves alpha-only sampling with a zero RGB mask texture because wgpu has no alpha-only equivalent.

Build the canopy mask at half river-bitmap resolution. Classify indices below the bulk land/sea classes as river, flip input rows for the filter, and use the last 2 × 2 write for each output texel. That write begins on the odd row and column of the input pair. Clamp the last row and column to avoid indexing past the recorded bitmap. Average the four bytes with integer truncation so the authored mask threshold divides canopy pixels as expected.

[Tree field and masks](../../crates/viewer-terrain/src/trees.rs) · [Tree ordering](../../crates/viewer-terrain/src/tree_order.rs) · [Caster](../../crates/viewer-scene-base/src/tree_caster.rs) · [Receiver](../../crates/viewer-terrain/src/tree_receiver.rs) · [Lit pass](../../crates/viewer-terrain/src/tree_shader.rs)
