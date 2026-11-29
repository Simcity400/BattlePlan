import { sameFieldValue } from '../laneRuntime.ts';
import { interpolatePosition } from '../motion.ts';
import type { BoundedSeries } from '../plan.ts';
import { boundedLine, boundedLineEvidence, firstIndex, headOf, nextLineEvidence, sameSpanPrefix, spanOverlapping, visitInlineLine, type WitnessedItem } from './history.ts';
import { parseChartInspect } from './hitTest.ts';
import type { PlacedGap, TimeChartLayout } from './layout.ts';
import type { ChartMissingSpan, ChartStackModel, TimeChartModel, TimeChartSeriesModel } from './model.ts';
import { prepareColumns, prepareRows, prepareStack, sameChartIdentities, type ColumnTail, type RowTail, type StackTail } from './playbackShapes.ts';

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

function knownHeadAt(series: TimeChartSeriesModel, bounded: BoundedSeries, hour: number): boolean {
  const proof = series.headProof;
  const head = bounded.headValue;
  return proof?.hour === hour && proof.value === series.headValue && (series.headHour ?? hour) === hour
    && !series.absentReason && (head === undefined || head.kind === 'known' || head.kind === 'zero')
    && !spanOverlapping(bounded.missing, hour) && !spanOverlapping(bounded.partial, hour)
    && !spanOverlapping(series.missingSpans, hour) && !spanOverlapping(series.partialSpans, hour);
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
    || !knownHeadAt(first, a, hour) || !knownHeadAt(next, b, hour + 1)
    || !sameSpanPrefix(a.missing, b.missing, hour) || !sameSpanPrefix(a.partial, b.partial, hour)
    || !sameSpanPrefix(first.missingSpans, next.missingSpans, hour)
    || !sameSpanPrefix(first.partialSpans, next.partialSpans, hour) || !sameBuckets(a, b)) return null;
  const head = before.head;
  const after = nextLineEvidence(a, b, scale, headOf(next, hour + 1), before);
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

function inlineSpanAt(spans: readonly ChartMissingSpan[] | undefined, hour: number): boolean {
  return spans?.some(span => span.firstHour <= hour && hour <= span.lastHour) ?? false;
}

function sameInlineSpanPrefix(first: readonly ChartMissingSpan[] | undefined, next: readonly ChartMissingSpan[] | undefined, through: number): boolean {
  if (first === next) return true;
  const prefix = (spans: readonly ChartMissingSpan[] | undefined) => spans?.filter(span => span.firstHour <= through) ?? [];
  const a = prefix(first);
  const b = prefix(next);
  return a.length === b.length && a.every((span, i) => span.firstHour === b[i]!.firstHour
    && Math.min(span.lastHour, through) === Math.min(b[i]!.lastHour, through));
}

function inlineTail(first: TimeChartSeriesModel, next: TimeChartSeriesModel, hour: number): number | null | undefined {
  const a = first.points;
  const b = next.points;
  const old = a?.at(-1);
  const head = b?.at(-1);
  if (!a || !b || !old || !head || old.hour > hour || head.hour > hour + 1
    || old.value === null || head.value === null || old.approximate || head.approximate
    || first.headProof?.hour !== hour || first.headProof.value !== old.value
    || next.headProof?.hour !== hour + 1 || next.headProof.value !== head.value
    || !first.headHolder || first.headHolder !== next.headHolder || first.step !== next.step
    || inlineSpanAt(first.missingSpans, hour) || inlineSpanAt(next.missingSpans, hour + 1)
    || inlineSpanAt(first.partialSpans, hour) || inlineSpanAt(next.partialSpans, hour + 1)
    || !sameInlineSpanPrefix(first.missingSpans, next.missingSpans, hour)
    || !sameInlineSpanPrefix(first.partialSpans, next.partialSpans, hour)) return undefined;
  if (old.hour !== hour || head.hour !== hour + 1) {
    return first.step && a.length === b.length && sameFieldValue(a, b) ? null : undefined;
  }
  const extended = b.length === a.length && a.length >= 2 && a[a.length - 2]!.value === old.value
    && sameFieldValue(old, { ...head, hour });
  const prefix = a.length - Number(extended);
  if ((!extended && b.length !== a.length + 1) || !a.every((point, i) => i >= prefix || sameFieldValue(point, b[i]))) return undefined;
  return first.step ? old.value : head.value;
}

export interface LinePlaybackPath {
  readonly paths: readonly VisiblePath[];
  readonly end: Sample | null;
  readonly tipY: number | null;
}

interface VisiblePath {
  readonly points: readonly (readonly [hour: number, y: number])[];
  readonly horizontal: number;
  readonly distance: number;
  readonly last: boolean;
}

