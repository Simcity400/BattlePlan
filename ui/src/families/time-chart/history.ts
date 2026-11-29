import { bucketSamples, type ChartBucket } from '../../charts/chartSummary.ts';
import type { Run } from '../../charts/series.ts';
import type { BoundedSeries, BoundedSlice } from '../plan.ts';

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
}

function adjacent(previous: WitnessedItem | undefined, hour: number): boolean {
  return previous !== undefined && previous.lastHour + 1 >= hour;
}

function sourceEvidence(
  slice: BoundedSlice<ChartBucket | Run | null>,
  from: number,
  to: number,
  scale: number,
  previous: WitnessedItem | undefined,
): WitnessedItem[] {
  const items: WitnessedItem[] = [];
  for (let i = from; i < to; i++) {
    const entry = slice.at(i);
    if (!entry) continue;
    const prior = items.at(-1) ?? previous;
    if ('value' in entry) {
      items.push({ firstHour: entry.firstHour, lastHour: entry.lastHour, value: entry.value * scale,
        joined: !entry.breakBefore && adjacent(prior, entry.firstHour) });
      continue;
    }
    const b = entry;
    const samples = bucketSamples(b, Infinity);
    samples.forEach(({ hour, value }, index) => {
      items.push({
        firstHour: hour,
        lastHour: !b.hasBreak && index + 1 === samples.length ? Math.max(hour, b.lastHour) : hour,
        value: value * scale,
        joined: index === 0 ? !b.firstBreak && adjacent(prior, hour) : !b.hasBreak,
      });
    });
  }
  return items;
}

function includeRun(items: WitnessedItem[], run: Run, scale: number): void {
  const { firstHour, lastHour } = run;
  const value = run.value * scale;
  let from = items.length;
  while (from > 0 && items[from - 1]!.lastHour >= firstHour) from--;
  let to = from;
  while (to < items.length && items[to]!.firstHour <= lastHour) to++;
  const preceding = items[from - 1];
  const first = items[from];
  const last = items[to - 1];
  const joined = !run.breakBefore && (first?.joined ?? adjacent(preceding, firstHour));
  const replacement: WitnessedItem[] = [];
  const keepStart = first && first.firstHour < firstHour;
  const keepEnd = to > from && last && last.lastHour > lastHour;
  if (keepStart && (first.value !== value || run.breakBefore)) {
    replacement.push({ ...first, lastHour: firstHour - 1 });
  }
  replacement.push({
    firstHour: keepStart && first.value === value && !run.breakBefore ? first.firstHour : firstHour,
    lastHour: keepEnd && last.value === value ? last.lastHour : lastHour,
    value,
    joined,
  });
  if (keepEnd && last.value !== value) {
    replacement.push({ ...last, firstHour: lastHour + 1, joined: false });
  }
  items.splice(from, to - from, ...replacement);
}

function closedSlice(bounded: BoundedSeries) {
  return bounded.runs?.length ? bounded.runs : bounded.buckets;
}

export function lineEvidence(
  bounded: BoundedSeries,
  scale: number,
  head: Sample | null,
  closed?: readonly WitnessedItem[],
): readonly WitnessedItem[] {
  const slice = closedSlice(bounded);
  const straddling = slice === bounded.buckets ? bounded.straddlingRuns : undefined;
  const panel = bounded.panelRuns;
  const segment = bounded.segmentStart;
  if (closed && slice.length === slice.closedLength && !straddling?.length && !panel?.length && !segment && !head) return closed;
  const items = closed ? [...closed] : sourceEvidence(slice, 0, slice.closedLength, scale, undefined);
  const limit = straddling?.length ? slice.closedLength : slice.length;
  items.push(...sourceEvidence(slice, slice.closedLength, limit, scale, items.at(-1)));
  if (straddling?.length) {
    const tail = bounded.buckets.at(slice.closedLength);
    straddling.forEach((run, index) => {
      const joined = !run.breakBefore && (index !== 0 || !tail?.firstBreak) && adjacent(items.at(-1), run.firstHour);
      items.push({ firstHour: run.firstHour, lastHour: run.lastHour, value: run.value * scale, joined });
    });
  }
  if (panel?.length) {
    for (const run of panel) includeRun(items, run, scale);
  } else if (segment) {
    includeRun(items, { firstHour: segment.hour, lastHour: segment.lastHour, value: segment.value, breakBefore: true }, scale);
  }
  const last = items.at(-1);
  if (head && (!last || head[0] > last.lastHour || (head[0] === last.lastHour && head[1] !== last.value))) {
    items.push({ firstHour: head[0], lastHour: head[0], value: head[1], joined: adjacent(last, head[0]) });
  }
  return items;
}

export function lineGeometry(items: readonly WitnessedItem[], step: boolean): Sample[][] {
  const paths: Sample[][] = [];
  let path: Sample[] = [];
  const add = (hour: number, value: number) => {
    const previous = path.at(-1);
    if (!previous || previous[0] !== hour || previous[1] !== value) path.push([hour, value]);
  };
  items.forEach((item, index) => {
    if (!item.joined) {
      path = [];
      paths.push(path);
    } else if (step) {
      add(item.firstHour, items[index - 1]!.value);
    }
    add(item.firstHour, item.value);
    if (step || !items[index + 1]?.joined) add(item.lastHour, item.value);
  });
  return paths;
}

interface LineEvidenceCache {
  readonly items: WitnessedItem[];
  length: number;
}

const evidence = new WeakMap<object, Map<number, LineEvidenceCache>>();

export function cachedLineEvidence(bounded: BoundedSeries, scale: number, head: Sample | null): readonly WitnessedItem[] {
  const slice = closedSlice(bounded);
  const variants = variantsOf(evidence, slice.source);
  let current = variants.get(scale);
  if (!current || current.length > slice.closedLength) {
    current = { items: [], length: 0 };
    variants.set(scale, current);
  }
  const { items } = current;
  for (const item of sourceEvidence(slice, current.length, slice.closedLength, scale, items.at(-1))) items.push(item);
  current.length = slice.closedLength;
  return lineEvidence(bounded, scale, head, items);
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
