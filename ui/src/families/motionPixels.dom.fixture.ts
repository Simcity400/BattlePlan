import { readableColour } from '../charts/palette.ts';
import { datedPanel, datedRecord } from '../dashboard/follow/messages.fixture.ts';
import type { Refusal } from '../dashboard/follow/page.ts';
import { drawSplitBar } from '../draw/kit.ts';
import { Lane, type LaneHost, type Presented } from '../draw/lane.ts';
import { cropSurfaces } from '../draw/laneDispatch.ts';
import { parseColor } from '../shell/appearance/color.ts';
import { DEFAULT_SEEDS, deriveColors } from '../shell/appearance/themes.ts';
import { defaultArtFrame, readyArt } from './art/types.ts';
import { barsLane, type FamilyBarsBinding } from './bars/laneView.ts';
import { layoutFamilyBars } from './bars/layout.ts';
import type { BarsModel } from './bars/model.ts';
import { drawFamilyBars } from './bars/painter.ts';
import { breakdownLane, type FamilyBreakdownBinding } from './breakdown/laneView.ts';
import type { BreakdownModel } from './breakdown/model.ts';
import type { BreakdownViewMode } from './breakdown/options.ts';
import type { BarsPlaybackForm, FamilyTheme } from './contract.ts';
import { heatLanesLane, type FamilyHeatLanesBinding } from './heat/lanesLaneView.ts';
import type { HeatLanesModel, HeatLanesProjection } from './heat/lanesModel.ts';
import { heatMatrixLane, type FamilyHeatMatrixBinding } from './heat/matrixLaneView.ts';
import type { HeatMatrixModel, MatrixCell } from './heat/matrixModel.ts';
import { meterLane, type FamilyMeterBinding } from './meter/laneView.ts';
import type { MeterModel } from './meter/model.ts';
import { createLaneView } from './laneRuntime.ts';
import { registerFamilyProjection } from './registry.ts';
import { timelineLane, type FamilyTimelineBinding } from './timeline/laneView.ts';
import { timelineModel } from './timeline/helpers.ts';
import { productionLinesProjection } from '../widgets/production-lines/productionLinesProjection.ts';
import { scoreboardProjection } from '../widgets/scoreboard/scoreboardProjection.ts';
import { tableLane, type FamilyTableBinding } from './table/laneView.ts';
import { productionMotionPanel, productionMotionReading, productionMotionSettings } from './table/productionMotion.fixture.ts';
import { MEDIA_ROW_HEIGHT } from './table/settings.ts';
import { scoreEnd, scoreStart, scoreboardMotionOptions, scoreboardMotionPanel, scoreboardMotionSettings } from './table/scoreMotion.fixture.ts';
import { shapeMotionProjection, shapeMotionSettings, TABLE_SHAPES, type TableShapeCase } from './table/shapeMotion.fixture.ts';
import { knownValue } from './value.ts';
import { flowLane, type FamilyFlowBinding } from './flow/laneView.ts';
import { flowIdentitySnapshot, flowReply } from './flow/motion.fixture.ts';
import { tradeFlowProjection } from '../widgets/trade-flows/tradeFlowsProjection.ts';
import type { TimeChartBinding } from './time-chart/declaration.ts';
import { timeChartLane } from './time-chart/laneView.ts';
import { layoutTimeChart } from './time-chart/layout.ts';
import { drawTimeChart } from './time-chart/painter.ts';
import { chartMotionForms, motionChart, motionLine, playbackLineFrame, shapeMotionChart } from './time-chart/playback.fixture.ts';

const colours = deriveColors(DEFAULT_SEEDS.dark);
const theme: FamilyTheme = {
  surface: colours.surface, raised: colours.raised, dark: true, text: colours.text, muted: colours.muted,
  line: colours.border, lineSoft: colours.border, accent: colours.accent, blue: colours.accent, red: colours.error,
  shortage: colours.error, amber: colours.warning, green: colours.positive, grey: colours.muted, hatch: colours.muted,
  hatchEdge: colours.border, font: 'Segoe UI, sans-serif', fontSize: { small: 11, body: 12 }, lineWidth: 1, hatchSpacing: 6,
};

