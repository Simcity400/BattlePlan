import type { FamilyNavTuple } from '../host/keyboard.ts';
import { sameFieldValue, type LaneBinding, type LaneFamily, type LaneFrame } from '../laneRuntime.ts';
import { interpolatePosition } from '../motion.ts';
import { parseRegionHitKey, REGION_ADD_KEY, regionHitKey, type RegionRowsField } from '../regions/regionRows.ts';
import { heatLanesHourX, hitHeatLanes, LANE_PAD, lanesWindow, laneSpans, layoutLanesModel, sameLaneCell, type HeatLanesLayout, type MovingHeatLanes, type PixelLaneSpan } from './lanesLayout.ts';
import {
  deriveLanesAudit,
  deriveLanesMirror,
  deriveLanesTooltip,
  findRunAtHour,
  laneIdentities,
  laneInspectKey,
  parseLaneInspectKey,
  type HeatLanesModel,
  type HeatLaneRow,
} from './lanesModel.ts';
import { collectVisibleLaneArt, drawHeatLanes } from './lanesPainter.ts';

export interface FamilyHeatLanesBinding<TOptions = unknown> extends LaneBinding<TOptions> {
  readonly family: 'heat-lanes';
  readonly width: number;
  readonly height: number;
  readonly pauseFlush?: number;
  readonly reducedMotion?: boolean;
}

const inspectedLane = (inspect: string | null) => parseLaneInspectKey(inspect?.startsWith('lane:') ? inspect.slice(5) : null);

function sameLaneHit(installed: string | null, painted: string | null): boolean {
  if (installed === painted) return true;
  const first = inspectedLane(installed);
  const next = inspectedLane(painted);
  return !!first && !!next && first.id !== undefined && first.id === next.id && (first.hour === null) === (next.hour === null);
}

function hoveredOf(model: HeatLanesModel, inspect: string | null): { readonly rowIndex: number | null; readonly hour: number | null; readonly add: boolean } {
  const lane = inspectedLane(inspect);
  if (lane && (lane.id === undefined || model.rows[lane.rowIndex]?.id === lane.id)) return { rowIndex: lane.rowIndex, hour: lane.hour, add: false };
  const region = parseRegionHitKey(inspect);
  if (!region) return { rowIndex: null, hour: null, add: false };
  if (region.part === 'add') return { rowIndex: null, hour: null, add: true };
  const rowIndex = model.rows.findIndex(row => row.id === region.key);
  return { rowIndex: rowIndex >= 0 ? rowIndex : null, hour: null, add: false };
}

function regionRows(model: HeatLanesModel, layout: HeatLanesLayout): RegionRowsField | null {
  if (!model.regions) return null;
  return {
    rows: model.rows.flatMap((row, index) => (row.region === undefined ? [] : [{
      key: row.id,
      id: row.region,
      label: row.label,
      picked: row.pinned === true,
      top: layout.plotTop + layout.rowTops[index]!,
      height: layout.rowHeight,
      active: row.pinned !== true || row.readout?.kind === 'value',
    }])),
    add: layout.addTop === null ? null : { top: layout.plotTop + layout.addTop, height: layout.rowHeight },
    nameLeft: LANE_PAD,
    nameRight: layout.plotLeft,
    ...(model.regions.active ? { active: model.regions.active } : {}),
  };
}

const windows = new WeakMap<HeatLanesLayout, { readonly scrollTop: number; readonly layout: HeatLanesLayout }>();

function shown(frame: { readonly layout: HeatLanesLayout; readonly binding: { readonly scrollTop: number } }): HeatLanesLayout {
  const held = windows.get(frame.layout);
  if (held && held.scrollTop === frame.binding.scrollTop) return held.layout;
  const layout = { ...frame.layout, ...lanesWindow(frame.layout, frame.binding.scrollTop) };
  windows.set(frame.layout, { scrollTop: frame.binding.scrollTop, layout });
  return layout;
}

type HeatLanesFrame = LaneFrame<FamilyHeatLanesBinding, HeatLanesModel, HeatLanesLayout> & { readonly moving?: MovingHeatLanes };

