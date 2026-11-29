import type { FamilyTooltipEntry, TooltipListItem } from '../host/tooltips.ts';
import { interpolatePosition } from '../motion.ts';
import type { BoundedSeries } from '../plan.ts';
import { formatDateHover, formatDateOnly, formatRational, formatRecordedPercent, formatScalar, formatShare, formatShareRatio, notRecordedLabel } from '../valueFormat.ts';
import { drawnOpenValue, firstIndex, headOf, spanOverlapping } from './history.ts';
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
  step: boolean,
  endDot: boolean,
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
  const drawn = drawnOpenValue(bounded, scale, head, step, endDot, hour);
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
    const sampled = sampleBoundedAt(series.bounded, hour, series.valueScale ?? 1, headOf(series, until), series.step === true, !!series.endLabel);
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
  readonly y0: number;
  readonly y1: number;
}

interface LineCandidate {
  readonly dist: number;
  readonly series: number;
  readonly hour: number;
}

interface EnvelopePiece {
  readonly t0: number;
  readonly t1: number;
  readonly m: number;
  readonly c: number;
  readonly member: number;
}

interface TailIndex {
  readonly py: number;
  readonly near: readonly LineTail[];
  readonly envelope: readonly EnvelopePiece[];
  readonly crossings: readonly number[];
  readonly crossingTails: readonly number[];
}

interface RecordedMember {
  readonly series: number;
  readonly step: boolean;
}

interface RecordedLines {
  readonly py: number;
  readonly floor: number;
  readonly members: readonly RecordedMember[];
  readonly envelope: readonly EnvelopePiece[];
}

