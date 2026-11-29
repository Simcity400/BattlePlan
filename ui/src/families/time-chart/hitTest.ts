import type { FamilyTooltipEntry, TooltipListItem } from '../host/tooltips.ts';
import { interpolatePosition } from '../motion.ts';
import type { BoundedSeries } from '../plan.ts';
import { formatDateHover, formatDateOnly, formatRational, formatRecordedPercent, formatScalar, formatShare, formatShareRatio, notRecordedLabel } from '../valueFormat.ts';
import { firstIndex, headOf, openRunValue, spanOverlapping } from './history.ts';
import { chartGapLeft, chartGapRight, formatChartAxisValue, gapVisible, type TimeChartLayout } from './layout.ts';
import { seriesLookAt, type ChartMissingSpan, type ChartStackModel, type ChartValueFormat, type TimeChartModel, type TimeChartSeriesModel } from './model.ts';
import type { LinePlayback } from './playback.ts';
import { hitChartRows, hitMovingRows, rowsTooltip } from './rows.ts';

const NEGATIVE_SWATCH = 'var(--short-ink)';

export type ParsedChartInspect =
  | { readonly kind: 'marker'; readonly index: number; readonly hour?: number }
  | { readonly kind: 'label'; readonly seriesId: string }
  | { readonly kind: 'gap'; readonly index: number; readonly hour?: number }
  | { readonly kind: 'fold'; readonly index: number; readonly hour?: number }
  | { readonly kind: 'month'; readonly index: number; readonly hour?: number }
  | { readonly kind: 'line'; readonly seriesId: string; readonly hour: number }
  | { readonly kind: 'plot'; readonly hour: number };

export function parseChartInspect(key: string | null | undefined): ParsedChartInspect | null {
  if (!key) return null;
  if (key.startsWith('marker:')) {
    const [rawIndex, rawHour] = key.slice(7).split('@');
    const index = Number(rawIndex);
    const hour = rawHour === undefined ? undefined : Number(rawHour);
    if (!Number.isInteger(index) || index < 0 || (hour !== undefined && !Number.isFinite(hour))) return null;
    return hour === undefined ? { kind: 'marker', index } : { kind: 'marker', index, hour };
  }
  if (key.startsWith('label:')) {
    const seriesId = key.slice(6);
    return seriesId ? { kind: 'label', seriesId } : null;
  }
  if (key.startsWith('gap:')) {
    const [rawIndex, rawHour] = key.slice(4).split('@');
    const index = Number(rawIndex);
    const hour = rawHour === undefined ? undefined : Number(rawHour);
    if (!Number.isInteger(index) || index < 0 || (hour !== undefined && !Number.isFinite(hour))) return null;
    return hour === undefined ? { kind: 'gap', index } : { kind: 'gap', index, hour };
  }
  if (key.startsWith('fold:')) {
    const [rawIndex, rawHour] = key.slice(5).split('@');
    const index = Number(rawIndex);
    const hour = rawHour === undefined ? undefined : Number(rawHour);
    if (!Number.isInteger(index) || index < 0 || (hour !== undefined && !Number.isFinite(hour))) return null;
    return hour === undefined ? { kind: 'fold', index } : { kind: 'fold', index, hour };
  }
  if (key.startsWith('month:')) {
    const [rawIndex, rawHour] = key.slice(6).split('@');
    const index = Number(rawIndex);
    const hour = rawHour === undefined ? undefined : Number(rawHour);
    if (!Number.isInteger(index) || index < 0 || (hour !== undefined && !Number.isFinite(hour))) return null;
    return hour === undefined ? { kind: 'month', index } : { kind: 'month', index, hour };
  }
  if (key.startsWith('line:')) {
    const at = key.lastIndexOf('@');
    if (at <= 5) return null;
    const seriesId = key.slice(5, at);
    const hour = Number(key.slice(at + 1));
    return seriesId && Number.isFinite(hour) ? { kind: 'line', seriesId, hour } : null;
  }
  if (key.startsWith('plot:')) {
    const hour = Number(key.slice(5));
    return Number.isFinite(hour) ? { kind: 'plot', hour } : null;
  }
  return null;
}

function sampleBoundedAt(
  bounded: BoundedSeries,
  hour: number,
  scale: number,
  head: readonly [hour: number, value: number] | null,
): { readonly value: number; readonly min: number; readonly max: number; readonly exact: boolean } | null {
  if (bounded.runs && bounded.runs.length > 0) {
    let lo = 0;
    let hi = bounded.runs.length - 1;
    while (lo <= hi) {
      const mid = (lo + hi) >>> 1;
      const run = bounded.runs.at(mid)!;
      if (hour < run.firstHour) hi = mid - 1;
      else if (hour > run.lastHour) lo = mid + 1;
      else {
        const v = run.value * scale;
        return { value: v, min: v, max: v, exact: true };
      }
    }
    return null;
  }
  const drawn = head?.[0] === hour && !spanOverlapping(bounded.missing, hour) ? head[1] : openRunValue(bounded, scale, hour);
  if (drawn !== undefined) return { value: drawn, min: drawn, max: drawn, exact: true };
  const idx = Math.floor((hour - bounded.from) / bounded.binHours);
  if (idx < 0 || idx >= bounded.buckets.length) return null;
  if (idx === bounded.buckets.closedLength && bounded.straddling === 'cut' && bounded.straddlingRuns?.length) {
    for (const run of bounded.straddlingRuns) {
      if (hour < run.firstHour) break;
      if (hour <= run.lastHour) {
        const v = run.value * scale;
        return { value: v, min: v, max: v, exact: true };
      }
    }
    return null;
  }
  const bucket = bounded.buckets.at(idx);
  if (!bucket || hour < bucket.firstHour || hour > bucket.lastHour) return null;
  const exact = !bucket.hasBreak && (bucket.firstHour === bucket.lastHour || bucket.minValue === bucket.maxValue);
  return { value: bucket.lastValue * scale, min: bucket.minValue * scale, max: bucket.maxValue * scale, exact };
}