function availableEnd(row: HeatLaneRow, hour: number): boolean {
  const run = findRunAtHour(row.runs, hour, hour);
  if (!run || run.readHour === null || run.cell.kind === 'missing' || run.cell.kind === 'gap') return false;
  return run.cell.kind !== 'parts' || run.cell.look !== 'split'
    || run.cell.parts.reduce((total, part) => total + part.share, Number.EPSILON) >= 1;
}

function continuedSpans(first: HeatLaneRow, next: HeatLaneRow, from: HeatLanesLayout, to: HeatLanesLayout): readonly PixelLaneSpan[] | null {
  if (!availableEnd(first, from.displayedHour) || !availableEnd(next, to.displayedHour)) return null;
  const before = laneSpans(from, first.runs);
  const after = laneSpans(to, next.runs);
  return before.length === after.length && before.every((span, i) => {
    const end = after[i]!;
    return span.firstHour === end.firstHour && sameLaneCell(span.cell, end.cell)
      && (i === before.length - 1 ? span.lastHour === from.displayedHour && end.lastHour === to.displayedHour : span.lastHour === end.lastHour);
  }) ? after : null;
}

function sameRows(first: HeatLanesModel, next: HeatLanesModel): boolean {
  return first.rows.length === next.rows.length && first.rows.every((row, i) => {
    const end = next.rows[i]!;
    return row.id === end.id && row.label === end.label && row.nameMissing === end.nameMissing
      && row.labelValue?.kind === end.labelValue?.kind && row.pinned === end.pinned && row.region === end.region
      && row.tag === end.tag && sameFieldValue(row.flag, end.flag);
  });
}

const endpointPairs = new WeakMap<HeatLanesLayout, WeakMap<HeatLanesLayout, Map<number, readonly PixelLaneSpan[] | null> | null>>();

function matchedRows(first: HeatLanesModel, next: HeatLanesModel, from: HeatLanesLayout, to: HeatLanesLayout) {
  let ends = endpointPairs.get(from);
  if (!ends) endpointPairs.set(from, ends = new WeakMap());
  const cached = ends.get(to);
  if (cached !== undefined) return cached;
  const compatible = first.dayHours === next.dayHours && sameRows(first, next)
    && sameFieldValue(first.legend, next.legend) && sameFieldValue(first.gaps, next.gaps)
    && !(first.gaps?.some(gap => gap.lastHour >= first.hour && gap.firstHour <= next.hour))
    && first.regions?.addLabel === next.regions?.addLabel && from.firstHour === to.firstHour
    && from.plotLeft === to.plotLeft && from.plotWidth === to.plotWidth && from.plotTop === to.plotTop
    && from.addTop === to.addTop && from.rowHeight === to.rowHeight && sameFieldValue(from.sections, to.sections);
  const rows = compatible ? new Map<number, readonly PixelLaneSpan[] | null>() : null;
  if (rows) {
    for (let i = from.firstRow; i < from.endRow; i++) rows.set(i, continuedSpans(first.rows[i]!, next.rows[i]!, from, to));
  }
  ends.set(to, rows);
  return rows;
}

function unavailable(model: HeatLanesModel): boolean {
  return model.waiting === true || model.refused !== undefined || model.emptyKind === 'unavailable';
}

function movingLanes(frame: HeatLanesFrame, next: HeatLanesModel, fraction: number, nextLayout: () => HeatLanesLayout): HeatLanesFrame | null {
  const first = frame.model;
  if (unavailable(first) || unavailable(next) || !first.rows.length || first.hour !== frame.hour || next.hour !== first.hour + 1
    || first.playhead !== first.hour || next.playhead !== next.hour) return null;
  const from = shown(frame);
  const to = shown({ layout: nextLayout(), binding: frame.binding });
  const rows = matchedRows(first, next, from, to);
  if (!rows) return null;
  const playhead = interpolatePosition(first.playhead, next.playhead, fraction);
  const playheadX = interpolatePosition(heatLanesHourX(from, first.playhead), heatLanesHourX(to, next.playhead), fraction);
  return { ...frame, moving: { from, to, fraction, playhead, playheadX, rows } };
}

