import type { ChartBucket } from '../../charts/chartSummary.ts';
import type { Run } from '../../charts/series.ts';
import type { BoundedSeries, BoundedSlice } from '../plan.ts';
import { timeChartCacheState } from './cacheControl.ts';
import type { TimeChartSeriesModel } from './model.ts';

export interface LineWindow {
  readonly from: number;
  readonly to: number;
}

type Sample = readonly [hour: number, value: number];

export function headOf(series: TimeChartSeriesModel, until: number): Sample | null {
  const hour = series.headHour ?? until;
  return Number.isFinite(hour) && hour <= until && series.headValue != null && Number.isFinite(series.headValue)
    ? [hour, series.headValue] : null;
}

export function visitInlineLine(
  series: TimeChartSeriesModel, until: number, emit: (hour: number, value: number, startsPath: boolean) => void,
): Sample | null {
  let open = false;
  let end: Sample | null = null;
  for (const point of series.points ?? []) {
    if (point.hour > until) break;
    const { hour, value, min, max } = point;
    if (value === null || !Number.isFinite(value)) {
      open = false;
      continue;
    }
    const range = min != null && max != null && Number.isFinite(min) && Number.isFinite(max) && min !== max;
    if (open && series.step) emit(hour, end![1], false);
    if (range) {
      emit(hour, min, !open);
      emit(hour, max, false);
    }
    emit(hour, value, !open && !range);
    open = true;
    end = [hour, value];
  }
  return end;
}

export function boundedLine(series: TimeChartSeriesModel, bounded: BoundedSeries, until: number) {
  return boundedLineGeometry(bounded, series.valueScale ?? 1, headOf(series, until), series.step === true);
}

export function firstIndex(length: number, before: (index: number) => boolean): number {
  let lo = 0;
  let hi = length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (before(mid)) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

interface HourSpan { readonly firstHour: number; readonly lastHour: number }
type SpanSequence<T extends HourSpan> = Pick<BoundedSlice<T>, 'length' | 'at'> & Partial<Pick<BoundedSlice<T>, 'closedLength' | 'source'>>;

export function spanOverlapping<T extends HourSpan>(
  spans: SpanSequence<T> | undefined, from: number, to = from,
): T | undefined {
  if (!spans) return undefined;
  const span = spans.at(firstIndex(spans.length, i => spans.at(i)!.lastHour < from));
  return span && span.firstHour <= to ? span : undefined;
}

export function sameSpanPrefix(first: SpanSequence<HourSpan> | undefined, next: SpanSequence<HourSpan> | undefined, through: number): boolean {
  if (first === next) return true;
  const length = (spans: SpanSequence<HourSpan> | undefined) =>
    spans ? firstIndex(spans.length, i => spans.at(i)!.firstHour <= through) : 0;
  const count = length(first);
  if (count !== length(next)) return false;
  const shared = first?.source && first.source === next?.source ? Math.min(first.closedLength!, next.closedLength!) : 0;
  for (let i = shared; i < count; i++) {
    const a = first!.at(i)!;
    const b = next!.at(i)!;
    if (a.firstHour !== b.firstHour || Math.min(through, a.lastHour) !== Math.min(through, b.lastHour)) return false;
  }
  return true;
}

export interface WitnessedItem {
  readonly firstHour: number;
  readonly lastHour: number;
  readonly value: number;
  readonly joined: boolean;
  readonly isolated?: true;
  readonly coverageEnd?: number;
  readonly breakAfter?: true;
  readonly stepThrough?: number;
}

type JoinAnchor = Pick<WitnessedItem, 'lastHour' | 'coverageEnd' | 'breakAfter' | 'stepThrough' | 'isolated'>;

interface JoinProof {
  readonly breakBefore?: boolean;
  readonly open?: boolean;
}

function coverageEndOf(item: JoinAnchor): number {
  return item.coverageEnd ?? item.lastHour;
}

function canJoin(previous: JoinAnchor | undefined, hour: number, proof: JoinProof = {}): boolean {
  if (!previous || previous.isolated || previous.breakAfter || proof.breakBefore) return false;
  const through = coverageEndOf(previous);
  return hour <= through + 1
    && (!proof.open || previous.coverageEnd === undefined || previous.stepThrough !== undefined || hour > through);
}

function coveredSpans(missing: BoundedSeries['missing'], from: number, to: number): LineWindow[] {
  let lo = 0;
  let hi = missing.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (missing.at(mid)!.lastHour < from) lo = mid + 1;
    else hi = mid;
  }
  const spans: LineWindow[] = [];
  for (let i = lo; i < missing.length; i++) {
    const gap = missing.at(i)!;
    if (gap.firstHour > to) break;
    if (gap.firstHour > from) spans.push({ from, to: gap.firstHour - 1 });
    from = Math.max(from, gap.lastHour + 1);
    if (from > to) return spans;
  }
  spans.push({ from, to });
  return spans;
}