export function sampleSeriesValueAt(
  series: TimeChartSeriesModel,
  hour: number,
  until: number,
): { readonly value: number; readonly min: number; readonly max: number; readonly exact: boolean; readonly raw?: bigint; readonly denominator?: bigint } | null {
  if (hour > until || readingSpan(series, series.missingSpans, hour)) return null;
  if (series.bounded) {
    const sampled = sampleBoundedAt(series.bounded, hour, series.valueScale ?? 1, headOf(series, until));
    if (sampled) return sampled;
  }
  if (series.points && series.points.length > 0) {
    const pointSample = (pt: { readonly value: number | null; readonly raw?: bigint; readonly denominator?: bigint; readonly min?: number | null; readonly max?: number | null; readonly approximate?: boolean }) => {
      if (pt.value === null) return null;
      const min = pt.min != null && Number.isFinite(pt.min) ? pt.min : pt.value;
      const max = pt.max != null && Number.isFinite(pt.max) ? pt.max : pt.value;
      return {
        value: pt.value,
        min,
        max,
        exact: !pt.approximate && min === max,
        ...(pt.raw !== undefined && pt.denominator !== undefined ? { raw: pt.raw, denominator: pt.denominator } : {}),
      };
    };
    const points = series.points;
    const index = firstIndex(points.length, i => points[i]!.hour <= hour);
    const prev = points[index - 1];
    const next = points[index];
    if (next && next.hour <= until) {
      if (!prev || prev.value === null) return null;
      if (series.step || next.value === null || prev.approximate) {
        return pointSample(prev);
      }
      const f = (hour - prev.hour) / Math.max(1, next.hour - prev.hour);
      const v = prev.value + f * (next.value - prev.value);
      return { value: v, min: v, max: v, exact: true };
    }
    if (prev && prev.value !== null) {
      return pointSample(prev);
    }
  }
  if (series.headValue != null && Number.isFinite(series.headValue) && hour === (series.headHour ?? until)) {
    return { value: series.headValue, min: series.headValue, max: series.headValue, exact: true };
  }
  return null;
}

function readingSpan(series: TimeChartSeriesModel, spans: readonly ChartMissingSpan[] | undefined, hour: number): ChartMissingSpan | undefined {
  return series.bounded ? spanOverlapping(spans, hour) : spans?.find(span => span.firstHour <= hour && hour <= span.lastHour);
}

export function hitTestTimeChart(
  model: TimeChartModel,
  layout: TimeChartLayout,
  point: readonly [number, number],
  playback?: LinePlayback,
): string | null {
  const key = hitRecordedTimeChart(model, layout, point, playback);
  const marker = playback ? parseChartInspect(key) : null;
  if (marker?.kind !== 'marker') return key;
  const shown = layout.markers.find(mark => mark.index === marker.index);
  return shown && playback!.recordedMarkers.find(mark => mark.index === marker.index)?.marker === shown.marker ? key : null;
}

function labelHit(labels: TimeChartLayout['endLabels'], px: number, py: number): string | null {
  for (const label of labels) {
    if (px >= label.x - 4 && px <= label.x + label.width + 4 && py >= label.y - label.height / 2 - 2 && py <= label.y + label.height / 2 + 2) {
      return `label:${label.seriesId}`;
    }
  }
  return null;
}

const movingLabelHits = new WeakMap<TimeChartLayout['endLabels'], { readonly px: number; readonly py: number; readonly key: string | null }>();

function movingLabelHit(labels: TimeChartLayout['endLabels'], px: number, py: number): string | null {
  const held = movingLabelHits.get(labels);
  if (held?.px === px && held.py === py) return held.key;
  const key = labelHit(labels, px, py);
  movingLabelHits.set(labels, { px, py, key });
  return key;
}

