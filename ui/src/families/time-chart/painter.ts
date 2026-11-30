import { measureCanvasText, textWidthRevision, type Canvas2D } from '../../charts/textWidth.ts';
import { timeChartCacheState } from './cacheControl.ts';
import {
  contextSlotBacking,
  contextWidgetKey,
  drawArtSlot,
  drawCrosshairLine,
  drawDateTab,
  drawFlagSlot,
  drawGapBand,
  drawLegendStrip,
  drawPlayheadLine,
  drawSelectedHourLine,
  drawSeriesMissingStrip,
  drawTimeAxis,
  fitLegendStrip,
  resolveKitTokens,
  snapCanvasText,
  type LegendFit,
  type LegendMeasure,
  type LegendStripSpec,
  type TimeAxisOptions,
} from '../../draw/kit.ts';
import { parseColor, rgbaRgb } from '../../shell/appearance/color.ts';
import { resolveCachedArt, toArtSlotState } from '../art/adapters.ts';
import type { LaneArtCache } from '../art/laneCache.ts';
import { collectArtUrls, type ArtUrlInput } from '../art/provider.ts';
import type { FamilyTheme } from '../contract.ts';
import { interpolatePosition } from '../motion.ts';
import { formatDateOnly } from '../valueFormat.ts';
import { parseChartInspect, sampleSeriesValueAt } from './hitTest.ts';
import { boundedLine, firstIndex, visitInlineLine } from './history.ts';
import { chartGapLeft, chartGapRight, formatChartAxisValue, gapVisible, type TimeChartLayout } from './layout.ts';
import { seriesLookAt, type ChartSeriesLook, type ChartStackBand, type TimeChartModel, type TimeChartSeriesModel } from './model.ts';
import { retainLinePath, type LinePlayback, type LinePlaybackPath, type RecordedLineGeometry } from './playback.ts';
import { columnHeight, stepStackGapAfter } from './playbackShapes.ts';
import { beginPaintedHits, paintedHitsOf, type PaintedHits } from './paintedHits.ts';
import { drawChartRows, parseRowsInspect } from './rows.ts';

export function timeChartLegendSpec(model: TimeChartModel, artCache?: LaneArtCache, ink?: string): LegendStripSpec | null {
  const legend = model.legend;
  if (!legend || legend.length === 0) return null;
  const isLineLegend = model.mode === 'lines';
  let ordinaryLen = legend.length;
  while (ordinaryLen > 0 && legend[ordinaryLen - 1]!.hatch) ordinaryLen--;
  const trailing = ordinaryLen < legend.length
    ? legend.slice(ordinaryLen).map(item => ({ label: item.label, color: item.color, hatch: true, muted: false }))
    : undefined;
  return {
    entries: {
      length: ordinaryLen,
      at: i => {
        const item = legend[i]!;
        return {
          label: item.label,
          color: item.color ?? ink ?? '',
          ...(isLineLegend && !item.hatch ? { line: true } : {}),
          dash: item.dash,
          hatch: item.hatch,
          flag: item.flag ? toArtSlotState(resolveCachedArt(item.flag.art, artCache), item.flag.tag ?? item.flag.label) : undefined,
          muted: false,
        };
      },
      ...(trailing ? { trailing } : {}),
    },
    entryGap: 14,
  };
}

interface CachedLegendFit {
  readonly key: string;
  readonly fit: LegendFit;
}

const legendFitCache = new WeakMap<LegendMeasure, { revision: number; map: Map<string, CachedLegendFit> }>();
const LEGEND_FIT_CACHE_MAX = 64;
const LEGEND_FIT_MAX_ENTRIES = 32;

function legendFitKey(model: TimeChartModel, layout: TimeChartLayout, theme: FamilyTheme, ink: string): string | null {
  const legend = model.legend;
  if (!legend || legend.length === 0 || legend.length > LEGEND_FIT_MAX_ENTRIES || layout.legendTop === null) return null;
  let key = `${model.mode}\u0000${layout.left}\u0000${layout.width - layout.left}\u0000${theme.font}\u0000${theme.fontSize.small}\u0000${ink}`;
  for (let i = 0; i < legend.length; i++) {
    const item = legend[i]!;
    const dash = item.dash?.length ? item.dash.join(',') : '';
    const flag = item.flag
      ? (item.flag.art.status === 'noArtExpected' ? '0' : `${item.flag.art.status}:${item.flag.tag ?? item.flag.label ?? ''}`)
      : '';
    key += `\u0001${item.label}\u0002${item.color ?? ink}\u0002${dash}\u0002${item.hatch ? 1 : 0}\u0002${flag}`;
  }
  return key;
}

export function fitTimeChartLegend(model: TimeChartModel, layout: TimeChartLayout, theme: FamilyTheme, measure: LegendMeasure): LegendFit | null {
  if (layout.legendTop === null || !model.legend?.length) return null;
  const ink = resolveKitTokens(theme).textSecondary;
  const key = timeChartCacheState.enabled ? legendFitKey(model, layout, theme, ink) : null;
  if (key !== null) {
    const rev = textWidthRevision();
    let bucket = legendFitCache.get(measure);
    if (!bucket) {
      bucket = { revision: rev, map: new Map() };
      legendFitCache.set(measure, bucket);
    } else if (bucket.revision !== rev) {
      bucket.revision = rev;
      bucket.map.clear();
    }
    const hit = bucket.map.get(key);
    if (hit !== undefined) return hit.fit;
    const spec = timeChartLegendSpec(model, undefined, ink);
    if (!spec) return null;
    const fit = fitLegendStrip(layout.left, layout.width - layout.left, spec, theme, measure);
    if (bucket.map.size >= LEGEND_FIT_CACHE_MAX) bucket.map.clear();
    bucket.map.set(key, { key, fit });
    return fit;
  }
  const spec = timeChartLegendSpec(model, undefined, ink);
  return spec ? fitLegendStrip(layout.left, layout.width - layout.left, spec, theme, measure) : null;
}

export function collectVisibleChartArt(model: TimeChartModel, layout: TimeChartLayout, legend: LegendFit | null): string[] {
  const items: ArtUrlInput[] = [];
  for (const band of model.stack?.bands ?? []) {
    if (band.identities?.length) {
      visibleBandLooks(band, layout.xDomain[0], Math.min(model.hour, layout.xDomain[1]), (_, look) => items.push(look.flag));
    }
  }
  for (const label of layout.endLabels) {
    items.push(label.flag, label.icon);
  }
  for (const m of layout.markers) {
    if (m.kind === 'flag') items.push(m.marker.flag);
    if (m.kind === 'icon') items.push(m.marker.icon);
  }
  if (legend && model.legend) {
    for (let i = 0; i < legend.shown.length; i++) items.push(model.legend[i]!.flag);
  }
  if (model.overlays) {
    for (const ov of model.overlays) items.push(ov.icon);
  }
  for (const placed of layout.rows?.rows.rows ?? []) items.push(placed.row.icon);
  return collectArtUrls(items);
}

interface LinePoints {
  readonly subpaths: readonly (readonly [number, number][])[];
  readonly end: readonly [number, number] | null;
}

export function buildLineSubpaths(series: TimeChartSeriesModel, layout: TimeChartLayout, until: number): LinePoints {
  const subpaths: [number, number][][] = [];
  const window = { from: layout.xDomain[0], to: layout.xDomain[1] };
  const bounded = series.bounded;
  if (bounded) {
    const { paths, end } = boundedLine(series, bounded, until);
    return {
      subpaths: paths.map(path => path.map(([hour, value]) => [layout.toX(hour), layout.toY(value)])),
      end: end && end[0] >= window.from && end[0] <= window.to ? [layout.toX(end[0]), layout.toY(end[1])] : null,
    };
  }
  let end: readonly [number, number] | null = null;
  if (series.points && series.points.length > 0) {
    const step = series.step === true;
    let cur: [number, number][] = [];
    for (const pt of series.points) {
      if (pt.hour > until) break;
      if (pt.value === null || !Number.isFinite(pt.value)) {
        if (cur.length) { subpaths.push(cur); cur = []; }
        continue;
      }
      const x = layout.toX(pt.hour);
      const y = layout.toY(pt.value);
      const hasRange = pt.min != null && pt.max != null && Number.isFinite(pt.min) && Number.isFinite(pt.max) && pt.min !== pt.max;
      if (!cur.length) {
        if (hasRange) cur.push([x, layout.toY(pt.min!)], [x, layout.toY(pt.max!)], [x, y]);
        else cur.push([x, y]);
      } else if (step) {
        cur.push([x, cur[cur.length - 1]![1]]);
        if (hasRange) cur.push([x, layout.toY(pt.min!)], [x, layout.toY(pt.max!)], [x, y]);
        else cur.push([x, y]);
      } else if (hasRange) {
        cur.push([x, layout.toY(pt.min!)], [x, layout.toY(pt.max!)], [x, y]);
      } else {
        cur.push([x, y]);
      }
      end = [x, y];
    }
    if (cur.length) subpaths.push(cur);
  }
  return { subpaths, end };
}

interface LinePath {
  readonly path: Path2D;
  readonly first: readonly [number, number];
  last: readonly [number, number];
  count: number;
}

function pathOfPoints(pts: readonly (readonly [number, number])[]): LinePath {
  const path = new Path2D();
  path.moveTo(pts[0]![0], pts[0]![1]);
  for (let i = 1; i < pts.length; i++) path.lineTo(pts[i]![0], pts[i]![1]);
  return { path, first: pts[0]!, last: pts[pts.length - 1]!, count: pts.length };
}

export interface LineVertexBuffer {
  coords: Float64Array;
  starts: Int32Array;
  counts: Int32Array;
  offsets: number[];
  subpathCount: number;
  coordLen: number;
  hasEnd: boolean;
  endX: number;
  endY: number;
  endHour: number;
  hours: number[];
  sources: number[];
}

