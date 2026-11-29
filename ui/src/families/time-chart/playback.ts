import type { Canvas2D } from '../../charts/textWidth.ts';
import { contextWidgetKey } from '../../draw/kit.ts';
import { sameFieldValue } from '../laneRuntime.ts';
import { interpolatePosition } from '../motion.ts';
import type { BoundedSeries } from '../plan.ts';
import { boundedLineEvidence, headOf, lineEnd, visitItemVertices, type WitnessedItem } from './history.ts';
import { parseChartInspect } from './hitTest.ts';
import type { TimeChartLayout } from './layout.ts';
import type { TimeChartModel, TimeChartSeriesModel } from './model.ts';

type Sample = readonly [hour: number, value: number];
type Evidence = ReturnType<typeof boundedLineEvidence>;

function itemAt(evidence: Evidence, index: number): WitnessedItem {
  return (index < evidence.length ? evidence.closed[index] : evidence.open[index - evidence.length])!;
}

function matchesPrefix(first: Evidence, next: Evidence, length: number): boolean {
  const common = first.closed === next.closed ? Math.min(first.length, next.length) : 0;
  for (let i = common; i < length; i++) {
    const a = itemAt(first, i);
    const b = itemAt(next, i);
    if (a !== b && !sameFieldValue(a, b)) return false;
  }
  return true;
}

function sameBuckets(first: BoundedSeries, next: BoundedSeries): boolean {
  if (Boolean(first.runs?.length) !== Boolean(next.runs?.length)) return false;
  if (first.runs?.length) return true;
  if (first.from !== next.from || first.binHours !== next.binHours) return false;
  const a = first.buckets;
  const b = next.buckets;
  const common = a.source === b.source ? Math.min(a.closedLength, b.closedLength) : 0;
  const length = first.straddlingRuns?.length && next.straddlingRuns?.length ? a.closedLength : a.length;
  if (b.length < length) return false;
  for (let i = common; i < length; i++) {
    if (!sameFieldValue(a.at(i), b.at(i))) return false;
  }
  return b.length === a.length || !!next.straddlingRuns?.length || !b.at(b.length - 1)?.hasBreak;
}

function missingAt(series: TimeChartSeriesModel, bounded: BoundedSeries, hour: number): boolean {
  const contains = (span: { readonly firstHour: number; readonly lastHour: number } | undefined) =>
    span !== undefined && span.firstHour <= hour && span.lastHour >= hour;
  const head = bounded.headValue;
  return !!series.absentReason || series.headIncomplete === true
    || (head !== undefined && head.kind !== 'known' && head.kind !== 'zero')
    || contains(bounded.missing.at(bounded.missing.length - 1))
    || contains(bounded.partial?.at(bounded.partial.length - 1))
    || (series.missingSpans?.some(contains) ?? false)
    || (series.partialSpans?.some(contains) ?? false);
}

function evidenceOf(series: TimeChartSeriesModel, hour: number): Evidence | null {
  return series.bounded ? boundedLineEvidence(series.bounded, series.valueScale ?? 1, headOf(series, hour)) : null;
}

