# 1444. Measure until the picture is complete

A window can appear while the map is still empty. A frame counter can count the same picture twice. Neither tells us when the player saw the answer.

## Decision

Measure an optimised build in a real window. Start at the input and end at the complete picture for that hour. On a page this means every visible widget, including names and pictures. On the map it means every requested layer. Count late, missing and wrong-hour pictures.

Start with an empty app data folder and a recording without prepared answers. A cache hit can hide work that every new player pays for. Open a replay, visit each page twice, including a page the player built, enter the map, zoom and pan, play at top speed while moving the camera, drag the timeline, open details and return to a page. Include a campaign of at least twenty years. Run with the available processors and with four threads.

Aim for half a second from launch to the complete map, 16 ms for a click and 50 ms for a map request. A wrong hour fails at any speed.

Target 60 pictures a second on every supported computer, including during a first visit to a page, playback at any speed, timeline dragging, panning and zooming. At 60 Hz each picture has 16.6 ms from input to display. Count every missed refresh. On a faster display use its refresh interval.

On the reference machine, measure the drawing thread with both 16 and four threads available. The targets per picture are a median of 1.5 ms, a 95th percentile of 2 ms and a maximum of 4 ms. Report these costs separately from the displayed frame rate.

A page change goes straight to the new page. Keep motion short and let the next input through. A fade that hides the content counts towards the wait. An animation that continues after the content is final has its own end time.

## Checks

The [journey](../../tools/blood/journey.py) takes its steps from [the script](../../e2e/journey/steps.json). Its timings and pictures let a reader check the wait. A missing recording or device leaves that measurement open.

The [baseline check](../../tools/check-desktop-perf.py) compares individual operations and memory against the [committed figures](../../perf/desktop-baseline.toml) on the [same pages](../../perf/desktop-pages.json). Keep the recording and conditions with the figures. Record the reason for raising a baseline and have a maintainer agree to the trade. The complete journey still matters when every operation is fast on its own.
