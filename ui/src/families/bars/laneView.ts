import { LABEL_WEIGHT } from '../../charts/draw.ts';
import { textWidth, textWidthRevision } from '../../charts/textWidth.ts';
import { shareBarGeometry, shareBarLabelDecisions, splitBarWidths, type ShareBarLabelDecision } from '../../draw/kit.ts';
import type { BarsPlaybackForm } from '../contract.ts';
import type { LaneBinding, LaneFamily, LaneFrame } from '../laneRuntime.ts';
import type { MotionSampleDiagnostic } from '../motion.ts';
import { glideDurationForSpeed } from '../table/painter.ts';
import { barsAuditWindow, barsRangeForBand, barsScaleForMax, barsScrollHeight, layoutFamilyBars, twoSidedBarScale, twoSidedBarWidth, visibleBarsRange, type BarsLayout } from './layout.ts';
import { assertBarsModelValid, barsLabelText, deriveBarsAudit, deriveBarsMirror, deriveBarsTooltip, formatBarsValueField, supportsBarsPlayback, type BarsDataRow, type BarsModel, type BarsValueField } from './model.ts';
import { collectVisibleBarsIcons, drawFamilyBars, easeBarFraction, hitFamilyBars, netBarExtent, orderedBarGeometry, type BarsEasedRow, type BarsGlideOffset } from './painter.ts';
import { barsPlaybackWindow, type PaintedBarsRow } from './playbackRows.ts';
import { hitPickList, pickAudit, pickedKey, pickNav, pickTooltip } from './pickList.ts';
import { barsRegionRows } from './shareRows.ts';
import { regionHitKey } from '../regions/regionRows.ts';
import type { ValueFormat } from '../valueFormat.ts';
import { formatShare } from '../valueFormat.ts';

export interface FamilyBarsBinding<TOptions = unknown> extends LaneBinding<TOptions> {
  readonly family: 'bars';
  readonly width: number;
  readonly height: number;
  readonly reducedMotion?: boolean;
  readonly pauseFlush?: number;
}

type BarsFrame = LaneFrame<FamilyBarsBinding, BarsModel, BarsLayout> & {
  readonly playbackValues?: ReadonlyMap<string, BarsEasedRow>;
  readonly playbackRows?: readonly PaintedBarsRow[];
  readonly recordedScaleMax?: number;
};

interface Glide {
  readonly duration: number;
  readonly offsets: ReadonlyMap<string, BarsGlideOffset>;
  readonly moving: boolean;
}

const STILL: Glide = { duration: 0, offsets: new Map(), moving: false };
const glides = new WeakMap<BarsLayout, { readonly continuity: number; readonly scrollTop: number; readonly offsets: ReadonlyMap<string, BarsGlideOffset> }>();

function glideOf(frame: BarsFrame): Glide {
  if (frame.exactPlayback) return STILL;
  const { model, layout, before, binding } = frame;
  const duration = model.animateOrder ? glideDurationForSpeed(frame.speed, binding.reducedMotion, binding.motion?.glideDurationMs) : 0;
  if (duration === 0 || !before || before.hour === frame.hour || frame.now - frame.changedAt >= duration) return { ...STILL, duration };
  let held = glides.get(layout);
  if (!held || held.continuity !== frame.continuity || held.scrollTop !== binding.scrollTop) {
    const visible = visibleBarsRange(layout, binding.scrollTop, 0);
    const bandTop = binding.scrollTop - layout.bodyHeight;
    const bandBottom = binding.scrollTop + layout.bodyHeight * 2;
    const priorRange = barsRangeForBand(before.layout, bandTop, bandBottom, 0);
    const prior = new Map<string, number>();
    for (let i = priorRange.first; i < priorRange.last; i++) {
      prior.set(before.model.rows[i]!.key, before.layout.rowTops[i]!);
    }
    const offsets = new Map<string, BarsGlideOffset>();
    for (let i = visible.first; i < visible.last; i++) {
      const key = model.rows[i]!.key;
      const beforeRowTop = prior.get(key);
      const nextRowTop = layout.rowTops[i]!;
      if (beforeRowTop !== undefined && Math.abs(beforeRowTop - nextRowTop) > 1 && Math.abs(beforeRowTop - nextRowTop) <= layout.bodyHeight) {
        offsets.set(key, { fromY: layout.bodyTop + beforeRowTop - binding.scrollTop, startedAt: frame.changedAt });
      }
    }
    glides.set(layout, held = { continuity: frame.continuity, scrollTop: binding.scrollTop, offsets });
  }
  return { duration, offsets: held.offsets, moving: held.offsets.size > 0 };
}

function isMeasuredField(field: BarsValueField | undefined): boolean {
  if (!field) return true;
  const kind = formatBarsValueField(field).kind;
  return kind !== 'notRecorded' && kind !== 'notApplicable';
}

