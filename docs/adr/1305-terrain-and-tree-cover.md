# 1305. Terrain and tree cover

Terrain block detail, coasts and map copies, and the tree canopy instances drawn over them.

## Draw terrain at the recorded game's block detail

The viewer runs the terrain effects through the compiled content pipeline. A map whose dimensions cannot be tiled by the shader's 64-cell blocks is refused by name. The terrain cover is also the source of the map copies drawn by the other world layers.

### Cover and coasts

Select the coarsest block step allowed by the distance to the group's nearest corner at the top of the height range. Each group can coarsen only when all of its constituent blocks are far enough. The squared distance separates by axis, so each axis is evaluated once and the block distances are reduced in a pyramid. The map size limits how coarse the step gets, as in the game. A side whose block count divides by 16 allows step 16, by 8 step 8, by 4 step 4, and otherwise step 2; the map takes the smaller of its two sides. The squared distance is compared with the squares of 150, 350, 750 and 1600, only up to that limit. So vanilla (88 by 32 blocks) and TNO (80 by 40) reach step 8 at the whole-map view, and Old World Blues (88 by 36) reaches step 4. At lower views the camera height, as well as horizontal distance, affects the step.

Only a side with an odd block count leaves a partial group at the map edge. The game then reduces the finer level with a row stride of twice the whole groups, not the real width, so with an odd width each row's groups take distances from shifted cells. An odd height drops the last row. The edge block then reads a neighbouring group's distance, or past the end of the level for the last row. Use the game's stride and linear index for every defined distance. When the index exceeds the allocation there is no defined game distance. Use the remaining blocks' nearest corner there.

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

### Keep land that stands

Land is the dearest thing in a picture, and with a resting camera above the fog of war it is the same one from picture to picture while the water goes on. Then the land of the first map copy is drawn into a colour and a depth of its own, and the next pictures copy both instead of shading it again. The copies hold every bit, so nothing of the picture changes.

It stands while everything that its compiled program reads is the same to the last bit: its squares and heights, the numbers of the frame, lamps and shadows. The hour of the day counts only while day and night show. Pulsing colours are never kept, and neither is land under shadows or the fog of war, which drifts everywhere. Land that is another one in every picture is drawn as ever, because keeping it costs a copy; where the last one has stood, the next one is kept from its first picture on. The two pictures take 60 MB at 3440 by 1440 and exist only once a camera has rested.

Where only country colours, stripes, snow or mud changed, the kept land is drawn anew there alone. The scene's depth is free at that moment: it is cleared to the nearest, boxes over the changed ground are opened to the farthest, and the land is drawn once with its own pipeline, order and comparison. Outside the boxes no pixel passes the depth test. A free camera, which looks up a long way of the colours around a far pixel, draws all of it.

Comparing each pixel's shadow and fog with those of the kept land was tried near the ground. To be exact it has to look at all nine texels around the pixel's own, and then it cost more than the land.

A film never goes this way, so a film cannot prove it. `parity_m2 flight .. proves` holds the kept land against the same land drawn whole behind each played picture.

What lies under a window is still shaded. The finish measures how bright the whole scene is, so leaving pixels out would change those that are seen.

### Look land up by its place while the camera moves

**While the camera moves above the fog of war, the grain of the land may differ pixel by pixel from land shaded in place.** With the simple shaders the colour of a place does not depend on where it is looked at from, but for a trace of the sun's gloss, so a pan needs no new colours for ground that was there a picture before. Above the height where shadows and the fog of war end nothing lies on the land either. What the game's land shader makes of a place is therefore kept, finished and with day and night in it, in a layer as seen from straight above. A pan shades the strips that come into sight, by that same shader and over real squares of land, because snow asks for the ground's height; every pixel looks its place up.

Tone, sharpness, flicker and rest stay as they are, and each of them has decided something:

- The shader is told to take the version of the ground's pictures that the picture's own pixels would take. With that of the finer layer the edges of forests had another tone, a band of up to 5 of 255.
- The layer has 2.5 texels for each pixel where the ground is nearest, never fewer than one for each pixel of the map, and holds halves. With 1.5 texels of bytes the ground was either softer or flickered more, by how the card goes over from one texel to the next; with these it is neither. That step is a quarter as long as the card's own.
- When the camera stops, the exact land is drawn, and the looked-up one fades out over it in eight pictures.

Ground whose country colours, stripes, snow or mud change is shaded anew in the same picture. More than two million texels or 256 pieces at once, a height that the layer doesn't serve, a free camera, the detailed shaders and any other shader file draw the land as ever. So does light that is another one in every picture: while time plays slowly, day and night glide by. Where they stand still, as on a map that is paused, they are part of the layer.

No picture may cost more than one that draws the land as ever. While the camera moves the layer is therefore only gone on with, never begun. It is made, and kept ready, in the first 300 pictures behind a movement, a part at a time and only in pictures in which nothing changes, for the hand often only pauses; a camera that stands longer costs nothing, and what changes is noted until it moves. While time plays at 12 hours a second or more it is kept ready only where it has at most 1.6 texels for a pixel of the map, which is high above it: a day changes some 700,000 such pixels at once, and nearer to the ground that is more than a picture may shade, so the layer would be made and lost again and again.