function rig(kind: string, dpr: number, values: (number | undefined)[] = [30, 150], family: 'bars' | 'heat-lanes' | 'heat-matrix' | 'meters' | 'timeline' | 'flow' | 'breakdown' | 'table' | 'time-chart' = 'bars',
  config: BreakdownViewMode | { dedicated?: boolean; cold?: boolean; width?: number; scrollTop?: number; behind?: boolean; shape?: TableShapeCase; bitmapFallback?: boolean } = 'parts') {
  const table = typeof config === 'string' ? undefined : config;
  const breakdown = typeof config === 'string' ? config : 'parts';
  let now = 1000;
  let serial = 0;
  let seek = 1;
  let presented: Presented<ImageBitmap> | undefined;
  const queued: (() => void)[] = [];
  const served: Parameters<NonNullable<LaneHost<ImageBitmap>['served']>>[0][] = [];
  const view = family === 'meters' ? createLaneView(meterLane, () => {})
    : family === 'timeline' ? createLaneView(timelineLane, () => {})
    : family === 'table' ? createLaneView(tableLane, () => {})
    : family === 'breakdown' ? createLaneView(breakdownLane, () => {})
    : family === 'heat-lanes' ? createLaneView(heatLanesLane, () => {})
    : family === 'heat-matrix' ? createLaneView(heatMatrixLane, () => {})
    : family === 'time-chart' ? createLaneView(timeChartLane, () => {})
    : family === 'flow' ? createLaneView(flowLane, () => {}) : createLaneView(barsLane, () => {});
  let playbackDraws = 0;
  const lane = new Lane<ImageBitmap>({
    lane: 0, lanes: 1, views: () => view,
    crop: table?.bitmapFallback ? cropSurfaces : async () => [],
    present: picture => { presented = picture; }, release() {},
    served(reply) {
      if (family === 'timeline' || family === 'flow' || family === 'breakdown' || family === 'heat-lanes' || family === 'table' || family === 'time-chart') served.push(reply);
      if (reply.motionDiagnostics) playbackDraws += reply.changed + reply.motionDiagnostics.recorded;
    },
    fail: reason => { throw new Error(reason); }, later: draw => queued.push(draw), clock: () => now,
  });
  const canvas = new OffscreenCanvas(1, 1);
  if (!table?.dedicated) lane.setLaneSurface(canvas, true);
  lane.follow(1, 'panel', 'p');
  lane.bindRoute(1, 1, 9, 1, 0);
  const width = table?.width ?? 481;
  const binding = { kind, view: 'main', options: {}, sources: { main: 1 }, scrollTop: 0, width, height: 235, theme };
  if (family === 'flow') lane.payloads({ type: 'payloads', put: [[1, flowIdentitySnapshot('flow-pixels')]] });
  if (table?.behind) lane.payloads({ type: 'payloads', put: [[2, flowIdentitySnapshot('scoreboard-pixels')]] });
  lane.mount(1, [1], family, family === 'timeline'
    ? { ...binding, family, expanded: {}, pauseFlush: 0, selectedKey: null, focusedKey: null } satisfies FamilyTimelineBinding
    : family === 'heat-matrix'
      ? { ...binding, family, scrollLeft: 0 } satisfies FamilyHeatMatrixBinding
      : family === 'table'
        ? { ...binding, family, view: 'default', scrollLeft: table?.behind || table?.shape ? 0 : 80, scrollTop: table?.scrollTop ?? 0,
          settings: table?.shape ? shapeMotionSettings() : table?.behind ? scoreboardMotionSettings() : productionMotionSettings(),
          options: table?.shape ? { shape: table.shape, cold: table.cold }
            : table?.behind ? scoreboardMotionOptions(!table.cold) : { country: 'GER', playEfficiency: !table?.cold },
          ...(table?.behind ? { revisions: { identitySnapshot: 2 } } : {}),
        } satisfies FamilyTableBinding
      : family === 'meters'
        ? { ...binding, family } satisfies FamilyMeterBinding
      : family === 'flow'
        ? { ...binding, family, identitySnapshot: flowIdentitySnapshot('flow-pixels'), revisions: { identitySnapshot: 1 } } satisfies FamilyFlowBinding
      : family === 'breakdown'
        ? { ...binding, family, options: { view: breakdown, namesInRing: true }, expanded: {} } satisfies FamilyBreakdownBinding
      : family === 'heat-lanes'
        ? { ...binding, family } satisfies FamilyHeatLanesBinding
        : family === 'time-chart'
          ? { ...binding, family, extent: [0, 110] } satisfies TimeChartBinding
        : { ...binding, family } satisfies FamilyBarsBinding);
  lane.bind(1, { generation: 1, pin: null, offset: 0, surfaces: [{ width, height: 235, dpr }] });
  const layout = (laneWidth = width + 9, scrollLeft = 0, slotX = 3, visible = true) => {
    const x = table ? Math.round(slotX * dpr) / dpr : slotX;
    const by = table ? Math.round(2 * dpr) / dpr : 2;
    lane.setLaneSlots({
      width: laneWidth, height: 250, dpr, scrollLeft, scrollTop: 0, clipPathFallback: false, surfaceColor: theme.surface, cornerRadius: 9,
      slots: [{ widget: 1, x, y: 4, w: width, h: 235, bx: x, by, bw: width, bh: 238, visible }],
    });
  };
  if (table?.dedicated) lane.setCanvas(1, canvas, true);
  else layout();
  const tableReadings = () => {
    if (table?.shape) {
      lane.receive('panels', datedPanel(1, 100, {}, seek, 9));
      lane.receive('panels', datedPanel(1, 101, { end: true, singleRateSide: table.shape === 'rate' }, seek, 9));
      return;
    }
    if (table?.behind) {
      lane.receive('panels', scoreboardMotionPanel(1, 100, seek, 9, scoreStart));
      lane.receive('panels', scoreboardMotionPanel(1, 101, seek, 9, scoreEnd));
      return;
    }
    lane.receive('panels', productionMotionPanel(1, 100, seek, 9));
    lane.receive('follow', productionMotionReading(100, seek, 9, [20, 60], true));
    lane.receive('panels', datedPanel(1, 101, undefined, seek, 9));
    lane.receive('follow', productionMotionReading(101, seek, 9, [80, 10]));
  };
  const panelReadings = () => {
    for (const [i, value] of values.entries()) {
      lane.receive('panels', datedPanel(1, 100 + i, family === 'flow' && value !== undefined ? flowReply(value) : value, seek));
    }
  };
  if (family === 'table') tableReadings();
  else panelReadings();
  const request = async (now: number, speed = 0, acknowledge = false, refused: Refusal[] = []) => {
    const installed = acknowledge ? (presented?.entries ?? []).map(({ id, widget, binding }) => ({ id, widget, binding })) : [];
    lane.frame({ type: 'frame', serial: ++serial, now, target: now, exact: true, seek, speed, installed, refused, inspect: [] });
    for (let i = 0; i < 12; i++) await Promise.resolve();
  };
  const clock = (playing: boolean, position = 100, speed = playing ? 1 : 0, startPosition?: number) => lane.setClock({
    playing, speed, anchorPosition: position, anchorTimeMs: performance.timeOrigin + now, seek, exactHour: Math.floor(position),
    ...(startPosition !== undefined ? { startPosition } : {}),
    ...(family !== 'bars' ? { diagnostics: true } : {}),
  });
  const step = (elapsed = 200) => {
    now += elapsed;
    for (const draw of queued.splice(0)) draw();
  };
  return {
    request, clock, step, layout, served,
    pixels: (x = 0, y = 0, w = canvas.width, h = canvas.height) => canvas.getContext('2d')!.getImageData(x, y, w, h).data,
    later: () => lane.receive('panels', datedPanel(1, 104, 185)),
    supply: (statics: unknown) => lane.supply(1, { statics }),
    revoke: () => lane.receive('panels', datedRecord(1, 101, 0, 'Withdrawn')),
    lastEntry: () => presented?.entries.at(-1),
    playbackDraws: () => playbackDraws,
    seekTable() { lane.bindRoute(1, 1, 9, ++seek, 0); tableReadings(); },
    seekChart() { lane.bindRoute(1, 1, 9, ++seek, 0); panelReadings(); },
    seekBars(hour: number) {
      lane.bindRoute(1, 1, 9, ++seek, 0);
      lane.receive('panels', datedPanel(1, hour, values[0], seek, 9));
      for (let i = hour - 100 + 1; i < values.length; i++) lane.receive('panels', datedPanel(1, 100 + i, values[i], seek, 9));
    },
  };
}

function changedBytes(a: Uint8ClampedArray, b: Uint8ClampedArray): number {
  let changed = 0;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) changed++;
  return changed;
}

async function checkRankedBarsPixels() {
  const kind = 'ranked-bars-pixel-motion';
  registerFamilyProjection({
    family: 'bars', kind, singleValueBars: () => true,
    project(view): BarsModel {
      const later = Number(view.panel('main')) > 100;
      const row = (key: string, label: string, value: number, color = theme.blue) => ({
        kind: 'data' as const, key, label: knownValue(label), color, numeric: value, value: { value: knownValue(value) },
      });
      const alpha = row('alpha', 'Alpha', later ? 40 : 100);
      const beta = row('beta', 'Beta', later ? 150 : 30, theme.red);
      const prefix = 'Expeditionary Battalion of the Republic of the Long Mountains';
      const rows = [
        row('visible', `${prefix} North`, 8),
        ...(later ? [beta, alpha] : [alpha, beta]),
        ...Array.from({ length: 7 }, (_, i) => row(`spare-${i}`, `Spare ${i}`, 4)),
        row('overscan', `${prefix} South`, 3),
      ];
      return { form: 'ordered', hour: view.hour, scaleMax: 200, rowHeight: 24, rows };
    },
  }, 'main');
  const values = Array.from({ length: 25 }, (_, i) => i === 0 ? 30 : i === 24 ? 150 : undefined);
  const results = [];
  for (const dpr of [1, 1.25, 1.5, 2]) {
    const namePixels = (scene: ReturnType<typeof rig>) =>
      scene.pixels(Math.floor(12 * dpr), Math.floor(10 * dpr), Math.ceil(201 * dpr), Math.ceil(22 * dpr));
    const cold = rig(kind, dpr, values);
    await cold.request(112);
    const first = cold.pixels();
    const firstName = namePixels(cold);
    await cold.request(124);
    const last = cold.pixels();
    const played = rig(kind, dpr, values);
    played.clock(true, 100, 1, 100);
    await played.request(100, 1);
    played.step(0);
    played.step(1000);
    const firstFraction = played.pixels();
    played.step(11000);
    const midpoint = played.pixels();
    for (const reset of ['pause', 'seek'] as const) {
      const resumed = reset === 'pause' ? played : rig(kind, dpr, values);
      if (reset === 'seek') resumed.seekBars(112);
      resumed.clock(false, 112);
      await resumed.request(112);
      resumed.step(0);
      const exact = changedBytes(first, resumed.pixels());
      resumed.step(1000);
      const still = changedBytes(first, resumed.pixels());
      resumed.clock(true, 112, 1, 112);
      await resumed.request(112, 1);
      resumed.step(0);
      const restart = changedBytes(first, resumed.pixels());
      resumed.step(500);
      const fractional = changedBytes(firstFraction, resumed.pixels());
      const name = changedBytes(firstName, namePixels(resumed));
      resumed.step(11500);
      results.push({ dpr, reset, moved: changedBytes(first, midpoint), exact, still, restart, fractional, name,
        arrival: changedBytes(last, resumed.pixels()) });
    }
  }
  return results;
}