function rowFractions(row: BarsDataRow, form: BarsModel['form'], layout: BarsLayout): BarsEasedRow {
  const scaleMax = Math.max(1e-6, layout.scaleMax);
  const out: {
    numericFrac?: number;
    leftFrac?: number;
    rightFrac?: number;
    rightSideFrac?: number;
    targetFrac?: number;
    segmentShares?: Record<string, number>;
  } = {};
  if (form === 'share' || form === 'stacked') {
    if (isMeasuredField(row.value) && row.segments?.length) {
      const shares: Record<string, number> = {};
      for (const seg of row.segments) {
        if (!isMeasuredField({ value: seg.value })) continue;
        shares[seg.key] = seg.share;
      }
      if (Object.keys(shares).length > 0) {
        out.segmentShares = shares;
      }
    }
  } else if (form === 'two-sided' && layout.twoSidedLayout === 'split-sides') {
    if (isMeasuredField(row.value) && row.numeric !== undefined && row.numeric !== null) {
      out.numericFrac = row.numeric / twoSidedBarScale(layout, 'left');
    }
    if (row.rightSide && isMeasuredField(row.rightSide.value) && row.rightSide.numeric !== undefined && row.rightSide.numeric !== null) {
      out.rightSideFrac = row.rightSide.numeric / twoSidedBarScale(layout, 'right');
    }
  } else if (form === 'two-sided') {
    if (row.left && isMeasuredField(row.left.value) && row.left.numeric !== undefined && row.left.numeric !== null) {
      out.leftFrac = row.left.numeric / twoSidedBarScale(layout, 'left');
    }
    if (row.right && isMeasuredField(row.right.value) && row.right.numeric !== undefined && row.right.numeric !== null) {
      out.rightFrac = row.right.numeric / twoSidedBarScale(layout, 'right');
    }
  } else {
    if (isMeasuredField(row.value) && row.numeric !== undefined && row.numeric !== null) {
      out.numericFrac = row.numeric / scaleMax;
    }
    if (row.target && row.target.numeric > 0) {
      out.targetFrac = row.target.numeric / scaleMax;
    }
  }
  return out;
}

function easedBarsOf(frame: BarsFrame): { readonly map?: ReadonlyMap<string, BarsEasedRow>; readonly moving: boolean } {
  const motion = frame.binding.motion;
  if (!motion?.easeValues || frame.binding.reducedMotion) return { moving: false };
  const duration = glideDurationForSpeed(frame.speed, false, motion.glideDurationMs);
  if (duration <= 0 || !frame.before || frame.before.hour === frame.hour || frame.before.model.form !== frame.model.form) {
    return { moving: false };
  }
  const progress = (frame.now - frame.changedAt) / duration;
  if (progress >= 1) return { moving: false };
  const prior = new Map<string, BarsEasedRow>();
  for (const item of frame.before.model.rows) {
    if (item.kind === 'data') {
      prior.set(item.key, rowFractions(item, frame.before.model.form, frame.before.layout));
    }
  }
  const eased = new Map<string, BarsEasedRow>();
  let moving = false;
  for (const item of frame.model.rows) {
    if (item.kind !== 'data') continue;
    const prev = prior.get(item.key);
    if (!prev) continue;
    const cur = rowFractions(item, frame.model.form, frame.layout);
    const next: {
      numericFrac?: number;
      leftFrac?: number;
      rightFrac?: number;
      rightSideFrac?: number;
      targetFrac?: number;
      segmentShares?: Record<string, number>;
    } = {};
    const step = (p: number | undefined, c: number | undefined): number | undefined => {
      if (p === undefined || c === undefined) return c;
      if (Math.abs(p - c) > 1e-4) moving = true;
      return easeBarFraction(p, c, progress) ?? c;
    };
    const nf = step(prev.numericFrac, cur.numericFrac);
    if (nf !== undefined) next.numericFrac = nf;
    const lf = step(prev.leftFrac, cur.leftFrac);
    if (lf !== undefined) next.leftFrac = lf;
    const rf = step(prev.rightFrac, cur.rightFrac);
    if (rf !== undefined) next.rightFrac = rf;
    const rsf = step(prev.rightSideFrac, cur.rightSideFrac);
    if (rsf !== undefined) next.rightSideFrac = rsf;
    const tf = step(prev.targetFrac, cur.targetFrac);
    if (tf !== undefined) next.targetFrac = tf;
    if (cur.segmentShares) {
      if (prev.segmentShares) {
        const shares: Record<string, number> = {};
        for (const [segKey, curShare] of Object.entries(cur.segmentShares)) {
          const prevShare = prev.segmentShares[segKey];
          const val = step(prevShare, curShare);
          shares[segKey] = val ?? curShare;
        }
        next.segmentShares = shares;
      } else {
        next.segmentShares = cur.segmentShares;
      }
    }
    eased.set(item.key, next);
  }
  return moving ? { map: eased, moving: true } : { moving: false };
}

function inspected(inspect: string | null): { readonly key: string; readonly side?: 'right' } | null {
  if (inspect?.startsWith('row:')) return { key: inspect.slice(4) };
  if (inspect?.startsWith('right:')) return { key: inspect.slice(6), side: 'right' };
  if (inspect?.startsWith('pick:')) return { key: inspect };
  return null;
}

