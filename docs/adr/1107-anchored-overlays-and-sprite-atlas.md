# 1107. Anchored overlays and sprite atlas

Anchored overlay placement between camera placements, and retained sprite cells and atlas pages for fades and uploads.

## Translate anchored overlays between placements and keep atlas coordinates stable

Lay out and paint overlay geometry relative to its anchor. While the camera only pans at the same height, pose and lens, shift only affected windows and hit shapes in whole interface pixels. Free-eye views, an unprojectable anchor or a move beyond the padded placement require a new layout. Padding gives offscreen windows room to enter before a new layout is necessary. Compute movement from the placement camera and compare it with the shift already written, so rounded deltas do not accumulate. This keeps the placement error within one pixel per axis until a new layout replaces it.

Track shifts by painting generation. A new painting starts with its own quads, and a painting of a reused layout still starts from that layout's camera and playback hour. Place a publication's movers at the drawing frame's actual head, even when the publication was prepared for a later hour. Preserve fractional playback time as an integer hour plus a fraction. A single-precision value at an absolute replay hour would snap to four-hour steps. Track endpoints hold position outside the published interval.

An upload key and stamp also have to identify the position of a retained window. When moving reused geometry, add the new step to the offset the composition already wrote. Apply the same displacement to its rectangle, exact corners, clipping, hit shapes and world transform, accounting for the transform's inverted Y direction. These are the changes a fresh painting at another whole-pixel origin would produce. The anchor judge checks every quad against its own expected shift and reports travel, track coverage and moves that round to the previous pixel so a viewer can distinguish a playback stall from rounding.

Keep fixed-size texture pages and allocate new pages as cells fill. The page size respects the adapter limit, with a supported default before the device reports one. A cell larger than a page is refused, and no country-count limit is needed. Stable page dimensions keep normalized coordinates stable. Cells have no gutters. Whole-pixel 1:1 and minified sampling stays inside the cell, and scaled variants clamp their taps to its texel centres and average the minified footprint.

[Anchored overlays](../../crates/viewer-native-gui/src/anchored.rs) · [Atlas pages](../../crates/viewer-gpu/src/atlas_pages.rs)

## Preserve sprite pixels across retained uploads and fades

Free-camera icons scale about their anchors. Fade an icon as a group by drawing its quads in their original order and with their original programs and bindings into a premultiplied page cell. Draw the cell in the icon's slot in the original order. This changes opacity once for the combined image, so overlapping parts fade together. Draws with their own projection use a clip-space affine after the projection, composed into the draw's column-major matrix without changing later constants. Round placed scissor bounds outward and intersect them with the target.

Separate cells by a filtering gap. Pack from left to right and top to bottom. A cell the size of a page occupies it on its own. Page extents track their cells, quantized to limit churn. Keep each side that still fits and is within twice the needed size. The largest clipped cell is bounded by the device's frame limit. Keep the composite program per device, format, and sample count so changing views does not rebuild it.

Retained GUI uploads keep a pass-owned arena because the next scene frame can overwrite its own uploads. A matching window key and stamp certifies its quads. Loose quads compare individually, and equality includes drawn order and exact float bits. That preserves negative zero and distinguishes NaN payloads. Transform-only window moves can rewrite ranges in place after confirming the remaining contents, owners, and order are unchanged. Any other mismatch rebuilds from current inputs. A matching frame writes no bytes and leaves the pass-owned arena alone.

Hold an allocation while using its pointer as a packet key. Re-resolve texture views for every draw so a texture becoming resident, disappearing, or being bound to null takes effect. Report each reached declared failure. An absent technique leaves the prior native state with no additional diagnostic. Submit bake commands before sampling baked data. The GUI composes over the single-sample output after the multisampled map has been presented.

The optional overlay check compares the bytes and runs the GPU will actually read against a whole rebuild, naming each affected window and range. Quad comparison alone cannot detect a wrong transform write. Tests use direct content-program draws and analytic pixel bounds that avoid the production projection and bake helpers. They also exercise null bindings, texture and scale changes, alpha composition, and frames that reuse the previous upload.

[Fade and placement](../../crates/viewer-native-gui/src/sprites/fade.rs) · [Packet caching](../../crates/viewer-native-gui/src/sprites/packets.rs) · [Retained inputs](../../crates/viewer-native-gui/src/sprites/retained.rs) · [Resident verification](../../crates/viewer-native-gui/src/sprites/resident.rs) · [Reference draws](../../crates/viewer-native-gui/src/sprites/oracle.rs)
