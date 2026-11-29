import type { Canvas2D } from '../../charts/textWidth.ts';
import { contextWidgetKey } from '../../draw/kit.ts';
import { sameFieldValue } from '../laneRuntime.ts';
import { interpolatePosition } from '../motion.ts';
import type { BoundedSeries } from '../plan.ts';
import { boundedLine, boundedLineEvidence, headOf, lineEnd, type WitnessedItem } from './history.ts';
import { parseChartInspect } from './hitTest.ts';
import type { TimeChartLayout } from './layout.ts';
import type { ChartMissingSpan, TimeChartModel, TimeChartSeriesModel } from './model.ts';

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

interface LinePlaybackPath {
  readonly evidence: Evidence;
  readonly step: boolean;
  readonly dashed: boolean;
  readonly end: Sample | null;
  readonly tipY: number | null;
}

interface LinePlaybackPair {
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
  readonly zoom: TimeChartLayout['xDomain'] | null;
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
    const gap = [first, next].some(model => model.gaps?.some(gap => gap.firstHour <= next.hour && gap.lastHour >= first.hour));
    pair = {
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
    zoom: zoom ?? null,
  };
}

interface TailStroke {
  readonly path: Path2D | null;
  readonly end: Sample;
  readonly extend: boolean;
  readonly distance: number;
  readonly slope: number;
}

interface PlaybackTail {
  readonly origin: number;
  readonly scale: number;
  readonly strokes: readonly (readonly TailStroke[])[];
  readonly gaps: TimeChartLayout['gaps'];
  readonly missing: readonly (readonly ChartMissingSpan[] | undefined)[];
}

