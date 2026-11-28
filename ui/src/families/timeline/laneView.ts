import { computeTimeAxisTicks } from '../../draw/kit.ts';
import { collectArtUrls } from '../art/provider.ts';
import type { ArtResult, BoundedReadView, FamilyTheme, MirrorModel } from '../contract.ts';
import type { FamilyNavTuple } from '../host/keyboard.ts';
import type { FamilyTooltipPayload } from '../host/tooltips.ts';
import { sameFieldValue, type LaneBinding, type LaneFamily, type LaneFrame } from '../laneRuntime.ts';
import type { MotionSampleDiagnostic } from '../motion.ts';
import { frameTimeline, hourToX, hoursPerPixel, placeTimeline, visibleRange, type TimelineLayout, type TimelinePlacement } from './layout.ts';
import { paintedSpans, resolutionFor, type PaintedSpan, type TimelineResolution } from './resolution.ts';
import { decodeTimelineHit, deriveTimelineAudit, encodeTimelineHit, laneByKey, spanAt, type TimelineHit, type TimelineLane, type TimelineModel, type TimelineProjection, type TimelineSpan } from './model.ts';
import { drawTimeline, hitTimeline, laneDecoration, timelineAxisLabels } from './painter.ts';

export interface FamilyTimelineBinding<TOptions = unknown> extends LaneBinding<TOptions> {
  readonly family: 'timeline';
  readonly width: number;
  readonly height: number;
  readonly theme: FamilyTheme;
  readonly selectedKey: string | null;
  readonly focusedKey: string | null;
  readonly expanded: Readonly<Record<string, boolean>>;
  readonly pauseFlush: number;
  readonly reducedMotion?: boolean;
}

export interface TimelineExtentField {
  readonly height: number;
}

export interface TimelineFrameLayout {
  readonly placement: TimelinePlacement;
  readonly frame: TimelineLayout;
  readonly resolution: TimelineResolution;
  readonly measure: OffscreenCanvasRenderingContext2D;
}

function navOf(layout: TimelinePlacement): FamilyNavTuple[] {
  const nav: FamilyNavTuple[] = [];
  for (const placed of layout.lanes) {
    const lane = placed.lane;
    if (lane.kind === 'heading') continue;
    const tree = lane.expandable ? (layout.lanes[placed.ordinal + 1]?.lane.parentKey === lane.key ? 1 : 0) : -1;
    nav.push([lane.key, lane.label, nav.length, tree, lane.parentKey ?? '', lane.meta ?? null, placed.y, placed.height]);
  }
  return nav;
}

function mirrorOf(layout: TimelinePlacement): MirrorModel {
  const rows = layout.lanes.filter(placed => placed.lane.kind !== 'heading').map((placed, index) => ({
    key: placed.lane.key,
    name: placed.lane.label,
    rowIndex: index,
    level: placed.lane.depth ?? 0,
    ...(placed.lane.expandable ? { group: true, open: layout.lanes[placed.ordinal + 1]?.lane.parentKey === placed.lane.key } : {}),
    cells: placed.lane.subtitle ? [{ column: 'status', spoken: placed.lane.subtitle }] : [],
  }));
  return { first: 0, total: rows.length, rows };
}

export function defaultTimelineTooltip(model: TimelineModel, lane: TimelineLane, hit: TimelineHit): FamilyTooltipPayload {
  const span = spanAt(lane, hit);
  return {
    title: span?.label ?? lane.label,
    ...(span?.label && span.label !== lane.label ? { subtitle: lane.label } : lane.subtitle ? { subtitle: lane.subtitle } : {}),
    hour: hit.hour ?? model.hour,
  };
}

function tooltipFor(
  projection: TimelineProjection<unknown>,
  model: TimelineModel,
  hit: TimelineHit,
  readView: BoundedReadView | null,
  options: unknown,
): FamilyTooltipPayload | null {
  const lane = laneByKey(model, hit.laneKey);
  if (!lane) return null;
  if (projection.tooltip && readView) return projection.tooltip(model, hit, readView, options);
  return defaultTimelineTooltip(model, lane, hit);
}