type EmitVertex = (hour: number, y: number, startsPath: boolean) => void;

function visiblePaths(paths: readonly (readonly Sample[])[], layout: TimeChartLayout, from: number, to: number, dashed: boolean,
  emit?: EmitVertex,
): VisiblePath[] {
  const low = firstIndex(paths.length, i => paths[i]!.at(-1)![0] < from);
  const high = firstIndex(paths.length, i => paths[i]![0]![0] <= to);
  const visible: VisiblePath[] = [];
  const scale = layout.plotWidth / (layout.xDomain[1] - layout.xDomain[0]);
  for (let i = emit ? 0 : low; i < (emit ? paths.length : high); i++) {
    const path = paths[i]!;
    const inWindow = i >= low && i < high;
    const start = inWindow ? Math.max(0, firstIndex(path.length, j => path[j]![0] < from) - 1) : 0;
    const stop = inWindow ? Math.min(path.length, firstIndex(path.length, j => path[j]![0] <= to) + 1) : 0;
    let horizontal = 0;
    let distance = 0;
    const addLength = (hours: number, dy: number) => {
      if (dy === 0) horizontal += hours;
      else distance += Math.hypot(hours * scale, dy);
    };
    const points: Sample[] = [];
    let lastHour = 0;
    let lastY = 0;
    for (let j = emit || dashed ? 0 : start; j < (emit ? path.length : stop); j++) {
      const [hour, value] = path[j]!;
      const y = layout.toY(value);
      emit?.(hour, y, j === 0);
      if (dashed && j > 0 && j <= start) addLength(hour - lastHour, y - lastY);
      if (j >= start && j < stop) points.push([hour, y]);
      lastHour = hour;
      lastY = y;
    }
    if (!inWindow) continue;
    const head = points[0]!;
    const tail = points.at(-1)!;
    if (head[0] < from) {
      const second = points[1]!;
      const y = interpolatePosition(head[1], second[1], (from - head[0]) / (second[0] - head[0]));
      points[0] = [from, y];
      if (dashed) addLength(from - head[0], y - head[1]);
    }
    if (tail[0] > to) {
      const prior = points[points.length - 2]!;
      points[points.length - 1] = [to, interpolatePosition(prior[1], tail[1], (to - prior[0]) / (tail[0] - prior[0]))];
    }
    visible.push({ points, horizontal, distance, last: i === paths.length - 1 && stop === path.length && tail[0] <= to });
  }
  return visible;
}

export interface RecordedLineGeometry {
  readonly from: number;
  readonly to: number;
  readonly lines: Map<TimeChartSeriesModel, LinePlaybackPath>;
}

const recordedGeometry = new WeakMap<TimeChartLayout, RecordedLineGeometry>();

export function recordedLineGeometry(model: TimeChartModel, layout: TimeChartLayout): RecordedLineGeometry | undefined {
  if (model.mode !== 'lines' || !model.series.some(series => series.bounded || series.points?.length)) return undefined;
  let geometry = recordedGeometry.get(layout);
  if (!geometry) {
    const span = layout.xDomain[1] - layout.xDomain[0];
    const width = model.series.reduce((widest, series) => Math.max(widest, series.width ?? 1.75), 1.75);
    const padding = (width / 2 + 2) * (span + 1) / layout.plotWidth;
    geometry = { from: layout.xDomain[0] - padding, to: layout.xDomain[1] + 1 + padding, lines: new Map() };
    recordedGeometry.set(layout, geometry);
  }
  return geometry;
}

function retainInlinePath(
  geometry: RecordedLineGeometry, series: TimeChartSeriesModel, layout: TimeChartLayout, hour: number,
): LinePlaybackPath {
  const paths: Sample[][] = [];
  const end = visitInlineLine(series, hour, (at, value, startsPath) => {
    if (startsPath) paths.push([]);
    paths.at(-1)!.push([at, value]);
  });
  const line = {
    paths: visiblePaths(paths, layout, geometry.from, geometry.to, !!series.dash?.length || series.role === 'ceiling'),
    end, tipY: null,
  };
  geometry.lines.set(series, line);
  return line;
}

export function retainLinePath(
  geometry: RecordedLineGeometry, series: TimeChartSeriesModel, bounded: BoundedSeries,
  layout: TimeChartLayout, hour: number, emit?: EmitVertex,
): LinePlaybackPath {
  const { paths, end } = boundedLine(series, bounded, hour);
  const line = {
    paths: visiblePaths(paths, layout, geometry.from, geometry.to, !!series.dash?.length || series.role === 'ceiling', emit),
    end, tipY: null,
  };
  geometry.lines.set(series, line);
  return line;
}

