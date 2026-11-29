import assert from 'node:assert/strict';
import test from 'node:test';
import { withNativePage } from '../../../tools/native-page.ts';

async function motionBrowser(url: string) {
  const { cdpSession } = await import(new URL('../../../tools/e2e/cdp.mjs', import.meta.url).href) as {
    cdpSession(url: string): Promise<{ send(method: string, params: Record<string, unknown>): Promise<unknown>; close(): void }>;
  };
  const cdp = await cdpSession(url);
  try {
    await cdp.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }] });
    return cdp;
  } catch (error) {
    cdp.close();
    throw error;
  }
}

test('bounded line playback reveals only proven geometry and matches cold pixels at each device scale', async () => {
  await withNativePage('bounded-line-pixels', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const results = await page.evaluate<{
      mode: string; dpr: number; first: number; moving: number; paused: number; last: number; backward: number;
      dot: boolean; joined: boolean; flat: boolean;
    }[]>('window.checkLinePlaybackPixels()');
    for (const result of results) {
      const { mode, dpr, first, moving, paused, last, backward, dot, joined, flat } = result;
      assert.ok(moving > 0, JSON.stringify(result));
      assert.deepEqual([first, paused, last, backward], [0, 0, 0, 0], `${mode} at DPR ${dpr}`);
      assert.deepEqual([dot, joined, flat], [true, mode === 'join', mode === 'step' || mode === 'hold'], JSON.stringify(result));
    }
  });
});

test('a line chart below one device pixel per hour keeps both recorded pictures', async () => {
  await withNativePage('bounded-line-pixel-threshold', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const results = await page.evaluate<{ dpr: number; plotWidth: number; between: number; last: number; interpolated: number }[]>(
      'window.checkLineThresholdPixels()',
    );
    assert.equal(results.length, 4);
    for (const result of results) {
      const expected = result.dpr * result.plotWidth >= 101;
      assert.equal(result.interpolated, Number(expected), JSON.stringify(result));
      assert.equal(result.between > 0, expected, JSON.stringify(result));
      assert.equal(result.last, 0, JSON.stringify(result));
    }
  });
});

test('a shared canvas resize keeps the late chart lines from a paused seek', async () => {
  await withNativePage('late-chart-tiles', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const results = await page.evaluate<{ dpr: number; direct: boolean; late: boolean; paused: number }[]>('window.checkLateChartTiles()');
    assert.equal(results.length, 8);
    for (const { dpr, direct, late, paused } of results) {
      const detail = `DPR ${dpr}, direct ${direct}`;
      assert.ok(late, `late lines offered at ${detail}`);
      assert.equal(paused, 0, `resized pixels match a cold render at ${detail}`);
    }
  });
});

test('remaining time-chart forms move and settle to cold pixels after pause, seek and backward step', async () => {
  await withNativePage('time-chart-shape-pixels', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const results = await page.evaluate<{
      form: string; dpr: number; first: number; moving: number; paused: number; last: number; backward: number; seek: number; hold: number;
    }[]>('window.checkRemainingChartPixels()');
    assert.equal(results.length, 24);
    for (const result of results) {
      const { form, dpr, first, moving, paused, last, backward, seek, hold } = result;
      assert.ok(moving > 0, JSON.stringify(result));
      assert.deepEqual([first, paused, last, backward, seek], [0, 0, 0, 0, 0], `${form} at DPR ${dpr}`);
      assert.equal(hold, 0, `${form} holds at DPR ${dpr}`);
    }
  });
});

test('bounded line painter keeps held lines above lower tips and paints translucent joins once', async () => {
  await withNativePage('bounded-line-paint-order', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const result = await page.evaluate('window.checkLinePainterPixels()');
    assert.ok(result.orderCold[0] > result.orderCold[1], JSON.stringify(result));
    assert.deepEqual(result.orderActual, result.orderCold);
    assert.equal(result.translucent, 0);
    assert.equal(result.verticalPixels, 0);
    assert.deepEqual(result.join, result.coldJoin);
  });
});

