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
  readonly breakBefore?: true;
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
      ...(breakBefore ? { breakBefore: true } : {}),
      ...(bucket.hasBreak && !start && !last ? { isolated: true } : {}),
      ...(through !== undefined ? { joinThrough: through, ...(!bucket.hasBreak ? { stepThrough: through } : {}) } : {}),
    };
  });
}

function appendRun(
  items: WitnessedItem[], run: Run, missing: BoundedSeries['missing'], scale: number, previous: WitnessedItem | undefined,
): void {
  for (const part of coveredRuns(run, missing)) {
    items.push({
      firstHour: part.firstHour, lastHour: part.lastHour, value: part.value * scale,
      joined: canJoin(items.at(-1) ?? previous, part.firstHour, part),
      ...(part.breakBefore ? { breakBefore: true } : {}),
    });
  }
}

function sourceEvidence(
  slice: BoundedSlice<ChartBucket | Run | null>,
  missing: BoundedSeries['missing'],
  from: number,
  to: number,
  scale: number,
  previous: WitnessedItem | undefined,
): WitnessedItem[] {
  const items: WitnessedItem[] = [];
  for (let i = from; i < to; i++) {
    const entry = slice.at(i);
    if (!entry) continue;
    if ('value' in entry) {
      appendRun(items, entry, missing, scale, previous);
      continue;
    }
    items.push(...bucketEvidence(entry, missing, scale, items.at(-1) ?? previous));
  }
  return items;
}

function includeRun(items: WitnessedItem[], run: Run, scale: number, previous: WitnessedItem | undefined): void {
  const { firstHour, lastHour } = run;
  const value = run.value * scale;
  let from = items.length;
  while (from > 0 && items[from - 1]!.lastHour >= firstHour) from--;
  let to = from;
  while (to < items.length && items[to]!.firstHour <= lastHour) to++;
  const preceding = items[from - 1] ?? previous;
  const first = items[from];
  const last = items[to - 1];
  const replacement: WitnessedItem[] = [];
  const keepStart = first && first.firstHour < firstHour;
  const keepEnd = to > from && last && last.lastHour > lastHour;
  if (from > 0 && preceding?.joinThrough !== undefined && preceding.joinThrough >= firstHour) {
    items[from - 1] = { ...preceding, joinThrough: firstHour - 1,
      ...(preceding.stepThrough !== undefined ? { stepThrough: firstHour - 1 } : {}) };
  }
  const extendStart = keepStart && first.value === value && !run.breakBefore;
  if (keepStart && !extendStart) {
    replacement.push({ ...first, lastHour: firstHour - 1 });
  }
  const start = extendStart ? first.firstHour : firstHour;
  let boundaryIndex = from;
  let breakBefore = run.breakBefore === true;
  while (boundaryIndex < to && items[boundaryIndex]!.firstHour <= start) {
    const boundary = items[boundaryIndex++]!;
    breakBefore ||= boundary.breakBefore === true && boundary.firstHour === start;
  }
  let piece: WitnessedItem = {
    firstHour: start,
    lastHour: keepEnd && last.value === value ? last.lastHour : lastHour,
    value,
    joined: canJoin(preceding, start, {
      breakBefore: breakBefore || first?.joined === false,
      through: first?.joined ? first.firstHour : undefined,
      open: true,
    }),
    ...(breakBefore ? { breakBefore: true } : {}),
  };
  for (let i = boundaryIndex; i < to; i++) {
    const boundary = items[i]!;
    if (!boundary.breakBefore || boundary.firstHour === piece.firstHour) continue;
    replacement.push({ ...piece, lastHour: boundary.firstHour - 1 });
    piece = { ...piece, firstHour: boundary.firstHour, joined: canJoin(piece, boundary.firstHour, boundary), breakBefore: true };
  }
  replacement.push(piece);
  if (keepEnd && last.value !== value) {
    replacement.push({ firstHour: lastHour + 1, lastHour: last.lastHour,
      value: last.value, joined: canJoin(piece, lastHour + 1, { breakBefore: true }) });
  }
  items.splice(from, to - from, ...replacement);
}

function closedSlice(bounded: BoundedSeries) {
  return bounded.runs?.length ? bounded.runs : bounded.buckets;
}

function firstAffected(items: readonly WitnessedItem[], hour: number): number {
  let lo = 0;
  let hi = items.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (items[mid]!.lastHour < hour) lo = mid + 1;
    else hi = mid;
  }
  const through = items[lo - 1]?.joinThrough;
  return through !== undefined && through >= hour ? lo - 1 : lo;
}

function coveredHead(missing: BoundedSeries['missing'], head: Sample | null): Sample | null {
  return head && (missing.length === 0 || coveredSpans(missing, head[0], head[0]).length > 0) ? head : null;
}