(window as unknown as { checkRankedBarsPixels: typeof checkRankedBarsPixels }).checkRankedBarsPixels = checkRankedBarsPixels;

const matrixMarks = {
  fill: [{ kind: 'value', color: '#000000', text: '100' }, { kind: 'value', color: '#ffffff', text: '101' }],
  alpha: [{ kind: 'value', color: 'rgba(230, 100, 20, 0.25)' }, { kind: 'value', color: 'rgba(30, 100, 230, 0.75)' }],
  square: [{ kind: 'value', mark: 'square', color: '#000000' }, { kind: 'value', mark: 'square', color: '#ffffff' }],
  ring: [{ kind: 'value', mark: 'ring', fraction: 0.2, color: '#aaccee' }, { kind: 'value', mark: 'ring', fraction: 0.8, color: '#aaccee' }],
} satisfies Record<string, readonly [MatrixCell, MatrixCell]>;
const matrixKind = (mark: string) => `heat-matrix-pixel-motion-${mark}`;
for (const [mark, [first, last]] of Object.entries(matrixMarks)) {
  registerFamilyProjection({
    family: 'heat-matrix', kind: matrixKind(mark), playback: () => true,
    project(view): HeatMatrixModel {
      return {
        hour: view.hour,
        rows: [{ id: 'A', label: 'Alpha' }],
        columns: [{ id: 'B', label: 'Beta' }],
        cells: { present: new Map([[0, Number(view.panel('main')) === 100 ? first : last]]), absent: { kind: 'empty' } },
      };
    },
  }, 'main');
}

async function checkMatrixSettledPixels() {
  const results = [];
  for (const mark of Object.keys(matrixMarks)) for (const dpr of [1, 1.25, 1.5, 2]) {
    const played = rig(matrixKind(mark), dpr, [100, 101], 'heat-matrix');
    const cold = rig(matrixKind(mark), dpr, [100, 101], 'heat-matrix');
    played.clock(true);
    await played.request(100, 1);
    played.step(0);
    const initial = played.pixels();
    await cold.request(100);
    const first = changedBytes(cold.pixels(), initial);
    played.step(500);
    const moving = changedBytes(initial, played.pixels());
    played.clock(false, 100.5);
    const atPause = played.playbackDraws();
    await played.request(100, 0, true);
    played.step(0);
    const pausedDraws = played.playbackDraws() - atPause;
    const paused = changedBytes(initial, played.pixels());
    played.clock(true, 101);
    played.step(0);
    await cold.request(101);
    const last = changedBytes(cold.pixels(), played.pixels());
    results.push({ mark, dpr, moving, paused, pausedDraws, first, last });
  }
  return results;
}

function checkSubpixelHatchTail() {
  return [1, 1.25, 1.5, 2].flatMap(dpr => [false, true].map(moving => {
    const canvas = new OffscreenCanvas(16 * dpr, 16 * dpr);
    const ctx = canvas.getContext('2d')!;
    ctx.scale(dpr, dpr);
    ctx.fillStyle = theme.surface;
    ctx.fillRect(0, 0, 16, 16);
    const firstOutside = 12 * dpr;
    const column = (x: number) => ctx.getImageData(x, 0, 1, canvas.height).data;
    const background = column(firstOutside);
    drawSplitBar(ctx, 4, 2, 8, 12, [
      { fraction: 31 / 32, fill: theme.surface },
      { fraction: 1 / 32, fill: theme.surface, hatched: true },
    ], { ...theme, hatch: '#fff', hatchEdge: '#fff' }, moving ? { widths: [7.75, 0.25] } : undefined);
    return { dpr, moving, inside: changedBytes(background, column(firstOutside - 1)), outside: changedBytes(background, column(firstOutside)) };
  }));
}

function checkStackedPairOutline() {
  const model: BarsModel = {
    form: 'two-sided', twoSidedLayout: 'stacked-pair', hour: 100,
    rows: [{
      kind: 'data', key: 'fixture', label: knownValue('Fixture'),
      left: { value: { value: knownValue(0) }, numeric: 0 },
    }],
  };
  const layout = layoutFamilyBars(model, 490, 60, theme);
  return [1, 1.25, 1.5, 2].map(dpr => {
    const canvas = new OffscreenCanvas(Math.ceil(layout.width * dpr), Math.ceil(layout.height * dpr));
    const ctx = canvas.getContext('2d')!;
    ctx.scale(dpr, dpr);
    const render = (leftWidth?: number) => drawFamilyBars(ctx, {
      model, layout, theme, scrollTop: 0, now: 0, glideDuration: 0,
      easedValues: leftWidth === undefined ? undefined : new Map([['fixture', { leftWidth }]]),
    });
    const first = Math.floor(layout.plotLeft * dpr);
    const edge = Math.ceil((layout.plotLeft + 1) * dpr);
    const inside = () => ctx.getImageData(first, 0, edge - first, canvas.height).data;
    const outside = () => ctx.getImageData(edge, 0, 4, canvas.height).data;
    render();
    const empty = inside(), background = outside();
    render(0);
    const zero = changedBytes(empty, inside()) + changedBytes(background, outside());
    render(1);
    return { dpr, zero, inside: changedBytes(empty, inside()), outside: changedBytes(background, outside()) };
  });
}