function createLineVertexBuffer(): LineVertexBuffer {
  return {
    coords: new Float64Array(512),
    starts: new Int32Array(16),
    counts: new Int32Array(16),
    offsets: [],
    subpathCount: 0,
    coordLen: 0,
    hasEnd: false,
    endX: 0,
    endY: 0,
    endHour: 0,
    hours: [],
    sources: [],
  };
}

function ensureBufferCoords(buf: LineVertexBuffer, needed: number): Float64Array {
  if (needed <= buf.coords.length) return buf.coords;
  let cap = buf.coords.length;
  while (cap < needed) cap *= 2;
  const next = new Float64Array(cap);
  next.set(buf.coords.subarray(0, buf.coordLen));
  buf.coords = next;
  return next;
}

function pushBufferSubpath(buf: LineVertexBuffer, x: number, y: number): void {
  const s = buf.subpathCount;
  if (s >= buf.starts.length) {
    const cap = buf.starts.length * 2;
    const nextStarts = new Int32Array(cap);
    nextStarts.set(buf.starts);
    buf.starts = nextStarts;
    const nextCounts = new Int32Array(cap);
    nextCounts.set(buf.counts);
    buf.counts = nextCounts;
  }
  const off = buf.coordLen;
  const coords = ensureBufferCoords(buf, off + 2);
  coords[off] = x;
  coords[off + 1] = y;
  buf.starts[s] = off;
  buf.counts[s] = 1;
  buf.subpathCount = s + 1;
  buf.coordLen = off + 2;
}

function pushBufferPoint(buf: LineVertexBuffer, x: number, y: number): void {
  const off = buf.coordLen;
  const coords = ensureBufferCoords(buf, off + 2);
  coords[off] = x;
  coords[off + 1] = y;
  buf.counts[buf.subpathCount - 1]!++;
  buf.coordLen = off + 2;
}

const scratchBuffer = createLineVertexBuffer();
const CEILING_DASH: readonly number[] = [5, 4];

let stackXsBuf = new Float64Array(512);
let stackPosAccBuf = new Float64Array(512);
let stackNegAccBuf = new Float64Array(512);
let stackPosTopYsBuf = new Float64Array(512);
let stackNegTopYsBuf = new Float64Array(512);
let stackBotYsBuf = new Float64Array(512);
let stackTopYsBuf = new Float64Array(512);
let stackSignBuf = new Int8Array(512);

function ensureStackScratch(len: number): void {
  if (len <= stackXsBuf.length) return;
  let cap = stackXsBuf.length;
  while (cap < len) cap *= 2;
  stackXsBuf = new Float64Array(cap);
  stackPosAccBuf = new Float64Array(cap);
  stackNegAccBuf = new Float64Array(cap);
  stackPosTopYsBuf = new Float64Array(cap);
  stackNegTopYsBuf = new Float64Array(cap);
  stackBotYsBuf = new Float64Array(cap);
  stackTopYsBuf = new Float64Array(cap);
  stackSignBuf = new Int8Array(cap);
}

function drawLinePoint(ctx: Canvas2D, x: number, y: number): void {
  const fill = ctx.fillStyle;
  ctx.beginPath();
  ctx.arc(x, y, ctx.lineWidth / 2, 0, Math.PI * 2);
  ctx.fillStyle = ctx.strokeStyle;
  ctx.fill();
  ctx.fillStyle = fill;
}

function emitBufferSubpath(ctx: Canvas2D, buf: LineVertexBuffer, subIndex: number): void {
  const coords = buf.coords;
  const start = buf.starts[subIndex]!;
  const end = start + buf.counts[subIndex]! * 2;
  ctx.beginPath();
  ctx.moveTo(coords[start]!, coords[start + 1]!);
  for (let i = start + 2; i < end; i += 2) {
    ctx.lineTo(coords[i]!, coords[i + 1]!);
  }
}

function strokeBufferSubpath(ctx: Canvas2D, buf: LineVertexBuffer, subIndex: number, showPoints: boolean): void {
  if (showPoints && buf.counts[subIndex] === 1) {
    const start = buf.starts[subIndex]!;
    drawLinePoint(ctx, buf.coords[start]!, buf.coords[start + 1]!);
  } else {
    emitBufferSubpath(ctx, buf, subIndex);
    const offset = buf.offsets[subIndex] ?? 0;
    if (offset === 0) ctx.stroke();
    else {
      const original = ctx.lineDashOffset;
      ctx.lineDashOffset = original + offset;
      ctx.stroke();
      ctx.lineDashOffset = original;
    }
  }
}

function fillPointsIntoBuffer(series: TimeChartSeriesModel, layout: TimeChartLayout, until: number, out: LineVertexBuffer): void {
  const end = visitInlineLine(series, until, (hour, value, startsPath) => {
    if (startsPath) pushBufferSubpath(out, layout.toX(hour), layout.toY(value));
    else pushBufferPoint(out, layout.toX(hour), layout.toY(value));
  });
  if (end) {
    out.hasEnd = true;
    out.endX = layout.toX(end[0]);
    out.endY = layout.toY(end[1]);
  }
}

export function fillLineBuffer(
  series: TimeChartSeriesModel,
  layout: TimeChartLayout,
  until: number,
  out: LineVertexBuffer = scratchBuffer,
  playback?: LinePlayback,
  moving?: LinePlaybackPath | null,
  recordedGeometry?: RecordedLineGeometry,
): LineVertexBuffer {
  out.subpathCount = 0;
  out.coordLen = 0;
  out.hasEnd = false;
  out.offsets.length = 0;
  out.hours.length = 0;
  out.sources.length = 0;
  const bounded = series.bounded;
  if (bounded || moving) {
    const appendPath = (points: readonly (readonly [number, number])[], projectY: (value: number) => number) => {
      const [hour, value] = points[0]!;
      pushBufferSubpath(out, layout.toX(hour), projectY(value));
      for (let i = 1; i < points.length; i++) {
        const [at, held] = points[i]!;
        pushBufferPoint(out, layout.toX(at), projectY(held));
      }
    };
    let end;
    const retained = moving ?? recordedGeometry?.lines.get(series);
    if (retained) {
      end = retained.end;
      const scale = layout.plotWidth / (layout.xDomain[1] - layout.xDomain[0]);
      for (const path of retained.paths) {
        out.offsets[out.subpathCount] = path.distance + path.horizontal * scale;
        const startCoord = out.coordLen;
        appendPath(path.points, y => y);
        if (moving) {
          const { points } = path;
          const last = points.length - 1;
          for (let i = 0; i <= last; i++) {
            const source = i === 0 ? path.ends[0] : i === last ? path.ends[1] : points[i]!;
            const next = points[i + 1];
            const riserFoot = series.step === true && i > 0 && points[i]![1] === points[i - 1]![1]
              && next !== undefined && next[0] === points[i]![0] && next[1] !== points[i]![1];
            out.hours.push(riserFoot ? out.hours.at(-1)! : source[0]);
            if (source === points[i]) out.sources.push(out.coords[startCoord + i * 2]!, out.coords[startCoord + i * 2 + 1]!);
            else out.sources.push(layout.toX(source[0]), source[1]);
          }
        }
        if (playback && path.last && end && retained.tipY !== null) {
          const tipX = layout.toX(playback.hour);
          const tipY = interpolatePosition(layout.toY(end[1]), retained.tipY, playback.fraction);
          pushBufferPoint(out, tipX, tipY);
          if (moving) {
            out.hours.push(end[0]);
            out.sources.push(tipX, tipY);
          }
        }
      }
    } else if (recordedGeometry && bounded) {
      end = retainLinePath(recordedGeometry, series, bounded, layout, until, (hour, y, startsPath) => {
        const x = layout.toX(hour);
        if (startsPath) pushBufferSubpath(out, x, y);
        else pushBufferPoint(out, x, y);
      }).end;
    } else if (bounded) {
      const recorded = boundedLine(series, bounded, until);
      end = recorded.end;
      for (const path of recorded.paths) appendPath(path, layout.toY);
    }
    if (end && end[0] >= layout.xDomain[0] && end[0] <= layout.xDomain[1]) {
      out.hasEnd = true;
      out.endX = layout.toX(end[0]);
      out.endY = layout.toY(end[1]);
      out.endHour = end[0];
    }
    return out;
  }
  fillPointsIntoBuffer(series, layout, until, out);
  return out;
}

function recordStrokes(hits: PaintedHits | undefined, series: number, step: boolean, buf: LineVertexBuffer, points: boolean): void {
  if (!hits || buf.hours.length * 2 !== buf.coordLen) return;
  const { coords, hours, sources } = buf;
  const source = (i: number) => [sources[i * 2]!, sources[i * 2 + 1]!] as const;
  for (let k = 0; k < buf.subpathCount; k++) {
    const first = buf.starts[k]! / 2;
    const count = buf.counts[k]!;
    if (count === 1 && points) {
      hits.stroke(series, step, 'stroke', coords[first * 2]!, coords[first * 2 + 1]!, coords[first * 2]!, coords[first * 2 + 1]!,
        source(first), source(first), hours[first]!, hours[first]!);
    }
    for (let j = first; j < first + count - 1; j++) {
      hits.stroke(series, step, 'stroke', coords[j * 2]!, coords[j * 2 + 1]!, coords[j * 2 + 2]!, coords[j * 2 + 3]!,
        source(j), source(j + 1), hours[j]!, hours[j + 1]!);
    }
  }
}

function strokeLineDirect(
  ctx: Canvas2D,
  series: TimeChartSeriesModel,
  layout: TimeChartLayout,
  until: number,
  outEnd: { hasEnd: boolean; x: number; y: number },
  playback?: LinePlayback,
  moving?: LinePlaybackPath | null,
  recordedGeometry?: RecordedLineGeometry,
): void {
  const buf = fillLineBuffer(series, layout, until, scratchBuffer, playback, moving, recordedGeometry);
  for (let i = 0; i < buf.subpathCount; i++) {
    strokeBufferSubpath(ctx, buf, i, series.bounded !== undefined);
  }
  outEnd.hasEnd = buf.hasEnd;
  if (buf.hasEnd) {
    outEnd.x = buf.endX;
    outEnd.y = buf.endY;
  }
}