interface LinePlaybackPair {
  readonly lines: readonly (LinePlaybackPath | null)[];
  readonly seriesIndex: ReadonlyMap<string, number>;
  readonly visibleSeries: readonly number[];
  readonly dots: readonly number[];
  readonly tails: readonly number[];
  readonly base: TimeChartLayout;
  readonly gaps: readonly IndexedGap[];
  readonly span: number;
  readonly tickWindows: Map<number, TimeChartLayout['rawAxisTicks']>;
  readonly stack?: StackTail;
  readonly column?: ColumnTail;
  readonly rows?: readonly (RowTail | null)[];
}

export interface LinePlayback {
  readonly hour: number;
  readonly fraction: number;
  readonly layout: TimeChartLayout;
  readonly lines: LinePlaybackPair['lines'];
  readonly seriesIndex: LinePlaybackPair['seriesIndex'];
  readonly visibleSeries: LinePlaybackPair['visibleSeries'];
  readonly dots: LinePlaybackPair['dots'];
  readonly tails: LinePlaybackPair['tails'];
  readonly recordedMarkers: TimeChartLayout['markers'];
  readonly stack?: StackTail;
  readonly column?: ColumnTail;
  readonly rows?: readonly (RowTail | null)[];
}

function sameSeries(first: TimeChartSeriesModel, next: TimeChartSeriesModel): boolean {
  return first.id === next.id && first.key === next.key && first.name === next.name && first.color === next.color
    && first.role === next.role && first.width === next.width && first.opacity === next.opacity
    && first.area === next.area && first.negRed === next.negRed && !!first.bounded === !!next.bounded
    && sameFieldValue(first.dash, next.dash);
}

interface IndexedGap {
  readonly placed: PlacedGap;
  readonly lastThrough: number;
}

function indexGaps(layout: TimeChartLayout): readonly IndexedGap[] {
  let lastThrough = -Infinity;
  return [...layout.gaps].sort((a, b) => a.gap.firstHour - b.gap.firstHour).map(placed => {
    lastThrough = Math.max(lastThrough, placed.gap.lastHour);
    return { placed, lastThrough };
  });
}

const layouts = new WeakMap<TimeChartLayout, {
  gaps: readonly IndexedGap[];
  successors: WeakMap<TimeChartModel, LinePlaybackPair | null>;
}>();

function stackWitnesses(stack: ChartStackModel, hour: number) {
  const sample = firstIndex(stack.hours.length, i => stack.hours[i]! <= hour) - 1;
  const lines = stack.playbackHead?.lines;
  if (sample < 0 || !lines?.length) return null;
  const byId = new Map(lines.map(line => [line.series.id, line]));
  const active = stack.bands.filter(band => !band.outside?.[sample]);
  if (active.length !== lines.length || byId.size !== lines.length || !active.every(band => {
    const line = byId.get(band.id);
    return line?.series.key === band.key && line.recorded === band.values[sample];
  })) return null;
  return byId;
}

function provenStack(first: TimeChartModel, next: TimeChartModel): boolean {
  const a = first.stack;
  const b = next.stack;
  if (!a || !b) return false;
  if (a.step) return true;
  const current = stackWitnesses(a, first.hour);
  const after = stackWitnesses(b, next.hour);
  return !!current && !!after && current.size === after.size && [...current].every(([id, witness]) => {
    const nextWitness = after.get(id);
    return !!nextWitness && appendedLineValue(witness.series, nextWitness.series, first.hour) !== null;
  });
}