function hitRecordedTimeChart(
  model: TimeChartModel,
  layout: TimeChartLayout,
  point: readonly [number, number],
  moving?: LinePlayback,
): string | null {
  const [px, py] = point;
  if (px < 0 || py < 0 || px > layout.width || py > layout.height) return null;
  if (layout.rows) return moving ? hitMovingRows(layout.rows, point, moving) : hitChartRows(layout.rows, point);

  const label = moving ? movingLabelHit(layout.endLabels, px, py) : labelHit(layout.endLabels, px, py);
  if (label) return label;

  if (layout.markerLaneHeight > 0 && py >= layout.baseY && py <= layout.axisY + 2 && px >= layout.left - 8 && px <= layout.left + layout.plotWidth + 8) {
    let best: (typeof layout.markers)[number] | null = null;
    let bestDist = 11;
    for (const m of layout.markers) {
      const d = Math.abs(px - m.x);
      if (d <= bestDist) {
        bestDist = d;
        best = m;
      }
    }
    if (best) return `marker:${best.index}@${best.marker.hour}`;
  }

  if (px < layout.left || px > layout.left + layout.plotWidth || py < layout.top - 4 || py > layout.baseY + 4) {
    return null;
  }

  if (model.mode === 'columns') {
    for (const col of layout.columns) {
      if (px >= col.x && px <= col.x + col.width) {
        if (col.kind === 'fold') {
          const hour = col.foldMonths?.[0]?.firstHour;
          return hour !== undefined ? `fold:${col.index}@${hour}` : `fold:${col.index}`;
        }
        const hour = col.month?.firstHour;
        return hour !== undefined ? `month:${col.index}@${hour}` : `month:${col.index}`;
      }
    }
    return null;
  }

  const rawHour = Math.round(layout.fromX(px));
  const clampedHour = Math.max(Math.floor(layout.xDomain[0]), Math.min(Math.floor(model.hour), rawHour));

  for (const gap of layout.gaps) {
    if (!gapVisible(layout, gap)) continue;
    const right = chartGapRight(layout, gap);
    if (px <= right && px >= chartGapLeft(layout, gap, right)) {
      const gapLast = Math.min(Math.floor(model.hour), Math.floor(gap.gap.lastHour));
      const gapHour = Math.max(Math.floor(gap.gap.firstHour), Math.min(gapLast, clampedHour));
      return `gap:${gap.index}@${gapHour}`;
    }
  }

  if (moving && model.mode === 'lines') {
    return hitMovingLines(model, layout, px, py, moving) ?? `plot:${clampedHour}`;
  } else if (moving?.stack && model.mode === 'stack' && model.stack && model.stack.hours.length > 0) {
    return hitMovingStack(model, model.stack, layout, px, py, moving, clampedHour) ?? `plot:${clampedHour}`;
  } else if (model.mode === 'lines') {
    let bestId: string | null = null;
    let bestDist = 9;
    for (const s of model.series) {
      const sampled = sampleSeriesValueAt(s, clampedHour, model.hour);
      if (!sampled) continue;
      const sy = layout.toY(sampled.value);
      const d = Math.abs(py - sy);
      if (d <= bestDist) {
        bestDist = d;
        bestId = s.id;
      }
    }
    if (bestId) return `line:${bestId}@${clampedHour}`;
  } else if (model.mode === 'stack' && model.stack && model.stack.hours.length > 0) {
    const hours = model.stack.hours;
    const at = firstIndex(hours.length, i => hours[i]! <= clampedHour) - 1;
    const band = at >= 0 ? stackBandAt(model.stack, layout, at, py) : null;
    if (band !== null) return `line:${band}@${clampedHour}`;
  }

  return `plot:${clampedHour}`;
}

function stackBandAt(stack: ChartStackModel, layout: TimeChartLayout, at: number, py: number): string | null {
  let posAcc = 0;
  let negAcc = 0;
  for (const band of stack.bands) {
    const v = band.values[at];
    if (v == null || !Number.isFinite(v) || band.outside?.[at]) continue;
    const base = v >= 0 ? posAcc : negAcc;
    const yBot = layout.toY(base);
    const yTop = layout.toY(base + v);
    if (v >= 0) posAcc += v;
    else negAcc += v;
    if (py >= Math.min(yTop, yBot) && py <= Math.max(yTop, yBot)) return band.id;
  }
  return null;
}

const HIT_REACH = 9;

interface EndGroup {
  readonly lo: readonly number[];
  readonly hi: readonly number[];
  readonly series: readonly number[];
  readonly widest: readonly number[];
}

interface LineTail {
  readonly series: number;
  readonly hour: number;
  readonly y0: number;
  readonly y1: number;
}

interface LineCandidate {
  readonly dist: number;
  readonly series: number;
  readonly hour: number;
}

interface LineHits {
  readonly toY: TimeChartLayout['toY'];
  readonly ranges: readonly (readonly number[] | undefined)[];
  readonly endHours: readonly number[];
  readonly ends: readonly EndGroup[];
  readonly tails: readonly LineTail[];
  recorded?: { readonly py: number; readonly round: number; readonly floor: number; readonly ceil: number; readonly best: LineCandidate | null };
  near?: { readonly py: number; readonly tails: readonly { readonly tail: LineTail; readonly low: number }[] };
}

const movingLineHits = new WeakMap<LinePlayback['lines'], LineHits>();

function endGroup(entries: { lo: number; hi: number; series: number }[]): EndGroup {
  entries.sort((a, b) => a.lo - b.lo || a.hi - b.hi || a.series - b.series);
  const lo: number[] = [];
  const hi: number[] = [];
  const series: number[] = [];
  const widest: number[] = [];
  for (const entry of entries) {
    const last = lo.length - 1;
    if (last >= 0 && lo[last] === entry.lo && hi[last] === entry.hi) {
      series[last] = entry.series;
      continue;
    }
    lo.push(entry.lo);
    hi.push(entry.hi);
    series.push(entry.series);
    const prior = widest[last];
    widest.push(prior !== undefined && hi[prior]! > entry.hi ? prior : last + 1);
  }
  return { lo, hi, series, widest };
}

