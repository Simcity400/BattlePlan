# 1307. Match the campaign map to the game

Status: Accepted · Revised 2026-12-31

## Decision

Follow the game for every map and game window, including while the camera moves. Use the recording’s mod stack, the player’s selected game settings and the game’s own distance, detail and timing rules. Performance work must preserve the picture and motion. The owner withdrew the earlier visual exceptions on 28 December 2026.

On a full map, the campaign camera starts over the first province in the viewing country’s capital state at height 310, subject to the map and camera limits. A saved or requested place takes precedence. The game’s vertical field of view applies. Use the game’s signed perspective division for icons and paint visible names in depth order even when their text overlaps. Keep the full geometry of [borders and rivers](1301-border-and-line-geometry.md) at every distance. Use the game’s [window placements, scale and stacking](1419-campaign-map-chrome.md) and its own words in mode lists and tooltips.

Once the recorded columns and art are available, draw the ready layers for the hour on screen together. A change of mode takes effect in the first picture with its inputs. Use the game’s train mesh clearance at a closed end and stop at the missing segment on an open route. Compute winter weights in the game’s region and province order.

## Cases specific to replay

- A viewport below 1280 physical pixels wide or 720 high can fit an untouched camera to the world, fit windows to the viewport, move a window away from the opening click and rest the minimap closed. Restore the game’s layout as soon as the viewport fits again. Respect explicit camera moves and minimap choices. A film keeps the framing of the source viewport across output sizes.
- The replay has time and navigation controls, keyboard focus and screen reader descriptions. The game’s lists and controls retain their own labels.
- Units and their counters walk at the pace at which a campaign is watched, not the one at which it was played. Up to the fastest limited speed in `GAME_SPEED_SECONDS` (ten hours a second without mods) they walk as in the game. Above it the game puts them at the end of their way at once; the replay draws them evenly between the places of two hours, so that single hours can be followed. The former app went by the recorded speed, so a campaign played without a limit leapt at every full hour however slowly it was watched.
- Where a recording lacks an input, identify what is missing. A displayed value requires evidence in the recording or the applicable game files.
- Who holds a sea is worked out from recorded strengths and two rules of the game’s files. When a mod or the game was updated since and nobody knows what its files said before, the map colours the seas by today’s rules, and says so in its list and in the campaign’s notice. A rule that is known to have been another withholds the seas that need it. Cards and windows never tell a rule of today.
- The [viewer](../../pkg/map/units/land.blood) uses the measured turn of a standing land figure. If a sample failed, it withholds the figure and reports the affected division. Recordings made before the turn was recorded retain the heading derived from the province and owner.

## Verification

A remaining difference is a fault. Record its evidence and owner. For example, standing land figures need their recorded facing, idle and defence animations need their phase, and competing impacts need their order within the hour. Missing visibility and script scope also belong with recording and playback. Verify changes against the game at the same place, time, scale and mod stack.