function sameDash(a: readonly number[] | null, b: readonly number[] | null): boolean {
  if (a === b) return true;
  if (!a || !b || a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

function visibleBandLooks(band: ChartStackBand, first: number, last: number, visit: (hour: number, look: ChartSeriesLook) => void): void {
  if (first > last) return;
  const runs = band.identities!;
  let lo = 0, hi = runs.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (runs[mid]!.lastHour < first) lo = mid + 1;
    else hi = mid;
  }
  let at = first;
  for (let i = lo; i < runs.length && runs[i]!.firstHour <= last; i++) {
    const run = runs[i]!;
    if (at < run.firstHour) visit(at, band);
    visit(Math.max(at, run.firstHour), run);
    at = run.lastHour + 1;
  }
  if (at <= last) visit(at, band);
}

function bandFill(ctx: Canvas2D, band: ChartStackBand, layout: TimeChartLayout, hour: number): string | CanvasGradient {
  const [first, end] = layout.xDomain;
  const last = Math.min(end, hour);
  let color: string | undefined;
  let gradient: CanvasGradient | undefined;
  visibleBandLooks(band, first, last, (at, look) => {
    if (color !== undefined && color !== look.color && end > first) {
      gradient ??= ctx.createLinearGradient(layout.toX(first), 0, layout.toX(end), 0);
      const offset = (at - first) / (end - first);
      gradient.addColorStop(offset, color);
      gradient.addColorStop(offset, look.color);
    }
    color = look.color;
  });
  return gradient ?? color ?? band.color;
}

function colourStretches(s: TimeChartSeriesModel, layout: TimeChartLayout, hour: number): readonly { readonly color: string; readonly x0: number; readonly x1: number }[] | null {
  const runs = s.identities;
  if (!runs || runs.length < 2) return null;
  const out: { color: string; x0: number; x1: number }[] = [];
  const pad = 4;
  let low = 0;
  let high = runs.length;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if (runs[mid]!.lastHour < layout.xDomain[0]) low = mid + 1;
    else high = mid;
  }
  const last = Math.min(hour, layout.xDomain[1]);
  for (let i = low; i < runs.length; i++) {
    const run = runs[i]!;
    if (run.firstHour > last) break;
    const x0 = layout.toX(Math.max(run.firstHour, layout.xDomain[0]));
    const x1 = layout.toX(Math.min(run.lastHour + 1, layout.xDomain[1]));
    const prev = out[out.length - 1];
    if (prev && prev.color === run.color) prev.x1 = x1;
    else out.push({ color: run.color, x0, x1 });
  }
  if (out.length === 0 || (out.length === 1 && out[0]!.color === s.color)) return null;
  out[0]!.x0 -= pad;
  out[out.length - 1]!.x1 += pad;
  return out;
}

function drawChartGaps(ctx: Canvas2D, layout: TimeChartLayout, theme: FamilyTheme, axis = false): void {
  for (const gap of layout.gaps) {
    if (!gapVisible(layout, gap)) continue;
    const right = chartGapRight(layout, gap);
    const left = chartGapLeft(layout, gap, right);
    if (axis) drawSeriesMissingStrip(ctx, left, layout.axisY - 2, right - left, theme.hatch, theme, 5);
    else drawGapBand(ctx, left, layout.top, right - left, layout.plotHeight, theme);
  }
}

function drawLineMissing(
  ctx: Canvas2D, layout: TimeChartLayout, hour: number, color: string, theme: FamilyTheme,
  spans: TimeChartSeriesModel['missingSpans'],
): void {
  if (!spans) return;
  const first = firstIndex(spans.length, i => spans[i]!.lastHour <= layout.xDomain[0]);
  const end = Math.min(layout.xDomain[1], hour);
  for (let i = first; i < spans.length; i++) {
    const span = spans[i]!;
    if (span.firstHour >= end) break;
    const start = Math.max(layout.xDomain[0], span.firstHour);
    const stop = Math.min(end, span.lastHour);
    if (stop <= start) continue;
    const x = layout.toX(start);
    drawSeriesMissingStrip(ctx, x, layout.baseY - 6, Math.max(2, layout.toX(stop) - x), color, theme, 5);
  }
}

interface BackdropArtSnapshot {
  readonly status: string;
  readonly bitmap: unknown;
  readonly reason: string | undefined;
}

interface TimeChartBackdropEntry {
  canvas: OffscreenCanvas | null;
  ctx: OffscreenCanvasRenderingContext2D | null;
  bw: number;
  bh: number;
  dpr: number;
  colorSpace: PredefinedColorSpace;
  model: TimeChartModel | null;
  layout: TimeChartLayout | null;
  hoveredSeriesId: string | null;
  legendFit: LegendFit | null;
  themeKey: string;
  textRev: number;
  artSnapshot: BackdropArtSnapshot[];
}

const backdropCache = new WeakMap<object, TimeChartBackdropEntry>();

export function clearTimeChartBackdrop(ctx: Canvas2D): void {
  backdropCache.delete(contextWidgetKey(ctx));
}

function backdropThemeKey(theme: FamilyTheme): string {
  return [
    theme.surface,
    theme.raised ?? '',
    theme.dark ? '1' : '0',
    theme.text,
    theme.muted,
    theme.line,
    theme.lineSoft,
    theme.hairline ?? '',
    theme.hairlineStrong ?? '',
    theme.bandDivider ?? '',
    theme.headerBand ?? '',
    theme.rowHover ?? '',
    theme.rowSelected ?? '',
    theme.childTint ?? '',
    theme.accent,
    theme.blue,
    theme.red,
    theme.shortage ?? '',
    theme.amber,
    theme.green,
    theme.grey,
    theme.barMuted ?? '',
    theme.barTrack ?? '',
    theme.gridLine ?? '',
    theme.zeroLine ?? '',
    theme.tailLine ?? '',
    theme.playhead ?? '',
    theme.crosshair ?? '',
    theme.dateTabBg ?? '',
    theme.dateTabText ?? '',
    theme.hoverTabBg ?? '',
    theme.hoverTabText ?? '',
    theme.hatch,
    theme.hatchEdge ?? '',
    theme.font,
    String(theme.fontSize.small),
    String(theme.fontSize.body),
    String(theme.lineWidth),
    String(theme.hatchSpacing),
  ].join('\u0000');
}

function artResultEntry(art: Parameters<typeof resolveCachedArt>[0], artCache: LaneArtCache | undefined): BackdropArtSnapshot {
  const res = resolveCachedArt(art, artCache);
  return {
    status: res.status,
    bitmap: res.status === 'ready' ? res.bitmap : undefined,
    reason: 'reason' in res ? res.reason : undefined,
  };
}

function sameArtEntry(
  snap: BackdropArtSnapshot,
  art: Parameters<typeof resolveCachedArt>[0],
  artCache: LaneArtCache | undefined,
): boolean {
  const res = resolveCachedArt(art, artCache);
  if (snap.status !== res.status) return false;
  const bitmap = res.status === 'ready' ? res.bitmap : undefined;
  if (snap.bitmap !== bitmap) return false;
  const reason = 'reason' in res ? res.reason : undefined;
  return snap.reason === reason;
}

function collectBackdropArtSnapshot(
  model: TimeChartModel,
  layout: TimeChartLayout,
  legendFit: LegendFit | null,
  artCache: LaneArtCache | undefined,
): BackdropArtSnapshot[] {
  const out: BackdropArtSnapshot[] = [];
  if (layout.legendTop !== null && model.legend) {
    const legendLimit = legendFit ? Math.min(legendFit.shown.length, model.legend.length) : model.legend.length;
    for (let i = 0; i < legendLimit; i++) {
      const flag = model.legend[i]!.flag;
      if (flag) out.push(artResultEntry(flag.art, artCache));
    }
  }
  for (let i = 0; i < layout.endLabels.length; i++) {
    const label = layout.endLabels[i]!;
    if (label.flag && label.flag.art.status !== 'noArtExpected') {
      out.push(artResultEntry(label.flag.art, artCache));
    } else if (label.icon && label.icon.art.status !== 'noArtExpected') {
      out.push(artResultEntry(label.icon.art, artCache));
    }
  }
  for (let i = 0; i < layout.markers.length; i++) {
    const m = layout.markers[i]!;
    if (m.kind === 'flag' && m.marker.flag) {
      out.push(artResultEntry(m.marker.flag.art, artCache));
    } else if (m.kind === 'icon' && m.marker.icon) {
      out.push(artResultEntry(m.marker.icon.art, artCache));
    }
  }
  return out;
}

function sameBackdropArtSnapshot(
  prev: readonly BackdropArtSnapshot[],
  model: TimeChartModel,
  layout: TimeChartLayout,
  legendFit: LegendFit | null,
  artCache: LaneArtCache | undefined,
): boolean {
  let idx = 0;
  if (layout.legendTop !== null && model.legend) {
    const legendLimit = legendFit ? Math.min(legendFit.shown.length, model.legend.length) : model.legend.length;
    for (let i = 0; i < legendLimit; i++) {
      const flag = model.legend[i]!.flag;
      if (!flag) continue;
      if (idx >= prev.length || !sameArtEntry(prev[idx++]!, flag.art, artCache)) return false;
    }
  }
  for (let i = 0; i < layout.endLabels.length; i++) {
    const label = layout.endLabels[i]!;
    if (label.flag && label.flag.art.status !== 'noArtExpected') {
      if (idx >= prev.length || !sameArtEntry(prev[idx++]!, label.flag.art, artCache)) return false;
    } else if (label.icon && label.icon.art.status !== 'noArtExpected') {
      if (idx >= prev.length || !sameArtEntry(prev[idx++]!, label.icon.art, artCache)) return false;
    }
  }
  for (let i = 0; i < layout.markers.length; i++) {
    const m = layout.markers[i]!;
    if (m.kind === 'flag' && m.marker.flag) {
      if (idx >= prev.length || !sameArtEntry(prev[idx++]!, m.marker.flag.art, artCache)) return false;
    } else if (m.kind === 'icon' && m.marker.icon) {
      if (idx >= prev.length || !sameArtEntry(prev[idx++]!, m.marker.icon.art, artCache)) return false;
    }
  }
  return idx === prev.length;
}