test('bounded line painter continues dashes in the cold direction', async () => {
  await withNativePage('bounded-line-dashes', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const result = await page.evaluate('window.checkLinePainterPixels()');
    assert.ok(result.coldDashes.some(Boolean) && result.coldDashes.some((visible: boolean) => !visible));
    assert.deepEqual(result.dashes, result.coldDashes, JSON.stringify(result));
  });
});

test('flow playback matches recorded endpoints, unchanged hours, pause and backward steps at each device scale', async () => {
  await withNativePage('flow-pixel-settle', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const results = await page.evaluate<{ dpr: number; moving: number; paused: number; exactFirst: number; unchanged: number; exactUnchanged: number; exactLast: number; backward: number; interpolated: boolean }[]>('window.checkFlowPixels()');
    for (const { dpr, moving, paused, exactFirst, unchanged, exactUnchanged, exactLast, backward, interpolated } of results) {
      assert.ok(interpolated && moving > 0, `no movement at DPR ${dpr}`);
      assert.deepEqual([paused, exactFirst, unchanged, exactUnchanged, exactLast, backward], [0, 0, 0, 0, 0, 0], `recorded pictures at DPR ${dpr}`);
    }
  });
});

test('timeline playback matches both recorded endpoints and the paused picture at each device scale', async () => {
  await withNativePage('timeline-pixel-settle', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const results = await page.evaluate<{ dpr: number; moving: number; paused: number; exactFirst: number; exactLast: number; interpolated: boolean }[]>('window.checkTimelinePixels()');
    for (const { dpr, moving, paused, exactFirst, exactLast, interpolated } of results) {
      assert.ok(interpolated && moving > 0, `no movement at DPR ${dpr}`);
      assert.deepEqual([paused, exactFirst, exactLast], [0, 0, 0], `recorded pictures at DPR ${dpr}`);
    }
  });
});

test('Production lines rows slide and playback settles to cold pixels on shared and dedicated canvases', async () => {
  await withNativePage('table-pixel-settle', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const results = await page.evaluate<{
      dpr: number; dedicated: boolean; moving: number; paused: number; exactFirst: number; exactLast: number;
      sought: number; interpolated: boolean; topBefore: number; topBetween: number;
    }[]>('window.checkTablePixels()');
    assert.equal(results.length, 8);
    for (const { dpr, dedicated, moving, paused, exactFirst, exactLast, sought, interpolated, topBefore, topBetween } of results) {
      const detail = `DPR ${dpr}, dedicated ${dedicated}`;
      assert.ok(interpolated && moving > 0, `no movement at ${detail}`);
      assert.ok(topBefore > 0, `the first recorded row has ink near the top at ${detail}`);
      assert.equal(topBetween, 0, `both rows have slid below that strip at ${detail}`);
      assert.deepEqual([paused, exactFirst, exactLast, sought], [0, 0, 0, 0], detail);
    }
  });
});

test('Scoreboard behind-number bars settle to cold pixels on shared and dedicated canvases', async () => {
  await withNativePage('table-bar-pixel-settle', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const results = await page.evaluate<{ dpr: number; dedicated: boolean; moving: number; paused: number; exactFirst: number; exactLast: number; sought: number; interpolated: boolean }[]>('window.checkTablePixels(true)');
    assert.equal(results.length, 8);
    for (const { dpr, dedicated, moving, paused, exactFirst, exactLast, sought, interpolated } of results) {
      const detail = `DPR ${dpr}, dedicated ${dedicated}`;
      assert.ok(interpolated && moving > 0, `no movement at ${detail}`);
      assert.deepEqual([paused, exactFirst, exactLast, sought], [0, 0, 0, 0], detail);
    }
  });
});

test('signed, net, split, win-rate and share bars and Trade tints settle to cold table pixels', async () => {
  await withNativePage('table-shape-pixel-settle', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const results = await page.evaluate<{
      shape: string; dpr: number; dedicated: boolean; moving: number; paused: number; exactFirst: number;
      exactLast: number; sought: number; interpolated: boolean;
    }[]>('window.checkTablePixels(false, true)');
    assert.equal(results.length, 12);
    for (const { shape, dpr, dedicated, moving, paused, exactFirst, exactLast, sought, interpolated } of results) {
      const detail = `${shape}, DPR ${dpr}, dedicated ${dedicated}`;
      assert.ok(interpolated && moving > 0, detail);
      assert.deepEqual([paused, exactFirst, exactLast, sought], [0, 0, 0, 0], detail);
    }
  });
});