export function appendedLineValue(
  first: TimeChartSeriesModel, next: TimeChartSeriesModel, hour: number, before = evidenceOf(first, hour),
): number | null {
  const a = first.bounded;
  const b = next.bounded;
  const scale = first.valueScale ?? 1;
  if (!before || !a || !b || first.step !== next.step || scale !== (next.valueScale ?? 1)
    || first.headHolder === null || first.headHolder !== next.headHolder
    || missingAt(first, a, hour) || missingAt(next, b, hour + 1) || !sameBuckets(a, b)) return null;
  const head = before.head;
  const after = boundedLineEvidence(b, scale, headOf(next, hour + 1));
  const length = before.length + before.open.length;
  const nextLength = after.length + after.open.length;
  if (length === 0 || nextLength < length || nextLength > length + 1) return null;
  const terminal = itemAt(before, length - 1);
  const end = itemAt(after, nextLength - 1);
  const lastHour = first.step ? terminal.stepThrough ?? terminal.lastHour : terminal.lastHour;
  if (lastHour !== hour || terminal.isolated || terminal.breakAfter || !Number.isFinite(terminal.value)
    || (head && (head[0] !== lastHour || head[1] !== terminal.value))) return null;
  if (after.head && (after.head[0] !== hour + 1 || after.head[1] !== end.value)) return null;
  if (nextLength === length) {
    const { lastHour: through, ...tail } = end;
    return through === hour + 1 && sameFieldValue(terminal, { ...tail, lastHour: hour })
      && matchesPrefix(before, after, length - 1) ? terminal.value : null;
  }
  if (end.firstHour !== hour + 1 || end.lastHour !== hour + 1 || !end.joined || end.isolated || end.breakAfter
    || !Number.isFinite(end.value) || !matchesPrefix(before, after, length)) return null;
  return first.step ? terminal.value : end.value;
}

interface RecordedLinePath {
  readonly stroke: Path2D;
  readonly dots: Path2D | null;
  readonly loneEnd: Sample | null;
  readonly last: Sample | null;
  readonly openStroke: boolean;
  readonly distance: number;
  readonly firstHour: number;
}

interface NativeLine {
  readonly origin: number;
  readonly toY: TimeChartLayout['toY'];
  readonly pixelsPerHour: number;
  readonly stroke: Path2D;
  dots: Path2D | null;
  last: Sample | null;
  lone: boolean;
  distance: number;
  seed?: Sample | null;
}

const DOT_STROKE_HEIGHT = 1 / 1024;

function nativeDot(path: NativeLine, hour: number, value: number): void {
  const dots = path.dots ??= new Path2D();
  const x = hour - path.origin;
  const y = path.toY(value);
  dots.moveTo(x, y);
  dots.lineTo(x, y + DOT_STROKE_HEIGHT);
}

function nativeVertex(path: NativeLine, hour: number, value: number): void {
  const last = path.last;
  if (last) {
    if (last[0] === hour && last[1] === value) return;
    if (path.lone) path.stroke.moveTo(last[0] - path.origin, path.toY(last[1]));
    const y = path.toY(value);
    path.stroke.lineTo(hour - path.origin, y);
    if (path.pixelsPerHour) path.distance += Math.hypot((hour - last[0]) * path.pixelsPerHour, y - path.toY(last[1]));
    path.lone = false;
  } else {
    path.lone = true;
  }
  path.last = [hour, value];
}

function nativeItem(path: NativeLine, item: WitnessedItem, step: boolean): void {
  if (item.isolated) {
    nativeDot(path, item.firstHour, item.value);
    return;
  }
  if (!item.joined) {
    if (path.lone && path.last && path.last !== path.seed) nativeDot(path, path.last[0], path.last[1]);
    path.last = null;
    path.distance = 0;
  }
  visitItemVertices(item, step, path.last?.[1], path, nativeVertex);
}

interface NativeHistory {
  readonly fit: readonly number[];
  readonly path: NativeLine;
  length: number;
}

const nativeHistory = new WeakMap<Evidence['closed'], Map<boolean, NativeHistory>>();