function lineHitsOf(model: TimeChartModel, layout: TimeChartLayout, playback: LinePlayback): LineHits {
  const held = movingLineHits.get(playback.lines);
  if (held?.toY === layout.toY) return held;
  const ranges: (readonly number[] | undefined)[] = [];
  const byHour = new Map<number, { lo: number; hi: number; series: number }[]>();
  const addEnd = (hour: number, lo: number, hi: number, series: number) => {
    let group = byHour.get(hour);
    if (!group) byHour.set(hour, group = []);
    group.push({ lo, hi, series });
  };
  const addVertices = (points: readonly (readonly [number, number])[], start: number, step: number, series: number) => {
    const hour = points[start]![0];
    let lo = Infinity;
    let hi = -Infinity;
    for (let i = start; i >= 0 && i < points.length && points[i]![0] === hour; i += step) {
      lo = Math.min(lo, points[i]![1]);
      hi = Math.max(hi, points[i]![1]);
    }
    addEnd(hour, lo, hi, series);
  };
  const tails: LineTail[] = [];
  for (const series of playback.dots) {
    const line = playback.lines[series];
    if (!line) {
      const head = headOf(model.series[series]!, model.hour);
      if (head) addEnd(head[0], layout.toY(head[1]), layout.toY(head[1]), series);
      continue;
    }
    const range: number[] = [];
    for (const path of line.paths) {
      range.push(path.points[0]![0], path.points.at(-1)![0]);
      addVertices(path.points, 0, 1, series);
      addVertices(path.points, path.points.length - 1, -1, series);
    }
    ranges[series] = range;
    if (line.tipY !== null && line.end && line.paths.some(path => path.last)) {
      tails.push({ series, hour: line.end[0], y0: layout.toY(line.end[1]), y1: line.tipY });
    }
  }
  const endHours = [...byHour.keys()].sort((a, b) => a - b);
  tails.sort((a, b) => a.y0 - b.y0 || a.y1 - b.y1 || a.hour - b.hour || a.series - b.series);
  const distinct = tails.filter((tail, i) => {
    const after = tails[i + 1];
    return !after || after.y0 !== tail.y0 || after.y1 !== tail.y1 || after.hour !== tail.hour;
  });
  const hits: LineHits = { toY: layout.toY, ranges, endHours, ends: endHours.map(hour => endGroup(byHour.get(hour)!)), tails: distinct };
  movingLineHits.set(playback.lines, hits);
  return hits;
}

function nearestEnd(group: EndGroup, py: number): { readonly dist: number; readonly series: number } {
  const count = group.lo.length;
  const above = firstIndex(count, i => group.lo[i]! <= py);
  let dist = Infinity;
  let series = -1;
  if (above > 0) {
    const widest = group.widest[above - 1]!;
    dist = Math.max(0, py - group.hi[widest]!);
    series = group.series[widest]!;
  }
  if (above < count) {
    const below = group.lo[above]! - py;
    if (below < dist || (below === dist && group.series[above]! > series)) {
      dist = below;
      series = group.series[above]!;
    }
  }
  return { dist, series };
}

function recordedLineCandidate(
  model: TimeChartModel, layout: TimeChartLayout, playback: LinePlayback, hits: LineHits,
  py: number, round: number, floor: number, ceil: number,
): LineCandidate | null {
  let best: LineCandidate | null = null;
  for (const series of playback.dots) {
    const range = hits.ranges[series];
    if (!range) continue;
    const path = firstIndex(range.length / 2, i => range[i * 2]! <= floor) - 1;
    if (path < 0 || ceil > range[path * 2 + 1]!) continue;
    const s = model.series[series]!;
    const hour = s.step ? floor : round;
    const sampled = sampleSeriesValueAt(s, hour, model.hour);
    if (!sampled) continue;
    const dist = Math.abs(py - layout.toY(sampled.value));
    if (dist <= HIT_REACH && (!best || dist <= best.dist)) best = { dist, series, hour };
  }
  return best;
}

function hitMovingLines(model: TimeChartModel, layout: TimeChartLayout, px: number, py: number, playback: LinePlayback): string | null {
  const hits = lineHitsOf(model, layout, playback);
  const perHour = layout.plotWidth / (layout.xDomain[1] - layout.xDomain[0]);
  const reach = HIT_REACH / perHour;
  const hour = layout.fromX(px);
  if (hour > playback.hour + reach) return null;
  let best: LineCandidate | null = null;
  const consider = (dist: number, series: number, at: number) => {
    if (dist <= HIT_REACH && (!best || dist < best.dist || (dist === best.dist && series > best.series))) best = { dist, series, hour: at };
  };

  const round = Math.round(hour);
  const floor = Math.floor(hour);
  const ceil = Math.ceil(hour);
  let recorded = hits.recorded;
  if (recorded?.py !== py || recorded.round !== round || recorded.floor !== floor || recorded.ceil !== ceil) {
    recorded = { py, round, floor, ceil, best: recordedLineCandidate(model, layout, playback, hits, py, round, floor, ceil) };
    hits.recorded = recorded;
  }
  if (recorded.best) consider(recorded.best.dist, recorded.best.series, recorded.best.hour);

  const { endHours, ends } = hits;
  const low = Math.max(hour - reach, layout.xDomain[0]);
  for (let g = firstIndex(endHours.length, i => endHours[i]! < low); g < endHours.length && endHours[g]! <= hour + reach; g++) {
    const near = nearestEnd(ends[g]!, py);
    consider(Math.hypot((hour - endHours[g]!) * perHour, near.dist), near.series, endHours[g]!);
  }

  if (hits.tails.length > 0 && hour > model.hour) {
    let near = hits.near;
    if (near?.py !== py) {
      near = {
        py,
        tails: hits.tails
          .map(tail => ({ tail, low: Math.max(0, Math.min(tail.y0, tail.y1) - py, py - Math.max(tail.y0, tail.y1)) }))
          .filter(item => item.low <= HIT_REACH)
          .sort((a, b) => a.low - b.low),
      };
      hits.near = near;
    }
    const past = Math.max(0, hour - playback.hour) * perHour;
    const at = Math.min(hour, playback.hour);
    for (const { tail, low } of near.tails) {
      if (Math.hypot(past, low) > ((best as LineCandidate | null)?.dist ?? HIT_REACH)) break;
      const tipY = interpolatePosition(tail.y0, tail.y1, playback.fraction);
      const y = interpolatePosition(tail.y0, tipY, (at - tail.hour) / (playback.hour - tail.hour));
      consider(Math.hypot(past, py - y), tail.series, tail.hour);
    }
  }
  const won = best as LineCandidate | null;
  return won ? `line:${model.series[won.series]!.id}@${won.hour}` : null;
}