function vertexAtOrAfter(path: readonly Sample[], hour: number): number {
  let lo = 0;
  let hi = path.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (path[mid]![0] < hour) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

function horizontalScale(layout: TimeChartLayout): number {
  return layout.plotWidth / (layout.xDomain[1] - layout.xDomain[0]);
}

function prepareTail(moving: LinePlayback, cut: number, dpr: number): PlaybackTail {
  const { pair, layout } = moving;
  const scale = horizontalScale(layout);
  const origin = pair.model.extent[0];
  const margin = pair.widestStroke / 2 + HISTORY_TOLERANCE / dpr;
  const first = layout.fromX(cut - margin);
  const last = layout.fromX(layout.left + layout.plotWidth + 1 + margin);
  const stripStart = layout.fromX(cut - 2 - 1 / dpr);
  return {
    origin, scale,
    gaps: layout.gaps.filter(({ gap }) => Math.max(gap.lastHour, gap.firstHour) >= stripStart),
    missing: pair.model.series.map(series => series.missingSpans?.filter(span => span.lastHour >= stripStart)),
    strokes: pair.model.series.map((series, index) => {
      const line = pair.lines[index];
      if (!line || !series.bounded) return [];
      const { paths } = boundedLine(series, series.bounded, pair.model.hour);
      const strokes: TailStroke[] = [];
      for (let i = 0; i < paths.length; i++) {
        const points = paths[i]!;
        const end = points.at(-1)!;
        if (end[0] < first || points[0]![0] > last) continue;
        const extend = line.tipY !== null && line.end?.[0] === end[0] && line.end[1] === end[1] && i === paths.length - 1;
        const start = Math.max(0, vertexAtOrAfter(points, first) - 1);
        const stop = Math.min(points.length - 1, vertexAtOrAfter(points, last));
        const path = points.length === 1 ? null : new Path2D();
        let distance = 0;
        let slope = 0;
        if (path) {
          const initial = points[start]!;
          const following = points[start + 1];
          const proportion = following && initial[0] < first
            ? (first - initial[0]) / (following[0] - initial[0]) : 0;
          const startY = layout.toY(initial[1]);
          path.moveTo(proportion ? first - origin : initial[0] - origin,
            proportion ? interpolatePosition(startY, layout.toY(following![1]), proportion) : startY);
          for (let j = start + 1; j <= stop; j++) {
            const [hour, value] = points[j]!;
            path.lineTo(hour - origin, layout.toY(value));
          }
          if (line.dashed) {
            for (let j = 1; j <= start + Number(proportion > 0); j++) {
              const a = points[j - 1]!;
              const b = points[j]!;
              const dx = b[0] - a[0];
              const segment = Math.hypot(dx * scale, layout.toY(b[1]) - layout.toY(a[1]));
              const portion = j <= start ? 1 : proportion;
              distance += portion * segment;
              if (segment > 0) slope += portion * dx * dx * scale / segment;
            }
          }
        }
        strokes.push({ path, end, extend: extend && end[0] <= last, distance, slope });
      }
      if (line.tipY !== null && line.end && line.end[0] <= last && !strokes.some(stroke => stroke.extend)) {
        strokes.push({ path: null, end: line.end, extend: true, distance: 0, slope: 0 });
      }
      return strokes;
    }),
  };
}

export function playbackStroke(
  ctx: Canvas2D, tail: PlaybackTail, index: number, moving: LinePlayback, point: (ctx: Canvas2D, x: number, y: number) => void,
): () => void {
  const { layout, hour, fraction } = moving;
  const scale = horizontalScale(layout);
  const transform = { a: scale, e: layout.toX(tail.origin) };
  const strokes = tail.strokes[index]!.map(({ path, end, extend, distance, slope }) => {
    const visible = path || extend ? new Path2D() : null;
    const x = layout.toX(end[0]);
    const y = layout.toY(end[1]);
    if (path) visible!.addPath(path, transform);
    if (extend) {
      if (!path) visible!.moveTo(x, y);
      visible!.lineTo(layout.toX(hour), interpolatePosition(y, moving.lines[index]!.tipY!, fraction));
    }
    return { visible, x, y, phase: distance + (scale - tail.scale) * slope };
  });
  return () => {
    for (const { visible, x, y, phase } of strokes) {
      if (visible) {
        ctx.lineDashOffset = phase;
        ctx.stroke(visible);
      } else {
        point(ctx, x, y);
      }
    }
  };
}

const LIVE_HISTORY_ITEMS = 24;

function coversPrefix(saved: Evidence, evidence: Evidence, frontier: number): boolean {
  const length = saved.length + saved.open.length;
  const end = evidence.length + evidence.open.length;
  if (end < length || end - length > LIVE_HISTORY_ITEMS) return false;
  if (length === 0) return end === 0 || itemAt(evidence, 0).firstHour >= frontier;
  const a = itemAt(saved, length - 1);
  const b = itemAt(evidence, length - 1);
  if (sameFieldValue(a, b)) {
    if (end > length) {
      const appended = itemAt(evidence, length);
      const start = appended.joined ? a.stepThrough ?? a.lastHour : appended.firstHour;
      if (start < frontier) return false;
    }
    return matchesPrefix(saved, evidence, length - 1);
  }
  return !a.isolated && a.stepThrough === undefined && a.lastHour >= frontier && b.lastHour > a.lastHour
    && sameFieldValue(a, { ...b, lastHour: a.lastHour }) && matchesPrefix(saved, evidence, length - 1);
}

interface HistoryLayer {
  readonly canvas: OffscreenCanvas;
  readonly basis: LinePlayback;
  readonly cut: number;
  readonly dpr: number;
  readonly hover: string | null;
  readonly style: string;
  readonly colorSpace: PredefinedColorSpace | undefined;
  readonly x: number;
  readonly y: number;
  pair: LinePlaybackPair;
  tail: PlaybackTail;
}

type PlaybackPaint = (ctx: Canvas2D, tail: PlaybackTail | null, cut: number) => void;

const historyLayers = new WeakMap<object, HistoryLayer>();

export function releaseLineHistory(key: object): void {
  const layer = historyLayers.get(key);
  if (!layer) return;
  historyLayers.delete(key);
  layer.canvas.width = 0;
  layer.canvas.height = 0;
}

function layerCoversHistory(layer: HistoryLayer, { pair, lines }: LinePlayback): boolean {
  if (layer.pair === pair) return true;
  const before = layer.basis.pair.model;
  const after = pair.model;
  const frontier = layer.basis.layout.fromX(layer.cut + pair.widestStroke / 2 + HISTORY_TOLERANCE / layer.dpr);
  return before.hour <= after.hour && before.series.length === after.series.length
    && sameFieldValue(before.gaps, after.gaps)
    && before.series.every((s, i) => {
      const next = after.series[i]!;
      const a = layer.basis.lines[i];
      const b = lines[i];
      return sameSeries(s, next) && sameIdentities(s, next, before.hour, after.hour)
        && sameFieldValue(s.missingSpans, next.missingSpans)
        && (a && b ? a.step === b.step && coversPrefix(a.evidence, b.evidence, frontier) : a === b);
    });
}

const HISTORY_TOLERANCE = 0.5;
const colorSpaces = new WeakMap<Canvas2D, PredefinedColorSpace | null>();

function historyColorSpace(ctx: Canvas2D): PredefinedColorSpace | undefined {
  let space = colorSpaces.get(ctx);
  if (space === undefined) {
    space = (ctx as CanvasRenderingContext2D).getContextAttributes?.()?.colorSpace ?? null;
    colorSpaces.set(ctx, space);
  }
  return space ?? undefined;
}

function sameLayerFit(layer: HistoryLayer, moving: LinePlayback, dpr: number, hover: string | null, style: string,
  colorSpace: PredefinedColorSpace | undefined): boolean {
  const a = layer.basis.layout;
  const b = moving.layout;
  if (layer.dpr !== dpr || layer.hover !== hover || layer.style !== style || layer.colorSpace !== colorSpace
    || a.width !== b.width || a.height !== b.height || a.left !== b.left || a.plotWidth !== b.plotWidth
    || a.top !== b.top || a.plotHeight !== b.plotHeight || a.axisY !== b.axisY || a.logShown !== b.logShown
    || a.yDomain[0] !== b.yDomain[0] || a.yDomain[1] !== b.yDomain[1] || !sameFieldValue(layer.basis.zoom, moving.zoom)) return false;
  const pad = moving.pair.widestStroke / 2 + 2;
  const left = a.left - pad;
  const right = a.left + a.plotWidth + pad;
  return Math.max(Math.abs(b.toX(a.fromX(left)) - left), Math.abs(b.toX(a.fromX(right)) - right)) * dpr <= HISTORY_TOLERANCE;
}

export function drawPlaybackLayers(
  ctx: Canvas2D, moving: LinePlayback, dpr: number, hover: string | null, style: string, paint: PlaybackPaint,
): void {
  const key = contextWidgetKey(ctx);
  const { layout, pair } = moving;
  const colorSpace = historyColorSpace(ctx);
  let layer = historyLayers.get(key);
  if (!layer || !sameLayerFit(layer, moving, dpr, hover, style, colorSpace) || !layerCoversHistory(layer, moving)) {
    const x = Math.floor(layout.left * dpr) / dpr;
    const y = Math.floor((layout.top - 2) * dpr) / dpr;
    const width = Math.ceil((layout.left + layout.plotWidth + 1 - x) * dpr);
    const height = Math.ceil((layout.axisY + 3 - y) * dpr);
    const trail = pair.widestStroke / 2 + HISTORY_TOLERANCE / dpr;
    const cut = Math.floor(Math.max(layout.left, Math.min(layout.left + layout.plotWidth, layout.toX(pair.model.hour) - trail)) * dpr) / dpr;
    let canvas = layer?.canvas;
    if (canvas && (canvas.width !== width || canvas.height !== height || layer?.colorSpace !== colorSpace)) {
      releaseLineHistory(key);
      canvas = undefined;
    }
    canvas ??= typeof OffscreenCanvas !== 'undefined' ? new OffscreenCanvas(width, height) : undefined;
    const target = canvas?.getContext('2d', { colorSpace });
    if (!canvas || !target || typeof ctx.drawImage !== 'function') {
      paint(ctx, prepareTail(moving, -Infinity, dpr), -Infinity);
      return;
    }
    target.setTransform(1, 0, 0, 1, 0, 0);
    target.clearRect(0, 0, width, height);
    target.setTransform(dpr, 0, 0, dpr, -x * dpr, -y * dpr);
    target.save();
    target.beginPath();
    target.rect(x, y, cut - x, height / dpr);
    target.clip();
    paint(target, null, cut);
    target.restore();
    layer = { canvas, basis: moving, cut, dpr, hover, style, colorSpace, x, y, pair, tail: prepareTail(moving, cut, dpr) };
    historyLayers.set(key, layer);
  } else if (layer.pair !== pair) {
    layer.pair = pair;
    layer.tail = prepareTail(moving, layer.cut, dpr);
  }
  ctx.drawImage(layer.canvas, layer.x, layer.y, layer.canvas.width / dpr, layer.canvas.height / dpr);
  ctx.save();
  ctx.beginPath();
  ctx.rect(layer.cut, layer.y, layer.x + layer.canvas.width / dpr - layer.cut, layer.canvas.height / dpr);
  ctx.clip();
  paint(ctx, layer.tail, layer.cut);
  ctx.restore();
}

export function sameTimeChartHit(first: string | null, next: string | null): boolean {
  if (first === next) return true;
  const a = parseChartInspect(first);
  const b = parseChartInspect(next);
  return (a?.kind === 'plot' || a?.kind === 'line') && (b?.kind === 'plot' || b?.kind === 'line')
    && (a.kind === 'plot' || b.kind === 'plot' || a.seriesId === b.seriesId);
}