function recordedPath(evidence: Evidence, line: LinePlaybackPath, origin: number, layout: TimeChartLayout): RecordedLinePath {
  const { step, dashed } = line;
  let variants = nativeHistory.get(evidence.closed);
  if (!variants) nativeHistory.set(evidence.closed, variants = new Map());
  const pixelsPerHour = dashed ? layout.plotWidth / (layout.xDomain[1] - layout.xDomain[0]) : 0;
  const fit = [origin, layout.top, layout.plotHeight, layout.yDomain[0], layout.yDomain[1], Number(layout.logShown), pixelsPerHour];
  let closed = variants.get(step);
  if (!closed || closed.length > evidence.length || !closed.fit.every((value, i) => value === fit[i])) {
    closed = { fit, length: 0, path: {
      origin, toY: layout.toY, pixelsPerHour, stroke: new Path2D(), dots: null, last: null, lone: false, distance: 0,
    } };
    variants.set(step, closed);
  }
  for (let i = closed.length; i < evidence.length; i++) nativeItem(closed.path, evidence.closed[i]!, step);
  closed.length = evidence.length;
  const path: NativeLine = {
    ...closed.path,
    stroke: new Path2D(closed.path.stroke),
    dots: closed.path.dots ? new Path2D(closed.path.dots) : null,
  };
  for (const item of evidence.open) nativeItem(path, item, step);
  return {
    stroke: path.stroke, dots: path.dots, loneEnd: path.lone ? path.last : null, last: path.last,
    openStroke: !path.lone && !!path.last, distance: path.distance, firstHour: origin,
  };
}

interface LinePlaybackPath {
  readonly evidence: Evidence;
  readonly step: boolean;
  readonly dashed: boolean;
  readonly end: Sample | null;
  readonly tipY: number | null;
}

interface LinePlaybackPair {
  readonly origin: number;
  readonly lines: readonly (LinePlaybackPath | null)[];
  readonly seriesIndex: ReadonlyMap<string, number>;
  readonly model: TimeChartModel;
  readonly base: TimeChartLayout;
  readonly widestStroke: number;
  readonly tickWindows: Map<number, TimeChartLayout['rawAxisTicks']>;
}

export interface LinePlayback {
  readonly hour: number;
  readonly fraction: number;
  readonly layout: TimeChartLayout;
  readonly transform: DOMMatrix2DInit;
  readonly lines: LinePlaybackPair['lines'];
  readonly seriesIndex: LinePlaybackPair['seriesIndex'];
  readonly pair: LinePlaybackPair;
}

function sameSeries(first: TimeChartSeriesModel, next: TimeChartSeriesModel): boolean {
  return first.id === next.id && first.key === next.key && first.name === next.name && first.color === next.color
    && first.role === next.role && first.width === next.width && first.opacity === next.opacity
    && first.area === next.area && first.negRed === next.negRed && sameFieldValue(first.dash, next.dash);
}

function sameIdentities(first: TimeChartSeriesModel, next: TimeChartSeriesModel, hour: number, nextHour = hour + 1): boolean {
  const a = first.identities;
  const b = next.identities;
  if (a === b) return true;
  return !!a && !!b && a.length === b.length && a.every((run, i) => {
    const after = b[i]!;
    return sameFieldValue(run, after) || (i === a.length - 1 && run.lastHour === hour && after.lastHour === nextHour
      && sameFieldValue(run, { ...after, lastHour: hour }));
  });
}

const pairs = new WeakMap<TimeChartLayout, WeakMap<TimeChartModel, LinePlaybackPair | null>>();

function pairedLines(first: TimeChartModel, next: TimeChartModel, layout: TimeChartLayout): LinePlaybackPair | null {
  let successors = pairs.get(layout);
  if (!successors) pairs.set(layout, successors = new WeakMap());
  const cached = successors.get(next);
  if (cached !== undefined) return cached;
  let pair: LinePlaybackPair | null = null;
  if (first.series.length === next.series.length && first.series.length > 0
    && first.series.some(series => series.bounded)
    && sameFieldValue(first.legend, next.legend) && sameFieldValue(first.drawnKeys, next.drawnKeys)
    && sameFieldValue(first.followedTileRanks, next.followedTileRanks)
    && first.series.every((series, i) =>
      !series.area && !series.points?.length && sameSeries(series, next.series[i]!))) {
    const origin = first.extent[0];
    const gap = [first, next].some(model => model.gaps?.some(gap => gap.firstHour <= next.hour && gap.lastHour >= first.hour));
    pair = {
      origin,
      model: first,
      base: layout,
      widestStroke: first.series.reduce((width, series) => Math.max(width, series.width ?? 1.75), 1.75),
      tickWindows: new Map(),
      seriesIndex: new Map(first.series.map((series, index) => [series.id, index])),
      lines: first.series.map((series, i) => {
        const evidence = evidenceOf(series, first.hour);
        if (!evidence) return null;
        const successor = next.series[i]!;
        const value = !gap && sameIdentities(series, successor, first.hour)
          ? appendedLineValue(series, successor, first.hour, evidence) : null;
        const step = series.step === true;
        const last = evidence.open.at(-1) ?? evidence.closed[evidence.length - 1];
        return { evidence, step, dashed: !!series.dash?.length || series.role === 'ceiling', end: lineEnd(evidence.head, last, step),
          tipY: value === null || (layout.logShown && !step && value <= 0) ? null : layout.toY(value) };
      }),
    };
  }
  successors.set(next, pair);
  return pair;
}