function sameFormat(first: ValueFormat | undefined, second: ValueFormat | undefined): boolean {
  return first === second || (typeof first === 'object' && typeof second === 'object'
    && first.decimals === second.decimals && first.maxDecimals === second.maxDecimals
    && first.fixedDecimals === second.fixedDecimals && first.signed === second.signed
    && first.percent === second.percent && first.unit === second.unit);
}

function measuredTarget(target: NonNullable<BarsDataRow['target']>): boolean {
  return Number.isFinite(target.numeric) && target.numeric > 0
    && (target.value.kind === 'known' || target.value.kind === 'zero') && typeof target.value.value !== 'string';
}

function compatibleSegments(first: NonNullable<BarsDataRow['segments']>, second: NonNullable<BarsDataRow['segments']>, allowZero = false): boolean {
  return first.length === second.length && first.every((segment, i) => {
    const next = second[i]!;
    return segment.key === next.key && segment.label === next.label && segment.color === next.color
      && Boolean(segment.hatched) === Boolean(next.hatched) && sameFormat(segment.format, next.format)
      && (allowZero ? (segment.share > 0) === (next.share > 0) : segment.share > 0 && next.share > 0)
      && (segment.value.kind === 'known' || (allowZero && segment.value.kind === 'zero'))
      && (next.value.kind === 'known' || (allowZero && next.value.kind === 'zero'));
  });
}

function samePickList(first: BarsModel['pickList'], second: BarsModel['pickList']): boolean {
  return JSON.stringify(first) === JSON.stringify(second);
}

function matchingRows(first: BarsModel, second: BarsModel, diagnostic: MotionSampleDiagnostic): readonly number[] | null {
  if (first.readingKey === null || first.readingKey !== second.readingKey) {
    diagnostic.rowChange = 'reading';
    return null;
  }
  if (!samePickList(first.pickList, second.pickList)) return null;
  if (first.showAxis !== second.showAxis || first.rowHeight !== second.rowHeight || first.barHeight !== second.barHeight
    || first.caption !== second.caption || first.scaleUnit !== second.scaleUnit || !sameFormat(first.scaleFormat, second.scaleFormat)
    || first.leftHeader !== second.leftHeader || first.rightHeader !== second.rightHeader || first.readoutHeader !== second.readoutHeader) return null;
  if (first.rows.length !== second.rows.length) {
    diagnostic.rowChange = 'membership';
    return null;
  }
  const reordered = first.rows.some((row, i) => row.key !== second.rows[i]!.key);
  const indices: number[] = [];
  if (reordered) {
    const byKey = new Map<string, { index: number; section: number }>();
    let section = -1;
    for (const [i, row] of second.rows.entries()) {
      if (row.kind === 'section') section = i;
      byKey.set(row.key, { index: i, section });
    }
    let sectionMismatch = false;
    section = -1;
    for (const [i, row] of first.rows.entries()) {
      if (row.kind === 'section') section = i;
      const endpoint = byKey.get(row.key);
      if (!endpoint) {
        diagnostic.rowChange = 'membership';
        return null;
      }
      sectionMismatch ||= section !== endpoint.section;
      indices.push(endpoint.index);
      byKey.delete(row.key);
    }
    if (sectionMismatch) return null;
  } else {
    for (let i = 0; i < first.rows.length; i++) indices.push(i);
  }
  for (const [i, row] of first.rows.entries()) {
    const endpoint = second.rows[indices[i]!]!;
    if (row.kind !== endpoint.kind) return null;
    if (row.kind !== 'data' || endpoint.kind !== 'data') {
      if (row.label !== endpoint.label) {
        diagnostic.rowChange = 'label';
        return null;
      }
      if (reordered && row.kind === 'section' && endpoint.kind === 'section' && row.count !== endpoint.count) return null;
      continue;
    }
    if (row.label?.kind !== endpoint.label?.kind || barsLabelText(row.label) !== barsLabelText(endpoint.label)) {
      diagnostic.rowChange = 'label';
      return null;
    }
    if (row.subject !== endpoint.subject || row.group !== endpoint.group || row.region !== endpoint.region
      || row.media?.kind !== endpoint.media?.kind || (first.form !== 'stacked' && !sameFormat(row.value?.format, endpoint.value?.format))
      || Boolean(row.target) !== Boolean(endpoint.target) || !sameFormat(row.target?.format, endpoint.target?.format)
      || (first.form !== 'two-sided' && Boolean(row.readout) !== Boolean(endpoint.readout))) return null;
  }
  if (reordered) diagnostic.rowChange = 'reorder';
  return indices;
}

type EasedExtent = (fraction: number) => BarsEasedRow;

interface BarsMotion {
  readonly rows: ReadonlyMap<string, EasedExtent>;
  readonly plot?: (fraction: number) => BarsLayout;
  readonly orderCompatible?: boolean;
}

function sameRowReading(first: BarsDataRow, next: BarsDataRow): boolean {
  return first.readingKey !== null && first.readingKey === next.readingKey;
}