async function checkReadoutClearance() {
  const sprite = new OffscreenCanvas(16, 16);
  const brush = sprite.getContext('2d')!;
  brush.fillStyle = theme.green;
  brush.fillRect(0, 0, 3, 16);
  const bitmap = sprite.transferToImageBitmap();
  const icon = { ...readyArt('fixture-readout', { frame: defaultArtFrame(16, 16) }), bitmap };
  const kind = 'target-bars-readout-clearance';
  registerFamilyProjection({
    family: 'bars', kind,
    singleValueBars: () => 'target-markers',
    project(view): BarsModel {
      const value = Number(view.panel('main'));
      const target = value === 900 ? 1000 : 1;
      return {
        form: 'ordered', hour: view.hour, scaleMax: target, showAxis: false,
        rows: [{
          kind: 'data', key: 'fuel', label: knownValue('Fuel'), numeric: value, value: { value: knownValue(value) },
          target: { numeric: target, value: knownValue(target) },
          readout: { icon, primary: String(value), secondary: `/ ${target} a day`, ...(value === 900 ? { shortfall: '\u2212100' } : {}) },
        }],
      };
    },
  }, 'main');
  const width = 490;
  const fill = parseColor(readableColour(theme.accent, theme.surface))!;
  const readout = parseColor(theme.green)!;
  const live = rig(kind, 1, [900, 1]);
  const cold = rig(kind, 1, [900, 1]);
  const edges = () => {
    const pixels = live.pixels(0, 0, width, 250);
    let barRight = -1;
    let readoutLeft = width;
    for (let i = 0; i < pixels.length; i += 4) {
      const x = (i / 4) % width;
      if (pixels[i] === fill.r && pixels[i + 1] === fill.g && pixels[i + 2] === fill.b) barRight = Math.max(barRight, x);
      if (pixels[i] === readout.r && pixels[i + 1] === readout.g && pixels[i + 2] === readout.b) readoutLeft = Math.min(readoutLeft, x);
    }
    return { barRight, readoutLeft };
  };
  live.clock(true);
  await live.request(100, 1);
  live.step(0);
  const first = edges();
  await cold.request(100);
  const firstDifference = changedBytes(cold.pixels(), live.pixels());
  const readoutPixels = () => live.pixels(first.readoutLeft, 0, width - first.readoutLeft, 250);
  const heldReadout = readoutPixels();
  const samples = [.25, .5, .75, .99].map(fraction => {
    live.clock(true, 100 + fraction);
    live.step(0);
    return { fraction, ...edges(), readoutDifference: changedBytes(heldReadout, readoutPixels()) };
  });
  live.clock(true, 101);
  live.step(0);
  await cold.request(101);
  const result = { first, samples, last: edges(), firstDifference, lastDifference: changedBytes(cold.pixels(), live.pixels()) };
  bitmap.close();
  return result;
}

async function checkSettledPixels(form: BarsPlaybackForm) {
  const sprite = new OffscreenCanvas(37, 21);
  const brush = sprite.getContext('2d')!;
  brush.fillStyle = theme.red;
  brush.fillRect(0, 0, 37, 21);
  brush.fillStyle = theme.text;
  brush.fillRect(9, 0, 23, 11);
  const bitmap = sprite.transferToImageBitmap();
  const flag = { ...readyArt('fixture-flag', { frame: defaultArtFrame(37, 21) }), bitmap };
  const kind = `bars-pixel-settle-${form}`;
  registerFamilyProjection({
    family: 'bars', kind,
    singleValueBars: () => form,
    project(view): BarsModel {
      const modelForm = form === true || form === 'target-markers' || form === 'ordered-segments' || form === 'ordered-readout' ? 'ordered' : form;
      const refused = view.refused('main');
      if (refused) return { form: modelForm, hour: view.hour, rows: [], empty: refused, emptyKind: 'unavailable' };
      const value = Number(view.panel('main'));
      const target = value <= 0.1 ? 0.1 : value + 40;
      return {
        form: modelForm, hour: view.hour, scaleMax: 200, showAxis: modelForm === 'ordered' || modelForm === 'two-sided',
        rows: [{
          kind: 'data', key: 'fixture', label: knownValue('Fixture country'), numeric: value, value: { value: knownValue(value) },
          media: { kind: 'flag', art: flag, tag: 'FIX' },
          ...(form === 'target-markers' ? {
            target: { numeric: target, value: knownValue(target) },
            readout: { primary: String(value), secondary: `/ ${target} a day` },
          } : {}),
          ...(form === 'ordered-readout' ? { readout: { primary: String(value) } } : {}),
          ...(form === 'ordered-segments' ? {
            segments: [
              { key: 'solid', label: 'Solid', share: value < 100 ? .75 : .25, color: theme.blue, value: knownValue(value * .25) },
              { key: 'dashed', label: 'Dashed', share: .75, color: theme.red, hatched: true, value: knownValue(value * .75) },
            ],
          } : {}),
          ...(form === 'share' || form === 'stacked' ? {
            readout: { primary: `${value} units` },
            segments: [
              { key: 'solid', label: 'Solid', share: value < 100 ? .45 : .6, color: theme.blue, value: knownValue(value) },
              { key: 'dashed', label: 'Dashed', share: value < 100 ? .35 : .4, color: theme.red, hatched: true, value: knownValue(value) },
            ],
          } : {}),
          ...(form === 'two-sided' ? {
            value: undefined,
            numeric: undefined,
            left: { value: { value: knownValue(value) }, numeric: value, color: theme.red },
            right: { value: { value: knownValue(value) }, numeric: value, color: theme.blue },
          } : {}),
        }],
      };
    },
  }, 'main');
  const results: { dpr: number; moving: number; paused: number }[] = [];
  const tinyEndpoints: { dpr: number; first: number; last: number }[] = [];
  for (const dpr of [1, 1.25, 1.5, 2]) {
    const played = rig(kind, dpr);
    await played.request(100);
    const initial = played.pixels();
    played.clock(true);
    played.step();
    played.step();
    const moving = changedBytes(initial, played.pixels());
    played.clock(false);
    await played.request(100);
    played.step();
    const cold = rig(kind, dpr);
    await cold.request(100);
    results.push({ dpr, moving, paused: changedBytes(cold.pixels(), played.pixels()) });
    const tinyValues = form === 'target-markers' ? [[0.1, 0], [0, 0.1]]
      : form === 'net' ? [[-0.1, 150], [150, -0.1]] : form !== true ? [[0.1, 150], [150, 0.1]] : [];
    for (const values of tinyValues) {
      const live = rig(kind, dpr, values);
      const endpoint = rig(kind, dpr, values);
      live.clock(true);
      await live.request(100, 1);
      live.step(0);
      await endpoint.request(100);
      const first = changedBytes(endpoint.pixels(), live.pixels());
      live.step(500);
      live.step(500);
      await endpoint.request(101);
      const last = changedBytes(endpoint.pixels(), live.pixels());
      tinyEndpoints.push({ dpr, first, last });
    }
  }
  const histories = [];
  for (const revoked of [false, true]) {
    const cold = rig(kind, 1.25);
    if (revoked) cold.revoke();
    await cold.request(revoked ? 100 : 101);
    const expected = cold.pixels();
    for (const history of ['skip', 'midpoint', 'late-ack', 'speed-change'] as const) {
      const played = rig(kind, 1.25);
      played.clock(true);
      await played.request(100, 1);
      await played.request(100, 1, true);
      if (history !== 'skip') played.step(500);
      if (history === 'late-ack') await played.request(101, 1);
      if (revoked) played.revoke();
      if (history === 'late-ack') {
        const entry = played.lastEntry()!;
        await played.request(102, 1, !revoked, revoked ? [{ widget: 1, id: entry.id, reason: 'kept content' }] : []);
      }
      if (history === 'speed-change' && !revoked) {
        played.later();
        cold.later();
        played.clock(true, 104);
        played.step(0);
      }
      played.clock(true, 102, history === 'speed-change' ? 24 : 1);
      played.step(0);
      histories.push({ revoked, history, difference: changedBytes(expected, played.pixels()) });
    }
  }
  const geometry = rig(kind, 1);
  geometry.clock(true);
  await geometry.request(100, 1);
  geometry.step(500);
  const region = (x = 3) => geometry.pixels(x, 2, 481, 238);
  const moving = region();
  geometry.layout(490, 12);
  const afterScroll = changedBytes(moving, region());
  const positioned = rig(kind, 1);
  positioned.layout(525, 12, 14);
  positioned.clock(true);
  await positioned.request(100, 1);
  positioned.step(500);
  const expected = positioned.pixels(14, 2, 481, 238);
  geometry.layout(525, 12, 14);
  const afterResize = changedBytes(expected, region(14));
  geometry.step(0);
  const afterTick = changedBytes(expected, region(14));
  const refused = rig(kind, 1.25);
  refused.clock(true);
  await refused.request(100, 1);
  refused.step(500);
  refused.revoke();
  refused.clock(true, 101.5);
  refused.step(0);
  const coldRefusal = rig(kind, 1.25);
  coldRefusal.revoke();
  await coldRefusal.request(101);
  const afterRefusal = changedBytes(refused.pixels(), coldRefusal.pixels());
  bitmap.close();
  return { results, tinyEndpoints, histories, afterScroll, afterResize, afterTick, afterRefusal };
}