function visibleTicks(pair: LinePlaybackPair, ticks: TimeChartLayout['rawAxisTicks'], start: number, stop: number) {
  let first = 0;
  let end = ticks.length;
  while (first < end && ticks[first]!.hour < start) first++;
  while (end > first && ticks[end - 1]!.hour > stop) end--;
  if (first === 0 && end === ticks.length) return ticks;
  const key = first * (ticks.length + 1) + end;
  let window = pair.tickWindows.get(key);
  if (!window) pair.tickWindows.set(key, window = ticks.slice(first, end));
  return window;
}

export function playbackLineFrame(
  first: TimeChartModel, next: TimeChartModel, base: TimeChartLayout, fraction: number, zoom?: TimeChartLayout['xDomain'] | null,
): LinePlayback | null {
  if (fraction <= 0 || fraction >= 1 || first.mode !== 'lines' || next.mode !== 'lines' || next.hour !== first.hour + 1
    || next.empty) return null;
  const pair = pairedLines(first, next, base);
  if (!pair) return null;
  const hour = first.hour + fraction;
  const nextWindow = zoom ?? next.view?.x;
  const rawStart = interpolatePosition(first.view?.x?.[0] ?? first.extent[0], nextWindow?.[0] ?? next.extent[0], fraction);
  const rawEnd = Math.min(hour, interpolatePosition(first.view?.x?.[1] ?? first.hour, nextWindow?.[1] ?? next.hour, fraction));
  const start = Math.min(rawStart, rawEnd);
  const stop = Math.max(start + 1, rawEnd);
  const scale = base.plotWidth / (stop - start);
  const toX = (at: number) => base.left + (at - start) * scale;
  const fromX = (x: number) => start + (x - base.left) / scale;
  const playheadX = Math.max(base.left, Math.min(base.left + base.plotWidth, toX(hour)));
  const selected = first.selectedHour;
  const layout: TimeChartLayout = {
    ...base, xDomain: [start, stop], toX, fromX, playheadX, recordedHour: first.hour,
    selectedX: selected != null && selected >= start && selected <= stop ? toX(selected) : null,
    rawAxisTicks: visibleTicks(pair, base.rawAxisTicks, start, stop),
  };
  return {
    hour, fraction, layout, lines: pair.lines, seriesIndex: pair.seriesIndex, pair,
    transform: { a: scale, e: toX(pair.origin) },
  };
}

export function playbackStroke(ctx: Canvas2D, recorded: RecordedLinePath | null, line: LinePlaybackPath, moving: LinePlayback, tip: boolean) {
  const { layout, transform, hour, fraction } = moving;
  const { end } = line;
  const tipY = tip ? line.tipY : null;
  const loneEnd = recorded?.loneEnd;
  const path = recorded || tipY !== null ? new Path2D() : null;
  if (recorded) path!.addPath(recorded.stroke, transform);
  if (end && tipY !== null && path) {
    const y = layout.toY(end[1]);
    if (!recorded?.openStroke || recorded.last?.[0] !== end[0] || recorded.last[1] !== end[1]) path.moveTo(layout.toX(end[0]), y);
    path.lineTo(layout.toX(hour), interpolatePosition(y, tipY, fraction));
  }
  const dots = recorded?.dots ? new Path2D() : null;
  if (dots) dots.addPath(recorded!.dots!, transform);
  return () => {
    if (path) ctx.stroke(path);
    if (dots) {
      ctx.save();
      ctx.setLineDash([]);
      ctx.stroke(dots);
      ctx.restore();
    }
    if (loneEnd && tipY === null) {
      ctx.beginPath();
      ctx.arc(layout.toX(loneEnd[0]), layout.toY(loneEnd[1]), ctx.lineWidth / 2, 0, Math.PI * 2);
      ctx.save();
      ctx.fillStyle = ctx.strokeStyle;
      ctx.fill();
      ctx.restore();
    }
  };
}

