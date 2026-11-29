import { sameFieldValue } from '../laneRuntime.ts';
import { firstRowFrom, mosaicGroupRoom, mosaicKeepsLabels, ringKeepsLabels, type BreakdownLayout, type MosaicTile, type PartsRowLayout, type PartsViewLayout } from './layout.ts';
import { drawnChildren, type BreakdownModel, type BreakdownPart } from './model.ts';

type Blend = (a: number, b: number) => number;
type DrawMotion = (blend: Blend, scrollTop: number) => BreakdownLayout | false;

function sameParts(first: readonly BreakdownPart[], next: readonly BreakdownPart[]): boolean {
  return first.length === next.length && first.every((a, i) => {
    const b = next[i]!;
    return a.key === b.key && a.holder !== null && a.holder === b.holder
      && a.name === b.name && Boolean(a.nameMissing) === Boolean(b.nameMissing) && a.ordinal === b.ordinal
      && a.color === b.color && a.neutral === b.neutral && a.flag === b.flag && sameFieldValue(a.flagArt, b.flagArt)
      && sameParts(a.children ?? [], b.children ?? []);
  });
}

function complete(part: BreakdownPart): boolean {
  return part.value !== null && Number.isFinite(part.value) && !part.notRecorded && !part.partial && !part.atLeast;
}

function completeSubdivision(part: BreakdownPart): boolean {
  return drawnChildren(part).every(child => complete(child)
    && (child.value! <= 0 || (child.parentShare != null && Number.isFinite(child.parentShare) && child.parentShare >= 0)));
}

function partsMotion(first: PartsViewLayout, next: PartsViewLayout): DrawMotion {
  const moving = first.rows.map((row, i) => {
    const end = next.rows[i]!;
    if (!complete(row.part) || !complete(end.part)) return false;
    if ((row.part.value! < 0) !== (end.part.value! < 0)) return false;
    if (row.barX + row.barFillWidth >= row.valueX || end.barX + end.barFillWidth >= end.valueX) return false;
    if (row.depth === 0 && !row.expanded && (
      (row.barFillWidth > 0 && !completeSubdivision(row.part)) || (end.barFillWidth > 0 && !completeSubdivision(end.part))
    )) return false;
    if (row.segments.length !== end.segments.length || row.segments.some((segment, at) => {
      const target = end.segments[at]!;
      const labelX = segment.x + 5;
      return segment.key !== target.key || (segment.inlineLabel
        && (labelX < target.x || labelX + segment.labelWidth > target.x + target.width));
    })) return false;
    return row.barFillWidth !== end.barFillWidth || row.segments.some((segment, at) => {
      const target = end.segments[at]!;
      return segment.x !== target.x || segment.width !== target.width;
    });
  });
  return (blend, scrollTop) => {
    const paintedRows = new Map<number, PartsRowLayout>();
    for (let i = firstRowFrom(first.rows, scrollTop - 2); i < first.rows.length; i++) {
      const row = first.rows[i]!;
      if (first.bodyTop + row.y - scrollTop > first.height + 2) break;
      if (!moving[i]) continue;
      const end = next.rows[i]!;
      paintedRows.set(i, {
        ...row, barFillWidth: blend(row.barFillWidth, end.barFillWidth),
        segments: row.segments.map((segment, at) => ({
          ...segment, labelX: segment.x, x: blend(segment.x, end.segments[at]!.x), width: blend(segment.width, end.segments[at]!.width),
        })),
      });
    }
    return paintedRows.size > 0 && { ...first, paintedRows };
  };
}

interface Slice {
  readonly key: string;
  readonly a0: number;
  readonly a1: number;
  readonly parentKey?: string;
}

function sameSlices(first: readonly Slice[], next: readonly Slice[]): boolean {
  return first.length === next.length && first.every((a, i) => a.key === next[i]!.key && a.parentKey === next[i]!.parentKey);
}

function movedSlices(first: readonly Slice[], next: readonly Slice[]): boolean {
  return first.some((a, i) => a.a0 !== next[i]!.a0 || a.a1 !== next[i]!.a1);
}

function moveSlices<T extends Slice>(first: readonly T[], next: readonly T[], blend: Blend): T[] {
  return first.map((a, i) => ({ ...a, a0: blend(a.a0, next[i]!.a0), a1: blend(a.a1, next[i]!.a1) }));
}