function coveredRuns(run: Run, missing: BoundedSeries['missing']): readonly Run[] {
  if (missing.length === 0) return [run];
  return coveredSpans(missing, run.firstHour, run.lastHour).map(({ from, to }) => ({
    firstHour: from, lastHour: to, value: run.value, breakBefore: run.breakBefore || from > run.firstHour,
  }));
}

function nearestHour(hour: number, spans: readonly LineWindow[]): { hour: number; through: number } {
  let best = { hour: spans[0]!.from, through: spans[0]!.to };
  for (const span of spans) {
    const clamped = Math.max(span.from, Math.min(hour, span.to));
    if (Math.abs(clamped - hour) < Math.abs(best.hour - hour)) best = { hour: clamped, through: span.to };
    if (hour <= span.to) break;
  }
  return best;
}

function bucketEvidence(
  bucket: ChartBucket,
  missing: BoundedSeries['missing'],
  scale: number,
  previous: WitnessedItem | undefined,
): WitnessedItem[] {
  const spans = coveredSpans(missing, bucket.firstHour, bucket.lastHour);
  const lastSpan = spans.at(-1);
  if (!lastSpan) return [];
  const anchors: Sample[] = [
    [bucket.firstHour, bucket.firstValue], [bucket.minHour, bucket.minValue],
    [bucket.maxHour, bucket.maxValue], [bucket.lastValueHour, bucket.lastValue],
  ];
  const samples = anchors.map(([hour, value]) => ({ ...nearestHour(hour, spans), value }));
  samples.sort((a, b) => a.hour - b.hour);
  const same = (a: typeof samples[number], b: typeof samples[number]) => a.hour === b.hour && a.value === b.value;
  const first = samples[0]!;
  const closing = samples.at(-1)!;
  const distinct = bucket.hasBreak
    ? samples.filter((sample, index) => sample === closing || (!same(sample, closing) && !samples.slice(0, index).some(other => same(sample, other))))
    : samples.filter((sample, index) => index === 0 || !same(sample, samples[index - 1]!));
  return distinct.map((sample, index): WitnessedItem => {
    const prior = distinct[index - 1];
    const last = index === distinct.length - 1;
    const start = bucket.hasBreak ? same(sample, first) : index === 0;
    const breakBefore = start && bucket.firstBreak;
    const interior = !bucket.hasBreak && prior;
    const joined = canJoin(interior ? { lastHour: interior.through } : previous, sample.hour, {
      breakBefore: breakBefore || (bucket.hasBreak && !start),
    });
    return {
      firstHour: sample.hour, lastHour: sample.hour, value: sample.value * scale, joined,
      ...(bucket.hasBreak && !start && !last ? { isolated: true } : {}),
      ...(last && lastSpan.to > sample.hour ? { coverageEnd: lastSpan.to } : {}),
      ...(last && lastSpan.to > sample.through ? { breakAfter: true } : {}),
      ...(last && !bucket.hasBreak && sample.through > sample.hour ? { stepThrough: sample.through } : {}),
    };
  });
}