**While the wheel turns, land above 350 high looks up what lies there from the height before.** Borders, snow and mud no longer change with the height there, and stripes don't from 1200 on; below that nothing of it fits the next picture, and land is shaded in place. The layer serves from three quarters to 1.3 times the height that it was made for: a little softer towards the one end, a little finer towards the other. What comes into sight beside it is shaded in place, by the game's own shader and in the same picture, so it needs no more room. When the camera stands, the exact land comes through in eight pictures as behind a pull, and the layer is made anew.

The layer is the largest picture a view has: 120 MB of the card at 1920 by 1080, 202 at 2560 by 1440 and 440 at 3840 by 2160. It is made only once a camera has moved above the fog, and goes when nobody could use it for 300 pictures. A card without room for it, or that allows no picture so large, draws the land as ever.

**Kept land only takes what Windows still grants.** A program that takes more of a card than that is not refused: its pictures go out to the computer's own memory, and the map would be slower for the layers that are to make it faster. So each picture asks how much is granted and used. A layer is made only if it fits into the rest, and all of them are given back when the program is over its share, as when a game starts beside it. They come back when twice as much is left as they gave back, and when they have to go again at once twice as much again: otherwise something small that comes and goes at the border would have them made and given back by turns. An answer takes less than a microsecond. Where nobody can tell, or the computer has two cards of the same kind, only a refusal counts, as before. We have no limit of our own.

**Near the ground, where fog and shadow lie on the land, a camera that stands keeps the land without them.** The fog of war drifts in every picture, a pause too, so land there was shaded whole although neither the camera nor the ground had moved. What fog and shadow don't touch is now kept by the picture's pixels: the ground in full light, and what the sun gives to it, of which a shadow takes its part away. Each picture puts the two together, and the rest of the game's own shader, with the fog of war and the night, runs over that as it stands in the file.

The two layers have the shader's full precision, 32 bits a number. In halves every pixel was rounded twice, and one in two million came out two steps of 255 off. In full precision a few in two million are one step off, and in one of 344 pictures a single one was more. They take 66 MB of the card at 1920 by 1080, are made once nothing has changed for eight pictures, and go when nobody could use them for 300. Several samples a pixel, the detailed shaders, any other shader file and a card without room draw the land as ever.

**A camera that moves near the ground looks the same two up by their place on the map.** They lie as seen from straight above, like the finished colours high up, and a pan shades only their strips. Two layers cost twice the reading, and a view near the ground is tilted, so four things are otherwise than high up:

- Two texels for each pixel in place of 2.5, and never more than 4.8 for a pixel all in all, for the far edge shows much more ground than the near one. The sun's layer has 4 bytes: 12 a texel, 134 MB at 1920 by 1080.
- The step from one texel to the next is a share of a pixel, about a fifth. A harder one flickered a tenth more, and more texels didn't help.
- The version of the ground's pictures is that of the middle of the view.
- Slopes seen nearly from their edge are shaded in place. The game takes a much coarser version of its pictures there; looked up, the snow of the Alps was grainy and up to 26 of 255 darker.

When that camera stops it goes on with them for eight pictures, and each of these shades one strip of the land at rest. Then the one fades out over the other as high up. So no picture of a stop has to shade all land.

These were tried and not taken:

- **Two layers coloured for two heights, blended while the camera zooms.** The fill of a border is a front that runs through the province with the height. Halfway between two heights a factor of two apart it was up to 80 of 255 off.
- **Earth and slope alone, with borders, snow and mud added for every pixel.** The game's sums for those cost more than the lookup saves.

### Look into no list at a computed place

The shadow on land is asked at five places, in a loop that looks into a list of its own, and the light from around lies in two lists of six colours that every pixel looks into six times. A graphics card reads a computed place in such a list from slow memory, or one place after another. Before a file is compiled, a loop of four to eight known rounds is therefore written out, and the day's colour becomes a choice between two, in every file and every mod, with the same numbers in the same order. The simple land and water also leave the lower layer of country colours out where it is empty.

On an integrated AMD GPU at 3440x1440 a playing picture fell from 52.1 to 45.2 ms at a height of 60, from 63.1 to 53.5 at 300 and from 46.5 to 41.1 at 3000, and no texel changed.

More was measured there and is not taken, because the AMD driver then rounds a few pixels otherwise, though NVIDIA's and the software driver don't: the night's colours chosen as well (up to 3 of 921,600 texels, by one step of 255), both layers left out of the simple shaders (up to 37 texels), and one instruction for each `min` and `max` in place of Direct3D's written rules (the last bits of models and rivers; another 5 ms).

### Skip country colours where their amount is zero