function changedRowReading(model: BarsModel, next: BarsModel, indices: readonly number[], form: BarsPlaybackForm): boolean {
  const whole = form === 'two-sided' || form === 'share';
  return model.rows.some((row, i) => {
    const end = next.rows[indices[i]!]!;
    if (row.kind !== 'data' || end.kind !== 'data') return false;
    return whole ? !sameRowReading(row, end) : row.readingKey != null && end.readingKey != null && row.readingKey !== end.readingKey;
  });
}

function blend(from: number, to: number, fraction: number): number {
  return from + (to - from) * fraction;
}

function orderedMotion(current: BarsModel, next: BarsModel, indices: readonly number[], start: BarsLayout, endLayout: BarsLayout, form: BarsPlaybackForm): BarsMotion | null {
  const holdPlot = start.showReadout && endLayout.plotRight > start.plotRight;
  const endPlotLeft = holdPlot ? start.plotLeft : endLayout.plotLeft;
  const endPlotWidth = holdPlot ? start.plotWidth : endLayout.plotWidth;
  const scaleChanged = start.scaleMax !== endLayout.scaleMax;
  const plotChanged = start.plotLeft !== endPlotLeft || start.plotWidth !== endPlotWidth || scaleChanged;
  const rows = new Map<string, EasedExtent>();
  let orderCompatible = true;
  let provenStartMax = 0;
  let provenEndMax = 0;
  let unprovenStartMax = 0;
  let unprovenEndMax = 0;
  for (const [i, row] of current.rows.entries()) {
    const end = next.rows[indices[i]!]!;
    if (row.kind === 'section') continue;
    if (row.kind !== 'data' || end.kind !== 'data'
      || row.numeric == null || end.numeric == null || !knownReading(row.value) || !knownReading(end.value)) return null;
    const unproved = row.readingKey === null || end.readingKey === null;
    if (!unproved && !sameRowReading(row, end)) return null;
    orderCompatible &&= !unproved;
    if (form === 'ordered-segments' && (row.segmentsIncomplete || end.segmentsIncomplete || (row.numeric < 0) !== (end.numeric < 0))) return null;
    if ((row.target && !measuredTarget(row.target)) || (end.target && !measuredTarget(end.target))) return null;
    const from = orderedBarGeometry(start.plotWidth, row.numeric / start.scaleMax, row.target && row.target.numeric / start.scaleMax);
    if (unproved) {
      unprovenStartMax = Math.max(unprovenStartMax, Math.abs(row.numeric), Math.abs(row.target?.numeric ?? 0));
      unprovenEndMax = Math.max(unprovenEndMax, Math.abs(end.numeric), Math.abs(end.target?.numeric ?? 0));
      if (plotChanged) {
        const segmentWidths = row.segments?.length
          ? splitBarWidths(start.plotLeft, from.fill, row.segments.map(segment => segment.share)) : undefined;
        rows.set(row.key, () => ({ orderedGeometry: from, segmentWidths }));
      }
      continue;
    }
    provenStartMax = Math.max(provenStartMax, Math.abs(row.numeric), Math.abs(row.target?.numeric ?? 0));
    provenEndMax = Math.max(provenEndMax, Math.abs(end.numeric), Math.abs(end.target?.numeric ?? 0));
    const to = orderedBarGeometry(endPlotWidth, end.numeric / endLayout.scaleMax, end.target && end.target.numeric / endLayout.scaleMax);
    const firstSegments = row.segments;
    const lastSegments = end.segments;
    let segments: { from: readonly number[]; to: readonly number[] } | undefined;
    let changed = from.fill !== to.fill || from.gapStart !== to.gapStart || from.gapEnd !== to.gapEnd
      || from.gapStroke !== to.gapStroke || from.labelEnd !== to.labelEnd;
    if (firstSegments?.length || lastSegments?.length) {
      if (!firstSegments || !lastSegments || !compatibleSegments(firstSegments, lastSegments)) return null;
      const startWidths = splitBarWidths(start.plotLeft, from.fill, firstSegments.map(segment => segment.share));
      const endWidths = splitBarWidths(endPlotLeft, to.fill, lastSegments.map(segment => segment.share));
      segments = { from: startWidths, to: endWidths };
      changed ||= startWidths.some((width, i) => width !== endWidths[i]);
    }
    if (changed || plotChanged) {
      const segmentBounds = segments;
      rows.set(row.key, fraction => ({
        segmentWidths: segmentBounds?.from.map((width, n) => blend(width, segmentBounds.to[n]!, fraction)),
        orderedGeometry: {
          fill: blend(from.fill, to.fill, fraction),
          gapStart: blend(from.gapStart, to.gapStart, fraction),
          gapEnd: blend(from.gapEnd, to.gapEnd, fraction),
          gapStroke: blend(from.gapStroke, to.gapStroke, fraction),
          labelEnd: blend(from.labelEnd, to.labelEnd, fraction),
        },
      }));
    }
  }
  if (scaleChanged && !orderCompatible
    && (barsScaleForMax(current, start.showAxis, provenStartMax) !== start.scaleMax
      || barsScaleForMax(next, endLayout.showAxis, provenEndMax) !== endLayout.scaleMax
      || unprovenStartMax >= start.scaleMax || unprovenEndMax >= endLayout.scaleMax)) return null;
  const plot = plotChanged ? (fraction: number) => {
    const plotWidth = blend(start.plotWidth, endPlotWidth, fraction);
    const plotLeft = blend(start.plotLeft, endPlotLeft, fraction);
    const pixelsPerUnit = blend(start.plotWidth / start.scaleMax, endPlotWidth / endLayout.scaleMax, fraction);
    return { ...start, plotWidth, plotLeft, plotRight: plotLeft + plotWidth, scaleMax: plotWidth / pixelsPerUnit };
  } : undefined;
  return { rows, plot, orderCompatible };
}

