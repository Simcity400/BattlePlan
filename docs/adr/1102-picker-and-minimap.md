# 1102. Map picker and minimap

The map mode picker and the minimap: their retained windows, layout, pointer input and camera footprint.

## Keep map picker layout and input with the authored windows

The picker binds modes and toggles supplied by its caller to the retained native GUI and lays them out at the bottom right. The recorded feature selects the three- or four-button layout. Large buttons use slot frames; small buttons use the mode's normal frame or a scripted mode's own sprite. Each slot has selected and deselected controls. An unavailable mode keeps its entry and explains the disabled state. A mode whose whole reading the current zoom hides says so on the line above the click hint, in its button's and its list row's tooltip, only where the camera and the game's defines establish it: Resources beyond the game's unit icon distance (`UNITS_ICONS_DISTANCE_CUTOFF`) reads "Zoom in to see resources". A mode whose own layer establishes it has nothing to paint for the viewing country at the hour shown says so in the shown mode's button and row: Resistance and Compliance read "This country occupies no states" when the occupation table was read whole and no state the country controls is occupied (a state with no occupation row is not occupied, as the recorder's occupation totals read it), and Operatives reads "This country has no intelligence networks" when the networks were read and the country holds none with any strength; Raids reads "No raids are under way" when the raid icons for the viewing country at that hour were built whole and hold none. Each fact is taken from what paints the mode (`Quiet` on the mode fill, `RaidIcons::none_under_way`), so the words and the picture never disagree. A mode that is empty for reasons the map does not hold at that moment, or whose reading was not recorded, says nothing. A missing toggle value disables that control. The caller's mode order and configurable boundary govern the available choices; by default the navy slot precedes air.

Use the authored show-all control for the standalone list and right-click a configurable slot to open its configuration and the adjacent assignment list. The list grows upward one authored slot height per scripted mode, holding its bottom edge rather than adding a scrollbar. Show each entry's first shortcut from the slot that currently holds it. The separate find view toggle retains the authored button behavior.

Remember rectangle, paint order and authored alpha hit geometry for each placed control. The topmost target takes the pointer, subject to transparent pixel pass-through. The window background and disabled buttons absorb hits without an action. An open list sits ahead of the picker. A press captured by one window stays with it until release, and a right-click can play the button's authored sound. The output keeps frame click order so callers apply transitions in the same order.

Rebuild the retained windows on content or viewport change. Rebind when the relevant values change. A stationary pointer and unchanged values permit reusing the drawn frame only when no window animates and no button changes or is held. Reuse the picture without replaying spent sounds or clicks.

[Picker](../../crates/viewer-combat/src/picker.rs)

## Bind the minimap to recorded content and viewer input

The viewer hosts the minimap with the retained native GUI used by the picker. The world picture is static. Mouse press and drag set the camera target, and wheel zoom is centered at that target. A pointer across either end of the picture wraps horizontally. Its north and south values clamp to the map, with north at the top of the picture.

The outline describes the camera's ground footprint in world coordinates. Its input points are top left, top right, bottom left, bottom right, and middle. The world picture rectangle is in interface pixels. Four lines outline the footprint, with seam copies for the far vertical line and the two horizontal lines. The picture's container clips every line, and the two-pixel line sprites take half the requested length as stretch. A footprint with depth less than one tenth of a world unit, or an absent footprint, leaves the previous outline in place. Coordinates round ties away from zero.

The handle's first authored shortcut also toggles the minimap. Duration and shift follow the matching authored defines. Reversing a slide mirrors its progress through the easing curve to hold the current position. Retained geometry rebuilds when content or viewport changes, and the authored tooltip anchor is 90 pixels above the hovered control's top-left corner. Failed localisation leaves that tooltip unset.

The offensive and defensive controls arm a ping, as do Ctrl and Alt held together. Shift makes a held-key or armed defensive ping offensive. The recording has no ping stream and the replay never sends the game command. The pinged handle and circle therefore stay hidden, with the refusal named in the window.

[Minimap bindings](../../crates/viewer-combat/src/minimap.rs)