(window as unknown as { checkSettledPixels: typeof checkSettledPixels }).checkSettledPixels = checkSettledPixels;
(window as unknown as { checkReadoutClearance: typeof checkReadoutClearance }).checkReadoutClearance = checkReadoutClearance;
(window as unknown as { checkSubpixelHatchTail: typeof checkSubpixelHatchTail }).checkSubpixelHatchTail = checkSubpixelHatchTail;
(window as unknown as { checkStackedPairOutline: typeof checkStackedPairOutline }).checkStackedPairOutline = checkStackedPairOutline;
(window as unknown as { checkMatrixSettledPixels: typeof checkMatrixSettledPixels }).checkMatrixSettledPixels = checkMatrixSettledPixels;

async function checkMeterSettledPixels() {
  const results: { mode: string; dpr: number; moving: number; first: number; last: number; paused: number }[] = [];
  for (const mode of ['rows', 'columns', 'ciphers'] as const) {
    const kind = `meter-pixel-settle-${mode}`;
    registerFamilyProjection({
      family: 'meters', kind,
      playback: () => true,
      project(view): MeterModel {
        const value = Number(view.panel('main'));
        return {
          hour: view.hour,
          layout: mode,
          sections: [{ key: 'main', title: 'Progress', rows: [{
            key: 'meter', name: 'Meter', bar: mode === 'columns' ? { kind: 'threshold', fraction: value / 100, ticks: [{ at: .5, reached: false }] } : { kind: 'track', fraction: value / 100, height: 8 }, figure: `${value}%`,
            spoken: `${value}%`, audit: String(value),
          }] }],
        };
      },
    }, 'main');
    for (const dpr of [1, 1.25, 1.5, 2]) {
      const played = rig(kind, dpr, [20, 80], 'meters');
      const cold = rig(kind, dpr, [20, 80], 'meters');
      await cold.request(100);
      const initial = cold.pixels();
      played.clock(true);
      await played.request(100, 1);
      played.step(0);
      const first = changedBytes(initial, played.pixels());
      played.clock(true, 100.5);
      played.step(0);
      const moving = changedBytes(initial, played.pixels());
      played.clock(true, 101);
      played.step(0);
      await cold.request(101);
      const last = changedBytes(cold.pixels(), played.pixels());
      played.clock(false, 100.5);
      await played.request(100);
      played.step(0);
      results.push({ mode, dpr, moving, first, last, paused: changedBytes(initial, played.pixels()) });
    }
  }
  return results;
}

async function checkTimelinePixels() {
  const kind = 'timeline-pixel-settle';
  registerFamilyProjection({
    family: 'timeline', kind,
    playback: () => true,
    project(view) {
      return timelineModel({
        hour: view.hour, firstHour: 92, labelWidth: 120,
        empty: view.refused('main'),
        lanes: !view.panel('main') ? [] : [{
          key: 'war', kind: 'item', label: 'War', auditValue: 'War',
          spans: [{ id: 'war', firstHour: 96, lastHour: view.hour, color: theme.blue, open: true }],
        }],
      });
    },
  }, 'main');
  const results = [];
  for (const dpr of [1, 1.25, 1.5, 2]) {
    const played = rig(kind, dpr, undefined, 'timeline');
    const cold = rig(kind, dpr, undefined, 'timeline');
    await played.request(100, 1);
    played.clock(true);
    await played.request(100, 1, true);
    played.step(0);
    await cold.request(100);
    const exactFirst = changedBytes(played.pixels(), cold.pixels());
    played.step(500);
    const moving = changedBytes(played.pixels(), cold.pixels());
    played.clock(false, 100.5);
    await played.request(100);
    played.step(0);
    const paused = changedBytes(played.pixels(), cold.pixels());
    played.clock(true, 100);
    await played.request(100, 1, true);
    played.step(1000);
    await cold.request(101);
    const exactLast = changedBytes(played.pixels(), cold.pixels());
    const interpolated = played.served.some(sample => !sample.exact && sample.motionDiagnostics && sample.changed > 0);
    results.push({ dpr, moving, paused, exactFirst, exactLast, interpolated });
  }
  return results;
}

(window as unknown as { checkMeterSettledPixels: typeof checkMeterSettledPixels }).checkMeterSettledPixels = checkMeterSettledPixels;
(window as unknown as { checkTimelinePixels: typeof checkTimelinePixels }).checkTimelinePixels = checkTimelinePixels;

async function checkTablePixels(behind = false, shapes = false) {
  const results = [];
  const surfaces = shapes ? [[1, false], [1.25, true]] as const
    : [1, 1.25, 1.5, 2].flatMap(dpr => [[dpr, false], [dpr, true]] as const);
  for (const shape of shapes ? TABLE_SHAPES : [undefined]) {
    for (const [dpr, dedicated] of surfaces) {
      const table = { dedicated, width: dedicated ? 540 : 481, scrollTop: dedicated ? 12 : 0, behind, shape };
      const kind = shape ? shapeMotionProjection.kind : behind ? scoreboardProjection.kind : productionLinesProjection.kind;
      const played = rig(kind, dpr, undefined, 'table', table);
      const coldFirst = rig(kind, dpr, undefined, 'table', { ...table, cold: true });
      const coldLast = rig(kind, dpr, undefined, 'table', { ...table, cold: true });
      await coldFirst.request(100);
      await coldLast.request(101);
      await played.request(100);
      played.clock(true);
      await played.request(100, 1, true);
      played.step(0);
      const firstPixels = played.pixels();
      const exactFirst = changedBytes(firstPixels, coldFirst.pixels());
      const x = Math.round((dedicated ? 12 : 15) * dpr);
      const y = Math.round((dedicated ? 1 : 5) * dpr);
      const stripWidth = Math.floor((table.width - 24) * dpr);
      const stripHeight = Math.floor((MEDIA_ROW_HEIGHT.normal / 2 - table.scrollTop - 1) * dpr);
      const rowStrip = () => played.pixels(x, y, stripWidth, stripHeight);
      const background = played.pixels(x, Math.round(160 * dpr), stripWidth, stripHeight);
      const topBefore = changedBytes(rowStrip(), background);
      played.step(500);
      const moving = changedBytes(played.pixels(), firstPixels);
      const topBetween = changedBytes(rowStrip(), background);
      const interpolated = played.served.at(-1)?.changed === 1;
      played.clock(false, 100.5);
      await played.request(100, 0, true);
      played.step(0);
      const paused = changedBytes(played.pixels(), coldFirst.pixels());
      played.clock(true, 101);
      played.step(0);
      const exactLast = changedBytes(played.pixels(), coldLast.pixels());
      played.seekTable();
      played.clock(false, 100);
      await played.request(100, 0, true);
      played.step(0);
      const sought = changedBytes(played.pixels(), coldFirst.pixels());
      results.push({ dpr, dedicated, shape, moving, paused, exactFirst, exactLast, sought, interpolated, topBefore, topBetween });
    }
  }
  return results;
}