function shareMotion(frame: BarsFrame, next: BarsModel, indices: readonly number[], endLayout: BarsLayout): BarsMotion | null {
  const current = frame.model;
  const layout = frame.layout;
  if (layout.plotLeft !== endLayout.plotLeft || layout.plotWidth !== endLayout.plotWidth
    || layout.showReadout !== endLayout.showReadout) return null;
  const rows = new Map<string, EasedExtent>();
  const measureCanvas = new OffscreenCanvas(1, 1).getContext('2d')!;
  measureCanvas.font = `600 11px ${frame.theme.font}`;
  const measure = (text: string) => textWidth(measureCanvas, text);
  const sameLabels = (first: readonly ShareBarLabelDecision[], second: readonly ShareBarLabelDecision[]) => first.length === second.length
    && first.every((label, i) => label.kind === second[i]!.kind && label.align === second[i]!.align);
  for (const [i, row] of current.rows.entries()) {
    if (row.kind !== 'data') continue;
    const end = next.rows[indices[i]!]!;
    if (end.kind !== 'data' || !sameRowReading(row, end) || row.segmentsIncomplete || end.segmentsIncomplete
      || (row.value && row.value.value.kind !== 'known' && row.value.value.kind !== 'zero')
      || (end.value && end.value.value.kind !== 'known' && end.value.value.kind !== 'zero')) return null;
    const first = row.segments ?? [];
    const last = end.segments ?? [];
    if (!compatibleSegments(first, last, true)) return null;
    if (!first.length || first.every((segment, i) => segment.share === last[i]!.share && segment.inlineLabel === last[i]!.inlineLabel)) continue;
    const from = shareBarGeometry(layout.plotLeft, layout.plotWidth, first.map(segment => segment.share));
    const to = shareBarGeometry(layout.plotLeft, layout.plotWidth, last.map(segment => segment.share));
    const currentSegments = first.filter(segment => segment.share > 0).map(segment => ({
      share: segment.share, color: segment.color, hatched: segment.hatched,
      label: segment.inlineLabel ?? `${segment.label} ${formatShare(segment.share)}`,
      shortLabel: formatShare(segment.share), labelAlign: undefined,
    }));
    const nextSegments = last.filter(segment => segment.share > 0).map(segment => ({
      share: segment.share, color: segment.color, hatched: segment.hatched,
      label: segment.inlineLabel ?? `${segment.label} ${formatShare(segment.share)}`,
      shortLabel: formatShare(segment.share), labelAlign: undefined,
    }));
    const currentLabels = shareBarLabelDecisions(currentSegments, from.segments, measure);
    const nextLabels = shareBarLabelDecisions(nextSegments, to.segments, measure);
    const narrowLabels = shareBarLabelDecisions(currentSegments, from.segments.map((bounds, i) => ({
      x: bounds.x, width: Math.min(bounds.width, to.segments[i]!.width),
    })), measure);
    if (!sameLabels(currentLabels, nextLabels)
      || !sameLabels(currentLabels, narrowLabels)) continue;
    rows.set(row.key, fraction => {
      const blendBounds = (first: { x: number; width: number }, last: { x: number; width: number }) => ({
        x: blend(first.x, last.x, fraction),
        width: blend(first.width, last.width, fraction),
      });
      return { shareGeometry: {
        segments: from.segments.map((bounds, i) => blendBounds(bounds, to.segments[i]!)),
        remainder: blendBounds(from.remainder, to.remainder),
        labels: currentLabels,
      } };
    });
  }
  return { rows };
}

function compatibleSideReading(
  first: BarsValueField | undefined, second: BarsValueField | undefined,
  from: number | null | undefined, to: number | null | undefined,
): boolean {
  if (!first || !second) return first === second;
  if (!Number.isFinite(from) || !Number.isFinite(to) || !sameFormat(first.format, second.format)) return false;
  const a = first.value, b = second.value;
  return (a.kind === 'known' || a.kind === 'zero') && (b.kind === 'known' || b.kind === 'zero')
    && first.recordedSign === second.recordedSign
    && typeof a.value !== 'string' && typeof b.value !== 'string' && (a.value < 0) === (b.value < 0);
}

function compatibleSide(first: BarsDataRow['left'], second: BarsDataRow['left']): boolean {
  return first?.color === second?.color
    && compatibleSideReading(first?.value, second?.value, first?.numeric, second?.numeric);
}