function appendRun(
  items: WitnessedItem[], run: Run, missing: BoundedSeries['missing'], scale: number,
  previous: WitnessedItem | undefined, firstHour = run.firstHour, lastHour = run.lastHour,
): void {
  const clipped = firstHour > run.firstHour;
  const held = clipped || lastHour < run.lastHour
    ? { ...run, firstHour, lastHour, breakBefore: !clipped && run.breakBefore } : run;
  for (const part of coveredRuns(held, missing)) {
    const prior = items.at(-1) ?? previous;
    const value = part.value * scale;
    items.push({
      firstHour: part.firstHour, lastHour: part.lastHour, value,
      joined: canJoin(prior, part.firstHour, { breakBefore: part.breakBefore || (clipped && prior?.value !== value) }),
    });
  }
}

interface SourceEvidence {
  readonly items: WitnessedItem[];
  coverageEnd: number;
}

function sourceEvidence(
  slice: BoundedSlice<ChartBucket | Run | null>,
  missing: BoundedSeries['missing'],
  from: number,
  to: number,
  scale: number,
  previous?: WitnessedItem,
): SourceEvidence {
  const items: WitnessedItem[] = [];
  let coverageEnd = -Infinity;
  for (let i = from; i < to; i++) {
    const entry = slice.at(i);
    if (!entry) continue;
    const length = items.length;
    if ('value' in entry) appendRun(items, entry, missing, scale, previous);
    else items.push(...bucketEvidence(entry, missing, scale, items.at(-1) ?? previous));
    if (items.length > length) coverageEnd = Math.max(coverageEnd, coverageEndOf(items.at(-1)!));
  }
  return { items, coverageEnd };
}

function closedSlice(bounded: BoundedSeries) {
  return bounded.runs?.length ? bounded.runs : bounded.buckets;
}

function coveredHead(missing: BoundedSeries['missing'], head: Sample | null): Sample | null {
  return head && (missing.length === 0 || coveredSpans(missing, head[0], head[0]).length > 0) ? head : null;
}

type OpenVisit = (entry: Run | ChartBucket, firstHour?: number, lastHour?: number) => void;

function visitOpen(bounded: BoundedSeries, coverageEnd: number, visit: OpenVisit): void {
  const slice = closedSlice(bounded);
  const prefixRuns = slice === bounded.buckets && bounded.straddlingRuns?.length ? bounded.straddlingRuns : undefined;
  const prefix = prefixRuns ?? (slice.tail ? [slice.tail] : []);
  const prefixBreak = prefixRuns && bounded.buckets.tail?.firstBreak;
  const segment = bounded.segmentStart;
  const panelRuns = bounded.panelRuns ?? (segment
    ? [{ firstHour: segment.hour, lastHour: segment.lastHour, value: segment.value, breakBefore: true }]
    : []);
  let panelIndex = 0;
  let nextPanelHour = coverageEnd + 1;
  for (let i = 0; i <= prefix.length; i++) {
    const entry = prefix[i];
    const before = entry?.firstHour ?? Infinity;
    for (; panelIndex < panelRuns.length; panelIndex++) {
      const run = panelRuns[panelIndex]!;
      const firstHour = Math.max(nextPanelHour, run.firstHour);
      if (firstHour > run.lastHour) continue;
      if (firstHour >= before) break;
      const lastHour = Math.min(before - 1, run.lastHour);
      visit(run, firstHour, lastHour);
      nextPanelHour = lastHour + 1;
      if (lastHour < run.lastHour) break;
    }
    if (!entry) break;
    visit('value' in entry && i === 0 && prefixBreak ? { ...entry, breakBefore: true } : entry);
    nextPanelHour = Math.max(nextPanelHour, entry.lastHour + 1);
  }
}