test('breakdown parts, ring and mosaic move and match recorded endpoints, pauses and backward steps at each device scale', async () => {
  await withNativePage('breakdown-pixel-settle', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const results = await page.evaluate<{
      view: string; dpr: number; moving: number; paused: number; exactFirst: number; exactLast: number; backward: number; interpolated: boolean;
    }[]>('window.checkBreakdownPixels()');
    assert.equal(results.length, 12);
    for (const { view, dpr, moving, paused, exactFirst, exactLast, backward, interpolated } of results) {
      assert.ok(interpolated && moving > 0, `no movement for ${view} at DPR ${dpr}`);
      assert.deepEqual([exactFirst, paused, exactLast, backward], [0, 0, 0, 0], `${view} recorded pictures at DPR ${dpr}`);
    }
  });
});

test('heat lanes move between hours and settle to cold pixels at each device scale', async () => {
  await withNativePage('heat-lanes-pixel-settle', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const results = await page.evaluate<{ dpr: number; moving: number; paused: number; exactFirst: number; exactLast: number; backward: number; interpolated: boolean }[]>('window.checkHeatLanePixels()');
    for (const { dpr, moving, paused, exactFirst, exactLast, backward, interpolated } of results) {
      assert.ok(interpolated && moving > 0, `no movement at DPR ${dpr}`);
      assert.deepEqual([paused, exactFirst, exactLast, backward], [0, 0, 0, 0], `recorded pictures at DPR ${dpr}`);
    }
  });
});

test('a heat-lane pointer closes a replaced cell before the new reading installs', async () => {
  await withNativePage('heat-lanes-host-hover', '/ui/src/families/motionHost.dom.fixture.tsx', async page => {
    const cdp = await motionBrowser(page.page);
    try {
      const point = await page.evaluate<{ x: number; y: number }>('window.mountHostedHeatLaneHover()');
      await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
      assert.deepEqual(await page.evaluate('window.checkHostedHeatLaneHover()'), { before: true, behind: 100, closed: true, after: true });
    } finally {
      cdp.close();
    }
  });
});

test('a historical heat-lane tooltip stays open as the same run extends', async () => {
  await withNativePage('heat-lanes-host-history-hover', '/ui/src/families/motionHost.dom.fixture.tsx', async page => {
    const cdp = await motionBrowser(page.page);
    try {
      const point = await page.evaluate<{ x: number; y: number }>('window.mountHostedHeatLaneHover(true)');
      await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
      assert.deepEqual(await page.evaluate('window.checkHostedHeatLaneHistory()'), { behind: 100, installed: true, stillOpen: true, closed: 0 });
    } finally {
      cdp.close();
    }
  });
});

test('bars settle to the same pixels as a cold draw after worker playback', async () => {
  await withNativePage('ordered-bars-pixel-settle', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    for (const form of [true, 'target-markers', 'ordered-segments', 'ordered-readout', 'share', 'two-sided', 'stacked', 'net']) {
      const { results, tinyEndpoints, histories, afterScroll, afterResize, afterTick, afterRefusal } = await page.evaluate<{
        results: { dpr: number; moving: number; paused: number }[];
        tinyEndpoints: { dpr: number; first: number; last: number }[];
        histories: { revoked: boolean; history: string; difference: number }[];
        afterScroll: number; afterResize: number; afterTick: number; afterRefusal: number;
      }>(`window.checkSettledPixels(${JSON.stringify(form)})`);
      for (const result of results) {
        const detail = `DPR ${result.dpr}, form ${form}`;
        assert.ok(result.moving > 0, `no movement at ${detail}`);
        assert.equal(result.paused, 0, `paused picture differs at ${detail}`);
      }
      if (form !== true) assert.equal(tinyEndpoints.length, 8);
      for (const { dpr, first, last } of tinyEndpoints) assert.deepEqual([first, last], [0, 0], `${form} endpoints at DPR ${dpr}`);
      for (const sample of histories) assert.equal(sample.difference, 0, `${sample.history} with endpoint refusal ${sample.revoked}`);
      assert.equal(afterScroll, 0, 'layout must not copy other pixels into the owned slot');
      assert.equal(afterResize, 0, 'the worker redraws owned pixels as the resized geometry takes effect');
      assert.equal(afterTick, 0, 'the next tick at the same clock hour draws identical pixels');
      assert.equal(afterRefusal, 0, 'a proven unavailable hour matches its recorded cold picture');
    }
  });
});