interface StackHits {
  readonly toY: TimeChartLayout['toY'];
  readonly recordedAt: number;
  readonly top: readonly number[];
  readonly next: readonly number[];
  readonly zeroY: number;
  readonly yTop: readonly number[];
  readonly yNext: readonly number[];
  recorded?: { readonly at: number; readonly py: number; readonly band: string | null };
  near?: { readonly py: number; readonly bands: readonly number[] };
}

const movingStackHits = new WeakMap<NonNullable<LinePlayback['stack']>, StackHits>();

function stackHitsOf(stack: ChartStackModel, layout: TimeChartLayout, tail: NonNullable<LinePlayback['stack']>, hour: number): StackHits {
  const held = movingStackHits.get(tail);
  if (held?.toY === layout.toY) return held;
  const recordedAt = firstIndex(stack.hours.length, i => stack.hours[i]! <= hour) - 1;
  const top: number[] = [];
  const next: number[] = [];
  let acc = 0;
  let accNext = 0;
  stack.bands.forEach((band, i) => {
    acc += band.values[recordedAt] ?? 0;
    accNext += tail.bands[i] ?? 0;
    top.push(acc);
    next.push(accNext);
  });
  const hits: StackHits = {
    toY: layout.toY, recordedAt, top, next, zeroY: layout.toY(0),
    yTop: top.map(value => layout.toY(value)), yNext: next.map(value => layout.toY(value)),
  };
  movingStackHits.set(tail, hits);
  return hits;
}

function hitMovingStack(
  model: TimeChartModel, stack: ChartStackModel, layout: TimeChartLayout, px: number, py: number,
  playback: LinePlayback, clampedHour: number,
): string | null {
  const hour = layout.fromX(px);
  if (hour > playback.hour || !playback.stack) return null;
  const hits = stackHitsOf(stack, layout, playback.stack, model.hour);
  const recordedBand = (at: number) => {
    if (hits.recorded?.at !== at || hits.recorded.py !== py) hits.recorded = { at, py, band: stackBandAt(stack, layout, at, py) };
    return hits.recorded.band;
  };
  if (stack.step) {
    const at = firstIndex(stack.hours.length, i => stack.hours[i]! <= hour) - 1;
    const band = at >= 0 ? recordedBand(at) : null;
    return band === null ? null : `line:${band}@${Math.min(Math.floor(hour), Math.floor(model.hour))}`;
  }
  if (hour <= model.hour) {
    const at = firstIndex(stack.hours.length, i => stack.hours[i]! <= clampedHour) - 1;
    const band = at >= 0 ? recordedBand(at) : null;
    return band === null ? null : `line:${band}@${clampedHour}`;
  }
  if (hits.near?.py !== py) {
    const bands: number[] = [];
    for (let i = 0; i < stack.bands.length; i++) {
      const edges = [hits.yTop[i]!, hits.yNext[i]!, i > 0 ? hits.yTop[i - 1]! : hits.zeroY, i > 0 ? hits.yNext[i - 1]! : hits.zeroY];
      if (py >= Math.min(...edges) && py <= Math.max(...edges)) bands.push(i);
    }
    hits.near = { py, bands };
  }
  const along = (hour - model.hour) / playback.fraction;
  const edgeAt = (i: number) => {
    if (i < 0) return hits.zeroY;
    const tip = layout.toY(interpolatePosition(hits.top[i]!, hits.next[i]!, playback.fraction));
    return interpolatePosition(hits.yTop[i]!, tip, along);
  };
  for (const i of hits.near.bands) {
    const top = edgeAt(i);
    const bottom = edgeAt(i - 1);
    if (py >= Math.min(top, bottom) && py <= Math.max(top, bottom)) return `line:${stack.bands[i]!.id}@${Math.floor(model.hour)}`;
  }
  return null;
}