function openEvidence(
  bounded: BoundedSeries,
  scale: number,
  head: Sample | null,
  closed: readonly WitnessedItem[],
): { start: number; items: readonly WitnessedItem[] } {
  const slice = closedSlice(bounded);
  const straddling = slice === bounded.buckets ? bounded.straddlingRuns : undefined;
  const panel = bounded.panelRuns;
  const segment = bounded.segmentStart;
  const panelStart = panel?.[0]?.firstHour ?? segment?.hour;
  const start = panelStart === undefined ? closed.length : firstAffected(closed, panelStart);
  const previous = closed[start - 1];
  const items = closed.slice(start);
  const limit = straddling?.length ? slice.closedLength : slice.length;
  items.push(...sourceEvidence(slice, bounded.missing, slice.closedLength, limit, scale, items.at(-1) ?? previous));
  if (straddling?.length) {
    const tail = bounded.buckets.at(slice.closedLength);
    straddling.forEach((run, index) => {
      const part = index === 0 && tail?.firstBreak ? { ...run, breakBefore: true } : run;
      appendRun(items, part, bounded.missing, scale, previous);
    });
  }
  const panelRuns = panel?.length ? panel : segment
    ? [{ firstHour: segment.hour, lastHour: segment.lastHour, value: segment.value, breakBefore: true }]
    : [];
  for (const run of panelRuns) {
    for (const part of coveredRuns(run, bounded.missing)) includeRun(items, part, scale, previous);
  }
  const last = items.at(-1) ?? previous;
  if (head && (!last || head[0] > last.lastHour || (head[0] === last.lastHour && head[1] !== last.value))) {
    items.push({ firstHour: head[0], lastHour: head[0], value: head[1], joined: canJoin(last, head[0], { open: true }) });
  }
  return { start, items };
}

export function lineEvidence(bounded: BoundedSeries, scale: number, head: Sample | null): readonly WitnessedItem[] {
  const slice = closedSlice(bounded);
  const closed = sourceEvidence(slice, bounded.missing, 0, slice.closedLength, scale, undefined);
  const { start, items } = openEvidence(bounded, scale, coveredHead(bounded.missing, head), closed);
  return [...closed.slice(0, start), ...items];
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

interface LineEvidenceCache {
  readonly items: WitnessedItem[];
  readonly missingSource: object;
  length: number;
}

const evidence = new WeakMap<object, Map<number, LineEvidenceCache>>();

function closedEvidence(bounded: BoundedSeries, scale: number): readonly WitnessedItem[] {
  const slice = closedSlice(bounded);
  const variants = variantsOf(evidence, slice.source);
  let current = variants.get(scale);
  if (!current || current.length > slice.closedLength || current.missingSource !== bounded.missing.source) {
    current = { items: [], length: 0, missingSource: bounded.missing.source };
    variants.set(scale, current);
  }
  const { items } = current;
  for (const item of sourceEvidence(slice, bounded.missing, current.length, slice.closedLength, scale, items.at(-1))) items.push(item);
  current.length = slice.closedLength;
  return items;
}

interface DrawingCheckpoint {
  readonly paths: number;
  readonly activePath: number;
  readonly vertices: number;
}

interface ClosedDrawing extends Drawing {
  readonly checkpoints: DrawingCheckpoint[];
}

const drawings = new WeakMap<object, Map<boolean, ClosedDrawing>>();
const emptyDrawing: DrawingCheckpoint = { paths: 0, activePath: -1, vertices: 0 };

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
  const { start, items } = openEvidence(bounded, scale, shownHead, closed);
  const variants = variantsOf(drawings, closed);
  let drawing = variants.get(step);
  if (!drawing) {
    drawing = { paths: [], activePath: -1, checkpoints: [emptyDrawing] };
    variants.set(step, drawing);
  }
  const prefix = Math.min(start, drawing.checkpoints.length - 1);
  const saved = drawing.checkpoints[prefix]!;
  drawing.paths.length = saved.paths;
  drawing.activePath = saved.activePath;
  if (saved.activePath >= 0) drawing.paths[saved.activePath]!.length = saved.vertices;
  drawing.checkpoints.length = prefix + 1;
  for (let i = prefix; i < start; i++) {
    drawItem(drawing, closed[i]!, step);
    drawing.checkpoints.push({ paths: drawing.paths.length, activePath: drawing.activePath,
      vertices: drawing.paths[drawing.activePath]?.length ?? 0 });
  }
  for (const item of items) drawItem(drawing, item, step);
  return { paths: drawing.paths, end: lineEnd(shownHead, items.at(-1) ?? closed[start - 1], step) };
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