test('the bars race restarts at the recorded picture on a mid-stretch seek or pause and resume', async () => {
  await withNativePage('ranked-bars-pixel-motion', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const results = await page.evaluate<{
      dpr: number; reset: string; moved: number; exact: number; still: number; restart: number; fractional: number; name: number; arrival: number;
    }[]>('window.checkRankedBarsPixels()');
    assert.equal(results.length, 8);
    for (const result of results) {
      assert.ok(result.moved > 0, `DPR ${result.dpr}`);
      assert.deepEqual([result.exact, result.still, result.restart, result.fractional, result.arrival],
        [0, 0, 0, 0, 0], `${result.reset} at DPR ${result.dpr}`);
      assert.equal(result.name, 0, `a colliding overscan name keeps the same visible abbreviation after ${result.reset} at DPR ${result.dpr}`);
    }
  });
});

test('meters settle to the same pixels as a cold draw after worker playback', async () => {
  await withNativePage('meter-pixel-settle', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const results = await page.evaluate<{ mode: string; dpr: number; moving: number; first: number; last: number; paused: number }[]>('window.checkMeterSettledPixels()');
    for (const { mode, dpr, moving, first, last, paused } of results) {
      assert.ok(moving > 0, `no meter movement in ${mode} at DPR ${dpr}`);
      assert.deepEqual([first, last, paused], [0, 0, 0], `${mode} endpoints and pause at DPR ${dpr}`);
    }
  });
});

test('heat matrix colours move between readings and settle at every device pixel ratio', async () => {
  await withNativePage('heat-matrix-pixel-settle', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const results = await page.evaluate<{ mark: string; dpr: number; moving: number; paused: number; pausedDraws: number; first: number; last: number }[]>('window.checkMatrixSettledPixels()');
    assert.equal(results.length, 16);
    for (const result of results) {
      const detail = `${result.mark} at DPR ${result.dpr}`;
      assert.ok(result.moving > 0, `no matrix colour movement at ${detail}`);
      assert.equal(result.paused, 0, `paused matrix picture differs at ${detail}`);
      assert.equal(result.pausedDraws, 0, `worker playback repainted while paused at ${detail}`);
      assert.equal(result.first, 0, `matrix first endpoint differs at ${detail}`);
      assert.equal(result.last, 0, `matrix last endpoint differs at ${detail}`);
    }
  });
});

test('a moving target clears the recorded readout until the plot widens at the next hour', async () => {
  await withNativePage('target-bars-readout-clearance', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    type Edges = { barRight: number; readoutLeft: number };
    const { first, samples, last, firstDifference, lastDifference } = await page.evaluate<{
      first: Edges; samples: (Edges & { fraction: number; readoutDifference: number })[]; last: Edges; firstDifference: number; lastDifference: number;
    }>('window.checkReadoutClearance()');
    assert.ok(first.barRight > 0 && first.readoutLeft < 490 && last.readoutLeft < 490);
    assert.ok(last.barRight > first.readoutLeft, 'the next bar reaches into the previous readout column');
    assert.deepEqual([firstDifference, lastDifference], [0, 0], 'both recorded endpoints match cold draws');
    let previous = first.barRight;
    for (const { fraction, barRight, readoutLeft, readoutDifference } of samples) {
      assert.equal(readoutLeft, first.readoutLeft, `held readout at ${fraction}`);
      assert.ok(barRight > previous && barRight < readoutLeft, `bar ${barRight}, readout ${readoutLeft} at ${fraction}`);
      assert.equal(readoutDifference, 0, `recorded readout pixels at ${fraction}`);
      previous = barRight;
    }
  });
});