function twoSidedMotion(current: BarsModel, next: BarsModel, indices: readonly number[], start: BarsLayout, endLayout: BarsLayout): BarsMotion | null {
  if (start.twoSidedLayout !== endLayout.twoSidedLayout
    || start.plotLeft !== endLayout.plotLeft || start.plotRight !== endLayout.plotRight
    || start.centerX !== endLayout.centerX || start.rightPlotLeft !== endLayout.rightPlotLeft
    || start.rightPlotRight !== endLayout.rightPlotRight || start.showReadout !== endLayout.showReadout) return null;
  const rows = new Map<string, EasedExtent>();
  const width = (side: 'left' | 'right', first: number | null | undefined, last: number | null | undefined) => {
    const from = twoSidedBarWidth(start, side, first);
    const to = twoSidedBarWidth(endLayout, side, last);
    return from !== to ? (fraction: number) => blend(from, to, fraction) : undefined;
  };
  for (const [i, row] of current.rows.entries()) {
    if (row.kind !== 'data') continue;
    const end = next.rows[indices[i]!]!;
    if (end.kind !== 'data' || !sameRowReading(row, end) || row.color !== end.color) return null;
    if (start.twoSidedLayout === 'split-sides') {
      const right = row.rightSide, nextRight = end.rightSide;
      if (!compatibleSideReading(row.value, end.value, row.numeric, end.numeric)
        || !compatibleSide(right, nextRight) || right?.key !== nextRight?.key || right?.subject !== nextRight?.subject
        || right?.label.kind !== nextRight?.label.kind || barsLabelText(right?.label) !== barsLabelText(nextRight?.label)
        || right?.media?.kind !== nextRight?.media?.kind) return null;
      const leftWidth = row.value && width('left', row.numeric, end.numeric);
      const rightWidth = right && width('right', right.numeric, nextRight?.numeric);
      if (leftWidth || rightWidth) rows.set(row.key, fraction => ({
        numericWidth: leftWidth?.(fraction), rightSideWidth: rightWidth?.(fraction),
      }));
    } else {
      if (!compatibleSide(row.left, end.left) || !compatibleSide(row.right, end.right)) return null;
      const leftWidth = row.left && width('left', row.left.numeric, end.left?.numeric);
      const rightWidth = row.right && width('right', row.right.numeric, end.right?.numeric);
      if (leftWidth || rightWidth) rows.set(row.key, fraction => ({
        leftWidth: leftWidth?.(fraction), rightWidth: rightWidth?.(fraction),
      }));
    }
  }
  return { rows };
}

function knownReading(field: BarsValueField | undefined): boolean {
  const value = field?.value;
  return (value?.kind === 'known' || value?.kind === 'zero') && typeof value.value !== 'string';
}

function knownNet(row: BarsDataRow): boolean {
  return Number.isFinite(row.numeric) && knownReading(row.value);
}

function knownNetScale(model: BarsModel): boolean {
  return (model.scaleMax != null && Number.isFinite(model.scaleMax) && model.scaleMax > 0)
    || model.rows.every(row => row.kind !== 'data' || knownNet(row));
}

function sameLegend(first: BarsModel['legend'] = [], second: BarsModel['legend'] = []): boolean {
  return first.length === second.length && first.every((entry, i) => {
    const next = second[i]!;
    return entry.key === next.key && entry.label === next.label && entry.color === next.color
      && Boolean(entry.hatched) === Boolean(next.hatched);
  });
}

function extentMotion(model: BarsModel, next: BarsModel, indices: readonly number[], layout: BarsLayout, end: BarsLayout): BarsMotion | null {
  if (!sameLegend(model.legend, next.legend)) return null;
  const net = model.form === 'net';
  if (net && (!knownNetScale(model) || !knownNetScale(next))) return null;
  if (layout.plotLeft !== end.plotLeft || layout.plotRight !== end.plotRight || layout.centerX !== end.centerX
    || layout.showReadout !== end.showReadout || layout.showPair !== end.showPair || layout.bodyBottom !== end.bodyBottom) return null;

  const rows = new Map<string, EasedExtent>();
  let orderCompatible = true;
  for (const [i, row] of model.rows.entries()) {
    const nextRow = next.rows[indices[i]!]!;
    if (row.kind !== 'data' || nextRow.kind !== 'data') continue;
    if (!sameRowReading(row, nextRow)) {
      orderCompatible = false;
      continue;
    }
    if (net) {
      if (!knownNet(row) || !knownNet(nextRow) || row.color !== nextRow.color) {
        orderCompatible = false;
        continue;
      }
      const from = netBarExtent(layout, row.numeric);
      const to = netBarExtent(end, nextRow.numeric);
      if (from !== to) rows.set(row.key, fraction => ({ netExtent: from + (to - from) * fraction }));
    } else {
      const first = row.segments ?? [];
      const last = nextRow.segments ?? [];
      if (row.segmentsIncomplete || nextRow.segmentsIncomplete
        || (row.value && !knownReading(row.value)) || (nextRow.value && !knownReading(nextRow.value))
        || !compatibleSegments(first, last, true)) {
        orderCompatible = false;
        continue;
      }
      if (first.every((segment, i) => segment.share === last[i]!.share)) continue;
      const from = shareBarGeometry(layout.plotLeft, layout.plotWidth, first.map(segment => segment.share));
      const to = shareBarGeometry(end.plotLeft, end.plotWidth, last.map(segment => segment.share));
      const bounds = { from, to };
      rows.set(row.key, fraction => ({ stackedTransition: { bounds, fraction } }));
    }
  }
  return { rows, orderCompatible };
}