function collectArt(model: TimelineModel, layout: TimelinePlacement, scrollTop: number): string[] {
  const handles: (ArtResult | undefined)[] = [];
  if (model.header) {
    handles.push(model.header.portrait, model.header.flag);
  }
  const [first, end] = visibleRange(layout, scrollTop);
  for (let i = first; i < end; i++) {
    const lane = layout.lanes[i]!.lane;
    handles.push(lane.flag, lane.icon, lane.outcome?.flag);
    for (const side of lane.sides ?? []) {
      handles.push(side.flag);
      for (const member of side.strip) handles.push(member.flag);
    }
    for (const span of lane.spans) {
      if (model.iconsOnBars) handles.push(span.icon);
      for (const mark of span.marks ?? []) handles.push(mark.art);
    }
  }
  return collectArtUrls(handles);
}

const lastEvents = new WeakMap<TimelineModel, number>();

function lastEvent(model: TimelineModel): number {
  let last = lastEvents.get(model);
  if (last !== undefined) return last;
  last = -Infinity;
  for (const lane of model.lanes) {
    for (const span of lane.spans) {
      if (span.firstHour > last) last = span.firstHour;
      if (!span.open && span.lastHour > last) last = span.lastHour;
    }
  }
  lastEvents.set(model, last);
  return last;
}

const placements = new WeakMap<TimelineModel, { readonly key: readonly unknown[]; readonly placement: TimelinePlacement }>();
const resolutions = new WeakMap<TimelinePlacement, TimelineResolution>();

function placementOf(model: TimelineModel, width: number, height: number, expanded: Readonly<Record<string, boolean>>): TimelinePlacement {
  const held = placements.get(model);
  if (held && held.key[0] === width && held.key[1] === height && held.key[2] === expanded) return held.placement;
  const placement = placeTimeline(model, width, height, expanded);
  placements.set(model, { key: [width, height, expanded], placement });
  return placement;
}

function focusHit(model: TimelineModel, key: string, hour: number): TimelineHit {
  const current = laneByKey(model, key)?.spans.find(span => span.open);
  return current ? { kind: 'span', laneKey: key, spanId: current.id, hour } : { kind: 'lane', laneKey: key, hour };
}

function sameSpan(first: TimelineSpan, second: TimelineSpan): boolean {
  const { lastHour, meta: _meta, ...shape } = first;
  const { lastHour: endHour, meta: _endMeta, ...endShape } = second;
  return (first.open || lastHour === endHour) && sameFieldValue(shape, endShape);
}

function sameLane(first: TimelineLane, second: TimelineLane): boolean {
  if (first === second) return true;
  const { spans, auditValue: _audit, meta: _meta, ...shape } = first;
  const { spans: endSpans, auditValue: _endAudit, meta: _endMeta, ...endShape } = second;
  return sameFieldValue(shape, endShape)
    && spans.length === endSpans.length && spans.every((span, i) => sameSpan(span, endSpans[i]!));
}

function compatible(first: TimelineModel, second: TimelineModel, diagnostic?: MotionSampleDiagnostic): boolean {
  if (first === second) return true;
  if (first.lanes.length !== second.lanes.length || first.lanes.some((lane, i) => lane.key !== second.lanes[i]!.key)) {
    if (diagnostic) {
      const keys = new Set(second.lanes.map(lane => lane.key));
      diagnostic.rowChange = keys.size === first.lanes.length && first.lanes.every(lane => keys.has(lane.key)) ? 'reorder' : 'membership';
    }
    return false;
  }
  return first.axisPosition === second.axisPosition
    && first.iconsOnBars === second.iconsOnBars
    && first.labelWidth === second.labelWidth
    && first.outcomeWidth === second.outcomeWidth
    && sameFieldValue(first.header, second.header)
    && sameFieldValue(first.legend, second.legend)
    && sameFieldValue(first.meters, second.meters)
    && sameFieldValue(first.unobserved, second.unobserved)
    && first.lanes.every((lane, i) => sameLane(lane, second.lanes[i]!));
}