export const heatLanesLane: LaneFamily<FamilyHeatLanesBinding, HeatLanesModel, HeatLanesLayout> = {
  family: 'heat-lanes',
  boundary: () => Infinity,
  redraw: () => Infinity,
  playback: {
    layoutAtReadingHour: true,
    enabled: binding => !binding.reducedMotion && !binding.motion,
    supports: (_model, form) => form === true,
    unavailable,
    sameHit: sameLaneHit,
    frame: movingLanes,
  },
  status: model => (model.refused !== undefined ? { refused: model.refused } : model.waiting ? 'waiting' : model.emptyKind === 'unavailable' ? 'picture' : 'scene'),
  view: [],
  layout: (model, _binding, surface) => layoutLanesModel(model, surface.width, surface.height),
  paint(ctx, frame: HeatLanesFrame) {
    const hovered = hoveredOf(frame.model, frame.inspect);
    drawHeatLanes(ctx, {
      model: frame.model,
      layout: shown(frame),
      theme: frame.theme,
      scrollTop: frame.binding.scrollTop,
      hoveredRow: hovered.rowIndex,
      hoveredAdd: hovered.add,
      hoveredHour: hovered.hour,
      selectedRowId: frame.binding.selectedKey ?? null,
      focusedRowId: frame.binding.focusedKey ?? null,
      artCache: frame.art,
      moving: frame.moving,
    });
    return false;
  },
  hit(frame: HeatLanesFrame, point) {
    const { model } = frame;
    const focused = frame.binding.focusedKey ? model.rows.findIndex(row => row.id === frame.binding.focusedKey) : -1;
    const toolsRow = hoveredOf(model, frame.inspect).rowIndex ?? (focused >= 0 ? focused : null);
    const hit = hitHeatLanes(point[0], point[1], frame.binding.scrollTop, shown(frame), model.rows, toolsRow, frame.moving);
    if (!hit) return null;
    if (hit.kind === 'add') return regionHitKey('add', REGION_ADD_KEY);
    if (hit.kind === 'remove' || hit.kind === 'grip') return regionHitKey(hit.kind, model.rows[hit.rowIndex]!.id);
    return `lane:${laneInspectKey(hit.rowIndex, hit.kind === 'lane' ? hit.hour : null, model.rows[hit.rowIndex]!.id)}`;
  },
  tooltip(frame, key, focus) {
    const { model } = frame;
    if (focus) {
      const row = model.rows.findIndex(item => item.id === key);
      const payload = row >= 0 ? deriveLanesTooltip(model, row, model.hour) : null;
      return payload ? { rowKey: key, payload } : null;
    }
    const hovered = inspectedLane(key);
    if (!hovered || (hovered.id !== undefined && model.rows[hovered.rowIndex]?.id !== hovered.id)) return null;
    const payload = deriveLanesTooltip(model, hovered.rowIndex, hovered.hour);
    return payload ? { ...(hovered.hour !== null ? { hour: hovered.hour } : {}), rowKey: laneInspectKey(hovered.rowIndex, hovered.hour), payload } : null;
  },
  structure({ model, layout, exactPlayback }) {
    const regions = regionRows(model, layout);
    const nav = model.rows.map((row, index): FamilyNavTuple => [row.id, row.label, index, -1, '', row.meta ?? null, layout.rowTops[index]!, layout.rowHeight]);
    if (model.regions && layout.addTop !== null) nav.push([REGION_ADD_KEY, model.regions.addLabel, model.rows.length, -1, '', null, layout.addTop, layout.rowHeight]);
    return {
      ...(regions ? { regions } : {}),
      meta: {
        rowViewport: { top: layout.plotTop, height: layout.plotHeight },
        empty: model.empty ?? null,
        emptyDetail: model.emptyDetail ?? null,
        emptyKind: model.emptyKind ?? 'empty',
        ...(exactPlayback && model.emptyKind === 'unavailable' ? { playbackUnavailable: true } : {}),
        notes: model.notes ?? [],
        warnings: model.warnings ?? [],
      },
      extent: { totalHeight: layout.totalHeight, rowStride: layout.rowStride, plotTop: layout.plotTop, plotHeight: layout.plotHeight, rows: laneIdentities(model.rows) },
      nav,
    };
  },
  mirror: frame => {
    const window = shown(frame);
    return deriveLanesMirror(frame.model, window.firstRow, window.endRow + Number(window.addVisible));
  },
  audit: frame => {
    const window = shown(frame);
    return deriveLanesAudit(frame.model, { firstRow: window.firstRow, endRow: window.endRow });
  },
  visibleArt: frame => collectVisibleLaneArt(frame.model, shown(frame)),
};