interface BarsMotionPair {
  readonly model: BarsModel;
  readonly next: BarsModel;
  readonly fontRevision: number;
  readonly motion: BarsMotion | null;
  readonly rowChange: MotionSampleDiagnostic['rowChange'];
  readonly end: BarsLayout;
  readonly reorder?: readonly number[];
  window?: { scrollTop: number; sample: ReturnType<typeof barsPlaybackWindow> };
}

const motionPairs = new WeakMap<BarsLayout, BarsMotionPair>();

function prepareMotion(frame: BarsFrame, next: BarsModel, end: BarsLayout, form: BarsPlaybackForm): BarsMotionPair {
  const { model, layout } = frame;
  const changes: MotionSampleDiagnostic = {};
  const indices = matchingRows(model, next, changes);
  const pair = { model, next, end, fontRevision: textWidthRevision(), rowChange: changes.rowChange };
  if (!indices) return { ...pair, motion: null };
  const reordered = changes.rowChange === 'reorder';
  if (reordered && (layout.bodyTop !== end.bodyTop || layout.bodyHeight !== end.bodyHeight || layout.barHeight !== end.barHeight
    || indices.some((index, i) => layout.rowHeights[i] !== end.rowHeights[index]))) return { ...pair, motion: null };
  const motion = form === 'share' ? shareMotion(frame, next, indices, end)
    : form === 'two-sided' ? twoSidedMotion(model, next, indices, layout, end)
      : form === 'stacked' || form === 'net' ? extentMotion(model, next, indices, layout, end)
        : orderedMotion(model, next, indices, layout, end, form);
  if (!motion && changedRowReading(model, next, indices, form)) return { ...pair, rowChange: 'reading', motion: null };
  const reorder = reordered && motion?.orderCompatible !== false ? indices : undefined;
  return { ...pair, motion, reorder };
}

function barsMotion(frame: BarsFrame, next: BarsModel, fraction: number, nextLayout: () => BarsLayout, form: BarsPlaybackForm,
  diagnostic?: MotionSampleDiagnostic): BarsFrame | false | null {
  const { model, layout, binding } = frame;
  if (model === next) return false;
  const end = nextLayout();
  let pair = motionPairs.get(layout);
  if (!pair || pair.model !== model || pair.next !== next || pair.end !== end || pair.fontRevision !== textWidthRevision()) {
    motionPairs.set(layout, pair = prepareMotion(frame, next, end, form));
  }
  if (diagnostic && pair.rowChange) diagnostic.rowChange = pair.rowChange;
  if (!pair.motion) return null;
  const scrollTop = binding.scrollTop;
  let playbackRows: readonly PaintedBarsRow[] | undefined;
  if (pair.reorder) {
    if (!pair.window || pair.window.scrollTop !== scrollTop) {
      pair.window = { scrollTop, sample: barsPlaybackWindow(layout, end, pair.reorder, scrollTop) };
    }
    if (!pair.window.sample) return null;
    playbackRows = pair.window.sample(fraction);
  }
  const playbackValues = new Map<string, BarsEasedRow>();
  const { first, last } = visibleBarsRange(layout, scrollTop);
  for (let slot = 0; slot < (playbackRows?.length ?? last - first); slot++) {
    const i = playbackRows?.[slot]?.index ?? first + slot;
    const key = model.rows[i]!.key;
    const extent = pair.motion.rows.get(key);
    if (extent) playbackValues.set(key, extent(fraction));
  }
  return playbackRows || playbackValues.size || pair.motion.plot
    ? { ...frame, layout: pair.motion.plot?.(fraction) ?? layout, playbackValues, playbackRows,
      recordedScaleMax: layout.scaleMax, hitFollowsPaint: playbackRows ? true : undefined }
    : false;
}

