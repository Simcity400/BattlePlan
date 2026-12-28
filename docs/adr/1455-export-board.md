# 1455. An export is a board of its own widgets

## Context

The export menu pointed at a page. A page export drew the page at screen size and cut it off at the frame, a 9:16 or 1:1 one took two to four of its widgets in the page's order, and a map export had five templates with one or two widget slots. Each was a separate path with its own limits. A widget could only be set up on the page: the menu had to be closed, the page changed for good, and every export choice made again, because nothing was kept. A widget in a 16:9 frame was drawn at its on-screen size, so its text was about 13 pixels tall in a 1080p video.

## Decision

**An export holds a board.** An export board (`pkg/app`, `pkg/media`) is a list of tiles. A tile is the export's own copy of a placement, the placement it was opened with, and the page it came from. Opening an export copies the page, the widget or the map into a board, and the renderer draws the board; the page is read again only when the user saves a tile back to it. The map of a map export is the map tile, under the widgets.

**The preview is the editor.** One board-layout function says where every tile goes and how large its text is. The renderer draws from it and the menu draws its outlines, drags and handles from it, so what is grabbed is what is drawn. Dropping a widget on another swaps them, an edge moves every tile that shares it, and a removed tile's room goes to its neighbours. Every change is one step of undo.

**Arrangements are starting points.** With nothing placed by hand a board arranges itself: a grid that fills the frame, the page's own arrangement, widgets beside or below the map, or widgets in its corners. A hand arrangement is kept for each frame shape, so changing shape and back loses nothing. There is no limit on widgets. An export with no chosen widgets shows as many of the page's as read well in that shape (`capacity`).

**Text follows the room.** A tile's text is as large as its shape reads well at (twice screen size at 16:9 and 1:1, 2.8 times at 9:16) and shrinks only as far as the smallest tile needs. Below screen size the menu says so. In little room a table gives up its least important columns before it cuts a name by more than a column's width, and a split chart draws the countries that fit and counts the rest, on the page as well as in an export.

**One timeline.** The export draws and drives its timeline with the app's own timeline track: the same ticks down to single hours, zoom, overview strip, gaps and save loads, with trim handles and camera framings added. A long campaign has to be as easy to pinpoint in here as on the page. The preview draws the exact hour asked for, even when the video's speed steps over it ([ADR 1432](1432-weak-hardware-frame-cost.md)); the video's own frames are unchanged.

**What was chosen is kept.** The settings hold the last export of each map, page and widget, and named presets. Dates and camera framings come back only for the recording they were made on. A still map camera is always the view the map shows when the export opens. A tile that was not changed follows its page. An entry this version cannot read is dropped on its own and never costs the other settings.

## Consequences

- The templates, slots, corner choice, page framing, widget limits, widget checklist and the crop mode beside the map's own drag and zoom are gone from the app.
- The command line and agent flags stay as they were and are translated into a board. `--framing` gains `fit`, now the default for a page, so a page rendered without it no longer cuts widgets off. The reply names the widgets that had no room under `leftOut` ([ADR 1433](1433-agent-interface.md)). `--framing viewport` still draws the page at screen size.
- A change to a tile rebuilds the preview's page. On a map export the loaded map moves into the next preview, so only a change of recording, game folder or map graphics loads it again. The first preview shares the files and textures of a map already on screen ([ADR 1431](1431-desktop-memory-architecture.md)) and builds only its own scene.