async function checkFlowPixels() {
  const kind = 'flow-pixel-settle';
  registerFamilyProjection({ ...tradeFlowProjection, kind }, 'main');
  const results = [];
  for (const dpr of [1, 1.25, 1.5, 2]) {
    const played = rig(kind, dpr, [0, undefined, 90], 'flow');
    const cold = rig(kind, dpr, [0, undefined, 90], 'flow');
    await cold.request(100);
    const first = cold.pixels();
    await cold.request(102);
    const last = cold.pixels();
    await played.request(100, 1);
    played.clock(true);
    await played.request(100, 1, true);
    played.step(0);
    const exactFirst = changedBytes(played.pixels(), first);
    played.step(500);
    const unchanged = changedBytes(played.pixels(), first);
    played.step(500);
    const exactUnchanged = changedBytes(played.pixels(), first);
    played.step(500);
    const moving = changedBytes(played.pixels(), first);
    played.clock(false, 101.5);
    await played.request(101);
    played.step(0);
    const paused = changedBytes(played.pixels(), first);
    played.clock(true, 101);
    await played.request(101, 1, true);
    played.step(1000);
    const exactLast = changedBytes(played.pixels(), last);
    played.clock(false, 100);
    await played.request(100);
    played.step(0);
    const backward = changedBytes(played.pixels(), first);
    const interpolated = played.served.some(sample => !sample.exact && sample.motionDiagnostics && sample.changed > 0);
    results.push({ dpr, moving, paused, exactFirst, unchanged, exactUnchanged, exactLast, backward, interpolated });
  }
  return results;
}

(window as unknown as { checkFlowPixels: typeof checkFlowPixels }).checkFlowPixels = checkFlowPixels;

async function checkBreakdownPixels() {
  const kind = 'breakdown-pixel-settle';
  registerFamilyProjection({
    family: 'breakdown', kind, playback: () => true,
    project(view): BreakdownModel {
      const value = view.panel<number>('main')!;
      return {
        hour: view.hour, rootLabel: 'Used', total: { known: true, value: 100, text: '100', unit: 'IC', verb: 'Used' },
        parts: [value, 100 - value].map((value, ordinal) => ({
          key: String(ordinal), name: ordinal ? 'Beta' : 'Alpha', value, ordinal, text: String(value), share: value / 100,
        })),
      };
    },
  }, 'main');
  const results = [];
  for (const view of ['parts', 'ring', 'mosaic'] as const) for (const dpr of [1, 1.25, 1.5, 2]) {
    const played = rig(kind, dpr, [80, 70], 'breakdown', view);
    const cold = rig(kind, dpr, [80, 70], 'breakdown', view);
    await played.request(100, 1);
    played.clock(true);
    await played.request(100, 1, true);
    played.step(0);
    await cold.request(100);
    const exactFirst = changedBytes(played.pixels(), cold.pixels());
    played.step(500);
    const moving = changedBytes(played.pixels(), cold.pixels());
    played.clock(false, 100.5);
    await played.request(100);
    played.step(0);
    const paused = changedBytes(played.pixels(), cold.pixels());
    played.clock(true);
    await played.request(100, 1, true);
    played.step(1000);
    await cold.request(101);
    const exactLast = changedBytes(played.pixels(), cold.pixels());
    const interpolated = played.served.some(sample => !sample.exact && sample.changed > 0);
    played.clock(false, 100);
    await played.request(100);
    played.step(0);
    await cold.request(100);
    const backward = changedBytes(played.pixels(), cold.pixels());
    results.push({ view, dpr, moving, paused, exactFirst, exactLast, interpolated, backward });
  }
  return results;
}

(window as unknown as { checkTablePixels: typeof checkTablePixels }).checkTablePixels = checkTablePixels;
(window as unknown as { checkBreakdownPixels: typeof checkBreakdownPixels }).checkBreakdownPixels = checkBreakdownPixels;

async function checkHeatLanePixels() {
  const kind = 'heat-lanes-pixel-settle';
  registerFamilyProjection<HeatLanesProjection>({
    family: 'heat-lanes', kind,
    playback: () => true,
    project(view): HeatLanesModel {
      const hour = view.hour;
      return {
        hour, firstHour: 92, lastHour: hour, playhead: hour, dayHours: 24,
        rows: !view.panel('main') ? [] : [{ id: 'region', label: 'Region', runs: [
          { firstHour: 92, lastHour: 96, readHour: 96, cell: { kind: 'solid', color: theme.red } },
          { firstHour: 97, lastHour: hour, readHour: hour, cell: { kind: 'solid', color: theme.blue } },
        ] }],
      };
    },
  }, 'main');
  const results = [];
  for (const dpr of [1, 1.25, 1.5, 2]) {
    const played = rig(kind, dpr, undefined, 'heat-lanes');
    const cold = rig(kind, dpr, undefined, 'heat-lanes');
    await played.request(100, 1);
    played.clock(true);
    await played.request(100, 1, true);
    played.step(0);
    await cold.request(100);
    const exactFirst = changedBytes(played.pixels(), cold.pixels());
    played.step(500);
    const moving = changedBytes(played.pixels(), cold.pixels());
    played.clock(false, 100.5);
    await played.request(100);
    played.step(0);
    const paused = changedBytes(played.pixels(), cold.pixels());
    played.clock(true, 100);
    await played.request(100, 1, true);
    played.step(1000);
    await cold.request(101);
    const exactLast = changedBytes(played.pixels(), cold.pixels());
    played.clock(false, 100);
    await played.request(100);
    played.step(0);
    await cold.request(100);
    const backward = changedBytes(played.pixels(), cold.pixels());
    const interpolated = played.served.some(sample => !sample.exact && sample.motionDiagnostics && sample.changed > 0);
    results.push({ dpr, moving, paused, exactFirst, exactLast, backward, interpolated });
  }
  return results;
}

(window as unknown as { checkHeatLanePixels: typeof checkHeatLanePixels }).checkHeatLanePixels = checkHeatLanePixels;