export const barsLane: LaneFamily<FamilyBarsBinding, BarsModel, BarsLayout> = {
  family: 'bars',
  boundary(model, hour) {
    assertBarsModelValid(model, hour);
    return model.nextChangeAt ?? Infinity;
  },
  redraw: () => Infinity,
  playback: {
    retainsGeometryOnBitmapLoad: true,
    enabled: binding => !binding.reducedMotion && !binding.motion,
    supports: supportsBarsPlayback,
    unavailable: model => model.emptyKind === 'unavailable',
    frame: barsMotion,
  },
  status: model => (model.rows.length > 0 || model.empty !== undefined ? 'picture' : 'scene'),
  view: [],
  layout(model, _binding, surface, theme, measure) {
    const font = `${LABEL_WEIGHT} ${theme.fontSize.body}px ${theme.font}`;
    return layoutFamilyBars(model, surface.width, surface.height, theme, text => {
      measure.font = font;
      return textWidth(measure, text);
    });
  },
  paint(ctx, frame: BarsFrame) {
    const glide = glideOf(frame);
    const eased = easedBarsOf(frame);
    const values = frame.playbackValues ?? eased.map;
    drawFamilyBars(ctx, {
      model: frame.model,
      layout: frame.layout,
      theme: frame.theme,
      scrollTop: frame.binding.scrollTop,
      now: frame.now,
      glideDuration: glide.duration,
      glide: glide.offsets,
      playbackRows: frame.playbackRows,
      recordedScaleMax: frame.recordedScaleMax,
      ...(values ? { easedValues: values } : {}),
      artCache: frame.art,
      inspectedKey: inspected(frame.inspect)?.key ?? null,
      selectedKey: frame.binding.selectedKey,
      focusedKey: frame.binding.focusedKey,
    });
    return glide.moving || eased.moving;
  },
  hit(frame: BarsFrame, point) {
    if (frame.model.pickList) {
      const picked = hitPickList(frame.model.pickList, frame.layout, { x: point[0], y: point[1] });
      if (picked) return picked;
      if (point[0] < frame.layout.bodyLeft) return null;
    }
    const glide = glideOf(frame);
    const shown = new Set<string>();
    const hovered = inspected(frame.inspect)?.key;
    if (hovered) shown.add(hovered);
    if (frame.binding.focusedKey) shown.add(frame.binding.focusedKey);
    const res = hitFamilyBars(frame.layout, frame.model, { x: point[0], y: point[1] }, frame.binding.scrollTop, glide.moving ? glide.offsets : undefined, frame.now, glide.duration, shown, frame.playbackRows);
    if (res.kind === 'none' || !res.rowKey) return null;
    if (res.kind === 'add-region') return regionHitKey('add', res.rowKey);
    if (res.kind === 'remove-region') return regionHitKey('remove', res.rowKey);
    if (res.kind === 'grip-region') return regionHitKey('grip', res.rowKey);
    if (res.kind === 'right-row') return `right:${res.rowKey}`;
    return `row:${res.rowKey}`;
  },
  tooltip(frame, key, focus) {
    const target = focus ? { key } : inspected(key);
    if (!target) return null;
    const picked = pickedKey(target.key);
    const dataHour = frame.model.dataHours?.length === 1 ? frame.model.dataHours[0]! : undefined;
    const tipHour = dataHour ?? frame.model.hour;
    if (picked !== null) {
      const tip = frame.model.pickList ? pickTooltip(frame.model.pickList, picked, tipHour) : null;
      if (!tip) return null;
      const fixedHour = dataHour ?? (tip.hour !== undefined && tip.hour !== frame.model.hour ? tip.hour : undefined);
      return { rowKey: target.key, payload: tip, ...(fixedHour !== undefined ? { hour: fixedHour } : {}) };
    }
    const payload = deriveBarsTooltip(frame.model, target.key, target.side);
    if (!payload) return null;
    const fixedHour = dataHour ?? (payload.hour !== undefined && payload.hour !== frame.model.hour ? payload.hour : undefined);
    return { rowKey: target.key, payload, ...(fixedHour !== undefined ? { hour: fixedHour } : {}) };
  },
  structure({ model, layout, exactPlayback }) {
    const regions = barsRegionRows(model, layout);
    return {
      ...(regions ? { regions } : {}),
      meta: {
        form: model.form,
        count: model.rows.length,
        totalHeight: layout.totalHeight,
        scrollHeight: barsScrollHeight(layout),
        rowViewport: { top: layout.bodyTop, height: layout.bodyHeight },
        bodyHeight: layout.bodyHeight,
        rowHeight: layout.dataRowHeight,
        bodyTop: layout.bodyTop,
        summaryText: model.summaryText ?? null,
        empty: model.empty ?? null,
        emptyDetail: model.emptyDetail ?? null,
        emptyKind: model.emptyKind ?? 'empty',
        ...(exactPlayback && model.emptyKind === 'unavailable' ? { playbackUnavailable: true } : {}),
        notes: model.notes ?? [],
        warnings: model.warnings ?? [],
      },
      nav: [
        ...(model.pickList && layout.pickWidth > 0 ? pickNav(model.pickList) : []),
        ...model.rows.flatMap((row, index) => (row.kind === 'section' ? [] : [[row.key, row.kind === 'data' ? barsLabelText(row.label) : row.label, index, -1, '', row.kind === 'data' ? (row.meta ?? null) : null, layout.rowTops[index]!, layout.rowHeights[index]!] as const])),
      ],
    };
  },
  mirror(frame) {
    const shown = visibleBarsRange(frame.layout, frame.binding.scrollTop);
    return deriveBarsMirror(frame.model, { first: shown.first, count: Math.max(0, shown.last - shown.first) }, frame.binding.focusedKey);
  },
  audit: frame => [...(frame.model.pickList && frame.layout.pickWidth > 0 ? pickAudit(frame.model.pickList) : []), ...deriveBarsAudit(frame.model, { window: barsAuditWindow(frame.layout, frame.binding.scrollTop) })],
  visibleArt: (frame: BarsFrame) => collectVisibleBarsIcons(frame.model, frame.layout, frame.binding.scrollTop, frame.playbackRows),
};