The game's shaders work out both country-colour layers (nine texture reads each) for every pixel of land and water, then multiply them by an amount that is zero over much of the map. When the land and water programs are loaded, the viewer edits these functions to test the amount first. Both amounts are read before any branch, and every read inside one names its detail level, so no read needs derivatives where Vulkan leaves them undefined. The colour maps have one detail level, so naming it changes nothing.

The edit belongs to one checked program and technique, not to a function. A program is recognised by the identity that covers its source, every include and the shader header. When a mod or a later game version changes any of them, even a constant or a sampler, the program runs as written. The log names it once, because a game update that turns the gain off is otherwise invisible. Land that the sea hides is the exception: its last line is known by its words and replaced in any file that has them, a mod's too. The repository holds only the edit, never the game's text. When a graphics card refuses the edited program, its pipeline or its bindings, the viewer goes back to the game's own program before any other fallback.

On an integrated AMD GPU with two RDNA2 compute units, at 1920x1080 in December 1941, the frame's GPU time fell from 32.0 to 29.5 ms over the front and from 51.7 to 44.7 ms with the whole world in view.

These were measured on the same GPU and rejected, so they need no second try without a new idea:

- **The same test for mud and snow.** Both read textures behind the branch, where Vulkan leaves their derivatives undefined. With the gradients of the mud reads taken before it, 71 or more pixels in 921,600 move by one step of 255. Snow moves one or two pixels even without that, because the driver rounds the untouched code differently. Mud would save another 0.7 ms over the front and 1.8 ms with the whole world in view, snow 1.4 and 1.9 ms.
- **Leaving the sea-bed shader early under land or in deep water.** No gain. The game's clip keeps ground up to 3 units above the water, and the shallow sea bed is lit everywhere.
- **Skipping the day and night geometry while the night is off.** 1.2 to 1.5 ms slower.
- **A depth sheet over covered sea bed.** From far out the sea bed lies only about seven depth steps under the water, less than the sheet's safety margin, so it hid nothing there.

## Share authored tree geometry across the lit and shadow passes

Generate one canopy instance for each nonzero tree bitmap pixel. Walk north to south and west to east so only placed trees consume the rotation stream. Tile assignment happens before the alternate north-first row's half-cell offset. Position uses bottom-up world rows, independent bitmap pitch on both axes, and bilinear terrain samples whose fractional coordinates follow the clamped base. Scale is baked into canopy positions, while the instance record keeps position, rotation and terrain slope. Preserve the native linear partition behavior at an x or z remainder: a pixel past the last whole tile takes the next linear partition, so it joins the next row's first tile, or a tile past the grid on the last row. The game's tile view cache never writes a tile past the grid, so whether it draws those trees depends on memory it never set; the viewer culls them as the tile their partition names, so one edge pixel never refuses the forest.

Resolve used palette meshes from the complete descriptor roster. Keep the first usable material and geometry record for each authored LOD, with geometry uploaded together and indices absolute. The mesh's declared shade inputs include tangent handedness and a second UV pair. The declaration still fetches that pair from the next packed vertex when an LOD omits it, and gives zero at the allocation edge. Resolve the global texture index before mesh-relative lookup. Use the recorded content geometry and installed artwork. The coverage policy verifies covered bitmaps and names limitations for uncovered entities, meshes and textures. Refuse a broken visual overlay by name and fall back to the recorded layers. One tree kind unavailable in both does not prevent the replay opening.

Choose the closest visible wrap copy per bucket, changing the choice only for a strictly smaller squared distance. Compare to squared authored LOD thresholds and clamp to the available shape count. The distance is to the tile's nearest point at water height, evaluated in native axis order. Admit against the four expanded side planes. Preserve generator order before the native palette-and-distance sort, including its equal-key partition and heap permutations. Lit, caster and receiver passes share the admitted walk for the camera, so there is no distinct light-frustum walk. The caster uses the light matrix and has its own scene gates. The receiver runs before terrain and can still write depth at exactly the far fade height even with zero alpha.

The three techniques share the fixed tree vertex declaration. The caster replaces only the first scene matrix and does not copy a lit inverse matrix. Receiver constants contain their wrap matrix and fade. Lit constants clear the matrix and both modes write the known season fields, leaving unknown padding outside written ranges. The scene supplies shared physical texture slots. The tree pass owns its diffuse, normal, tint, season and river textures, with the river mask at slot 14. The renderer preserves alpha-only sampling with a zero RGB mask texture because wgpu has no alpha-only equivalent.

Build the canopy mask at half river-bitmap resolution. Classify indices below the bulk land/sea classes as river, flip input rows for the filter, and use the last 2 × 2 write for each output texel. That write begins on the odd row and column of the input pair. Clamp the last row and column to avoid indexing past the recorded bitmap. Average the four bytes with integer truncation so the authored mask threshold divides canopy pixels as expected.

[Cover](../../pkg/map/ground/cover.blood) · [Tree field](../../pkg/map/ground/tree_field.blood) · [Trees](../../pkg/map/ground/trees.blood)
