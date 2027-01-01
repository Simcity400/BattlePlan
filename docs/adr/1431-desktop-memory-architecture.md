# 1431. Who keeps a campaign alive

A map on a page, another in a popup and the same map in an export can all show different hours. If each kept a copy of the campaign, the cost of opening a popup would grow with the length of the war.

## Decision

Share the recording and the installed content. Keep the hour, camera and selection with the view that owns them. A view may keep what it needs for the next picture. It must let go when the campaign goes away. Bound retained work by space, never by the number of countries in a game.

One task owns the app state and the graphics card. Background work hands results to that task. A result for a campaign that has closed cannot take the place of one for the campaign now on screen.

On exit, close admission to new work. Stop openings, films, previews and battles. Give outstanding saves their chance to finish and report failures. Release the data folder lock last, so the next instance reads what this one wrote.

Make shaders, layouts and pipelines on a few threads of the graphics library's own. NVIDIA's driver commits working memory for every thread that ever makes one and gives none of it back: 16 threads had 208 MB, four had 121. How many are made at once does not matter. Use as many threads as the program has processors, four at most, and none with four processors or fewer, where everybody calls the driver directly. The thread that draws calls it directly everywhere, so that it never waits behind an opening. A single one would hold less, but a new user, whose shaders are all compiled at the first map, would wait twice as long for them. Bind groups, buffers and textures stay with their callers. They cost little there and are made in the middle of a picture.

## Measurement

Measure both private working set and commit, including peaks. Look before opening the recording, after Analytics, on the map and back on the page. A driver can keep committed memory after the app releases a resource. Measure that cost too. The [memory benchmark](../../tools/local/memory_bench.py) reads these limits.

```toml
[memory-benchmark]
library_private_ws_mib = 100
library_commit_mib = 180
analytics_idle_private_ws_mib = 220
analytics_idle_commit_mib = 300
analytics_play_private_ws_mib = 300
analytics_play_commit_mib = 350
after_map_private_ws_mib = 360
```

[Turn](../../pkg/app/turn/turn.blood) · [Closing](../../pkg/app/turn/closing.blood) · [Makers](../../vendor/bgpu/pkg/bgpu-hal/native/makers.c)
