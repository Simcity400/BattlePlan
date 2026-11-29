import type { ChartBucket } from '../../charts/chartSummary.ts';
import type { Run } from '../../charts/series.ts';
import type { BoundedSeries, BoundedSlice } from '../plan.ts';
import { timeChartCacheState } from './cacheControl.ts';

export interface LineWindow {
  readonly from: number;
  readonly to: number;
}

type Sample = readonly [hour: number, value: number];

export interface WitnessedItem {
  readonly firstHour: number;
  readonly lastHour: number;
  readonly value: number;
  readonly joined: boolean;
  readonly isolated?: true;
  readonly joinThrough?: number;
  readonly stepThrough?: number;
}

type JoinAnchor = Pick<WitnessedItem, 'lastHour' | 'joinThrough' | 'stepThrough' | 'isolated'>;

interface JoinProof {
  readonly breakBefore?: boolean;
  readonly through?: number;
  readonly open?: boolean;
}

function canJoin(previous: JoinAnchor | undefined, hour: number, proof: JoinProof = {}): boolean {
  if (!previous || previous.isolated || proof.breakBefore) return false;
  const through = proof.through ?? previous.joinThrough ?? previous.lastHour;
  return hour <= through + 1
    && (!proof.open || previous.joinThrough === undefined || previous.stepThrough !== undefined || hour > previous.joinThrough);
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
  if (!spans.length) return [];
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
    const joined = canJoin(interior ? { lastHour: interior.hour } : previous, sample.hour, {
      breakBefore: breakBefore || (bucket.hasBreak && !start),
      through: interior ? interior.through : undefined,
    });
    const through = last && sample.through > sample.hour ? sample.through : undefined;
    return {
      firstHour: sample.hour, lastHour: sample.hour, value: sample.value * scale, joined,
      ...(bucket.hasBreak && !start && !last ? { isolated: true } : {}),
      ...(through !== undefined ? { joinThrough: through, ...(!bucket.hasBreak ? { stepThrough: through } : {}) } : {}),
    };
  });
}

function appendRun(
  items: WitnessedItem[], run: Run, missing: BoundedSeries['missing'], scale: number,
  previous: WitnessedItem | undefined, after?: number,
): void {
  const firstHour = after === undefined ? run.firstHour : Math.max(run.firstHour, after + 1);
  if (firstHour > run.lastHour) return;
  const clipped = firstHour > run.firstHour;
  const held = clipped ? { ...run, firstHour, breakBefore: false } : run;
  for (const part of coveredRuns(held, missing)) {
    const prior = items.at(-1) ?? previous;
    const value = part.value * scale;
    items.push({
      firstHour: part.firstHour, lastHour: part.lastHour, value,
      joined: canJoin(prior, part.firstHour, {
        breakBefore: part.breakBefore || (clipped && prior?.value !== value),
        through: after === undefined ? undefined : prior?.lastHour,
      }),
    });
  }
}

interface SourceEvidence {
  readonly items: WitnessedItem[];
  through: number;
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
  let through = -Infinity;
  for (let i = from; i < to; i++) {
    const entry = slice.at(i);
    if (!entry) continue;
    through = Math.max(through, entry.lastHour);
    if ('value' in entry) appendRun(items, entry, missing, scale, previous);
    else items.push(...bucketEvidence(entry, missing, scale, items.at(-1) ?? previous));
  }
  return { items, through };
}

function closedSlice(bounded: BoundedSeries) {
  return bounded.runs?.length ? bounded.runs : bounded.buckets;
}

function coveredHead(missing: BoundedSeries['missing'], head: Sample | null): Sample | null {
  return head && (missing.length === 0 || coveredSpans(missing, head[0], head[0]).length > 0) ? head : null;
}

function openEvidence(
  bounded: BoundedSeries,
  scale: number,
  head: Sample | null,
  closed: SourceEvidence,
): readonly WitnessedItem[] {
  const slice = closedSlice(bounded);
  const straddling = slice === bounded.buckets ? bounded.straddlingRuns : undefined;
  const previous = closed.items.at(-1);
  const limit = straddling?.length ? slice.closedLength : slice.length;
  const open = sourceEvidence(slice, bounded.missing, slice.closedLength, limit, scale, previous);
  const { items } = open;
  let through = Math.max(closed.through, open.through);
  if (straddling?.length) {
    const tail = bounded.buckets.at(slice.closedLength);
    straddling.forEach((run, index) => {
      const part = index === 0 && tail?.firstBreak ? { ...run, breakBefore: true } : run;
      appendRun(items, part, bounded.missing, scale, previous);
      through = Math.max(through, part.lastHour);
    });
  }
  const segment = bounded.segmentStart;
  const panelRuns = bounded.panelRuns ?? (segment
    ? [{ firstHour: segment.hour, lastHour: segment.lastHour, value: segment.value, breakBefore: true }]
    : []);
  for (const run of panelRuns) {
    appendRun(items, run, bounded.missing, scale, previous, through);
    through = Math.max(through, run.lastHour);
  }
  const last = items.at(-1) ?? previous;
  if (head && head[0] > closed.through
    && (!last || head[0] > last.lastHour || (head[0] === last.lastHour && head[1] !== last.value))) {
    items.push({ firstHour: head[0], lastHour: head[0], value: head[1], joined: canJoin(last, head[0], { open: true }) });
  }
  return items;
}

export function lineEvidence(bounded: BoundedSeries, scale: number, head: Sample | null): readonly WitnessedItem[] {
  const slice = closedSlice(bounded);
  const closed = sourceEvidence(slice, bounded.missing, 0, slice.closedLength, scale);
  return [...closed.items, ...openEvidence(bounded, scale, coveredHead(bounded.missing, head), closed)];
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
    current = { items: [], through: -Infinity, length: 0, missingSource: bounded.missing.source };
    variants.set(scale, current);
  }
  if (current.length < slice.closedLength) {
    const { items, through } = sourceEvidence(slice, bounded.missing, current.length, slice.closedLength, scale, current.items.at(-1));
    for (const item of items) current.items.push(item);
    current.through = Math.max(current.through, through);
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
  const items = openEvidence(bounded, scale, shownHead, closed);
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