function sameTiles(first: readonly MosaicTile[], next: readonly MosaicTile[]): boolean {
  return first.length === next.length && first.every((a, i) => {
    const b = next[i]!;
    return a.key === b.key && a.parentKey === b.parentKey && a.isGroup === b.isGroup
      && sameFieldValue(a.childPacking, b.childPacking)
      && (!mosaicGroupRoom(a) || completeSubdivision(a.part))
      && (!mosaicGroupRoom(b) || completeSubdivision(b.part))
      && mosaicKeepsLabels(a, b)
      && sameTiles(a.children, b.children);
  });
}

function movedTiles(first: readonly MosaicTile[], next: readonly MosaicTile[]): boolean {
  return first.some((a, i) => {
    const b = next[i]!;
    return a.x !== b.x || a.y !== b.y || a.width !== b.width || a.height !== b.height || movedTiles(a.children, b.children);
  });
}

function moveTiles(first: readonly MosaicTile[], next: readonly MosaicTile[], blend: Blend): MosaicTile[] {
  return first.map((a, i) => {
    const b = next[i]!;
    return {
      ...a,
      x: blend(a.x, b.x), y: blend(a.y, b.y), width: blend(a.width, b.width), height: blend(a.height, b.height),
      children: moveTiles(a.children, b.children, blend),
    };
  });
}

function planMotion(first: BreakdownLayout, next: BreakdownLayout, from: BreakdownModel, to: BreakdownModel): DrawMotion | null {
  if (from.holder === null || from.holder !== to.holder
    || from.unprovenMembership || to.unprovenMembership
    || from.periodStart !== to.periodStart || from.periodLabel !== to.periodLabel || from.rootLabel !== to.rootLabel
    || !sameParts(from.parts, to.parts) || !from.parts.every(complete) || !to.parts.every(complete)) return null;
  if (first.items.length !== next.items.length || first.items.some((item, i) => {
    const end = next.items[i]!;
    return item.key !== end.key || item.depth !== end.depth || item.open !== end.open;
  })) return null;
  if (first.view === 'parts' && next.view === 'parts') return partsMotion(first, next);
  if (!from.total.known || !to.total.known || !Number.isFinite(from.total.value) || !Number.isFinite(to.total.value)) return null;
  if (first.view === 'ring' && next.view === 'ring') {
    if (first.openKey !== next.openKey || !sameSlices(first.innerSlices, next.innerSlices) || !sameSlices(first.outerSlices, next.outerSlices)
      || !ringKeepsLabels(first, next)
      || !first.innerSlices.every(slice => completeSubdivision(slice.part))
      || !next.innerSlices.every(slice => completeSubdivision(slice.part))) return null;
    if (!movedSlices(first.innerSlices, next.innerSlices) && !movedSlices(first.outerSlices, next.outerSlices)) return () => false;
    return blend => ({
      ...first, innerSlices: moveSlices(first.innerSlices, next.innerSlices, blend), outerSlices: moveSlices(first.outerSlices, next.outerSlices, blend),
    });
  }
  if (first.view === 'mosaic' && next.view === 'mosaic') {
    if (!sameFieldValue(first.packing, next.packing) || !sameTiles(first.tiles, next.tiles)) return null;
    if (!movedTiles(first.tiles, next.tiles)) return () => false;
    return blend => ({ ...first, tiles: moveTiles(first.tiles, next.tiles, blend) });
  }
  return null;
}

const plans = new WeakMap<BreakdownLayout, WeakMap<BreakdownLayout, DrawMotion | null>>();

export function moveBreakdown(
  from: BreakdownModel, to: BreakdownModel, first: BreakdownLayout, next: BreakdownLayout, fraction: number, scrollTop: number,
): BreakdownLayout | false | null {
  let pairs = plans.get(first);
  if (!pairs) plans.set(first, pairs = new WeakMap());
  let plan = pairs.get(next);
  if (plan === undefined) {
    plan = planMotion(first, next, from, to);
    pairs.set(next, plan);
  }
  return plan ? plan((a, b) => a + (b - a) * fraction, scrollTop) : null;
}