interface LineHits {
  readonly toY: TimeChartLayout['toY'];
  readonly ranges: readonly (readonly number[] | undefined)[];
  readonly endHours: readonly number[];
  readonly ends: readonly EndGroup[];
  readonly tails: readonly LineTail[];
  recorded?: RecordedLines;
  near?: TailIndex;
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
      range.push(Math.floor(path.points[0]![0]), path.points.at(-1)![0]);
      addVertices(path.points, 0, 1, series);
      addVertices(path.points, path.points.length - 1, -1, series);
    }
    ranges[series] = range;
    if (line.end && model.series[series]!.endLabel) addEnd(line.end[0], layout.toY(line.end[1]), layout.toY(line.end[1]), series);
    if (line.tipY !== null && line.end?.[0] === model.hour && line.paths.some(path => path.last)) {
      tails.push({ series, y0: layout.toY(line.end[1]), y1: line.tipY });
    }
  }
  const endHours = [...byHour.keys()].sort((a, b) => a - b);
  tails.sort((a, b) => a.y0 - b.y0 || a.y1 - b.y1 || a.series - b.series);
  const distinct = tails.filter((tail, i) => {
    const after = tails[i + 1];
    return !after || after.y0 !== tail.y0 || after.y1 !== tail.y1;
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

function envelopeValue(piece: EnvelopePiece, t: number): number {
  return piece.c + piece.m * t;
}

function distancePieces(a: number, b: number, member: number): EnvelopePiece[] {
  const root = b === 0 ? NaN : -a / b;
  if (root > 0 && root < 1) {
    const sign = a >= 0 ? 1 : -1;
    return [{ t0: 0, t1: root, m: sign * b, c: sign * a, member }, { t0: root, t1: 1, m: -sign * b, c: -sign * a, member }];
  }
  const sign = a + b / 2 >= 0 ? 1 : -1;
  return [{ t0: 0, t1: 1, m: sign * b, c: sign * a, member }];
}

function mergeEnvelopes(first: readonly EnvelopePiece[], second: readonly EnvelopePiece[], wins: (a: number, b: number) => boolean): EnvelopePiece[] {
  const out: EnvelopePiece[] = [];
  const push = (piece: EnvelopePiece, t0: number, t1: number) => {
    if (t1 <= t0) return;
    const last = out.at(-1);
    if (last && last.member === piece.member && last.m === piece.m && last.c === piece.c && last.t1 === t0) out[out.length - 1] = { ...last, t1 };
    else out.push({ ...piece, t0, t1 });
  };
  let i = 0;
  let j = 0;
  let t = 0;
  while (i < first.length && j < second.length) {
    const p = first[i]!;
    const q = second[j]!;
    const end = Math.min(p.t1, q.t1);
    const d0 = envelopeValue(p, t) - envelopeValue(q, t);
    const d1 = envelopeValue(p, end) - envelopeValue(q, end);
    const tie = wins(p.member, q.member);
    const leads = d0 < 0 || (d0 === 0 && (d1 < 0 || (d1 === 0 && tie)));
    const ends = d1 < 0 || (d1 === 0 && (d0 < 0 || (d0 === 0 && tie)));
    if (leads === ends) push(leads ? p : q, t, end);
    else {
      const cross = t + (end - t) * d0 / (d0 - d1);
      push(leads ? p : q, t, cross);
      push(leads ? q : p, cross, end);
    }
    t = end;
    if (p.t1 === end) i++;
    if (q.t1 === end) j++;
  }
  return out;
}

function lowerEnvelope(lines: readonly (readonly [y0: number, y1: number])[], py: number, wins: (a: number, b: number) => boolean): EnvelopePiece[] {
  let layers = lines.map(([y0, y1], i) => distancePieces(y0 - py, y1 - y0, i));
  while (layers.length > 1) {
    const merged: EnvelopePiece[][] = [];
    for (let i = 0; i < layers.length; i += 2) merged.push(i + 1 < layers.length ? mergeEnvelopes(layers[i]!, layers[i + 1]!, wins) : layers[i]!);
    layers = merged;
  }
  return layers[0] ?? [];
}

function envelopeAt(envelope: readonly EnvelopePiece[], t: number): EnvelopePiece | undefined {
  return envelope[Math.min(envelope.length - 1, firstIndex(envelope.length, i => envelope[i]!.t1 < t))];
}

function tailIndex(tails: readonly LineTail[], py: number): TailIndex {
  const near = tails.filter(tail => Math.max(0, Math.min(tail.y0, tail.y1) - py, py - Math.max(tail.y0, tail.y1)) <= HIT_REACH);
  const envelope = lowerEnvelope(near.map(tail => [tail.y0, tail.y1] as const), py, (a, b) => near[a]!.series > near[b]!.series);
  const crossing = near.flatMap((tail, i) => {
    const at = tail.y1 === tail.y0 ? NaN : (py - tail.y0) / (tail.y1 - tail.y0);
    return at >= 0 && at <= 1 ? [[at, i] as const] : [];
  }).sort((a, b) => a[0] - b[0]);
  return { py, near, envelope, crossings: crossing.map(item => item[0]), crossingTails: crossing.map(item => item[1]) };
}

function segmentDistance(px: number, py: number, x0: number, y0: number, x1: number, y1: number): number {
  const dx = x1 - x0;
  const dy = y1 - y0;
  const length = dx * dx + dy * dy;
  const along = length > 0 ? Math.max(0, Math.min(1, ((px - x0) * dx + (py - y0) * dy) / length)) : 0;
  return Math.hypot(px - (x0 + along * dx), py - (y0 + along * dy));
}

function pathYAt(points: readonly (readonly [number, number])[], hour: number, leaving: boolean): number {
  const at = leaving ? firstIndex(points.length, i => points[i]![0] <= hour) - 1 : firstIndex(points.length, i => points[i]![0] < hour);
  const vertex = points[at];
  if (vertex?.[0] === hour) return vertex[1];
  const prev = points[leaving ? at : at - 1];
  const next = points[leaving ? at + 1 : at];
  if (!prev || !next) return (prev ?? next)![1];
  return interpolatePosition(prev[1], next[1], (hour - prev[0]) / (next[0] - prev[0]));
}

function recordedLines(model: TimeChartModel, playback: LinePlayback, hits: LineHits, py: number, floor: number): RecordedLines {
  const members: RecordedMember[] = [];
  const lines: (readonly [number, number])[] = [];
  for (const series of playback.dots) {
    const range = hits.ranges[series];
    if (!range) continue;
    const path = firstIndex(range.length / 2, i => range[i * 2]! <= floor) - 1;
    if (path < 0 || range[path * 2 + 1]! < floor + 1) continue;
    const points = playback.lines[series]!.paths[path]!.points;
    const step = model.series[series]!.step === true;
    const y0 = pathYAt(points, floor, true);
    members.push({ series, step });
    lines.push([y0, step ? y0 : pathYAt(points, floor + 1, false)]);
  }
  return { py, floor, members, envelope: lowerEnvelope(lines, py, (a, b) => members[a]!.series > members[b]!.series) };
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

  const floor = Math.floor(hour);
  if (hour <= model.hour) {
    if (hits.recorded?.py !== py || hits.recorded.floor !== floor) hits.recorded = recordedLines(model, playback, hits, py, floor);
    const { envelope, members } = hits.recorded;
    const piece = envelopeAt(envelope, hour - floor);
    if (piece) {
      const member = members[piece.member]!;
      consider(envelopeValue(piece, hour - floor), member.series, member.step ? floor : Math.round(hour));
    }
  }

  const { endHours, ends } = hits;
  const low = Math.max(hour - reach, layout.xDomain[0]);
  const high = Math.min(hour + reach, layout.xDomain[1]);
  for (let g = firstIndex(endHours.length, i => endHours[i]! < low); g < endHours.length && endHours[g]! <= high; g++) {
    const near = nearestEnd(ends[g]!, py);
    consider(Math.hypot((hour - endHours[g]!) * perHour, near.dist), near.series, endHours[g]!);
  }

  const along = hour - model.hour;
  const { fraction } = playback;
  if (hits.tails.length > 0 && along >= -reach) {
    if (hits.near?.py !== py) hits.near = tailIndex(hits.tails, py);
    const index = hits.near;
    const startX = layout.toX(model.hour);
    const tipX = layout.toX(playback.hour);
    const { envelope, crossings, crossingTails } = index;
    const tip = envelopeAt(envelope, fraction);
    if (along > fraction) {
      if (tip) {
        const tail = index.near[tip.member]!;
        consider(Math.hypot(px - tipX, py - interpolatePosition(tail.y0, tail.y1, fraction)), tail.series, model.hour);
      }
    } else {
      const check = (k: number) => {
        const tail = index.near[k]!;
        consider(segmentDistance(px, py, startX, tail.y0, tipX, interpolatePosition(tail.y0, tail.y1, fraction)), tail.series, model.hour);
      };
      const nearest = envelopeAt(envelope, Math.max(0, along));
      if (nearest) check(nearest.member);
      if (tip) check(tip.member);
      const before = firstIndex(crossings.length, i => crossings[i]! <= along);
      if (before > 0) check(crossingTails[before - 1]!);
      if (before < crossings.length && crossings[before]! <= fraction) check(crossingTails[before]!);
    }
  }
  const won = best as LineCandidate | null;
  return won ? `line:${model.series[won.series]!.id}@${won.hour}` : null;
}

interface StackSegment {
  readonly tip: boolean;
  readonly hourLeft: number;
  readonly hourRight: number;
  readonly accLeft: readonly number[];
  readonly accRight: readonly number[] | null;
  readonly yLeft: readonly number[];
  readonly yRight: readonly number[] | null;
  readonly monotone: boolean;
  owners?: { readonly py: number; readonly times: readonly number[]; readonly owner: readonly number[] };
  candidates?: { readonly py: number; readonly bands: readonly number[] };
  isolated?: { readonly py: number; readonly band: number };
}

interface StackHits {
  readonly toY: TimeChartLayout['toY'];
  readonly recordedAt: number;
  readonly zeroY: number;
  recorded?: { readonly at: number; readonly py: number; readonly band: string | null };
  segment?: StackSegment | null;
  segmentAt?: number;
}

const movingStackHits = new WeakMap<NonNullable<LinePlayback['stack']>, StackHits>();

function stackAccumulated(stack: ChartStackModel, at: number): number[] | null {
  const acc: number[] = [];
  let sum = 0;
  for (const band of stack.bands) {
    const value = band.values[at];
    if (value == null || !Number.isFinite(value)) return null;
    sum += value;
    acc.push(sum);
  }
  return acc;
}

function stackSegment(
  stack: ChartStackModel, layout: TimeChartLayout, tail: NonNullable<LinePlayback['stack']>, left: number, recordedAt: number,
): StackSegment | null {
  const accLeft = stackAccumulated(stack, left);
  if (!accLeft) return null;
  const tip = left === recordedAt;
  let sum = 0;
  const accRight = tip ? tail.bands.map(value => sum += value) : stackAccumulated(stack, left + 1);
  const rising = (acc: readonly number[]) => acc.every((value, i) => value >= (i > 0 ? acc[i - 1]! : 0));
  return {
    tip, hourLeft: stack.hours[left]!, hourRight: tip ? stack.hours[left]! + 1 : stack.hours[left + 1]!,
    accLeft, accRight, yLeft: accLeft.map(value => layout.toY(value)), yRight: accRight?.map(value => layout.toY(value)) ?? null,
    monotone: !!accRight && layout.toY(1) < layout.toY(0) && rising(accLeft) && rising(accRight),
  };
}

function bandIntervals(top0: number, top1: number, bottom0: number, bottom1: number, py: number): (readonly [number, number])[] {
  const root = (a: number, b: number) => a === b ? NaN : (py - a) / (b - a);
  const cuts = [0, root(top0, top1), root(bottom0, bottom1), 1].filter(t => t >= 0 && t <= 1).sort((a, b) => a - b);
  const intervals: (readonly [number, number])[] = [];
  for (let i = 0; i + 1 < cuts.length; i++) {
    const t = (cuts[i]! + cuts[i + 1]!) / 2;
    const top = interpolatePosition(top0, top1, t);
    const bottom = interpolatePosition(bottom0, bottom1, t);
    if (py < Math.min(top, bottom) || py > Math.max(top, bottom) || cuts[i + 1]! <= cuts[i]!) continue;
    const last = intervals.at(-1);
    if (last && last[1] === cuts[i]) intervals[intervals.length - 1] = [last[0], cuts[i + 1]!];
    else intervals.push([cuts[i]!, cuts[i + 1]!]);
  }
  return intervals;
}

function bandOwners(segment: StackSegment, zeroY: number, py: number): StackSegment['owners'] {
  const yRight = segment.yRight!;
  const intervals = segment.yLeft.map((top, band) => bandIntervals(top, yRight[band]!,
    band > 0 ? segment.yLeft[band - 1]! : zeroY, band > 0 ? yRight[band - 1]! : zeroY, py));
  const times = [...new Set(intervals.flat(2))].sort((a, b) => a - b);
  const owner = new Array<number>(Math.max(0, times.length - 1)).fill(-1);
  const next = Array.from({ length: owner.length + 1 }, (_, i) => i);
  const free = (i: number): number => {
    while (next[i] !== i) {
      next[i] = next[next[i]!]!;
      i = next[i]!;
    }
    return i;
  };
  intervals.forEach((spans, band) => {
    for (const [from, to] of spans) {
      const stop = firstIndex(times.length, i => times[i]! < to);
      for (let i = free(firstIndex(times.length, k => times[k]! < from)); i < stop; i = free(i)) {
        owner[i] = band;
        next[i] = i + 1;
      }
    }
  });
  return { py, times, owner };
}

function hitMovingStack(
  model: TimeChartModel, stack: ChartStackModel, layout: TimeChartLayout, px: number, py: number,
  playback: LinePlayback, clampedHour: number,
): string | null {
  const hour = layout.fromX(px);
  if (hour > playback.hour || !playback.stack) return null;
  let hits = movingStackHits.get(playback.stack);
  if (hits?.toY !== layout.toY) {
    hits = { toY: layout.toY, recordedAt: firstIndex(stack.hours.length, i => stack.hours[i]! <= model.hour) - 1, zeroY: layout.toY(0) };
    movingStackHits.set(playback.stack, hits);
  }
  const at = Math.min(hits.recordedAt, firstIndex(stack.hours.length, i => stack.hours[i]! <= hour) - 1);
  if (at < 0) return null;
  if (stack.step) {
    const gap = playback.stack.stepGaps?.[at];
    if (gap !== undefined && hour >= gap) return null;
    if (hits.recorded?.at !== at || hits.recorded.py !== py) hits.recorded = { at, py, band: stackBandAt(stack, layout, at, py) };
    const band = hits.recorded.band;
    return band === null ? null : `line:${band}@${Math.min(Math.floor(hour), Math.floor(model.hour))}`;
  }
  if (hits.segmentAt !== at) {
    hits.segment = stackSegment(stack, layout, playback.stack, at, hits.recordedAt);
    hits.segmentAt = at;
  }
  const segment = hits.segment;
  if (!segment) return null;
  const zeroY = hits.zeroY;
  const key = (band: number) => band < 0 ? null : `line:${stack.bands[band]!.id}@${hour > model.hour ? Math.floor(model.hour) : clampedHour}`;
  const count = stack.bands.length;
  if (!segment.accRight || !segment.yRight) {
    if (px > Math.min(layout.playheadX, layout.toX(segment.hourLeft) + 1)) return null;
    if (segment.isolated?.py !== py) {
      const band = segment.yLeft.findIndex((top, i) => {
        const bottom = i > 0 ? segment.yLeft[i - 1]! : zeroY;
        return py >= Math.min(top, bottom) && py <= Math.max(top, bottom);
      });
      segment.isolated = { py, band };
    }
    return key(segment.isolated.band);
  }
  const { fraction } = playback;
  const linear = !segment.tip || !layout.logShown;
  const width = linear ? segment.hourRight - segment.hourLeft : fraction;
  const along = width > 0 ? Math.max(0, Math.min(1, (hour - segment.hourLeft) / width)) : 0;
  const accRight = segment.accRight;
  const yRight = segment.yRight;
  const edge = (band: number) => {
    if (band < 0) return zeroY;
    const right = linear ? yRight[band]! : layout.toY(interpolatePosition(segment.accLeft[band]!, accRight[band]!, fraction));
    return interpolatePosition(segment.yLeft[band]!, right, along);
  };
  if (segment.monotone) {
    const band = firstIndex(count, i => edge(i) > py);
    return band < count && py <= edge(band - 1) ? key(band) : null;
  }
  if (linear) {
    if (segment.owners?.py !== py) segment.owners = bandOwners(segment, zeroY, py);
    const { times, owner } = segment.owners!;
    const slot = Math.min(owner.length - 1, firstIndex(times.length, i => times[i]! <= along) - 1);
    return slot >= 0 && times[slot]! <= along && along <= times[slot + 1]! ? key(owner[slot]!) : null;
  }
  if (segment.candidates?.py !== py) {
    const bands: number[] = [];
    for (let i = 0; i < count; i++) {
      const edges = [segment.yLeft[i]!, yRight[i]!, i > 0 ? segment.yLeft[i - 1]! : zeroY, i > 0 ? yRight[i - 1]! : zeroY];
      if (py >= Math.min(...edges) && py <= Math.max(...edges)) bands.push(i);
    }
    segment.candidates = { py, bands };
  }
  for (const band of segment.candidates.bands) {
    const top = edge(band);
    const bottom = edge(band - 1);
    if (py >= Math.min(top, bottom) && py <= Math.max(top, bottom)) return key(band);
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