async function checkLinePlaybackPixels() {
  const results = [];
  for (const mode of ['join', 'step', 'hold', 'break'] as const) {
    const kind = `bounded-line-pixels-${mode}`;
    const early = [{ firstHour: 98, lastHour: 98, value: 75 }, { firstHour: 99, lastHour: 100, value: 30, breakBefore: true }];
    const runs = [...early, { firstHour: 101, lastHour: 101, value: 80, breakBefore: mode === 'break' }];
    const model = (hour: number) => {
      const line = mode === 'hold' ? motionLine([early[0]!, { ...early[1]!, lastHour: hour }]) : motionLine(runs, hour === 100 ? 2 : 3, mode === 'step');
      return motionChart(hour, [line], 3);
    };
    registerFamilyProjection({ kind, family: 'time-chart', playback: () => true, project: view => model(view.hour) }, 'main');
    const measure = new OffscreenCanvas(1, 1).getContext('2d')!;
    const base = layoutTimeChart(model(100), 481, 235, theme.font, (text, font) => {
      measure.font = font;
      return measure.measureText(text).width;
    });
    for (const dpr of [1, 1.25, 1.5, 2]) {
      const cold = rig(kind, dpr, [30, 80], 'time-chart');
      const played = rig(kind, dpr, [30, 80], 'time-chart');
      await cold.request(100);
      const initial = cold.pixels();
      played.clock(true);
      await played.request(100, 1, true);
      played.step(0);
      const first = changedBytes(initial, played.pixels());
      played.step(500);
      const moving = changedBytes(initial, played.pixels());
      const greenAt = (hour: number, value: number) => {
        const x = Math.round((3 + base.left + (hour - 97.5) * base.plotWidth / 3) * dpr);
        const y = Math.round((2 + base.toY(value)) * dpr);
        const pixels = played.pixels(x - 3, y - 3, 7, 7);
        for (let i = 0; i < pixels.length; i += 4) {
          if (pixels[i + 1]! > 145 && pixels[i]! < 54 && pixels[i + 2]! > 80) return true;
        }
        return false;
      };
      const dot = greenAt(98, 75);
      const joined = greenAt(100.25, 42.5);
      const flat = greenAt(100.25, 30);
      played.clock(false, 100.5);
      await played.request(100);
      played.step(0);
      const paused = changedBytes(initial, played.pixels());
      played.clock(true);
      await played.request(100, 1, true);
      played.step(1000);
      await cold.request(101);
      const last = changedBytes(cold.pixels(), played.pixels());
      played.clock(false, 100);
      await played.request(100);
      played.step(0);
      results.push({ mode, dpr, first, moving, paused, last, backward: changedBytes(initial, played.pixels()), dot, joined, flat });
    }
  }
  return results;
}

(window as unknown as { checkLinePlaybackPixels: typeof checkLinePlaybackPixels }).checkLinePlaybackPixels = checkLinePlaybackPixels;

async function checkLateChartTiles() {
  const kind = 'late-chart-tiles';
  const runs = [{ firstHour: 98, lastHour: 99, value: 30 }, { firstHour: 100, lastHour: 101, value: 80 }];
  const line = motionLine(runs);
  registerFamilyProjection({
    kind, family: 'time-chart', playback: () => true,
    project: view => motionChart(view.hour, [{ ...line, bounded: view.series('main')?.get(line.key) }], 3),
  }, 'main');
  const tiles = {
    tiledBySource: { main: { [line.key]: {
      source: 'main', tag: line.key, head: 'chart', decimals: 0, binHours: 1, from: 0, to: 101, width: 481,
      buckets: [], runs, missing: [], parts: [],
    } } },
  };
  const results = [];
  for (const dpr of [1, 1.25, 1.5, 2]) {
    const cold = rig(kind, dpr, [30, 80], 'time-chart', {});
    cold.layout(500, 0, 7);
    cold.supply(tiles);
    await cold.request(101);
    for (const direct of [true, false]) {
      const sought = rig(kind, dpr, [30, 80], 'time-chart', { bitmapFallback: !direct });
      await sought.request(100, 0, true);
      sought.seekChart();
      await sought.request(101);
      await sought.request(101, 0, true);
      if (!direct) sought.layout(490, 0, 3, false);
      const before = sought.lastEntry()?.id;
      sought.supply(tiles);
      await sought.request(101);
      const offer = sought.lastEntry();
      const bitmap = offer?.surfaces.find(part => part instanceof ImageBitmap);
      const late = offer?.id !== before && offer?.repainted === true && (direct || (bitmap?.width ?? 0) > 0);
      bitmap?.close();
      sought.layout(500, 0, 7);
      await sought.request(101);
      await sought.request(101, 0, true);
      results.push({ dpr, direct, late, paused: changedBytes(cold.pixels(), sought.pixels()) });
    }
  }
  return results;
}

(window as unknown as { checkLateChartTiles: typeof checkLateChartTiles }).checkLateChartTiles = checkLateChartTiles;

async function checkRemainingChartPixels() {
  const results = [];
  for (const form of chartMotionForms) {
    const kind = `chart-shape-pixels-${form}`;
    registerFamilyProjection({ kind, family: 'time-chart', playback: () => true,
      project: view => shapeMotionChart(form, view.hour, view.panel('main') !== 0) }, 'main');
    for (const dpr of [1, 1.25, 1.5, 2]) {
      const cold = rig(kind, dpr, [1, 1], 'time-chart');
      const played = rig(kind, dpr, [1, 1], 'time-chart');
      await cold.request(100);
      const initial = cold.pixels();
      played.clock(true);
      await played.request(100, 1, true);
      played.step(0);
      const first = changedBytes(initial, played.pixels());
      played.step(500);
      const moving = changedBytes(initial, played.pixels());
      played.clock(false, 100.5);
      await played.request(100);
      played.step(0);
      const paused = changedBytes(initial, played.pixels());
      played.clock(true);
      await played.request(100, 1, true);
      played.step(1000);
      await cold.request(101);
      const last = changedBytes(cold.pixels(), played.pixels());
      played.clock(false, 100);
      await played.request(100);
      played.step(0);
      const backward = changedBytes(initial, played.pixels());
      played.seekChart();
      played.clock(false, 101);
      await played.request(101);
      played.step(0);
      const seek = changedBytes(cold.pixels(), played.pixels());
      const held = rig(kind, dpr, [1, 0], 'time-chart');
      held.clock(true);
      await held.request(100, 1, true);
      held.step(500);
      const hold = changedBytes(initial, held.pixels());
      results.push({ form, dpr, first, moving, paused, last, backward, seek, hold });
    }
  }
  return results;
}

(window as unknown as { checkRemainingChartPixels: typeof checkRemainingChartPixels }).checkRemainingChartPixels = checkRemainingChartPixels;

