# 1444. Measure until the picture is complete

A window can appear while the map is still empty. A frame counter can count the same picture twice. Neither tells us when the player saw the answer.

## Decision

Measure an optimised build in a real window. Start at the input and end at the complete picture for that hour. On a page this means every visible widget, including names and pictures. On the map it means every requested layer. Count late, missing and wrong-hour pictures.

Start with an empty app data folder and a recording without prepared answers. A cache hit can hide work that every new player pays for. Open a replay, visit each page twice, enter the map, zoom and pan, play at top speed while moving the camera, drag the timeline, open details and return to a page. Include a campaign of at least twenty years. Run with the available processors and with four threads.

The targets are half a second from launch to the complete map, 16 ms for a click and 50 ms on the map. During motion, aim for every picture under 8 ms and 95 in 100 under 4 ms. A wrong hour fails at any speed.

A page change goes straight to the new page. Keep motion short and let the next input through. A fade that hides the content counts towards the wait. An animation that continues after the content is final has its own end time.

## Checks

The [journey](../../tools/blood/journey.py) takes its steps from [the script](../../e2e/journey/steps.json). Its timings and pictures let a reader check the wait. A missing recording or device leaves that measurement open.

The [baseline check](../../tools/check-desktop-perf.py) compares individual operations and memory against the [committed figures](../../perf/desktop-baseline.toml) on the [same pages](../../perf/desktop-pages.json). Keep the recording and conditions with the figures. Record the reason for raising a baseline and have a maintainer agree to the trade. The complete journey still matters when every operation is fast on its own.