test('an ordered split confines a subpixel hatched tail to its painted edge', async () => {
  await withNativePage('ordered-segment-hatch-edge', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const samples = await page.evaluate<{ dpr: number; moving: boolean; inside: number; outside: number }[]>('window.checkSubpixelHatchTail()');
    for (const { dpr, moving, inside, outside } of samples) {
      const at = `${moving ? 'moving' : 'cold'} split at DPR ${dpr}`;
      assert.ok(inside > 0, `the hatch is visible inside the ${at}`);
      assert.equal(outside, 0, `background just beyond the ${at}`);
    }
  });
});

test('a stacked-pair outline stays inside its interpolated width', async () => {
  await withNativePage('stacked-pair-outline', '/ui/src/families/motionPixels.dom.fixture.ts', async page => {
    const samples = await page.evaluate<{ dpr: number; zero: number; inside: number; outside: number }[]>('window.checkStackedPairOutline()');
    for (const { dpr, zero, inside, outside } of samples) {
      assert.equal(zero, 0, `zero width at DPR ${dpr}`);
      assert.ok(inside > 0, `one-pixel outline at DPR ${dpr}`);
      assert.equal(outside, 0, `beyond the outline at DPR ${dpr}`);
    }
  });
});

test('the shared host shows a proven refusal and reveals the held recorded bar after it expires', async () => {
  await withNativePage('ordered-bars-host-refusal', '/ui/src/families/motionHost.dom.fixture.tsx', async page => {
    const cdp = await motionBrowser(page.page);
    try {
      const result = await page.evaluate('window.checkHostedRefusal()');
      assert.deepEqual(result, { through: 100, painted: 100, rebound: true, resumed: true });
    } finally { cdp.close(); }
  });
});

test('a stationary pointer loses its tooltip on a painted row swap and recovers on installation', async () => {
  await withNativePage('ordered-bars-host-hover', '/ui/src/families/motionHost.dom.fixture.tsx', async page => {
    const cdp = await motionBrowser(page.page);
    try {
      const point = await page.evaluate<{ x: number; y: number }>('window.mountHostedHover()');
      await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
      const result = await page.evaluate<{ before: string; behind: number; closed: boolean; replaced: boolean; after: string; installed: number }>('window.checkHostedHover()');
      assert.equal(result.before, 'GER');
      assert.equal(result.behind, 100);
      assert.equal(result.closed, true, 'the Germany tooltip closes before the newer rows install');
      assert.equal(result.installed, 101);
      assert.equal(result.replaced, true, 'the same pointer opens the new row tooltip with its recorded value');
      assert.equal(result.after, 'FRA');
    } finally { cdp.close(); }
  });
});

test('Production lines slides without a React commit until the painted hover target changes', async () => {
  await withNativePage('table-host-motion', '/ui/src/families/motionHost.dom.fixture.tsx', async page => {
    const cdp = await motionBrowser(page.page);
    try {
      const point = await page.evaluate<{ x: number; y: number }>('window.mountHostedTableHover()');
      await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
      assert.deepEqual(await page.evaluate('window.checkHostedTableMotion()'), {
        commits: 0, installReads: 0, held: true, followed: true, behind: 100, closed: true, replaced: true,
      });
    } finally { cdp.close(); }
  });
});

test('Scoreboard hover follows the painted row and keeps the recorded figure during a slide', async () => {
  await withNativePage('table-bar-host-motion', '/ui/src/families/motionHost.dom.fixture.tsx', async page => {
    const cdp = await motionBrowser(page.page);
    try {
      const point = await page.evaluate<{ x: number; y: number }>('window.mountHostedTableHover(true)');
      await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
      assert.deepEqual(await page.evaluate('window.checkHostedTableMotion(true)'), {
        commits: 0, installReads: 0, held: true, followed: true, behind: 100, closed: true, replaced: true,
      });
    } finally { cdp.close(); }
  });
});

test('a stationary line-chart pointer follows the moving time axis and reads the recorded value', async () => {
  await withNativePage('bounded-line-host-hover', '/ui/src/families/motionHost.dom.fixture.tsx', async page => {
    const cdp = await motionBrowser(page.page);
    try {
      const point = await page.evaluate<{ x: number; y: number }>('window.mountHostedLineHover()');
      await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
      assert.deepEqual(await page.evaluate('window.checkHostedLineHover()'), {
        moved: true, reading: '50', key: 'plot:100', through: 100, nextShown: false,
      });
    } finally { cdp.close(); }
  });
});