function formatExactFigure(value: number, model: TimeChartModel, format: ChartValueFormat, raw?: bigint, denominator?: bigint): string {
  if (raw !== undefined && denominator !== undefined) {
    if (format === 'share') {
      return raw >= 0n && raw <= denominator * 100n
        ? formatShareRatio(raw, denominator * 100n)
        : formatRational(raw, denominator, { maxDecimals: 5, percent: true });
    }
    if (format === 'percent' || format === 'signedPercent') {
      return formatRational(raw, denominator, { maxDecimals: 5, percent: true, signed: format === 'signedPercent' });
    }
    if (format === 'signed1') {
      if (raw === 0n) return '0';
      return formatRational(raw, denominator, { maxDecimals: 2, signed: true });
    }
    const decimals = model.yAxis.exactDecimals ?? model.yAxis.decimals ?? 0;
    const absWhole = (raw < 0n ? -raw : raw) / denominator;
    if (decimals > 0 && (format === 'number' || absWhole < 1000n || model.yAxis.exactDecimals !== undefined)) {
      return formatRational(raw, denominator, { maxDecimals: decimals });
    }
    return formatRational(raw, denominator, { maxDecimals: 0 });
  }
  if (format === 'share') {
    return value >= 0 && value <= 100 ? formatShare(value / 100) : formatRecordedPercent(value);
  }
  if (format === 'percent' || format === 'signedPercent') {
    return formatRecordedPercent(value, { signed: format === 'signedPercent' });
  }
  if (format === 'signed1') {
    if (value === 0) return '0';
    return formatScalar(value, { decimals: 0, maxDecimals: 2, signed: true });
  }
  const decimals = model.yAxis.exactDecimals ?? model.yAxis.decimals ?? 0;
  if (decimals > 0 && (Math.abs(value) < 1000 || model.yAxis.exactDecimals !== undefined)) {
    return formatScalar(value, { decimals: 0, maxDecimals: decimals });
  }
  return formatScalar(value, 'integer');
}

function artUrlOf(slot: { readonly art: { readonly status: string; readonly url?: string } } | undefined): string | undefined {
  return slot?.art.status === 'ready' ? slot.art.url : undefined;
}

function seriesTooltipItemsAt(model: TimeChartModel, hour: number, only?: string, mergeHover = false): TooltipListItem[] {
  const entries: { readonly sortVal: number; readonly item: TooltipListItem }[] = [];
  if (model.mode === 'stack' && model.stack && model.stack.hours.length > 0) {
    if (hour > model.hour) return [];
    const hours = model.stack.hours;
    const at = firstIndex(hours.length, i => hours[i]! <= hour) - 1;
    const anyBandAt = at >= 0 && model.stack.bands.some(band => (
      (band.values[at] !== null && band.values[at] !== undefined && Number.isFinite(band.values[at]) && !band.outside?.[at])
      || Boolean(!band.outside?.[at] && band.missingReason?.[at])
    ));
    if (at >= 0 && !anyBandAt && !(model.stack.total?.values[at] != null) && !model.stack.total?.missingReason?.[at]) {
      return [];
    }
    const insideGrouped = model.stack.bucketed
      ? true
      : Boolean(model.stack.reduced && model.stack.hours[at] !== hour && at + 1 < model.stack.hours.length);
    if (at >= 0 && (insideGrouped || model.stack.hoverPendingMessage)) {
      return mergeHover && model.hoverDetail?.hour === hour
        ? []
        : [{
            label: model.measureTitle,
            missingReason: insideGrouped
              ? 'This hour is inside a grouped span; its figures come from the read of this hour'
              : model.stack.hoverPendingMessage!,
            tone: 'muted',
          }];
    }
    if (at >= 0) {
      const totalVal = model.stack.total?.values[at];
      const totalExact = model.stack.total?.exact?.[at];
      const totalMissing = model.stack.total?.missingReason?.[at];
      const totalItem: TooltipListItem | null = totalVal !== null && totalVal !== undefined && Number.isFinite(totalVal)
        ? { label: model.measureTitle, value: formatExactFigure(totalVal, model, model.yAxis.format, totalExact?.raw, totalExact?.denominator), strong: true }
        : totalMissing
          ? { label: model.measureTitle, missingReason: totalMissing, tone: 'muted', strong: true }
          : null;
      for (const band of model.stack.bands) {
        if (only !== undefined && band.id !== only) continue;
        const v = band.values[at];
        if (v === null || v === undefined || !Number.isFinite(v) || band.outside?.[at]) {
          const reason = !band.outside?.[at] ? band.missingReason?.[at] : null;
          if (reason) {
            const look = seriesLookAt(band, hour);
            const flagUrl = artUrlOf(look.flag);
            entries.push({
              sortVal: -Infinity,
              item: {
                label: look.name,
                missingReason: reason,
                swatch: look.color,
                tone: 'muted',
                ...(flagUrl ? { countryFlag: { flag: flagUrl } } : {}),
              },
            });
          }
          continue;
        }
        const bandExact = band.exact?.[at];
        const look = seriesLookAt(band, hour);
        const flagUrl = artUrlOf(look.flag);
        if (v === 0 && band.clampedZeroReason) {
          entries.push({
            sortVal: -Infinity,
            item: {
              label: look.name,
              missingReason: band.clampedZeroReason,
              swatch: look.color,
              tone: 'muted',
              ...(flagUrl ? { countryFlag: { flag: flagUrl } } : {}),
            },
          });
          continue;
        }
        entries.push({
          sortVal: v,
          item: {
            label: look.name,
            value: formatExactFigure(v, model, model.stack.bandFormat ?? model.yAxis.format, bandExact?.raw, bandExact?.denominator),
            swatch: look.color,
            ...(flagUrl ? { countryFlag: { flag: flagUrl } } : {}),
          },
        });
      }
      entries.sort((a, b) => b.sortVal - a.sortVal);
      const bandItems = entries.map(e => e.item);
      if (totalItem && only === undefined) {
        if (bandItems.length > 0) bandItems[0] = { ...bandItems[0]!, divider: true };
        return [totalItem, ...bandItems];
      }
      return bandItems;
    }
  } else {
    for (const s of model.series) {
      if (only !== undefined && s.id !== only) continue;
      const look = seriesLookAt(s, hour);
      const flagUrl = artUrlOf(look.flag);
      const iconUrl = artUrlOf(s.icon);
      if (s.exact && s.exact.hour === hour) {
        if (s.exact.value === null) {
          entries.push({
            sortVal: -Infinity,
            item: {
              label: look.name,
              missingReason: s.exact.reason ?? notRecordedLabel(),
              swatch: look.color,
              tone: 'muted',
              ...(flagUrl ? { countryFlag: { flag: flagUrl } } : {}),
            },
          });
        } else {
          const negative = s.negRed && (s.exact.raw !== undefined ? s.exact.raw < 0n : s.exact.value < 0);
          entries.push({
            sortVal: s.exact.value,
            item: {
              label: look.name,
              value: formatExactFigure(s.exact.value, model, model.yAxis.format, s.exact.raw, s.exact.denominator),
              swatch: negative ? NEGATIVE_SWATCH : look.color,
              tone: negative ? 'negative' : undefined,
              ...(flagUrl ? { countryFlag: { flag: flagUrl } } : {}),
              ...(iconUrl ? { icon: iconUrl } : {}),
            },
          });
        }
        continue;
      }
      const missingSpan = readingSpan(s, s.missingSpans, hour);
      if (missingSpan) {
        entries.push({
          sortVal: -Infinity,
          item: {
            label: look.name,
            missingReason: missingSpan.reason,
            swatch: look.color,
            tone: 'muted',
            ...(flagUrl ? { countryFlag: { flag: flagUrl } } : {}),
          },
        });
        continue;
      }
      const sampled = sampleSeriesValueAt(s, hour, model.hour);
      if (!sampled) {
        if (s.absentReason) {
          entries.push({
            sortVal: -Infinity,
            item: {
              label: look.name,
              missingReason: s.absentReason,
              swatch: look.color,
              tone: 'muted',
              ...(flagUrl ? { countryFlag: { flag: flagUrl } } : {}),
            },
          });
        }
        continue;
      }
      if (!sampled.exact && sampled.min === sampled.max) {
        entries.push({
          sortVal: -Infinity,
          item: {
            label: look.name,
            missingReason: 'This hour is inside a grouped span; its figures come from the read of this hour',
            swatch: look.color,
            tone: 'muted',
            ...(flagUrl ? { countryFlag: { flag: flagUrl } } : {}),
            ...(iconUrl ? { icon: iconUrl } : {}),
          },
        });
        continue;
      }
      const partialSpan = readingSpan(s, s.partialSpans, hour);
      const text = sampled.exact
        ? formatExactFigure(sampled.value, model, model.yAxis.format, sampled.raw, sampled.denominator)
        : `${formatChartAxisValue(sampled.min, model.yAxis.format)}\u2013${formatChartAxisValue(sampled.max, model.yAxis.format)}`;
      entries.push({
        sortVal: sampled.value,
        item: {
          label: look.name,
          value: text,
          ...(partialSpan ? { partialReason: partialSpan.reason } : {}),
          swatch: s.negRed && sampled.value < 0 ? NEGATIVE_SWATCH : look.color,
          tone: s.negRed && sampled.value < 0 ? 'negative' : undefined,
          ...(flagUrl ? { countryFlag: { flag: flagUrl } } : {}),
          ...(iconUrl ? { icon: iconUrl } : {}),
        },
      });
    }
  }
  entries.sort((a, b) => b.sortVal - a.sortVal);
  return entries.map(e => e.item);
}

