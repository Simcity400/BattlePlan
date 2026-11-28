import type { ChartBucket } from '../../charts/chartSummary.ts';
import type { Run } from '../../charts/series.ts';
import type { BoundedSeries } from '../plan.ts';

export interface LineSink {
  move(hour: number, value: number): void;
  line(hour: number, value: number): void;
}

export interface LineWindow {
  readonly from: number;
  readonly to: number;
}

export class LineTrace {
  private open = false;
  lastHour = 0;
  lastValue = 0;
  private ended = false;
  private prevLastHour = -Infinity;
  private heldRun = false;
  private segmentStart: BoundedSeries['segmentStart'];
  private segmentEnd = -Infinity;

  private step: boolean;
  private scale: number;
  private sink: LineSink;

  constructor(step: boolean, scale: number, sink: LineSink) {
    this.step = step;
    this.scale = scale;
    this.sink = sink;
  }

  configure(step: boolean, scale: number, sink: LineSink): void {
    this.step = step;
    this.scale = scale;
    this.sink = sink;
    this.open = false;
    this.lastHour = 0;
    this.lastValue = 0;
    this.ended = false;
    this.prevLastHour = -Infinity;
    this.heldRun = false;
    this.segmentStart = undefined;
    this.segmentEnd = -Infinity;
  }

  copyFrom(other: LineTrace, sink: LineSink): void {
    this.step = other.step;
    this.scale = other.scale;
    this.sink = sink;
    this.open = other.open;
    this.lastHour = other.lastHour;
    this.lastValue = other.lastValue;
    this.ended = other.ended;
    this.prevLastHour = other.prevLastHour;
    this.heldRun = other.heldRun;
    this.segmentStart = undefined;
    this.segmentEnd = -Infinity;
  }

  private start(hour: number, value: number): void {
    this.sink.move(hour, value);
    this.open = true;
    this.lastHour = hour;
    this.lastValue = value;
  }

  private to(hour: number, value: number): void {
    if (this.lastHour === hour && this.lastValue === value) return;
    this.sink.line(hour, value);
    this.lastHour = hour;
    this.lastValue = value;
  }

  private point(hour: number, value: number): void {
    if (!this.open) this.start(hour, value);
    else {
      if (this.step) this.to(hour, this.lastValue);
      this.to(hour, value);
    }
    this.ended = true;
  }

  markSegmentStart(start: BoundedSeries['segmentStart']): void {
    if (start && (!this.ended || start.hour > this.lastHour)) this.segmentStart = start;
  }

  closeSpan(): void {
    if (this.open && this.heldRun && this.prevLastHour > this.lastHour) this.to(this.prevLastHour, this.lastValue);
    this.open = false;
    this.heldRun = false;
  }

  emitSegmentStart(through: number): void {
    const start = this.segmentStart;
    if (start && start.hour <= through) {
      this.closeSpan();
      this.point(start.hour, start.value * this.scale);
      this.segmentEnd = start.lastHour;
      this.prevLastHour = Math.max(this.prevLastHour, start.lastHour);
      this.segmentStart = undefined;
    }
    if (through > this.segmentEnd && this.open && this.lastHour < this.segmentEnd) this.to(this.segmentEnd, this.lastValue);
  }

  private beginSpan(hour: number, breakBefore: boolean): void {
    this.emitSegmentStart(hour);
    if (hour > this.segmentEnd && (breakBefore || hour > this.prevLastHour + 1)) this.closeSpan();
    this.heldRun = false;
  }

  bucket(b: ChartBucket | null | undefined): void {
    if (!b) return;
    this.beginSpan(b.firstHour, b.firstBreak);
    const last: [number, number] = [b.lastValueHour, b.lastValue];
    const end: [number, number] = b.hasBreak && b.lastValueHour < b.lastHour ? [b.lastHour, b.lastValue] : last;
    const samples: [number, number][] = [
      [b.firstHour, b.firstValue], [b.minHour, b.minValue],
      [b.maxHour, b.maxValue], last,
    ];
    if (end !== last) samples.push(end);
    samples.sort(([a], [b]) => a - b);
    for (let i = 0; i < samples.length; i++) {
      const sample = samples[i]!;
      const [hour, value] = sample;
      if (this.step && !b.hasBreak && this.segmentStart && this.segmentStart.hour <= hour && this.lastHour >= b.firstHour) {
        this.to(this.segmentStart.hour - 1, this.lastValue);
      }
      this.emitSegmentStart(hour);
      const held = hour <= this.segmentEnd;
      if (held && value * this.scale !== this.lastValue) continue;
      if (b.hasBreak) {
        if (this.ended && this.lastHour === hour && this.lastValue === value * this.scale) continue;
        if (i > 0 && sample !== last && sample !== end && samples.some((other, j) =>
          (j < i || other === last || other === end) && other[0] === hour && other[1] === value)) continue;
        if (i > 0 && !held) this.open = false;
      }
      this.point(hour, value * this.scale);
    }
    const holdEnd = this.segmentStart ? Math.min(b.lastHour, this.segmentStart.hour - 1) : b.lastHour;
    if (this.step && !b.hasBreak && holdEnd > this.lastHour) this.to(holdEnd, this.lastValue);
    this.emitSegmentStart(b.lastHour);
    this.prevLastHour = Math.max(this.prevLastHour, b.lastHour);
  }