const LIVE_HISTORY_ITEMS = 24;

function continuedPath(
  old: LinePlaybackPath, next: LinePlaybackPath, last: Sample | null, origin: number, layout: TimeChartLayout,
): RecordedLinePath | null | false {
  const { evidence: saved } = old;
  const { evidence, step } = next;
  const length = saved.length + saved.open.length;
  const end = evidence.length + evidence.open.length;
  if (step !== old.step || end < length || end - length > LIVE_HISTORY_ITEMS) return false;
  let from = length;
  let extended: WitnessedItem | null = null;
  if (length && !sameFieldValue(itemAt(saved, length - 1), itemAt(evidence, length - 1))) {
    const a = itemAt(saved, length - 1);
    const b = itemAt(evidence, length - 1);
    if (a.isolated || a.stepThrough !== undefined || b.lastHour <= a.lastHour
      || !sameFieldValue(a, { ...b, lastHour: a.lastHour })) return false;
    extended = { firstHour: a.lastHour, lastHour: b.lastHour, value: b.value, joined: true };
    from--;
  }
  if (!matchesPrefix(saved, evidence, from)) return false;
  if (!extended && end === length) return null;
  const path: NativeLine = {
    origin, toY: layout.toY, pixelsPerHour: 0, stroke: new Path2D(), dots: null, last, lone: true, seed: last, distance: 0,
  };
  if (extended) nativeItem(path, extended, step);
  for (let i = length; i < end; i++) {
    const item = itemAt(evidence, i);
    if (next.dashed && !item.joined) return false;
    nativeItem(path, item, step);
  }
  const firstItem = extended ?? itemAt(evidence, length);
  return { stroke: path.stroke, dots: path.dots, loneEnd: path.lone && path.last !== last ? path.last : null,
    last: path.last, openStroke: !path.lone && !!path.last, distance: 0, firstHour: Math.min(last?.[0] ?? Infinity, firstItem.firstHour) };
}

type HistoryPaths = readonly (RecordedLinePath | null)[];

interface HistoryLayer {
  readonly canvas: OffscreenCanvas;
  readonly basis: LinePlayback;
  readonly paths: HistoryPaths;
  readonly dpr: number;
  readonly hover: string | null;
  readonly colour: string;
  readonly ends: WeakMap<LinePlaybackPair, HistoryPaths | false>;
}

type PlaybackStrokes = (ctx: Canvas2D, moving: LinePlayback, paths: HistoryPaths, tip: boolean, prefix?: HistoryPaths) => void;

const historyLayers = new WeakMap<object, HistoryLayer>();

function continuedPaths(layer: HistoryLayer, moving: LinePlayback): HistoryPaths | false {
  const { pair: before, lines: earlier } = layer.basis;
  if (before === moving.pair) return [];
  const { pair, lines } = moving;
  const cached = layer.ends.get(pair);
  if (cached !== undefined) return cached;
  let continued: HistoryPaths | false = false;
  if (before.origin === pair.origin && before.model.hour <= pair.model.hour && earlier.length === lines.length
    && before.model.series.every((s, i) => sameSeries(s, pair.model.series[i]!)
      && sameIdentities(s, pair.model.series[i]!, before.model.hour, pair.model.hour))) {
    const paths: (RecordedLinePath | null)[] = [];
    for (let i = 0; i < lines.length; i++) {
      const a = earlier[i];
      const b = lines[i];
      if (Boolean(a) !== Boolean(b)) break;
      const path = a && b ? continuedPath(a, b, layer.paths[i]?.last ?? null, pair.origin, moving.layout) : null;
      if (path === false) break;
      paths.push(path);
    }
    if (paths.length === lines.length) continued = paths;
  }
  layer.ends.set(pair, continued);
  return continued;
}