export function deriveTimeChartTooltip(
  model: TimeChartModel,
  layout: TimeChartLayout,
  inspectKey: string | null | undefined,
): FamilyTooltipEntry | null {
  if (layout.rows) return rowsTooltip(model, inspectKey);
  const parsed = parseChartInspect(inspectKey);
  if (!parsed || !inspectKey) return null;

  if (parsed.kind === 'gap') {
    const placed = layout.gaps.find(item => item.index === parsed.index);
    if (!placed) return null;
    const span = placed.ongoing
      ? `From ${formatDateOnly(placed.gap.firstHour)}`
      : `${formatDateOnly(placed.gap.firstHour)} \u2013 ${formatDateOnly(placed.gap.lastHour)}`;
    return {
      hour: parsed.hour ?? placed.gap.firstHour,
      rowKey: inspectKey,
      payload: {
        title: notRecordedLabel(),
        subtitle: span,
        note: placed.gap.reason,
      },
    };
  }

  if (parsed.kind === 'fold') {
    const col = layout.columns[parsed.index];
    if (!col || col.kind !== 'fold' || !col.foldMonths?.length) return null;
    const hasNotRecorded = col.foldMonths.some(m => m.status === 'not-recorded');
    const hasNoRows = col.foldMonths.some(m => m.status === 'no-rows');
    const title = hasNoRows && !hasNotRecorded ? 'No loss rows recorded' : notRecordedLabel();
    const note = col.foldMonths.find(m => m.reason)?.reason
      ?? (hasNoRows && !hasNotRecorded
        ? `${col.foldMonths.length} months with no loss rows recorded`
        : `${col.foldMonths.length} unrecorded months folded`);
    return {
      hour: col.foldMonths[0]!.firstHour,
      rowKey: inspectKey,
      payload: {
        title,
        subtitle: col.foldSpanText ?? col.foldLabel ?? '',
        note,
      },
    };
  }

  if (parsed.kind === 'month') {
    const col = layout.columns[parsed.index];
    if (!col || col.kind !== 'month' || !col.month) return null;
    const m = col.month;
    const title = `${formatDateOnly(m.firstHour).replace(/^\d+\s+/, '')}${m.partial && m.partialToHour != null ? ` (to ${formatDateOnly(m.partialToHour).replace(/\s+\d{4}$/, '')})` : ''}`;
    if (m.status !== 'recorded') {
      const label = m.status === 'no-rows' ? 'No loss rows recorded for this month' : notRecordedLabel();
      return {
        hour: m.firstHour,
        rowKey: inspectKey,
        payload: {
          title: label,
          subtitle: title,
          ...(m.reason ? { note: m.reason } : {}),
        },
      };
    }
    const items: TooltipListItem[] = m.segments.map(seg => ({
      label: seg.label,
      value: seg.exactText,
      swatch: seg.color,
    }));
    if (m.missingParts) {
      for (const part of m.missingParts) {
        items.push({
          label: part.label,
          swatch: part.color,
          missingReason: part.reason,
          tone: 'muted',
        });
      }
    }
    if (m.totalMissingReason) {
      items.push({ label: 'Total', missingReason: m.totalMissingReason, tone: 'muted', strong: true, divider: true });
    } else {
      items.push({ label: 'Total', value: m.totalText, strong: true, divider: true });
    }
    return {
      hour: m.firstHour,
      rowKey: inspectKey,
      payload: {
        title,
        subtitle: model.measureTitle,
        items,
        ...(m.note ? { note: m.note } : {}),
      },
    };
  }

  if (parsed.kind === 'marker') {
    const placed = layout.markers.find(marker => marker.index === parsed.index);
    if (!placed) return null;
    const m = placed.marker;
    const eventItems: TooltipListItem[] = [];
    for (const marker of placed.members ?? [m]) {
      const date = placed.members ? formatDateHover(marker.hour) : null;
      for (const item of marker.items?.length ? marker.items : [marker]) {
        const iconUrl = artUrlOf(item.icon);
        const flagUrl = artUrlOf(item.flag);
        const value = date && item.detail ? `${date} · ${item.detail}` : date ?? item.detail;
        eventItems.push({
          label: item.title,
          ...(value ? { value } : {}),
          ...(iconUrl ? { icon: iconUrl } : {}),
          ...(flagUrl ? { countryFlag: { flag: flagUrl } } : {}),
          strong: true,
        });
      }
    }
    const detail = model.hoverDetail;
    const valueItems = detail?.hour === m.hour && detail.replacesMarkerSeries ? [...detail.items] : seriesTooltipItemsAt(model, m.hour);
    if (valueItems.length > 0 && eventItems.length > 0) {
      valueItems[0] = { ...valueItems[0]!, divider: true };
    }
    return {
      hour: m.hour,
      rowKey: inspectKey,
      payload: {
        title: formatDateOnly(m.hour),
        items: [...eventItems, ...valueItems],
        ...(placed.members ? { scrollable: true } : {}),
      },
    };
  }

  if (parsed.kind === 'label') {
    if (model.mode === 'stack' && model.stack) {
      if (parsed.seriesId === '__total__') {
        const items = seriesTooltipItemsAt(model, model.hour);
        return {
          hour: model.hour,
          rowKey: inspectKey,
          payload: {
            title: model.measureTitle,
            subtitle: formatDateOnly(model.hour),
            items,
          },
        };
      }
      const band = model.stack.bands.find(b => b.id === parsed.seriesId);
      if (!band) return null;
      const items = seriesTooltipItemsAt(model, model.hour, band.id);
      return {
        hour: model.hour,
        rowKey: inspectKey,
        payload: {
          title: band.endLabel?.fullName ?? band.name,
          subtitle: model.measureTitle,
          items,
        },
      };
    }
    const s = model.series.find(item => item.id === parsed.seriesId);
    if (s) {
      const labelHour = Math.min(model.hour, s.headHour ?? model.hour);
      const items = seriesTooltipItemsAt(model, labelHour, s.id);
      return {
        hour: labelHour,
        rowKey: inspectKey,
        payload: {
          title: s.endLabel?.fullName ?? s.name,
          subtitle: model.measureTitle,
          items,
        },
      };
    }
    const band = model.mode === 'stack' ? model.stack?.bands.find(item => item.id === parsed.seriesId) : undefined;
    if (!band) return null;
    const items = seriesTooltipItemsAt(model, model.hour, band.id);
    return {
      hour: model.hour,
      rowKey: inspectKey,
      payload: {
        title: band.endLabel?.fullName ?? band.name,
        subtitle: model.measureTitle,
        items,
      },
    };
  }

  const hour = Math.floor(parsed.hour);
  const atHour = model.hoverDetail && model.hoverDetail.hour === hour ? model.hoverDetail : null;
  const items = atHour?.replacesSeries ? [] : seriesTooltipItemsAt(model, hour, undefined, Boolean(atHour));
  const detail = (parsed.kind === 'line' ? atHour?.itemsBySeries?.get(parsed.seriesId) : undefined) ?? atHour?.items;
  if (detail?.length) {
    if (items.length) items.push({ ...detail[0]!, divider: true }, ...detail.slice(1));
    else items.push(...detail);
  }
  if (!items.length) return null;
  return {
    hour,
    rowKey: inspectKey,
    payload: {
      title: model.measureTitle,
      items,
      scrollable: items.length > 10,
    },
  };
}