function unavailable(model: TimelineModel): boolean {
  return model.emptyKind === 'unavailable';
}

function sameHit(installed: string | null, painted: string | null): boolean {
  if (installed === painted) return true;
  const first = decodeTimelineHit(installed);
  const second = decodeTimelineHit(painted);
  return first !== null && second !== null && first.kind === second.kind && first.laneKey === second.laneKey && first.spanId === second.spanId;
}

const compatibleModels = new WeakMap<TimelineModel, WeakMap<TimelineModel, MotionSampleDiagnostic | true>>();

function modelPair(first: TimelineModel, second: TimelineModel): MotionSampleDiagnostic | true {
  if (first === second) return true;
  let endpoints = compatibleModels.get(first);
  if (!endpoints) compatibleModels.set(first, endpoints = new WeakMap());
  let result = endpoints.get(second);
  if (!result) {
    const diagnostic: MotionSampleDiagnostic = {};
    result = compatible(first, second, diagnostic) ? true : diagnostic;
    endpoints.set(second, result);
  }
  return result;
}

function blend(first: number, second: number, fraction: number): number {
  return first + (second - first) * fraction;
}

type TimelineFrame = LaneFrame<FamilyTimelineBinding, TimelineModel, TimelineFrameLayout>;

function movingTimeline(frame: TimelineFrame, next: TimelineModel, fraction: number, nextLayout: () => TimelineFrameLayout, diagnostic?: MotionSampleDiagnostic): TimelineFrame | false | null {
  const pair = modelPair(frame.model, next);
  if (pair !== true) {
    if (diagnostic) Object.assign(diagnostic, pair);
    return null;
  }
  const from = frame.layout;
  const to = nextLayout();
  const lastHour = to.frame.playhead ?? to.frame.endHour;
  if (!frame.model.lanes.length || frame.model.incomplete || next.incomplete || frame.model.summaryPartial || next.summaryPartial
    || frame.model.unobserved.some(gap => gap.lastHour >= frame.model.hour && gap.firstHour <= lastHour)) return null;
  const start = from.frame;
  const end = to.frame;
  const blendX = (x: number, nextX: number) => blend(x, nextX, fraction);
  const ticks = start.ticks!;
  const lastLabels = to.frame.axisLabels!;
  const firstLabels = start.axisLabels!;
  if (firstLabels.length !== lastLabels.length || firstLabels.some((label, i) => {
    const nextLabel = lastLabels[i]!;
    return label.hour !== nextLabel.hour || label.label !== nextLabel.label || label.major !== nextLabel.major;
  })) return null;
  const [first, stop] = visibleRange(start, frame.binding.scrollTop);
  const spans = new Map<string, readonly PaintedSpan[]>();
  let changed = start.startHour !== end.startHour || start.endHour !== end.endHour;
  const measure = from.measure;
  for (let i = first; i < stop; i++) {
    const lane = start.lanes[i]!.lane;
    const before = paintedSpans(from.resolution, lane, start);
    const after = paintedSpans(to.resolution, end.lanes[i]!.lane, end);
    if (before.length !== after.length || !sameFieldValue(laneDecoration(measure, before, lane, start, frame), laneDecoration(measure, after, lane, end, frame))) return null;
    const moving: PaintedSpan[] = [];
    for (const [index, a] of before.entries()) {
      const b = after[index]!;
      if (a.span.id !== b.span.id || !sameSpan(a.span, b.span)) return null;
      changed ||= a.x0 !== b.x0 || a.x1 !== b.x1;
      moving.push({
        span: a.span, x0: blendX(a.x0, b.x0), x1: blendX(a.x1, b.x1),
        width: blendX(a.width, b.width), centre: blendX(a.centre, b.centre),
      });
    }
    spans.set(lane.key, moving);
  }
  const startHead = hourToX(start, start.playhead ?? start.endHour);
  const endHead = hourToX(end, lastHour);
  if (!changed && startHead === endHead) return false;
  const scale = 1 / blendX(1 / hoursPerPixel(start), 1 / hoursPerPixel(end));
  const startHour = start.startHour + (start.plotLeft - blendX(start.plotLeft, hourToX(end, start.startHour))) * scale;
  const endHour = startHour + scale * (start.plotRight - start.plotLeft);
  const shown: TimelineLayout = {
    ...start, startHour, endHour,
    playhead: startHour + (blendX(startHead, endHead) - start.plotLeft) * scale,
    recordedHour: start.playhead,
    painted: spans,
    ticks,
    axisLabels: firstLabels.map((label, i) => ({ ...label, x: blendX(label.x, lastLabels[i]!.x) })),
  };
  return { ...frame, layout: { ...from, frame: shown } };
}