function openEvidence(
  bounded: BoundedSeries,
  scale: number,
  head: Sample | null,
  previous: WitnessedItem | undefined,
  coverageEnd: number,
): readonly WitnessedItem[] {
  const { missing } = bounded;
  const items: WitnessedItem[] = [];
  visitOpen(bounded, coverageEnd, (entry, firstHour, lastHour) => {
    if ('value' in entry) appendRun(items, entry, missing, scale, previous, firstHour, lastHour);
    else items.push(...bucketEvidence(entry, missing, scale, items.at(-1) ?? previous));
  });
  const last = items.at(-1) ?? previous;
  if (head && head[0] > coverageEnd
    && (!last || head[0] > last.lastHour || (head[0] === last.lastHour && head[1] !== last.value))) {
    items.push({ firstHour: head[0], lastHour: head[0], value: head[1], joined: canJoin(last, head[0], { open: true }) });
  }
  return items;
}

interface OpenDrawing {
  readonly scale: number;
  readonly head: Sample | null;
  readonly step: boolean;
  readonly headDrawn: boolean;
  readonly runs: readonly (readonly [firstHour: number, lastHour: number, value: number])[];
}

const openDrawings = new WeakMap<BoundedSeries, OpenDrawing>();

function drawsValueAt(closed: readonly WitnessedItem[], open: readonly WitnessedItem[], hour: number, value: number, step: boolean): boolean {
  const at = (i: number) => i < closed.length ? closed[i] : open[i - closed.length];
  for (let i = firstIndex(closed.length + open.length, k => at(k)!.firstHour <= hour) - 1; i >= 0; i--) {
    const item = at(i)!;
    const next = at(i + 1);
    const tread = step && !item.isolated && next?.joined && !next.isolated ? next.firstHour - 1 : item.stepThrough ?? item.lastHour;
    if (item.value === value && hour <= (step ? Math.max(item.lastHour, tread) : item.lastHour)) return true;
    if (item.firstHour < hour) return false;
  }
  return false;
}

function openDrawing(bounded: BoundedSeries, scale: number, head: Sample | null, step: boolean): OpenDrawing {
  const held = openDrawings.get(bounded);
  if (held && held.scale === scale && held.step === step && held.head?.[0] === head?.[0] && held.head?.[1] === head?.[1]) return held;
  const closed = closedEvidence(bounded, scale);
  const runs: [number, number, number][] = [];
  visitOpen(bounded, closed.coverageEnd, (entry, firstHour = entry.firstHour, lastHour = entry.lastHour) => {
    if ('value' in entry) runs.push([firstHour, lastHour, entry.value * scale]);
  });
  runs.sort((a, b) => a[0] - b[0]);
  const shown = coveredHead(bounded.missing, head);
  let headDrawn = false;
  if (shown) {
    const open = openEvidence(bounded, scale, shown, closed.items.at(-1), closed.coverageEnd);
    headDrawn = drawsValueAt(closed.items, open, shown[0], shown[1], step);
  }
  const drawing = { scale, head, step, headDrawn, runs };
  openDrawings.set(bounded, drawing);
  return drawing;
}

export function drawnOpenValue(
  bounded: BoundedSeries, scale: number, head: Sample | null, step: boolean, endDot: boolean, hour: number,
): number | undefined {
  if (spanOverlapping(bounded.missing, hour)) return undefined;
  const drawing = openDrawing(bounded, scale, head, step);
  if (head?.[0] === hour && (endDot || drawing.headDrawn)) return head[1];
  const { runs } = drawing;
  const run = runs[firstIndex(runs.length, i => runs[i]![0] <= hour) - 1];
  return run && hour <= run[1] ? run[2] : undefined;
}

export function lineEvidence(bounded: BoundedSeries, scale: number, head: Sample | null): readonly WitnessedItem[] {
  const slice = closedSlice(bounded);
  const closed = sourceEvidence(slice, bounded.missing, 0, slice.closedLength, scale);
  return [...closed.items, ...openEvidence(bounded, scale, coveredHead(bounded.missing, head), closed.items.at(-1), closed.coverageEnd)];
}