  run(r: Run): void {
    this.beginSpan(r.firstHour, r.breakBefore === true);
    const value = r.value * this.scale;
    this.point(r.firstHour, value);
    if (this.segmentStart && this.segmentStart.hour <= r.lastHour) {
      this.to(this.segmentStart.hour - 1, value);
      this.emitSegmentStart(r.lastHour);
    }
    if (this.step && r.lastHour > this.lastHour) this.to(r.lastHour, this.lastValue);
    this.prevLastHour = Math.max(this.prevLastHour, r.lastHour);
    this.heldRun = !this.step && r.lastHour > this.segmentEnd;
  }

  head(hour: number, value: number): void {
    if (this.ended && hour < this.lastHour) {
      this.lastHour = hour;
      this.lastValue = value;
      return;
    }
    if (this.ended && hour === this.lastHour && value === this.lastValue) return;
    if (hour > this.prevLastHour + 1) this.closeSpan();
    this.point(hour, value);
  }

  endIn(window: LineWindow): boolean {
    return this.ended && this.lastHour >= window.from && this.lastHour <= window.to;
  }
}

export interface HistorySubpath {
  coords: Float64Array;
  count: number;
}

export interface ClosedSpan {
  readonly from: number;
  readonly to: number;
  readonly items: number;
}

export interface LineHistory extends ClosedSpan {
  readonly subpaths: readonly HistorySubpath[];
  readonly trace: LineTrace;
}

export interface ClosedExtent extends ClosedSpan {
  readonly low: number;
  readonly high: number;
}

interface Building {
  subpaths: HistorySubpath[];
  trace: LineTrace;
  from: number;
  to: number;
  items: number;
}

interface Extent {
  from: number;
  to: number;
  low: number;
  high: number;
  items: number;
}

const histories = new WeakMap<object, Map<string, Building>>();
const INITIAL_SUBPATH_FLOATS = 64;

function coordSink(state: Building): LineSink {
  return {
    move(hour, value) {
      const coords = new Float64Array(2);
      coords[0] = hour;
      coords[1] = value;
      state.subpaths.push({ coords, count: 1 });
    },
    line(hour, value) {
      const sub = state.subpaths[state.subpaths.length - 1]!;
      const offset = sub.count * 2;
      if (offset + 2 > sub.coords.length) {
        const grown = new Float64Array(Math.max(INITIAL_SUBPATH_FLOATS, sub.coords.length * 2));
        grown.set(sub.coords);
        sub.coords = grown;
      }
      sub.coords[offset] = hour;
      sub.coords[offset + 1] = value;
      sub.count++;
    },
  };
}

function closedSlice(bounded: BoundedSeries) {
  return bounded.runs && bounded.runs.length > 0 ? bounded.runs : bounded.buckets;
}

function variantsOf<T>(cache: WeakMap<object, Map<string, T>>, source: object): Map<string, T> {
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

export function lineHistory(bounded: BoundedSeries, step: boolean, scale: number): LineHistory {
  const slice = closedSlice(bounded);
  const useRuns = slice !== bounded.buckets;
  const variants = variantsOf(histories, slice.source);
  const key = `${useRuns ? 'r' : 'b'}${step ? 's' : 'l'}${scale}`;
  let state = variants.get(key);
  if (!state || state.items > slice.closedLength) {
    state = { subpaths: [], trace: null!, from: Infinity, to: -Infinity, items: 0 };
    state.trace = new LineTrace(step, scale, coordSink(state));
    variants.set(key, state);
  }
  for (let i = state.items; i < slice.closedLength; i++) {
    if (useRuns) {
      const r = bounded.runs!.at(i)!;
      state.trace.run(r);
      if (r.firstHour < state.from) state.from = r.firstHour;
      if (r.lastHour > state.to) state.to = r.lastHour;
    } else {
      const b = bounded.buckets.at(i);
      state.trace.bucket(b);
      if (b && b.firstHour < state.from) state.from = b.firstHour;
      if (b && b.lastHour > state.to) state.to = b.lastHour;
    }
  }
  state.items = slice.closedLength;
  return state;
}

export function historyFits(history: ClosedSpan, window: LineWindow): boolean {
  return history.items === 0 || (window.from <= history.from && history.to <= window.to);
}
