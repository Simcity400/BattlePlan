# 1457. A map that moves is drawn smaller on a card that is too slow

## Context

The game's own shaders decide what a picture of the map costs the graphics card. A graphics chip inside a processor needs 30 to 70 ms for one of 1920 x 1080 while the hour or the camera moves, so a drag shows 15 to 30 pictures a second however fast the program is.

## Earlier decision

The owner must review the loss of detail before this trade-off can be used.

While the camera or hour moves, four consecutive frame intervals longer than 18.4 ms with the previous picture still on the card trigger a reduction. The program draws the world at three quarters or half the width and height, then enlarges it. Icons, names, windows and the page are laid over it in full size. The first picture at rest (a tenth of a second behind the last movement) is whole again.

- Measure from the start of one frame to the start of the next. Check that the previous frame is still in flight to distinguish a busy card from a delay on the CPU.
- After 20 seconds try a larger size again. A failed attempt doubles the wait up to 320 seconds.
- Films, stills and exports are always whole.
- Shadows, the sea bed and the lamps keep their size, so nothing is tied anew when the size changes, and borders keep their number of points, so no line jumps.

The rule stands in `pkg/map/view/moving_quality.blood`.

## Consequences

A moving map is less sharp on such a card. It costs up to half as much memory again as the scene's own pictures there, and nothing elsewhere.