export function boundedLineEvidence(bounded: BoundedSeries, scale: number, head: Sample | null) {
  const closed = closedEvidence(bounded, scale);
  const shownHead = coveredHead(bounded.missing, head);
  return {
    closed: closed.items,
    length: closed.items.length,
    coverageEnd: closed.coverageEnd,
    open: openEvidence(bounded, scale, shownHead, closed.items.at(-1), closed.coverageEnd),
    head: shownHead,
  };
}

export function nextLineEvidence(
  first: BoundedSeries, next: BoundedSeries, scale: number, head: Sample | null, before: ReturnType<typeof boundedLineEvidence>,
): ReturnType<typeof boundedLineEvidence> {
  const a = closedSlice(first);
  const b = closedSlice(next);
  const shownHead = coveredHead(next.missing, head);
  if (a.source === b.source && a.closedLength <= b.closedLength && first.missing.source === next.missing.source) {
    const previous = before.closed[before.length - 1];
    const added = sourceEvidence(b, next.missing, a.closedLength, b.closedLength, scale, previous);
    const coverageEnd = Math.max(before.coverageEnd, added.coverageEnd);
    return {
      closed: before.closed, length: before.length, coverageEnd, head: shownHead,
      open: [...added.items, ...openEvidence(next, scale, shownHead, added.items.at(-1) ?? previous, coverageEnd)],
    };
  }
  const closed = sourceEvidence(b, next.missing, 0, b.closedLength, scale);
  return {
    closed: closed.items, length: closed.items.length, coverageEnd: closed.coverageEnd, head: shownHead,
    open: openEvidence(next, scale, shownHead, closed.items.at(-1), closed.coverageEnd),
  };
}

interface Drawing {
  readonly paths: Sample[][];
  activePath: number;
}

function addVertex(path: Sample[], hour: number, value: number): void {
  const previous = path.at(-1);
  if (!previous || previous[0] !== hour || previous[1] !== value) path.push([hour, value]);
}

function drawItem(drawing: Drawing, item: WitnessedItem, step: boolean): void {
  if (item.isolated) {
    drawing.paths.push([[item.firstHour, item.value]]);
    return;
  }
  if (!item.joined) {
    drawing.activePath = drawing.paths.length;
    drawing.paths.push([]);
  }
  const path = drawing.paths[drawing.activePath]!;
  if (item.joined && step) addVertex(path, item.firstHour, path.at(-1)![1]);
  addVertex(path, item.firstHour, item.value);
  addVertex(path, step ? item.stepThrough ?? item.lastHour : item.lastHour, item.value);
}

interface LineEvidenceCache extends SourceEvidence {
  readonly missingSource: object;
  length: number;
}

const evidence = new WeakMap<object, Map<number, LineEvidenceCache>>();

function closedEvidence(bounded: BoundedSeries, scale: number): SourceEvidence {
  const slice = closedSlice(bounded);
  const variants = variantsOf(evidence, slice.source);
  let current = variants.get(scale);
  if (!current || current.length > slice.closedLength || current.missingSource !== bounded.missing.source) {
    current = { items: [], coverageEnd: -Infinity, length: 0, missingSource: bounded.missing.source };
    variants.set(scale, current);
  }
  if (current.length < slice.closedLength) {
    const { items, coverageEnd } = sourceEvidence(slice, bounded.missing, current.length, slice.closedLength, scale, current.items.at(-1));
    for (const item of items) current.items.push(item);
    current.coverageEnd = Math.max(current.coverageEnd, coverageEnd);
    current.length = slice.closedLength;
  }
  return current;
}

interface ClosedDrawing extends Drawing {
  length: number;
  closedPaths: number;
  closedPath: number;
  closedVertices: number;
}

const drawings = new WeakMap<object, Map<boolean, ClosedDrawing>>();