function sameLayerFit(layer: HistoryLayer, moving: LinePlayback, dpr: number, hover: string | null, colour: string): boolean {
  const a = layer.basis.layout;
  const b = moving.layout;
  const ratio = b.plotWidth * (a.xDomain[1] - a.xDomain[0]) / (a.plotWidth * (b.xDomain[1] - b.xDomain[0]));
  return layer.dpr === dpr && layer.hover === hover && layer.colour === colour
    && a.width === b.width && a.height === b.height
    && a.top === b.top && a.plotHeight === b.plotHeight && a.logShown === b.logShown
    && a.yDomain[0] === b.yDomain[0] && a.yDomain[1] === b.yDomain[1]
    && a.xDomain[0] <= b.xDomain[0]
    && Math.abs(ratio - 1) * moving.pair.widestStroke * dpr <= .5
    && (a.xDomain[1] >= layer.basis.pair.model.hour || a.xDomain[1] >= b.xDomain[1]);
}

export function drawPlaybackLayers(
  ctx: Canvas2D, moving: LinePlayback, dpr: number, hover: string | null, colour: string, paint: PlaybackStrokes,
): void {
  const key = contextWidgetKey(ctx);
  const { layout, pair } = moving;
  let layer = historyLayers.get(key);
  let live: HistoryPaths | false = false;
  if (layer && sameLayerFit(layer, moving, dpr, hover, colour)) live = continuedPaths(layer, moving);
  if (live === false) {
    const paths = moving.lines.map(line => line && recordedPath(line.evidence, line, pair.origin, layout));
    const width = Math.ceil(layout.width * dpr);
    const height = Math.ceil(layout.height * dpr);
    const canvas = layer?.canvas.width === width && layer.canvas.height === height ? layer.canvas
      : typeof OffscreenCanvas === 'undefined' ? null : new OffscreenCanvas(width, height);
    const target = canvas?.getContext('2d', { colorSpace: (ctx as CanvasRenderingContext2D).getContextAttributes?.()?.colorSpace });
    if (!canvas || !target) {
      paint(ctx, moving, paths, true);
      return;
    }
    target.setTransform(1, 0, 0, 1, 0, 0);
    target.clearRect(0, 0, width, height);
    target.setTransform(dpr, 0, 0, dpr, 0, 0);
    paint(target, moving, paths, false);
    layer = { canvas, basis: moving, paths, dpr, hover, colour, ends: new WeakMap() };
    historyLayers.set(key, layer);
    live = [];
  }
  const held = layer!;
  const a = held.basis.layout;
  const x = layout.toX(a.xDomain[0]);
  const right = layout.toX(a.xDomain[1]);
  const ratio = (right - x) / a.plotWidth;
  const dx = x - ratio * a.left;
  const close = Math.max(Math.abs(x - a.left), Math.abs(right - a.left - a.plotWidth)) * dpr <= .5;
  ctx.drawImage(held.canvas, close ? 0 : dx, 0, held.canvas.width / dpr * (close ? 1 : ratio), held.canvas.height / dpr);
  paint(ctx, moving, live, true, held.paths);
}

export function sameTimeChartHit(first: string | null, next: string | null): boolean {
  if (first === next) return true;
  const a = parseChartInspect(first);
  const b = parseChartInspect(next);
  return (a?.kind === 'plot' || a?.kind === 'line') && (b?.kind === 'plot' || b?.kind === 'line')
    && (a.kind === 'plot' || b.kind === 'plot' || a.seriesId === b.seriesId);
}
