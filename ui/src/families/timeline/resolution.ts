import type { HourSpan } from '../../generated/dashboard';
import { hourToX, hoursPerPixel, type TimelineLayout } from './layout.ts';
import type { TimelineLane, TimelineModel, TimelineSpan } from './model.ts';

export interface TimelineResolution {
  readonly model: TimelineModel;
  readonly plotWidth: number;
  readonly bucket: number;
  readonly minHours: number;
  readonly lanes: Map<string, readonly TimelineSpan[]>;
  readonly members: Map<TimelineSpan, readonly TimelineSpan[]>;
  gaps: readonly HourSpan[] | null;
}

export interface PaintedSpan {
  readonly span: TimelineSpan;
  readonly x0: number;
  readonly x1: number;
  readonly width: number;
  readonly centre: number;
}

export function resolutionFor(previous: TimelineResolution | null, model: TimelineModel, layout: TimelineLayout): TimelineResolution {
  const plotWidth = layout.plotRight - layout.plotLeft;
  const bucket = Math.floor(Math.log2(Math.max(1e-6, hoursPerPixel(layout))));
  if (previous && previous.model === model && previous.plotWidth === plotWidth && previous.bucket === bucket) return previous;
  return { model, plotWidth, bucket, minHours: 2 ** bucket, lanes: new Map(), members: new Map(), gaps: null };
}

function spanEnd(span: TimelineSpan): number {
  return span.open ? Infinity : span.lastHour + 1;
}

function artKey(art: TimelineSpan['icon']): string {
  return art === undefined ? '' : art.status === 'ready' ? art.url : art.status;
}

function interchangeable(a: TimelineSpan, b: TimelineSpan): boolean {
  return a.color === b.color && a.label === b.label && artKey(a.icon) === artKey(b.icon)
    && !a.diamond && !b.diamond && !a.histogram && !b.histogram && !a.halves && !b.halves && !a.marks?.length && !b.marks?.length;
}

export function coalescedSpans(resolution: TimelineResolution, lane: TimelineLane): readonly TimelineSpan[] {
  const held = resolution.lanes.get(lane.key);
  if (held) return held;
  const out: TimelineSpan[] = [];
  const min = resolution.minHours;
  for (const span of lane.spans) {
    const prev = out.at(-1);
    const tiny = spanEnd(span) - span.firstHour < min;
    if (prev && tiny && !prev.open && span.firstHour - spanEnd(prev) < min && interchangeable(prev, span)) {
      const merged = { ...prev, lastHour: span.lastHour, open: span.open, endUnseen: span.endUnseen };
      resolution.members.set(merged, [...(resolution.members.get(prev) ?? [prev]), span]);
      resolution.members.delete(prev);
      out[out.length - 1] = merged;
      continue;
    }
    out.push(span);
  }
  resolution.lanes.set(lane.key, out);
  return out;
}

export function coalescedGaps(resolution: TimelineResolution): readonly HourSpan[] {
  if (resolution.gaps) return resolution.gaps;
  const out: HourSpan[] = [];
  const reach = resolution.minHours * 1.5;
  for (const gap of resolution.model.unobserved) {
    const prev = out.at(-1);
    if (prev && gap.firstHour - (prev.lastHour + 1) < reach) {
      out[out.length - 1] = { firstHour: prev.firstHour, lastHour: Math.max(prev.lastHour, gap.lastHour) };
      continue;
    }
    out.push(gap);
  }
  resolution.gaps = out;
  return out;
}

export function spanUnder(resolution: TimelineResolution, painted: TimelineSpan, hour: number): TimelineSpan {
  const members = resolution.members.get(painted);
  if (!members) return painted;
  let best = members[0]!;
  let distance = Infinity;
  for (const span of members) {
    const gap = hour < span.firstHour ? span.firstHour - hour : span.open || hour <= span.lastHour ? 0 : hour - span.lastHour;
    if (gap < distance) {
      best = span;
      distance = gap;
    }
  }
  return best;
}

export function paintedSpans(resolution: TimelineResolution, lane: TimelineLane, layout: TimelineLayout): readonly PaintedSpan[] {
  const moving = layout.painted?.get(lane.key);
  if (moving) return moving;
  const out: PaintedSpan[] = [];
  const openUntil = layout.playhead ?? layout.endHour;
  for (const span of coalescedSpans(resolution, lane)) {
    if (span.firstHour > openUntil) continue;
    const x0 = Math.max(layout.plotLeft, hourToX(layout, span.firstHour));
    if (x0 >= layout.plotRight) continue;
    const end = span.open ? Math.min(layout.plotRight, hourToX(layout, openUntil)) : Math.min(layout.plotRight, hourToX(layout, span.lastHour + 1));
    if (end <= layout.plotLeft && !(span.open && span.firstHour === openUntil)) continue;
    const x1 = Math.max(x0 + 1.5, end);
    const width = lane.kind === 'group' ? Math.max(2, x1 - x0)
      : span.histogram ? Math.max(2, x1 - x0 - 1)
      : span.halves ? x1 - x0
      : Math.max(1.5, x1 - x0 - (span.open ? 0 : 1));
    const centre = span.diamond ? Math.max(layout.plotLeft + 4, Math.min(layout.plotRight - 4, x0)) : (x0 + x1) / 2;
    out.push({ span, x0, x1, width, centre });
  }
  return out;
}