function lineEnd(head: Sample | null, last: WitnessedItem | undefined, step: boolean): Sample | null {
  return head ?? (last ? [step ? last.stepThrough ?? last.lastHour : last.lastHour, last.value] : null);
}

export function boundedLineGeometry(
  bounded: BoundedSeries,
  scale: number,
  head: Sample | null,
  step: boolean,
): { readonly paths: readonly (readonly Sample[])[]; readonly end: Sample | null } {
  const shownHead = coveredHead(bounded.missing, head);
  if (!timeChartCacheState.enabled) {
    const items = lineEvidence(bounded, scale, shownHead);
    const drawing: Drawing = { paths: [], activePath: -1 };
    for (const item of items) drawItem(drawing, item, step);
    return { paths: drawing.paths, end: lineEnd(shownHead, items.at(-1), step) };
  }
  const closed = closedEvidence(bounded, scale);
  const items = openEvidence(bounded, scale, shownHead, closed.items.at(-1), closed.coverageEnd);
  const variants = variantsOf(drawings, closed);
  let drawing = variants.get(step);
  if (!drawing) {
    drawing = { paths: [], activePath: -1, length: 0, closedPaths: 0, closedPath: -1, closedVertices: 0 };
    variants.set(step, drawing);
  }
  drawing.paths.length = drawing.closedPaths;
  drawing.activePath = drawing.closedPath;
  if (drawing.closedPath >= 0) drawing.paths[drawing.closedPath]!.length = drawing.closedVertices;
  for (let i = drawing.length; i < closed.items.length; i++) drawItem(drawing, closed.items[i]!, step);
  drawing.length = closed.items.length;
  drawing.closedPaths = drawing.paths.length;
  drawing.closedPath = drawing.activePath;
  drawing.closedVertices = drawing.paths[drawing.closedPath]?.length ?? 0;
  for (const item of items) drawItem(drawing, item, step);
  return { paths: drawing.paths, end: lineEnd(shownHead, items.at(-1) ?? closed.items.at(-1), step) };
}

export interface ClosedSpan {
  readonly from: number;
  readonly to: number;
  readonly items: number;
}

export interface ClosedExtent extends ClosedSpan {
  readonly low: number;
  readonly high: number;
}

interface Extent {
  from: number;
  to: number;
  low: number;
  high: number;
  items: number;
}

function variantsOf<K, T>(cache: WeakMap<object, Map<K, T>>, source: object): Map<K, T> {
  let variants = cache.get(source);
  if (!variants) cache.set(source, variants = new Map());
  return variants;
}

const extents = new WeakMap<object, Map<string, Extent>>();

export function closedExtent(bounded: BoundedSeries, scale: number): ClosedExtent {
  const slice = closedSlice(bounded);
  const useRuns = slice !== bounded.buckets;
  const variants = variantsOf(extents, slice.source);
  const key = `${useRuns ? 'r' : 'b'}${scale}`;
  let state = variants.get(key);
  if (!state || state.items > slice.closedLength) variants.set(key, state = { from: Infinity, to: -Infinity, low: Infinity, high: -Infinity, items: 0 });
  const include = (first: number, last: number, low: number, high: number) => {
    if (first < state.from) state.from = first;
    if (last > state.to) state.to = last;
    if (Number.isFinite(low) && low < state.low) state.low = low;
    if (Number.isFinite(high) && high > state.high) state.high = high;
  };
  for (let i = state.items; i < slice.closedLength; i++) {
    if (useRuns) {
      const r = bounded.runs!.at(i)!;
      include(r.firstHour, r.lastHour, r.value * scale, r.value * scale);
    } else {
      const b = bounded.buckets.at(i);
      if (b) include(b.firstHour, b.lastHour, b.minValue * scale, b.maxValue * scale);
    }
  }
  state.items = slice.closedLength;
  return state;
}

export function historyFits(history: ClosedSpan, window: LineWindow): boolean {
  return history.items === 0 || (window.from <= history.from && history.to <= window.to);
}