export function prepareLinePlayback(
  first: TimeChartModel, next: TimeChartModel, layout: TimeChartLayout,
  zoom?: TimeChartLayout['xDomain'] | null, dpr = 1, nextLayout?: () => TimeChartLayout | null,
): LinePlaybackPair | null {
  const nextWindow = next.mode === 'rows' ? null : zoom ?? next.view?.x;
  const nextEnd = Math.min(nextWindow?.[1] ?? next.hour, next.hour);
  const nextStart = Math.min(nextWindow?.[0] ?? next.extent[0], nextEnd);
  const nextStop = Math.max(nextStart + 1, nextEnd);
  const span = Math.max(layout.xDomain[1] - layout.xDomain[0], nextStop - nextStart);
  if (span > layout.plotWidth * dpr || nextStart < layout.xDomain[0] || nextStop > layout.xDomain[1] + 1) return null;
  let prepared = layouts.get(layout);
  if (!prepared) layouts.set(layout, prepared = { gaps: indexGaps(layout), successors: new WeakMap() });
  const { successors } = prepared;
  const cached = successors.get(next);
  if (cached !== undefined) return cached;
  successors.set(next, null);
  if (first.mode !== next.mode || next.hour !== first.hour + 1 || next.empty
    || first.playbackHolder === null || first.playbackHolder !== next.playbackHolder
    || !sameFieldValue(first.overlays, next.overlays)
    || !sameFieldValue(first.legend, next.legend) || !sameFieldValue(first.drawnKeys, next.drawnKeys)
    || !sameFieldValue(first.followedTileRanks, next.followedTileRanks)) return null;
  const cuts = (model: TimeChartModel) => model.gaps?.some(item => item.firstHour <= next.hour && item.lastHour >= first.hour);
  const gap = cuts(first) || cuts(next);
  let shapes: Pick<LinePlaybackPair, 'stack' | 'column' | 'rows'> = {};
  let lines: LinePlaybackPair['lines'] = [];
  const visibleSeries: number[] = [];
  const dots: number[] = [];
  const tails: number[] = [];
  if (first.mode === 'lines') {
    const geometry = recordedLineGeometry(first, layout);
    if (!geometry || first.series.length !== next.series.length
      || !first.series.every((series, i) => sameSeries(series, next.series[i]!))) return null;
    let inlineCovered = false;
    let heldArea = false;
    lines = first.series.map((series, i) => {
      const spans = series.missingSpans;
      const missing = series.bounded ? spanOverlapping(spans, geometry.from, geometry.to) !== undefined
        : spans?.some(span => span.lastHour > geometry.from && span.firstHour < geometry.to);
      if (!series.bounded && !series.points?.length) {
        if (missing) visibleSeries.push(i);
        if (missing || headOf(series, first.hour)) dots.push(i);
        return null;
      }
      const successor = next.series[i]!;
      const visible = geometry.lines.get(series) ?? (series.bounded
        ? retainLinePath(geometry, series, series.bounded, layout, first.hour)
        : retainInlinePath(geometry, series, layout, first.hour));
      const value = !gap && sameChartIdentities(series, successor, first.hour)
        ? series.bounded ? appendedLineValue(series, successor, first.hour) : inlineTail(series, successor, first.hour) : undefined;
      if (!series.bounded && value !== undefined) inlineCovered = true;
      const tipY = value == null || (layout.logShown && !series.step && value <= 0) ? null : layout.toY(value);
      const reach = (series.width ?? 1.75) / 2 * (layout.xDomain[1] - layout.xDomain[0]) / layout.plotWidth;
      if (series.area && tipY === null && visible.paths.some(path =>
        path.points.at(-1)![0] + reach >= layout.xDomain[0] && path.points[0]![0] <= layout.xDomain[1] + 1)) heldArea = true;
      if (visible.paths.length || missing) {
        visibleSeries.push(i);
        dots.push(i);
      }
      if (tipY !== null) tails.push(i);
      return {
        ...visible,
        tipY,
      };
    });
    if (heldArea || (first.series.some(series => series.points?.length) && !inlineCovered)) return null;
  } else {
    if (gap) return null;
    if (first.mode === 'stack') {
      if (!provenStack(first, next)) return null;
      const stack = prepareStack(first, next);
      if (!stack) return null;
      shapes = { stack };
    } else if (first.mode === 'columns') {
      const column = prepareColumns(first, next, layout, nextLayout);
      if (!column) return null;
      shapes = { column };
    } else {
      const rows = prepareRows(first, next);
      if (!rows) return null;
      shapes = { rows };
    }
  }
  const pair = { base: layout, span, tickWindows: new Map(), lines, visibleSeries, dots, tails, gaps: prepared.gaps, ...shapes,
    seriesIndex: new Map(first.series.map((series, index) => [series.id, index])) };
  successors.set(next, pair);
  return pair;
}

function visibleGaps(gaps: readonly IndexedGap[], start: number, through: number): readonly PlacedGap[] {
  const first = firstIndex(gaps.length, i => gaps[i]!.lastThrough < start);
  const end = firstIndex(gaps.length, i => gaps[i]!.placed.gap.firstHour <= through);
  const visible: PlacedGap[] = [];
  for (let i = first; i < end; i++) {
    const { placed } = gaps[i]!;
    if (placed.gap.lastHour >= start) visible.push(placed);
  }
  return visible.sort((a, b) => a.index - b.index);
}

