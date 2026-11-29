import type { Canvas2D } from '../../charts/textWidth.ts';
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
  return (head !== undefined && head.kind !== 'known' && head.kind !== 'zero')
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
  readonly end: Sample | null;
}

interface NativeLine {
  readonly origin: number;
  readonly toY: TimeChartLayout['toY'];
  readonly stroke: Path2D;
  dots: Path2D | null;
  last: Sample | null;
  lone: boolean;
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
    path.stroke.lineTo(hour - path.origin, path.toY(value));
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
    if (path.lone && path.last) nativeDot(path, path.last[0], path.last[1]);
    path.last = null;
  }
  visitItemVertices(item, step, path.last?.[1], path, nativeVertex);
}

interface NativeHistory {
  readonly fit: readonly number[];
  readonly path: NativeLine;
  length: number;
}

const nativeHistory = new WeakMap<Evidence['closed'], Map<boolean, NativeHistory>>();

function recordedPath(evidence: Evidence, step: boolean, origin: number, layout: TimeChartLayout): RecordedLinePath {
  let variants = nativeHistory.get(evidence.closed);
  if (!variants) nativeHistory.set(evidence.closed, variants = new Map());
  const fit = [origin, layout.top, layout.plotHeight, layout.yDomain[0], layout.yDomain[1], Number(layout.logShown)];
  let closed = variants.get(step);
  if (!closed || closed.length > evidence.length || !closed.fit.every((value, i) => value === fit[i])) {
    closed = { fit, length: 0, path: { origin, toY: layout.toY, stroke: new Path2D(), dots: null, last: null, lone: false } };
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
  const last = evidence.open.at(-1) ?? evidence.closed[evidence.length - 1];
  return { stroke: path.stroke, dots: path.dots, loneEnd: path.lone ? path.last : null, end: lineEnd(evidence.head, last, step) };
}

interface LinePlaybackPath {
  readonly recorded: RecordedLinePath;
  readonly tipY: number | null;
}

interface LinePlaybackPair {
  readonly origin: number;
  readonly lines: readonly (LinePlaybackPath | null)[];
}

export interface LinePlayback {
  readonly hour: number;
  readonly fraction: number;
  readonly layout: TimeChartLayout;
  readonly transform: DOMMatrix2DInit;
  readonly lines: LinePlaybackPair['lines'];
}

function sameSeries(first: TimeChartSeriesModel, next: TimeChartSeriesModel): boolean {
  return first.id === next.id && first.key === next.key && first.name === next.name && first.color === next.color
    && first.role === next.role && first.width === next.width && first.opacity === next.opacity
    && first.area === next.area && first.negRed === next.negRed && sameFieldValue(first.dash, next.dash);
}

function sameIdentities(first: TimeChartSeriesModel, next: TimeChartSeriesModel, hour: number): boolean {
  const a = first.identities;
  const b = next.identities;
  if (a === b) return true;
  return !!a && !!b && a.length === b.length && a.every((run, i) => {
    const after = b[i]!;
    return sameFieldValue(run, after) || (i === a.length - 1 && run.lastHour === hour && after.lastHour === hour + 1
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
      lines: first.series.map((series, i) => {
        const evidence = evidenceOf(series, first.hour);
        if (!evidence) return null;
        const successor = next.series[i]!;
        const value = !gap && sameIdentities(series, successor, first.hour)
          ? appendedLineValue(series, successor, first.hour, evidence) : null;
        return {
          recorded: recordedPath(evidence, series.step === true, origin, layout),
          tipY: value === null ? null : layout.toY(value),
        };
      }),
    };
  }
  successors.set(next, pair);
  return pair;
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
    ...base, xDomain: [start, stop], toX, fromX, playheadX,
    selectedX: selected != null && selected >= start && selected <= stop ? toX(selected) : null,
    rawAxisTicks: base.rawAxisTicks.filter(tick => tick.hour >= start && tick.hour <= stop),
    markers: base.markers.filter(mark => mark.marker.hour >= start && mark.marker.hour <= stop)
      .map(mark => ({ ...mark, x: toX(mark.marker.hour) })),
    gaps: base.gaps.flatMap(placed => {
      const from = Math.max(start, placed.gap.firstHour);
      const to = Math.min(stop, first.hour, placed.gap.lastHour);
      if (from > to) return [];
      const x1 = Math.min(base.left + base.plotWidth, Math.max(toX(from) + 2, toX(to)));
      return [{ ...placed, x0: Math.max(base.left, Math.min(toX(from), x1 - 2)), x1 }];
    }),
  };
  return {
    hour, fraction, layout, lines: pair.lines,
    transform: { a: scale, e: toX(pair.origin) },
  };
}

export function playbackStroke(ctx: Canvas2D, line: LinePlaybackPath, moving: LinePlayback) {
  const { recorded, tipY } = line;
  const { layout, transform, hour, fraction } = moving;
  const { end, loneEnd } = recorded;
  const path = new Path2D();
  path.addPath(recorded.stroke, transform);
  if (end && tipY !== null) {
    const y = layout.toY(end[1]);
    if (loneEnd) path.moveTo(layout.toX(end[0]), y);
    path.lineTo(layout.toX(hour), interpolatePosition(y, tipY, fraction));
  }
  const dots = recorded.dots ? new Path2D() : null;
  if (dots) dots.addPath(recorded.dots!, transform);
  return () => {
    ctx.stroke(path);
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

export function sameTimeChartHit(first: string | null, next: string | null): boolean {
  if (first === next) return true;
  const a = parseChartInspect(first);
  const b = parseChartInspect(next);
  return (a?.kind === 'plot' || a?.kind === 'line') && (b?.kind === 'plot' || b?.kind === 'line')
    && (a.kind === 'plot' || b.kind === 'plot' || a.seriesId === b.seriesId);
}