function backdropColorSpaceOf(ctx: Canvas2D): PredefinedColorSpace | null {
  const attrs = typeof (ctx as { readonly getContextAttributes?: () => CanvasRenderingContext2DSettings }).getContextAttributes === 'function'
    ? (ctx as { readonly getContextAttributes: () => CanvasRenderingContext2DSettings }).getContextAttributes()
    : null;
  if (attrs && attrs.alpha === false) return null;
  return attrs?.colorSpace ?? 'srgb';
}

function drawChartAxisRule(ctx: Canvas2D, layout: TimeChartLayout, colour: string): void {
  ctx.save();
  ctx.strokeStyle = colour;
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.moveTo(layout.left, layout.axisY + 0.5);
  ctx.lineTo(layout.left + layout.plotWidth, layout.axisY + 0.5);
  ctx.stroke();
  ctx.restore();
}

function drawTimeChartBackdrop(
  ctx: Canvas2D,
  model: TimeChartModel,
  layout: TimeChartLayout,
  theme: FamilyTheme,
  tokens: ReturnType<typeof resolveKitTokens>,
  parsedInspect: ReturnType<typeof parseChartInspect>,
  hoveredSeriesId: string | null,
  legendFit: LegendFit | null | undefined,
  artCache: LaneArtCache | undefined,
  playback?: LinePlayback,
  recordedGeometry?: RecordedLineGeometry,
): void {
  const hits = playback ? paintedHitsOf(playback) : undefined;
  const smallFont = `${theme.fontSize.small}px ${theme.font}`;
  const labelNameFont = `500 ${theme.fontSize.body}px ${theme.font}`;
  const labelValueFont = `600 ${theme.fontSize.body}px ${theme.font}`;
  const overlayFont = `${theme.fontSize.body}px ${theme.font}`;
  const textSecondary = tokens.textSecondary;

  const legendSpec = layout.legendTop === null ? null : timeChartLegendSpec(model, artCache, tokens.textSecondary);
  if (legendSpec && layout.legendTop !== null) {
    const width = layout.width - layout.left;
    drawLegendStrip(ctx, layout.left, layout.legendTop, width, 14, legendSpec, theme,
      legendFit ?? fitLegendStrip(layout.left, width, legendSpec, theme, (text, font) => measureCanvasText(ctx, text, font)));
  }

  const visibleYTicks: { readonly index: number; readonly value: number; readonly y: number }[] = [];
  if (layout.yTicks.length > 0) {
    ctx.save();
    ctx.lineWidth = 1;
    for (let i = 0; i < layout.yTicks.length; i++) {
      const v = layout.yTicks[i]!;
      const y = Math.round(layout.toY(v)) + 0.5;
      if (y < layout.top - 2 || y > layout.baseY + 2) continue;
      visibleYTicks.push({ index: i, value: v, y });
      const isZeroCrossing = v === 0 && layout.yDomain[0] < 0;
      ctx.strokeStyle = isZeroCrossing ? tokens.zeroLine : tokens.gridLine;
      ctx.beginPath();
      ctx.moveTo(layout.left, y);
      ctx.lineTo(layout.left + layout.plotWidth, y);
      ctx.stroke();
    }
    ctx.restore();
  }
  if (visibleYTicks.length > 0) {
    const minGap = theme.fontSize.small + 2;
    const placedY: number[] = [];
    const lastIdx = visibleYTicks.length - 1;
    const order = lastIdx === 0
      ? [0]
      : [0, lastIdx, ...Array.from({ length: lastIdx - 1 }, (_, i) => i + 1)];
    ctx.save();
    ctx.font = smallFont;
    ctx.fillStyle = theme.muted;
    ctx.textAlign = 'right';
    ctx.textBaseline = 'middle';
    for (const idx of order) {
      const tick = visibleYTicks[idx]!;
      if (placedY.some(prev => Math.abs(prev - tick.y) < minGap)) continue;
      placedY.push(tick.y);
      const label = layout.yTickLabels?.[tick.index] ?? formatChartAxisValue(tick.value, model.yAxis.format, layout.yTicks);
      ctx.fillText(label, layout.left - 8, tick.y);
    }
    ctx.restore();
  }

  drawChartGaps(ctx, layout, theme);

  if (model.mode === 'columns') {
    const hoveredColIdx = parsedInspect?.kind === 'month' || parsedInspect?.kind === 'fold' ? parsedInspect.index : -1;
    for (const col of layout.columns) {
      if (col.index === hoveredColIdx) {
        ctx.save();
        ctx.fillStyle = theme.text;
        ctx.globalAlpha = 0.055;
        ctx.fillRect(col.x, layout.top, col.width, layout.plotHeight);
        ctx.restore();
      }
      if (col.kind === 'fold') {
        drawGapBand(ctx, col.barX, layout.top, col.barWidth, layout.plotHeight, theme);
        continue;
      }
      const m = col.month!;
      if (m.status !== 'recorded') {
        drawGapBand(ctx, col.barX, layout.top, col.barWidth, layout.plotHeight, theme);
        continue;
      }
      let yPos = layout.toY(0);
      let yNeg = layout.toY(0);
      const tail = playback?.column?.index === col.index ? playback.column : null;
      if (tail) {
        ctx.save();
        ctx.beginPath();
        ctx.rect(col.barX, layout.top, col.barWidth, layout.plotHeight);
        ctx.clip();
      }
      for (const [index, seg] of m.segments.entries()) {
        if (!tail && seg.value === 0) continue;
        const height = columnHeight(layout, seg.value);
        const h = tail ? interpolatePosition(height, tail.heights[index]!, playback!.fraction) : height;
        if (tail && h === 0) continue;
        ctx.save();
        ctx.globalAlpha = m.partial ? 0.55 : 1;
        ctx.fillStyle = seg.color;
        if (seg.value >= 0) {
          ctx.fillRect(col.barX, yPos - h, col.barWidth, h);
          yPos -= h;
        } else {
          ctx.fillRect(col.barX, yNeg, col.barWidth, h);
          yNeg += h;
        }
        ctx.restore();
      }
      if (tail) ctx.restore();
    }
  } else if (model.mode === 'stack' && model.stack && model.stack.hours.length > 0) {
    const { hours, bands, total, step } = model.stack;
    const tail = playback?.stack;
    const through = tail ? playback.hour : model.hour;
    const fills = bands.some(band => band.identities?.length)
      ? bands.map(band => band.identities?.length ? bandFill(ctx, band, layout, model.hour) : band.color)
      : null;
    const recordedCount = firstIndex(hours.length, i => hours[i]! <= model.hour);
    const first = tail ? Math.max(0, firstIndex(recordedCount, i => hours[i]! < layout.xDomain[0]) - 1) : 0;
    const stop = tail ? Math.min(recordedCount, firstIndex(recordedCount, i => hours[i]! <= layout.xDomain[1]) + 1) : recordedCount;
    const append = !!tail && !step && stop === recordedCount && recordedCount > 0;
    const count = stop + Number(append);
    const hourAt = (index: number) => append && index === stop ? through : hours[index]!;
    const valueAt = (values: readonly (number | null)[], index: number, successor: number | undefined) =>
      append && index === stop && successor !== undefined
        ? interpolatePosition(values[stop - 1]!, successor, playback!.fraction) : values[index];
    if (count > 0 && step) {
      const gapAfter = (index: number, before: number) => tail
        ? tail.stepGaps?.[index] : stepStackGapAfter(model.gaps, hours[index]!, before);
      const isNullAt = (i: number) => (total?.values[i] == null) && bands.every(b => b.values[i] == null);
      const runs: { readonly start: number; readonly end: number; readonly endHour: number }[] = [];
      let runStart = -1;
      for (let i = first; i < count; i++) {
        if (isNullAt(i)) {
          if (runStart >= 0) {
            runs.push({ start: runStart, end: i - 1, endHour: hours[i]! });
            runStart = -1;
          }
          continue;
        }
        const gap = runStart >= 0 ? gapAfter(i - 1, hours[i]!) : undefined;
        if (gap !== undefined) {
          runs.push({ start: runStart, end: i - 1, endHour: gap });
          runStart = i;
        } else if (runStart < 0) {
          runStart = i;
        }
      }
      if (runStart >= 0) {
        const trailingGap = gapAfter(count - 1, Math.floor(through) + 1);
        runs.push({ start: runStart, end: count - 1, endHour: trailingGap ?? Math.min(layout.xDomain[1], through) });
      }
      if (runs.length > 0) {
        ctx.save();
        ctx.beginPath();
        ctx.rect(layout.left, layout.top - 2, layout.plotWidth + 1, layout.plotHeight + 4);
        ctx.clip();
        const stackZeroY = layout.toY(0);
        for (const run of runs) {
          const len = run.end - run.start + 1;
          ensureStackScratch(len + 1);
          const xs = stackXsBuf;
          const posAcc = stackPosAccBuf;
          const negAcc = stackNegAccBuf;
          const posTopYs = stackPosTopYsBuf;
          const negTopYs = stackNegTopYsBuf;
          const botYs = stackBotYsBuf;
          const topYs = stackTopYsBuf;
          const sign = stackSignBuf;
          posAcc.fill(0, 0, len);
          negAcc.fill(0, 0, len);
          posTopYs.fill(stackZeroY, 0, len);
          negTopYs.fill(stackZeroY, 0, len);
          for (let k = 0; k < len; k++) xs[k] = layout.toX(hours[run.start + k]!);
          const endX = layout.toX(Math.min(run.endHour, layout.xDomain[1], through));
          xs[len] = endX;
          for (let bandIdx = 0; bandIdx < bands.length; bandIdx++) {
            const band = bands[bandIdx]!;
            const values = band.values;
            sign.fill(0, 0, len);
            for (let k = 0; k < len; k++) {
              const v = values[run.start + k];
              if (v == null || !Number.isFinite(v) || v === 0) continue;
              if (v > 0) {
                const top = posAcc[k]! + v;
                posAcc[k] = top;
                botYs[k] = posTopYs[k]!;
                const ty = layout.toY(top);
                topYs[k] = ty;
                posTopYs[k] = ty;
                sign[k] = 1;
              } else {
                const top = negAcc[k]! + v;
                negAcc[k] = top;
                botYs[k] = negTopYs[k]!;
                const ty = layout.toY(top);
                topYs[k] = ty;
                negTopYs[k] = ty;
                sign[k] = -1;
              }
            }
            let k = 0;
            while (k < len) {
              const s = sign[k]!;
              if (s === 0) { k++; continue; }
              const subStart = k;
              while (k < len && sign[k] === s) k++;
              const subEnd = k - 1;
              const subEndX = xs[subEnd + 1]!;
              if (hits) {
                for (let j = subStart; j <= subEnd; j++) {
                  const at = hours[run.start + j]!;
                  const until = j < len - 1 ? hours[run.start + j + 1]! - 1 : Math.ceil(Math.min(run.endHour, through)) - 1;
                  hits.ribbon(bandIdx, true, xs[j]!, topYs[j]!, botYs[j]!, at, xs[j + 1]!, topYs[j]!, botYs[j]!, Math.max(at, until));
                }
              }
              ctx.beginPath();
              for (let j = subStart; j <= subEnd; j++) {
                const x = xs[j]!;
                const y = topYs[j]!;
                if (j === subStart) ctx.moveTo(x, y);
                else {
                  ctx.lineTo(x, topYs[j - 1]!);
                  ctx.lineTo(x, y);
                }
              }
              if (subEndX > xs[subEnd]!) {
                ctx.lineTo(subEndX, topYs[subEnd]!);
                ctx.lineTo(subEndX, botYs[subEnd]!);
              }
              for (let j = subEnd; j >= subStart; j--) {
                const y = botYs[j]!;
                if (j < subEnd) {
                  ctx.lineTo(xs[j + 1]!, y);
                }
                ctx.lineTo(xs[j]!, y);
              }
              ctx.closePath();
              ctx.fillStyle = fills?.[bandIdx] ?? band.color;
              ctx.globalAlpha = (band.opacity ?? 0.78) * (hoveredSeriesId && hoveredSeriesId !== band.id ? 0.35 : 1);
              ctx.fill();
              if (bandIdx < bands.length - 1) {
                ctx.beginPath();
                for (let j = subStart; j <= subEnd; j++) {
                  const x0 = xs[j]!;
                  const x1 = xs[j + 1]!;
                  if (x1 <= x0) continue;
                  const y = topYs[j]!;
                  ctx.moveTo(x0, y);
                  ctx.lineTo(x1, y);
                }
                ctx.globalAlpha = 0.9;
                ctx.strokeStyle = theme.surface;
                ctx.lineWidth = 0.8;
                ctx.stroke();
              }
            }
          }
          if (total) {
            ctx.globalAlpha = 1;
            ctx.strokeStyle = total.color ?? theme.text;
            ctx.lineWidth = 1.6;
            ctx.lineJoin = 'round';
            let started = false;
            let prevY = 0;
            let lastValidK = -1;
            for (let k = 0; k < len; k++) {
              const tv = total.values[run.start + k];
              if (tv == null || !Number.isFinite(tv)) {
                if (started) {
                  const breakX = xs[k]!;
                  if (breakX > xs[lastValidK]!) ctx.lineTo(breakX, prevY);
                  ctx.stroke();
                  started = false;
                }
                continue;
              }
              const x = xs[k]!;
              const y = layout.toY(tv);
              if (!started) { ctx.beginPath(); ctx.moveTo(x, y); started = true; }
              else { ctx.lineTo(x, prevY); ctx.lineTo(x, y); }
              prevY = y;
              lastValidK = k;
            }
            if (started) {
              if (endX > xs[lastValidK]!) {
                ctx.lineTo(endX, prevY);
              }
              ctx.stroke();
            }
          }
        }
        if (layout.yDomain[0] < 0) {
          const zeroY = Math.round(layout.toY(0)) + 0.5;
          ctx.globalAlpha = 1;
          ctx.strokeStyle = tokens.hairlineStrong;
          ctx.lineWidth = 1;
          ctx.beginPath();
          ctx.moveTo(layout.left, zeroY);
          ctx.lineTo(layout.left + layout.plotWidth, zeroY);
          ctx.stroke();
        }
        ctx.restore();
      }
    } else if (count > 0 && bands.length > 0) {
      const segments: [number, number][] = [];
      let segStart = -1;
      for (let i = first; i < count; i++) {
        let valid = true;
        for (let b = 0; b < bands.length; b++) {
          const v = valueAt(bands[b]!.values, i, tail?.bands[b]);
          if (v === null || v === undefined || !Number.isFinite(v)) { valid = false; break; }
        }
        if (valid) {
          if (segStart < 0) segStart = i;
        } else if (segStart >= 0) {
          segments.push([segStart, i - 1]);
          segStart = -1;
        }
      }
      if (segStart >= 0) segments.push([segStart, count - 1]);

      if (segments.length > 0) {
        ctx.save();
        ctx.beginPath();
        ctx.rect(layout.left, layout.top - 2, layout.plotWidth + 1, layout.plotHeight + 4);
        ctx.clip();
        ensureStackScratch(count - first);
        const xs = stackXsBuf;
        for (let i = first; i < count; i++) xs[i - first] = layout.toX(hourAt(i));
        const zeroY = layout.toY(0);
        for (const [start, end] of segments) {
          const len = end - start + 1;
          const acc = stackPosAccBuf;
          let botYs = stackBotYsBuf;
          let topYs = stackTopYsBuf;
          acc.fill(0, 0, len);
          botYs.fill(zeroY, 0, len);
          for (let bandIdx = 0; bandIdx < bands.length; bandIdx++) {
            const band = bands[bandIdx]!;
            const values = band.values;
            for (let k = 0; k < len; k++) {
              const nextVal = acc[k]! + (valueAt(values, start + k, tail?.bands[bandIdx]) ?? 0);
              acc[k] = nextVal;
              topYs[k] = layout.toY(nextVal);
            }
            if (hits) {
              const recordedHour = (index: number) => append && index === stop ? model.hour : hours[index]!;
              if (len === 1) {
                const x0 = xs[start - first]!;
                hits.ribbon(bandIdx, false, x0, topYs[0]!, botYs[0]!, recordedHour(start), Math.min(layout.playheadX, x0 + 1), topYs[0]!, botYs[0]!, recordedHour(start));
              }
              for (let k = 0; k + 1 < len; k++) {
                hits.ribbon(bandIdx, false, xs[start + k - first]!, topYs[k]!, botYs[k]!, recordedHour(start + k),
                  xs[start + k + 1 - first]!, topYs[k + 1]!, botYs[k + 1]!, recordedHour(start + k + 1));
              }
            }
            ctx.beginPath();
            if (len === 1) {
              const x0 = xs[start - first]!;
              const x1 = Math.min(layout.playheadX, x0 + 1);
              const yTop = topYs[0]!;
              const yBot = botYs[0]!;
              ctx.moveTo(x0, yTop);
              ctx.lineTo(x1, yTop);
              ctx.lineTo(x1, yBot);
              ctx.lineTo(x0, yBot);
            } else {
              ctx.moveTo(xs[start - first]!, topYs[0]!);
              for (let k = 1; k < len; k++) ctx.lineTo(xs[start + k - first]!, topYs[k]!);
              for (let k = len - 1; k >= 0; k--) ctx.lineTo(xs[start + k - first]!, botYs[k]!);
            }
            ctx.closePath();
            ctx.fillStyle = fills?.[bandIdx] ?? band.color;
            ctx.globalAlpha = (band.opacity ?? 0.78) * (hoveredSeriesId && hoveredSeriesId !== band.id ? 0.35 : 1);
            ctx.fill();
            if (bandIdx < bands.length - 1 && len > 1) {
              ctx.beginPath();
              ctx.moveTo(xs[start - first]!, topYs[0]!);
              for (let k = 1; k < len; k++) ctx.lineTo(xs[start + k - first]!, topYs[k]!);
              ctx.globalAlpha = 0.9;
              ctx.strokeStyle = theme.surface;
              ctx.lineWidth = 0.8;
              ctx.stroke();
            }
            const tmp = botYs;
            botYs = topYs;
            topYs = tmp;
          }
        }
        if (total) {
          ctx.globalAlpha = 1;
          ctx.strokeStyle = total.color ?? theme.text;
          ctx.lineWidth = 1.6;
          ctx.lineJoin = 'round';
          let open = false;
          for (let i = first; i < count; i++) {
            const tv = valueAt(total.values, i, tail?.total);
            if (tv == null || !Number.isFinite(tv)) {
              if (open) { ctx.stroke(); open = false; }
              continue;
            }
            const x = xs[i - first]!;
            const y = layout.toY(tv);
            if (!open) { ctx.beginPath(); ctx.moveTo(x, y); open = true; }
            else ctx.lineTo(x, y);
          }
          if (open) ctx.stroke();
        }
        ctx.restore();
      }
    }
    drawPlayheadLine(ctx, layout.playheadX, layout.top - 2, layout.baseY + layout.markerLaneHeight, theme);
    if (layout.selectedX !== null) {
      drawSelectedHourLine(ctx, layout.selectedX, layout.top - 2, layout.baseY + layout.markerLaneHeight, theme);
    }
  } else {
    const zeroY = layout.toY(0);
    const clipZeroY = layout.yDomain[0] < 0 ? zeroY : layout.baseY + 4;
    const endDots: { readonly x: number; readonly y: number; readonly color: string; readonly opacity: number; readonly series?: number; readonly hour?: number; readonly step?: boolean }[] = [];

    if (!timeChartCacheState.enabled && !playback && !recordedGeometry) {
      for (let idx = model.series.length - 1; idx >= 0; idx--) {
        const s = model.series[idx]!;
        const { subpaths, end } = buildLineSubpaths(s, layout, model.hour);
        const paths = subpaths.map(pathOfPoints);
        const baseOpacity = s.opacity ?? (s.role === 'tail' ? 0.22 : s.role === 'ceiling' ? 0.55 : 1);
        const opacity = hoveredSeriesId && hoveredSeriesId !== s.id ? Math.min(baseOpacity, 0.33) : baseOpacity;
        const lineWidth = s.width ?? (s.role === 'tail' ? 1 : s.role === 'ceiling' ? 1.4 : model.series.length > 2 ? 1.6 : 1.75);

        ctx.save();
        ctx.beginPath();
        ctx.rect(layout.left, layout.top - 2, layout.plotWidth + 1, layout.plotHeight + 4);
        ctx.clip();

        if (s.area && paths.length > 0) {
          const baselineY = layout.toY(Math.max(layout.yDomain[0], 0));
          const areaRgb = parseColor(s.color);
          const topStop = areaRgb ? rgbaRgb(areaRgb, 0.26 * opacity) : '';
          const botStop = areaRgb ? rgbaRgb(areaRgb, 0.02 * opacity) : s.color;
          for (const line of paths) {
            if (line.count < 2) continue;
            ctx.save();
            ctx.beginPath();
            ctx.rect(layout.left, layout.top - 2, layout.plotWidth + 1, Math.max(0, clipZeroY - (layout.top - 2)));
            ctx.clip();
            const area = new Path2D(line.path);
            area.lineTo(line.last[0], baselineY);
            area.lineTo(line.first[0], baselineY);
            area.closePath();
            const grad = ctx.createLinearGradient(0, layout.top, 0, baselineY);
            if (topStop) {
              grad.addColorStop(0, topStop);
              grad.addColorStop(1, botStop);
              ctx.globalAlpha = 1;
            } else {
              grad.addColorStop(0, s.color);
              grad.addColorStop(1, s.color);
              ctx.globalAlpha = 0.22 * opacity;
            }
            ctx.fillStyle = grad;
            ctx.fill(area);
            ctx.restore();

            if (s.negRed && layout.yDomain[0] < 0) {
              ctx.save();
              ctx.beginPath();
              ctx.rect(layout.left, clipZeroY, layout.plotWidth + 1, Math.max(0, layout.baseY + 4 - clipZeroY));
              ctx.clip();
              const below = new Path2D(line.path);
              below.lineTo(line.last[0], zeroY);
              below.lineTo(line.first[0], zeroY);
              below.closePath();
              ctx.globalAlpha = 0.16 * opacity;
              ctx.fillStyle = tokens.shortFill;
              ctx.fill(below);
              ctx.restore();
            }
          }
        }

        const stretches = colourStretches(s, layout, model.hour);
        for (const line of paths) {
          const strokeSegment = (strokeColor: string, clip: { readonly x0: number; readonly x1: number; readonly y0: number; readonly y1: number } | null) => {
            if (clip && (clip.x1 <= clip.x0 || clip.y1 <= clip.y0)) return;
            ctx.save();
            if (clip) {
              ctx.beginPath();
              ctx.rect(clip.x0, clip.y0, clip.x1 - clip.x0, clip.y1 - clip.y0);
              ctx.clip();
            }
            ctx.globalAlpha = opacity;
            ctx.strokeStyle = strokeColor;
            ctx.lineWidth = lineWidth;
            ctx.lineJoin = 'round';
            ctx.lineCap = 'round';
            const dash = s.dash?.length ? s.dash : s.role === 'ceiling' ? CEILING_DASH : null;
            if (dash) ctx.setLineDash([...dash]);
            if (s.bounded && line.count === 1) drawLinePoint(ctx, line.first[0], line.first[1]);
            else ctx.stroke(line.path);
            ctx.restore();
          };
          const signed = s.negRed === true && layout.yDomain[0] < 0;
          const above = signed ? clipZeroY : layout.top + layout.plotHeight + 2;
          const columns = stretches ?? [{ color: s.color, x0: layout.left, x1: layout.left + layout.plotWidth + 1 }];
          for (const stretch of columns) {
            strokeSegment(stretch.color, stretches || signed ? { x0: stretch.x0, x1: stretch.x1, y0: layout.top - 2, y1: above } : null);
          }
          if (signed) strokeSegment(tokens.shortage, { x0: layout.left, x1: layout.left + layout.plotWidth + 1, y0: clipZeroY, y1: layout.baseY + 4 });
        }

        drawLineMissing(ctx, layout, model.hour, s.color, theme, s.missingSpans);
        ctx.restore();

        if (end && s.endLabel) {
          const isNeg = s.negRed && s.headValue != null && s.headValue < 0;
          endDots.push({ x: end[0], y: end[1], color: isNeg ? tokens.shortage : s.color, opacity });
        }
      }
    } else if (model.series.length > 0) {
      const seriesCount = model.series.length;
      const defaultPrimaryWidth = seriesCount > 2 ? 1.6 : 1.75;
      const signedGlobal = layout.yDomain[0] < 0;
      const plotClipTop = layout.top - 2;
      const plotClipWidth = layout.plotWidth + 1;
      const plotClipBottom = layout.top + layout.plotHeight + 2;
      const directEnd = { hasEnd: false, x: 0, y: 0 };
      const incomingAlpha = ctx.globalAlpha;
      const incomingLineCap = ctx.lineCap;
      const incomingLineJoin = ctx.lineJoin;
      const incomingLineWidth = ctx.lineWidth;
      const incomingStrokeStyle = ctx.strokeStyle;
      const incomingDash: readonly number[] = typeof ctx.getLineDash === 'function' ? ctx.getLineDash() : [];
      const endDotColorOf = (s: TimeChartSeriesModel) =>
        s.negRed && s.headValue != null && s.headValue < 0 ? tokens.shortage : s.color;

      ctx.save();
      ctx.beginPath();
      ctx.rect(layout.left, plotClipTop, plotClipWidth, layout.plotHeight + 4);
      ctx.clip();
      ctx.lineJoin = 'round';
      ctx.lineCap = 'round';

      let curAlpha = NaN;
      let curStroke = '';
      let curWidth = NaN;
      let curDash: readonly number[] = incomingDash;
      const applyStroke = (alpha: number, color: string, width: number, dash: readonly number[] | null) => {
        if (alpha !== curAlpha) { ctx.globalAlpha = alpha; curAlpha = alpha; }
        if (color !== curStroke) { ctx.strokeStyle = color; curStroke = color; }
        if (width !== curWidth) { ctx.lineWidth = width; curWidth = width; }
        const targetDash = dash ?? incomingDash;
        if (!sameDash(targetDash, curDash)) {
          ctx.setLineDash([...targetDash]);
          curDash = targetDash;
        }
      };

      const visible = playback?.visibleSeries;
      for (let at = (visible?.length ?? seriesCount) - 1; at >= 0; at--) {
        const idx = visible?.[at] ?? at;
        const s = model.series[idx]!;
        const baseOpacity = s.opacity ?? (s.role === 'tail' ? 0.22 : s.role === 'ceiling' ? 0.55 : 1);
        const opacity = hoveredSeriesId && hoveredSeriesId !== s.id ? Math.min(baseOpacity, 0.33) : baseOpacity;
        const lineWidth = s.width ?? (s.role === 'tail' ? 1 : s.role === 'ceiling' ? 1.4 : defaultPrimaryWidth);
        const dash = s.dash?.length ? s.dash : s.role === 'ceiling' ? CEILING_DASH : null;
        const signed = s.negRed === true && signedGlobal;
        const stretches = colourStretches(s, layout, model.hour);

        const movingLine = playback?.lines[idx];
        if (!s.area && !stretches && !signed) {
          applyStroke(opacity, s.color, lineWidth, dash);
          strokeLineDirect(ctx, s, layout, model.hour, directEnd, playback, movingLine, recordedGeometry);
          recordStrokes(hits, idx, s.step === true, scratchBuffer, s.bounded !== undefined);
          if (directEnd.hasEnd && s.endLabel) {
            endDots.push({ x: directEnd.x, y: directEnd.y, color: endDotColorOf(s), opacity, series: idx, hour: scratchBuffer.endHour, step: s.step === true });
          }
        } else {
          const buf = fillLineBuffer(s, layout, model.hour, scratchBuffer, playback, movingLine, recordedGeometry);
          recordStrokes(hits, idx, s.step === true, buf, !!s.bounded);
          const subCount = buf.subpathCount;

          if (s.area && subCount > 0) {
            const baselineY = layout.toY(Math.max(layout.yDomain[0], 0));
            const areaRgb = parseColor(s.color);
            const topStop = areaRgb ? rgbaRgb(areaRgb, 0.26 * opacity) : '';
            const botStop = areaRgb ? rgbaRgb(areaRgb, 0.02 * opacity) : s.color;
            const aboveHeight = Math.max(0, clipZeroY - plotClipTop);
            const belowHeight = Math.max(0, layout.baseY + 4 - clipZeroY);
            const coords = buf.coords;
            for (let si = 0; si < subCount; si++) {
              const count = buf.counts[si]!;
              if (count < 2) continue;
              const start = buf.starts[si]!;
              const firstX = coords[start]!;
              const lastX = coords[start + (count - 1) * 2]!;
              ctx.save();
              ctx.beginPath();
              ctx.rect(layout.left, plotClipTop, plotClipWidth, aboveHeight);
              ctx.clip();
              emitBufferSubpath(ctx, buf, si);
              ctx.lineTo(lastX, baselineY);
              ctx.lineTo(firstX, baselineY);
              ctx.closePath();
              const grad = ctx.createLinearGradient(0, layout.top, 0, baselineY);
              if (topStop) {
                grad.addColorStop(0, topStop);
                grad.addColorStop(1, botStop);
                ctx.globalAlpha = 1;
              } else {
                grad.addColorStop(0, s.color);
                grad.addColorStop(1, s.color);
                ctx.globalAlpha = 0.22 * opacity;
              }
              ctx.fillStyle = grad;
              ctx.fill();
              ctx.restore();

              if (signed) {
                ctx.save();
                ctx.beginPath();
                ctx.rect(layout.left, clipZeroY, plotClipWidth, belowHeight);
                ctx.clip();
                emitBufferSubpath(ctx, buf, si);
                ctx.lineTo(lastX, zeroY);
                ctx.lineTo(firstX, zeroY);
                ctx.closePath();
                ctx.globalAlpha = 0.16 * opacity;
                ctx.fillStyle = tokens.shortFill;
                ctx.fill();
                ctx.restore();
              }
            }
          }

          if (!stretches && !signed) {
            applyStroke(opacity, s.color, lineWidth, dash);
            for (let si = 0; si < subCount; si++) {
              strokeBufferSubpath(ctx, buf, si, !!s.bounded);
            }
          } else {
            const above = signed ? clipZeroY : plotClipBottom;
            const columns = stretches ?? [{ color: s.color, x0: layout.left, x1: layout.left + plotClipWidth }];
            const targetDash = dash ?? incomingDash;
            const needsDashOverride = !sameDash(targetDash, curDash);
            for (let si = 0; si < subCount; si++) {
              for (let ci = 0; ci < columns.length; ci++) {
                const stretch = columns[ci]!;
                if (stretch.x1 <= stretch.x0 || above <= plotClipTop) continue;
                ctx.save();
                ctx.beginPath();
                ctx.rect(stretch.x0, plotClipTop, stretch.x1 - stretch.x0, above - plotClipTop);
                ctx.clip();
                ctx.globalAlpha = opacity;
                ctx.strokeStyle = stretch.color;
                ctx.lineWidth = lineWidth;
                if (needsDashOverride) ctx.setLineDash([...targetDash]);
                strokeBufferSubpath(ctx, buf, si, !!s.bounded);
                ctx.restore();
              }
              if (signed && layout.baseY + 4 > clipZeroY) {
                ctx.save();
                ctx.beginPath();
                ctx.rect(layout.left, clipZeroY, plotClipWidth, layout.baseY + 4 - clipZeroY);
                ctx.clip();
                ctx.globalAlpha = opacity;
                ctx.strokeStyle = tokens.shortage;
                ctx.lineWidth = lineWidth;
                if (needsDashOverride) ctx.setLineDash([...targetDash]);
                strokeBufferSubpath(ctx, buf, si, !!s.bounded);
                ctx.restore();
              }
            }
          }

          if (buf.hasEnd && s.endLabel) {
            endDots.push({ x: buf.endX, y: buf.endY, color: endDotColorOf(s), opacity, series: idx, hour: buf.endHour, step: s.step === true });
          }
        }

        if (s.missingSpans && s.missingSpans.length > 0) {
          ctx.save();
          ctx.globalAlpha = incomingAlpha;
          ctx.lineCap = incomingLineCap;
          ctx.lineJoin = incomingLineJoin;
          ctx.lineWidth = incomingLineWidth;
          ctx.strokeStyle = incomingStrokeStyle;
          if (!sameDash(incomingDash, curDash)) ctx.setLineDash([...incomingDash]);
          drawLineMissing(ctx, layout, model.hour, s.color, theme, s.missingSpans);
          ctx.restore();
        }
      }

      ctx.restore();
    }

    drawPlayheadLine(ctx, layout.playheadX, layout.top - 2, layout.baseY + layout.markerLaneHeight, theme);
    if (layout.selectedX !== null) {
      drawSelectedHourLine(ctx, layout.selectedX, layout.top - 2, layout.baseY + layout.markerLaneHeight, theme);
    }

    for (const dot of endDots) {
      if (hits && dot.series !== undefined) {
        hits.stroke(dot.series, dot.step === true, 'dot', dot.x, dot.y, dot.x, dot.y, [dot.x, dot.y], [dot.x, dot.y], dot.hour!, dot.hour!);
      }
      ctx.save();
      ctx.globalAlpha = dot.opacity;
      ctx.beginPath();
      ctx.arc(dot.x, dot.y, 3.6, 0, Math.PI * 2);
      ctx.fillStyle = dot.color;
      ctx.fill();
      ctx.strokeStyle = theme.surface;
      ctx.lineWidth = 2;
      ctx.stroke();
      ctx.restore();
    }
  }

  for (const label of layout.endLabels) {
    ctx.save();
    if (label.faded) ctx.globalAlpha = 0.35;
    const lineIndex = playback?.seriesIndex.get(label.seriesId);
    const recorded = lineIndex === undefined ? null : playback?.lines[lineIndex]?.end;
    const visibleDot = recorded && recorded[0] >= layout.xDomain[0] && recorded[0] <= layout.xDomain[1];
    if (label.hasLeader && (!playback || playback.stack || visibleDot)) {
      ctx.strokeStyle = tokens.playhead;
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo((visibleDot ? layout.toX(recorded[0]) : playback?.stack && !model.stack?.step ? layout.toX(model.hour) : layout.playheadX) + 4,
        visibleDot ? layout.toY(recorded[1]) : label.anchorY);
      ctx.lineTo(label.x - 3, label.y);
      ctx.stroke();
    }
    let cursorX = label.x;
    if (label.colorBar) {
      ctx.fillStyle = label.colorBar;
      ctx.beginPath();
      ctx.roundRect(cursorX, label.y - 6, 3, 12, 1);
      ctx.fill();
      cursorX += 9;
    }
    if (label.flag && label.flag.art.status !== 'noArtExpected') {
      drawFlagSlot(ctx, cursorX, label.y - 6, toArtSlotState(resolveCachedArt(label.flag.art, artCache), label.flag.tag ?? label.flag.label), theme, { width: 18, height: 12 });
      cursorX += 24;
    } else if (label.icon && label.icon.art.status !== 'noArtExpected') {
      drawArtSlot(ctx, cursorX, label.y - 7.5, 16, 15, toArtSlotState(resolveCachedArt(label.icon.art, artCache), label.icon.label), theme, { radius: 0 });
      cursorX += 22;
    }
    if (label.name) {
      ctx.font = labelNameFont;
      ctx.fillStyle = label.valueMuted ? theme.muted : textSecondary;
      ctx.textAlign = 'left';
      ctx.textBaseline = 'middle';
      ctx.fillText(label.name, cursorX, label.y);
      cursorX += (label.nameWidth !== undefined && label.nameFont === labelNameFont ? label.nameWidth : measureCanvasText(ctx, label.name, labelNameFont)) + 6;
    }
    ctx.font = labelValueFont;
    ctx.fillStyle = label.valueMuted ? theme.muted : label.negative ? tokens.shortage : (label.valueColor ?? theme.text);
    ctx.textAlign = 'left';
    ctx.textBaseline = 'middle';
    ctx.fillText(label.value, cursorX, label.y);
    ctx.restore();
  }

  if (model.overlays && layout.plotHeight >= 72 && layout.plotWidth >= 240) {
    for (const ov of model.overlays) {
      ctx.save();
      ctx.font = overlayFont;
      const tw = measureCanvasText(ctx, ov.text, overlayFont);
      const ox = layout.left + layout.plotWidth - 8 - tw;
      const oy = ov.position === 'top-right' ? layout.top + 12 : layout.baseY - 12;
      const arrowW = ov.arrow ? 12 : 0;
      const padX = 5;
      const plateLeft = Math.max(layout.left + 2, ox - arrowW - padX);
      const plateRight = Math.min(layout.left + layout.plotWidth - 2, ox + tw + padX);
      if (plateRight > plateLeft) {
        ctx.fillStyle = theme.surface;
        ctx.beginPath();
        ctx.roundRect(plateLeft, oy - 8, plateRight - plateLeft, 16, 3);
        ctx.fill();
      }
      if (ov.arrow) {
        ctx.fillStyle = ov.color ?? textSecondary;
        ctx.beginPath();
        const ax = ox - 12;
        if (ov.arrow === 'right') {
          ctx.moveTo(ax, oy - 3.5);
          ctx.lineTo(ax + 6, oy);
          ctx.lineTo(ax, oy + 3.5);
        } else {
          ctx.moveTo(ax + 6, oy - 3.5);
          ctx.lineTo(ax, oy);
          ctx.lineTo(ax + 6, oy + 3.5);
        }
        ctx.closePath();
        ctx.fill();
      }
      ctx.fillStyle = textSecondary;
      ctx.textAlign = 'left';
      ctx.textBaseline = 'middle';
      ctx.fillText(ov.text, ox, oy);
      ctx.restore();
    }
  }

  for (const m of layout.markers) {
    const { x } = m;
    if (m.kind === 'flag' && m.marker.flag) {
      drawFlagSlot(ctx, x - 8, m.y - 5, toArtSlotState(resolveCachedArt(m.marker.flag.art, artCache), m.marker.flag.tag ?? m.marker.flag.label), theme, { width: 16, height: 10 });
    } else if (m.kind === 'icon' && m.marker.icon) {
      drawArtSlot(ctx, x - 9, m.y - 9, 18, 18, toArtSlotState(resolveCachedArt(m.marker.icon.art, artCache), m.marker.icon.label), theme, { radius: 0 });
    } else {
      ctx.save();
      ctx.strokeStyle = m.marker.tickColor ?? tokens.markerTick;
      ctx.lineWidth = 1.6;
      ctx.lineCap = 'round';
      ctx.beginPath();
      ctx.moveTo(x, m.y - m.size / 2);
      ctx.lineTo(x, m.y + m.size / 2);
      ctx.stroke();
      ctx.restore();
    }
  }

  drawChartAxisRule(ctx, layout, tokens.zeroLine);
  drawChartGaps(ctx, layout, theme, true);
}