test('a stationary timeline pointer refreshes the dated tooltip in place while it stays on the same span', async () => {
  await withNativePage('timeline-host-hover', '/ui/src/families/motionHost.dom.fixture.tsx', async page => {
    const cdp = await motionBrowser(page.page);
    try {
      const [point] = await page.evaluate<{ x: number; y: number }[]>('window.mountHostedTimelineHover()');
      await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
      assert.deepEqual(await page.evaluate('window.checkHostedTimelineHover()'), { closed: 0, hours: [101, 102, 103] });
    } finally { cdp.close(); }
  });
});

test('a breakdown tooltip follows recorded values while its shape moves during playback', async () => {
  await withNativePage('breakdown-host-hover', '/ui/src/families/motionHost.dom.fixture.tsx', async page => {
    const cdp = await motionBrowser(page.page);
    try {
      const point = await page.evaluate<{ x: number; y: number }>('window.mountHostedBreakdownHover()');
      await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
      assert.deepEqual(await page.evaluate('window.checkHostedBreakdownHover()'), { midpoint: true, next: true });
    } finally { cdp.close(); }
  });
});

test('a stationary timeline tooltip survives a distinct reading before the page installs it', async () => {
  await withNativePage('timeline-host-distinct-reading-hover', '/ui/src/families/motionHost.dom.fixture.tsx', async page => {
    const cdp = await motionBrowser(page.page);
    try {
      const [point] = await page.evaluate<{ x: number; y: number }[]>('window.mountHostedTimelineHover()');
      await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
      assert.deepEqual(await page.evaluate('window.checkTimelineHoverAcrossReadings()'), { behind: 100, held: true, refreshed: true, closed: 0 });
    } finally { cdp.close(); }
  });
});

test('moving to another timeline row clears the old tooltip while the replacement is pending', async () => {
  await withNativePage('timeline-host-pending-hover', '/ui/src/families/motionHost.dom.fixture.tsx', async page => {
    const cdp = await motionBrowser(page.page);
    try {
      const [first, second] = await page.evaluate<{ x: number; y: number }[]>('window.mountHostedTimelineHover(true)');
      await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...first });
      await page.evaluate('window.pauseTimelineHoverReplacement()');
      await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...second });
      assert.deepEqual(await page.evaluate('window.checkTimelineHoverReplacement()'), { pending: true, closed: true, replaced: true });
    } finally { cdp.close(); }
  });
});

test('the shared flow tooltip keeps its recorded value until the next reading installs', async () => {
  await withNativePage('flow-host-hover', '/ui/src/families/motionHost.dom.fixture.tsx', async page => {
    const cdp = await motionBrowser(page.page);
    try {
      const point = await page.evaluate<{ x: number; y: number }>('window.mountHostedFlowHover()');
      await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
      assert.deepEqual(await page.evaluate('window.checkHostedFlowHover()'), { during: '30 per day', after: '90 per day' });
    } finally { cdp.close(); }
  });
});

test('a time chart in a detail window moves between recorded hours on the solid backdrop releases its lane widget and strip registration while scrolled away and reinstalls when back', async () => {
  await withNativePage('detail-window-line-motion', '/ui/src/families/motionHost.dom.fixture.tsx', async page => {
    const cdp = await motionBrowser(page.page);
    try {
      const result = await page.evaluate<{
        installed: boolean; inDetail: boolean; presented: string | null; shared: boolean; moving: number; released: boolean; reinstalled: boolean; stripsWhileAway: number; stripsBack: number;
      }>('window.checkDetailWindowLineMotion()');
      assert.deepEqual({ ...result, moving: result.moving > 1 },
        { installed: true, inDetail: true, presented: '1', shared: false, moving: true, released: true, reinstalled: true, stripsWhileAway: 0, stripsBack: 1 }, JSON.stringify(result));
    } finally { cdp.close(); }
  });
});