function visibleTicks(pair: LinePlaybackPair, start: number, stop: number): TimeChartLayout['rawAxisTicks'] {
  const ticks = pair.base.rawAxisTicks;
  const first = firstIndex(ticks.length, i => ticks[i]!.hour < start);
  const end = firstIndex(ticks.length, i => ticks[i]!.hour <= stop);
  if (first === 0 && end === ticks.length) return ticks;
  const key = first * (ticks.length + 1) + end;
  let window = pair.tickWindows.get(key);
  if (!window) pair.tickWindows.set(key, window = ticks.slice(first, end));
  return window;
}

function visibleItems<T>(items: readonly T[], before: (item: T) => boolean, through: (item: T) => boolean): readonly T[] {
  const first = firstIndex(items.length, i => before(items[i]!));
  const end = firstIndex(items.length, i => through(items[i]!));
  return first === 0 && end === items.length ? items : items.slice(first, end);
}

function visibleMarkers(
  base: TimeChartLayout, from: number, through: number, toX: TimeChartLayout['toX'],
): TimeChartLayout['markers'] {
  return visibleItems(base.markers,
    mark => (mark.members?.at(-1) ?? mark.marker).hour < from,
    mark => (mark.members?.[0] ?? mark.marker).hour <= through,
  ).flatMap(mark => {
    if (!mark.members) return [{ ...mark, x: toX(mark.marker.hour) }];
    const members = visibleItems(mark.members, member => member.hour < from, member => member.hour <= through);
    if (members.length === 0) return [];
    if (mark.marker.hour >= from && mark.marker.hour <= through) return [{ ...mark, members, x: toX(mark.marker.hour) }];
    const marker = members[0]!;
    return [{ ...mark, marker, members, x: toX(marker.hour), kind: 'tick', size: base.markerLaneHeight >= 20 ? 8 : 6 }];
  });
}

export function playbackLineFrame(
  first: TimeChartModel, next: TimeChartModel, base: TimeChartLayout, fraction: number,
  zoom?: TimeChartLayout['xDomain'] | null, dpr = 1,
): LinePlayback | null {
  if (fraction <= 0 || fraction >= 1) return null;
  const pair = layouts.get(base)?.successors.get(next);
  if (!pair || pair.span > base.plotWidth * dpr) return null;
  const hour = first.hour + fraction;
  if (pair.column) return { hour, fraction, layout: base, lines: pair.lines, seriesIndex: pair.seriesIndex,
    visibleSeries: pair.visibleSeries, dots: pair.dots, tails: pair.tails, recordedMarkers: base.markers, column: pair.column };
  const firstWindow = pair.rows ? null : zoom ?? first.view?.x;
  const nextWindow = pair.rows ? null : zoom ?? next.view?.x;
  const rawStart = interpolatePosition(firstWindow?.[0] ?? first.extent[0], nextWindow?.[0] ?? next.extent[0], fraction);
  const rawEnd = Math.min(hour, interpolatePosition(firstWindow?.[1] ?? first.hour, nextWindow?.[1] ?? next.hour, fraction));
  const start = Math.min(rawStart, rawEnd);
  const stop = Math.max(start + 1, rawEnd);
  if (stop - start > base.plotWidth * dpr) return null;
  const toX = (at: number) => base.left + ((at - start) / (stop - start)) * base.plotWidth;
  const fromX = (x: number) => start + ((x - base.left) / base.plotWidth) * (stop - start);
  const playheadX = Math.max(base.left, Math.min(base.left + base.plotWidth, toX(hour)));
  const selected = first.selectedHour;
  const ticks = visibleTicks(pair, start, Math.min(stop, first.hour));
  const layout: TimeChartLayout = {
    ...base, xDomain: [start, stop], toX, fromX, playheadX, recordedHour: first.hour,
    selectedX: selected != null && selected >= start && selected <= stop ? toX(selected) : null,
    rawAxisTicks: ticks,
    markers: visibleMarkers(base, start, stop, toX),
    gaps: visibleGaps(pair.gaps, start, Math.min(stop, first.hour)),
    ...(pair.rows && base.rows ? { rows: { ...base.rows, xDomain: [start, stop], toX, axisTicks: ticks } } : {}),
  };
  return {
    hour, fraction, layout, lines: pair.lines, seriesIndex: pair.seriesIndex, visibleSeries: pair.visibleSeries, dots: pair.dots, tails: pair.tails, recordedMarkers: base.markers,
    stack: pair.stack, rows: pair.rows,
  };
}

export function sameTimeChartHit(first: string | null, next: string | null): boolean {
  if (first === next) return true;
  const a = parseChartInspect(first);
  const b = parseChartInspect(next);
  return (a?.kind === 'plot' || a?.kind === 'line') && (b?.kind === 'plot' || b?.kind === 'line')
    && (a.kind === 'plot' || b.kind === 'plot' || a.seriesId === b.seriesId);
}