async function checkLineThresholdPixels() {
  const kind = 'line-device-pixel-threshold';
  const runs = [{ firstHour: 0, lastHour: 100, value: 30 }, { firstHour: 101, lastHour: 101, value: 80 }];
  const model = (hour: number) => motionChart(hour, [motionLine(runs, hour - 99)]);
  registerFamilyProjection({ kind, family: 'time-chart', playback: () => true, project: view => model(view.hour) }, 'main');
  const ctx = new OffscreenCanvas(1, 1).getContext('2d')!;
  const layout = (width: number) => layoutTimeChart(model(100), width, 235, theme.font, (text, font) => {
    ctx.font = font;
    return ctx.measureText(text).width;
  });
  const margins = 200 - layout(200).plotWidth;
  const results = [];
  for (const dpr of [1, 2]) {
    for (const plotWidth of [51, 101]) {
      const chartWidth = plotWidth + margins;
      const cold = rig(kind, dpr, [30, 80], 'time-chart', { width: chartWidth });
      const played = rig(kind, dpr, [30, 80], 'time-chart', { width: chartWidth });
      await cold.request(100);
      const first = cold.pixels();
      played.clock(true);
      await played.request(100, 1, true);
      played.step(500);
      const between = changedBytes(first, played.pixels());
      const interpolated = played.served.at(-1)?.changed;
      played.step(500);
      await cold.request(101);
      const last = changedBytes(cold.pixels(), played.pixels());
      results.push({ dpr, plotWidth: layout(chartWidth).plotWidth, between, last, interpolated });
    }
  }
  return results;
}

(window as unknown as { checkLineThresholdPixels: typeof checkLineThresholdPixels }).checkLineThresholdPixels = checkLineThresholdPixels;

function checkLinePainterPixels() {
  const width = 720;
  const height = 270;
  const dpr = 2;
  const context = () => {
    const ctx = new OffscreenCanvas(width * dpr, height * dpr).getContext('2d')!;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    return ctx;
  };
  const measure = context();
  const base = (model: ReturnType<typeof motionChart>) => layoutTimeChart(model, width, height, theme.font, (text, font) => {
    measure.font = font;
    return measure.measureText(text).width;
  });
  const paint = (ctx: OffscreenCanvasRenderingContext2D, first: ReturnType<typeof motionChart>, next: ReturnType<typeof motionChart>,
    fraction: number, reference?: ReturnType<typeof motionChart>) => {
    const moving = playbackLineFrame(first, next, base(first), fraction, null, dpr)!;
    ctx.clearRect(0, 0, width, height);
    drawTimeChart(ctx, reference ?? first, moving.layout, theme, null, dpr, null, undefined, reference ? undefined : { playback: moving });
    return moving.layout;
  };
  const h = 2000;
  const red = { color: '#ff0000', endLabel: null, width: 5 };
  const green = { color: '#00ff00', endLabel: null, width: 3 };
  const held = { ...motionLine([{ firstHour: 0, lastHour: h, value: 54 }], 1, false, 'held'), ...red };
  const rising = [{ firstHour: 0, lastHour: h, value: 52 }, { firstHour: h + 1, lastHour: h + 1, value: 76 }];
  const top = motionChart(h, [held, { ...motionLine(rising, 1), ...green }], 80);
  const after = motionChart(h + 1, [held, { ...motionLine(rising), ...green }], 80);
  const layer = context();
  const cold = context();
  const crossing = paint(layer, top, after, .5);
  paint(cold, top, after, .5, motionChart(h + .5, [
    held, { ...motionLine([rising[0]!, { firstHour: h + .5, lastHour: h + .5, value: 64 }]), ...green },
  ], 80));
  const strip = (ctx: OffscreenCanvasRenderingContext2D, x: number, y: number, w: number, h: number) =>
    ctx.getImageData(Math.floor(x * dpr), Math.floor(y * dpr), w, h).data;
  const crossingX = crossing.toX(h);
  const crossingY = crossing.toY(54);
  const orderActual = strip(layer, crossingX, crossingY, 2, 1);
  const orderCold = strip(cold, crossingX, crossingY, 2, 1);

  const flat = (end: number, opacity: number, dash?: readonly number[]) => motionChart(end, [
    { ...motionLine([{ firstHour: 0, lastHour: end, value: 41 }]), ...green, opacity, dash },
  ], 80);
  const alphaLayer = context();
  const flatLayout = paint(alphaLayer, flat(h, .45), flat(h + 1, .45), .5);
  paint(cold, flat(h, .45), flat(h + 1, .45), .5, flat(h + .5, .45));
  const seamX = flatLayout.toX(h) - 4;
  const seamY = flatLayout.toY(41) - 1;
  const translucent = changedBytes(strip(alphaLayer, seamX, seamY, 9, 4), strip(cold, seamX, seamY, 9, 4));

  const dash = [5, 4];
  const dashHour = 101;
  const dashHistory = Array.from({ length: dashHour + 2 }, (_, hour) => ({ firstHour: hour, lastHour: hour, value: 41 }));
  const dashSpan = base(flat(dashHour, 1)).plotWidth / 12;
  const dashModel = (end: number) => {
    const series = { ...motionLine(dashHistory, Math.floor(end) + 1), ...green, width: 1, dash };
    const x: readonly [number, number] = [end - dashSpan, end];
    return { ...motionChart(end, [series]), view: { x } };
  };
  const dashFirst = dashModel(dashHour);
  const dashNext = dashModel(dashHour + 1);
  const dashLayer = context();
  const dashFraction = .875;
  const dashLayout = paint(dashLayer, dashFirst, dashNext, dashFraction);
  const dashEnd = dashHour + dashFraction;
  const dashRef = dashModel(dashEnd);
  paint(cold, dashFirst, dashNext, dashFraction, { ...dashRef, series: [{
    ...dashRef.series[0]!,
    ...motionLine([...dashHistory.slice(0, dashHour + 1), { firstHour: dashEnd, lastHour: dashEnd, value: 41 }]),
    ...green, width: 1, dash,
  }] });
  const dashX = dashLayout.toX(dashHour) - 2;
  const dashY = dashLayout.toY(41);
  const coverage = (data: Uint8ClampedArray) => Array.from({ length: data.length / 4 }, (_, i) => data[i * 4 + 3]! > 80);
  const dashes = coverage(strip(dashLayer, dashX, dashY, 18, 1));
  const coldDashes = coverage(strip(cold, dashX, dashY, 18, 1));

  const vertical = (end: number, step = 149) => motionChart(end, [
    { ...motionLine([{ firstHour: 0, lastHour: step - 1, value: 17 }, { firstHour: step, lastHour: end, value: 71 }], 2, true),
      ...green, width: .7, headHour: end },
  ]);
  const verticalLayer = context();
  const first = vertical(200);
  const next = vertical(201);
  paint(verticalLayer, first, next, .01);
  const verticalLayout = paint(verticalLayer, first, next, .99);
  paint(cold, first, next, .99, vertical(200.99));
  const strokeX = verticalLayout.toX(149) - 4;
  const strokeY = verticalLayout.toY(43);
  const verticalPixels = changedBytes(strip(verticalLayer, strokeX, strokeY, 17, 12), strip(cold, strokeX, strokeY, 17, 12));
  const joinX = verticalLayout.toX(200) - 3;
  const joinY = verticalLayout.toY(71);
  const join = coverage(strip(verticalLayer, joinX, joinY, 11, 1));
  const coldJoin = coverage(strip(cold, joinX, joinY, 11, 1));

  return {
    orderActual: [...orderActual], orderCold: [...orderCold], translucent, dashes, coldDashes, verticalPixels, join, coldJoin,
  };
}

(window as unknown as { checkLinePainterPixels: typeof checkLinePainterPixels }).checkLinePainterPixels = checkLinePainterPixels;