export interface DrawTimeChartOptions {
  readonly cacheBackdrop?: boolean;
  readonly playback?: LinePlayback;
  readonly recordedGeometry?: RecordedLineGeometry;
}

export function drawTimeChart(
  ctx: Canvas2D,
  model: TimeChartModel,
  layout: TimeChartLayout,
  theme: FamilyTheme,
  inspectKey: string | null | undefined,
  dpr: number,
  legendFit?: LegendFit | null,
  artCache?: LaneArtCache,
  options?: DrawTimeChartOptions,
): void {
  const tokens = resolveKitTokens(theme);
  const parsedInspect = parseChartInspect(inspectKey);
  const hoverHour = parsedInspect?.kind === 'plot' || parsedInspect?.kind === 'line'
    ? parsedInspect.hour
    : parsedInspect?.kind === 'marker'
      ? layout.markers.find(marker => marker.index === parsedInspect.index)?.marker.hour ?? null
      : null;
  const hoveredSeriesId = parsedInspect?.kind === 'label' || parsedInspect?.kind === 'line'
    ? parsedInspect.seriesId
    : null;

  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, layout.width, layout.height);
  if (layout.rows) {
    backdropCache.delete(contextWidgetKey(ctx));
    const inspected = parseRowsInspect(inspectKey);
    drawChartRows(ctx, model, layout.rows, theme, inspected?.kind === 'cell' ? inspected : null, artCache, options?.playback);
    return;
  }

  let usedBackdrop = false;
  let trackedBackdrop = false;
  if (
    options?.cacheBackdrop === true && !options.playback && !options.recordedGeometry
    && timeChartCacheState.enabled
    && model.mode !== 'columns'
    && typeof OffscreenCanvas !== 'undefined'
    && typeof (ctx as { readonly drawImage?: unknown }).drawImage === 'function'
  ) {
    const colorSpace = backdropColorSpaceOf(ctx);
    const slotBacking = contextSlotBacking(ctx);
    const canvas = (ctx as { readonly canvas?: { readonly width?: number; readonly height?: number } }).canvas;
    const bw = slotBacking ? slotBacking.bw : (canvas && typeof canvas.width === 'number' ? canvas.width : 0);
    const bh = slotBacking ? slotBacking.bh : (canvas && typeof canvas.height === 'number' ? canvas.height : 0);
    if (
      colorSpace !== null
      && bw > 0
      && bh > 0
      && Math.abs(bw - layout.width * dpr) <= 1
      && Math.abs(bh - layout.height * dpr) <= 1
    ) {
      trackedBackdrop = true;
      const themeKey = backdropThemeKey(theme);
      const textRev = textWidthRevision();
      const normLegendFit = legendFit ?? null;
      const cacheKey = contextWidgetKey(ctx);
      let entry = backdropCache.get(cacheKey);
      const sameKey = entry !== undefined
        && entry.bw === bw
        && entry.bh === bh
        && Object.is(entry.dpr, dpr)
        && entry.colorSpace === colorSpace
        && entry.model === model
        && entry.layout === layout
        && entry.hoveredSeriesId === hoveredSeriesId
        && entry.legendFit === normLegendFit
        && entry.themeKey === themeKey
        && entry.textRev === textRev
        && sameBackdropArtSnapshot(entry.artSnapshot, model, layout, normLegendFit, artCache);
      if (sameKey && entry) {
        if (!entry.canvas || !entry.ctx) {
          const off = new OffscreenCanvas(bw, bh);
          const offCtx = off.getContext('2d', colorSpace !== 'srgb' ? { colorSpace } : undefined);
          const offSpace = offCtx ? (backdropColorSpaceOf(offCtx) ?? null) : null;
          if (offCtx && offSpace === colorSpace) {
            snapCanvasText(offCtx);
            entry.canvas = off;
            entry.ctx = offCtx;
            offCtx.save();
            offCtx.setTransform(1, 0, 0, 1, 0, 0);
            offCtx.clearRect(0, 0, bw, bh);
            offCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
            drawTimeChartBackdrop(offCtx, model, layout, theme, tokens, null, hoveredSeriesId, legendFit, artCache);
            offCtx.restore();
          }
        }
        if (entry.canvas && entry.ctx) {
          ctx.setTransform(1, 0, 0, 1, 0, 0);
          ctx.drawImage(entry.canvas, 0, 0);
          ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
          usedBackdrop = true;
        }
      } else {
        const artSnapshot = collectBackdropArtSnapshot(model, layout, normLegendFit, artCache);
        if (!entry) {
          entry = {
            canvas: null,
            ctx: null,
            bw,
            bh,
            dpr,
            colorSpace,
            model,
            layout,
            hoveredSeriesId,
            legendFit: normLegendFit,
            themeKey,
            textRev,
            artSnapshot,
          };
          backdropCache.set(cacheKey, entry);
        } else {
          entry.canvas = null;
          entry.ctx = null;
          entry.bw = bw;
          entry.bh = bh;
          entry.dpr = dpr;
          entry.colorSpace = colorSpace;
          entry.model = model;
          entry.layout = layout;
          entry.hoveredSeriesId = hoveredSeriesId;
          entry.legendFit = normLegendFit;
          entry.themeKey = themeKey;
          entry.textRev = textRev;
          entry.artSnapshot = artSnapshot;
        }
      }
    }
  }
  if (options?.playback && (model.mode === 'lines' || model.mode === 'stack')) {
    beginPaintedHits(options.playback, { left: layout.left, top: layout.top - 2, right: layout.left + layout.plotWidth + 1, bottom: layout.top + layout.plotHeight + 2 });
  }
  if (!usedBackdrop) {
    if (!trackedBackdrop) backdropCache.delete(contextWidgetKey(ctx));
    drawTimeChartBackdrop(ctx, model, layout, theme, tokens, parsedInspect, hoveredSeriesId, legendFit, artCache, options?.playback, options?.recordedGeometry);
  }

  const smallFont = `${theme.fontSize.small}px ${theme.font}`;
  const textSecondary = tokens.textSecondary;
  const hoverInPlot = hoverHour != null && model.mode !== 'columns' && hoverHour >= layout.xDomain[0] && hoverHour <= model.hour;

  if (model.mode === 'columns') {
    for (const col of layout.columns) {
      const cx = col.x + col.width / 2;
      if (col.kind === 'fold') {
        ctx.save();
        ctx.fillStyle = theme.surface;
        ctx.fillRect(cx - 5, layout.axisY - 4, 10, 9);
        ctx.strokeStyle = tokens.zeroLine;
        ctx.lineWidth = 1.3;
        ctx.beginPath();
        ctx.moveTo(cx - 5, layout.axisY + 4);
        ctx.lineTo(cx - 1, layout.axisY - 4);
        ctx.moveTo(cx + 1, layout.axisY + 4);
        ctx.lineTo(cx + 5, layout.axisY - 4);
        ctx.stroke();
        ctx.restore();
      } else if (col.month?.status === 'recorded' && col.month.missingParts && col.month.missingParts.length > 0) {
        drawSeriesMissingStrip(ctx, col.barX, layout.axisY + 1, col.barWidth, theme.hatch, theme, 4);
      }
      if (col.label && Math.abs(cx - layout.dateTabX) > layout.dateTabWidth / 2 + 10) {
        ctx.save();
        ctx.font = smallFont;
        ctx.fillStyle = col.majorLabel ? textSecondary : theme.muted;
        ctx.textAlign = 'center';
        ctx.textBaseline = 'top';
        ctx.fillText(col.label, cx, layout.axisY + 6);
        ctx.restore();
      }
    }
    drawDateTab(ctx, layout.dateTabText, layout.dateTabX, layout.axisY + 3, theme, 'playhead', {
      left: layout.left,
      right: layout.width - 6,
    });
  } else {
    if (hoverInPlot) {
      const xh = layout.toX(hoverHour);
      drawCrosshairLine(ctx, xh, layout.top - 2, layout.axisY, theme);
      if (model.mode === 'stack' && model.stack?.total && model.stack.hours.length > 0) {
        const hours = model.stack.hours;
        const at = firstIndex(hours.length, i => hours[i]! <= hoverHour) - 1;
        const tv = at >= 0 ? model.stack.total.values[at] : null;
        if (tv != null && Number.isFinite(tv)) {
          ctx.save();
          ctx.beginPath();
          ctx.arc(xh, layout.toY(tv), 3.4, 0, Math.PI * 2);
          ctx.fillStyle = model.stack.total.color ?? theme.text;
          ctx.fill();
          ctx.strokeStyle = theme.surface;
          ctx.lineWidth = 1.8;
          ctx.stroke();
          ctx.restore();
        }
      }
      const dots = hoverHour === model.hour ? options?.playback?.dots : options?.playback?.visibleSeries;
      for (let at = 0; at < (dots?.length ?? model.series.length); at++) {
        const s = model.series[dots?.[at] ?? at]!;
        const sampled = sampleSeriesValueAt(s, hoverHour, model.hour);
        if (!sampled) continue;
        const dotColor = s.negRed && sampled.value < 0 ? tokens.shortage : seriesLookAt(s, hoverHour).color;
        ctx.save();
        ctx.beginPath();
        ctx.arc(xh, layout.toY(sampled.value), 3.4, 0, Math.PI * 2);
        ctx.fillStyle = dotColor;
        ctx.fill();
        ctx.strokeStyle = theme.surface;
        ctx.lineWidth = 1.8;
        ctx.stroke();
        ctx.restore();
      }
    }
    const axisOptions: TimeAxisOptions = {
      plotLeft: layout.left,
      plotRight: layout.left + layout.plotWidth,
      startHour: layout.xDomain[0],
      endHour: layout.xDomain[1],
      toX: layout.toX,
      axisTop: layout.axisY,
      playhead: options?.playback?.hour ?? model.hour,
      playheadLabel: layout.dateTabText,
      hover: hoverInPlot ? hoverHour : null,
      hoverLabel: hoverInPlot ? formatDateOnly(hoverHour) : undefined,
      playheadLineTop: null,
      hairline: 'none',
      tickColor: tokens.zeroLine,
      firstLabelOnly: layout.small,
      tabBounds: { left: layout.left, right: layout.width - 6 },
      tabY: layout.axisY + 3,
      labelY: layout.axisY + 12,
      theme,
    };
    drawTimeAxis(ctx, layout.rawAxisTicks, axisOptions);
  }
}
