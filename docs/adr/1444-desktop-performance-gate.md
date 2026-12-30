# 1444. Measure until the picture is complete

A window can appear while the map is still empty. A frame counter can count the same picture twice. Neither tells us when the player saw the answer.

## Decision

Measure an optimised build in a real window. Start at the input and end at the complete picture for that hour. On a page this means every visible widget, including names and pictures. On the map it means every requested layer. Count late, missing and wrong-hour pictures.

Measure first launch with an empty app data folder separately from everyday startup with a populated folder. Aim for half a second from launch to the complete map. Open a replay, visit each page twice, including a page the player built, enter the map, zoom and pan, play at top speed while moving the camera, drag the timeline, open details and return to a page.

A click, a jump or the end of a drag should show the complete result on the next refresh. A wrong hour fails at any speed. During playback and dragging, check the hour and the completeness of every picture.

Target 60 pictures a second on every supported computer, including during a first visit to a page, playback at any speed, timeline dragging, panning and zooming. At 60 Hz each picture has 16.6 ms from input to display. Count every missed refresh. On a faster display use its refresh interval.

Measure rendering speed again with display pacing disabled. On the reference machine, run a short campaign and a 22-year campaign with 16 threads and with four. For zoom, pan, playback and dragging, report the average frame rate, the rate over the slowest 1% of frames and the longest frame in milliseconds. Calculate each rate from the mean frame duration in that group. Report drawing thread and graphics completion times separately. The target for 240 Hz is at most 4.17 ms per frame.

A page change goes straight to the new page. Keep motion short and let the next input through. A fade that hides the content counts towards the wait. An animation that continues after the content is final has its own end time.

## Checks

The [journey](../../tools/blood/journey.py) takes its steps from [the script](../../e2e/journey/steps.json). Its timings and pictures let a reader check the wait. A missing recording or device leaves that measurement open.

The [baseline check](../../tools/check-desktop-perf.py) compares individual operations and memory against the [committed figures](../../perf/desktop-baseline.toml) on the [same pages](../../perf/desktop-pages.json). Keep the recording and conditions with the figures. Record the reason for raising a baseline and have a maintainer agree to the trade. The complete journey still matters when every operation is fast on its own.