export const timelineLane: LaneFamily<FamilyTimelineBinding, TimelineModel, TimelineFrameLayout> = {
  family: 'timeline',
  boundary: model => model.nextChangeAt,
  redraw: (_model, hour) => hour + 1,
  playback: {
    layoutAtReadingHour: true,
    sameHit,
    enabled: binding => !binding.motion && !binding.reducedMotion,
    supports: (_model, form) => form === true,
    unavailable,
    frame: (frame, next, fraction, nextLayout, _form, diagnostic) => movingTimeline(frame, next, fraction, nextLayout, diagnostic),
  },
  status: () => 'scene',
  view: ['expanded'],
  layout(model, binding, surface, theme, measure, hour) {
    const placement = placementOf(model, surface.width, surface.height, binding.expanded);
    const frame = frameTimeline(placement, Math.max(hour, lastEvent(model)) + 1, hour);
    const resolution = resolutionFor(resolutions.get(placement) ?? null, model, frame);
    resolutions.set(placement, resolution);
    const ticks = computeTimeAxisTicks(frame.startHour, frame.endHour, frame.plotRight - frame.plotLeft);
    const axisLabels = timelineAxisLabels(measure, ticks, frame, theme);
    return { placement, frame: { ...frame, ticks, axisLabels }, resolution, measure };
  },
  paint(ctx, frame) {
    drawTimeline(ctx, {
      model: frame.model,
      layout: frame.layout.frame,
      artCache: frame.art,
      theme: frame.theme,
      scrollTop: frame.binding.scrollTop,
      expanded: frame.binding.expanded,
      inspectedKey: decodeTimelineHit(frame.inspect)?.laneKey ?? null,
      selectedKey: frame.binding.selectedKey,
      focusedKey: frame.binding.focusedKey,
      resolution: frame.layout.resolution,
    });
    return false;
  },
  hit: (frame, point) => encodeTimelineHit(hitTimeline(frame.layout.frame, frame.layout.resolution, point[0], point[1], frame.binding.scrollTop)),
  tooltip(frame, key, focus) {
    const hit = focus ? focusHit(frame.model, key, frame.hour) : decodeTimelineHit(key);
    if (!hit) return null;
    const payload = tooltipFor(frame.projection as TimelineProjection<unknown>, frame.model, hit, frame.readNow(), frame.binding.options);
    return payload ? { ...(!focus && hit.hour !== undefined ? { hour: hit.hour } : {}), rowKey: hit.laneKey, payload } : null;
  },
  structure({ model, layout }) {
    return {
      meta: {
        empty: model.empty ?? null,
        emptyDetail: null,
        emptyKind: model.emptyKind ?? 'empty',
        summaryText: model.summaryText ?? null,
        summaryPartial: model.summaryPartial ?? null,
        notes: model.notes ?? [],
        warnings: model.warnings,
      },
      extent: { height: layout.frame.height - layout.frame.bodyHeight + layout.frame.contentHeight } satisfies TimelineExtentField,
      nav: navOf(layout.frame),
    };
  },
  mirror: frame => mirrorOf(frame.layout.frame),
  audit: frame => deriveTimelineAudit(frame.model, frame.hour),
  visibleArt: frame => collectArt(frame.model, frame.layout.frame, frame.binding.scrollTop),
};
