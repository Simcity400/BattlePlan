import { sameFieldValue } from '../laneRuntime.ts';
import type { FlowModel } from './model.ts';
import type { FlowLayout, FlowNodeBox, FlowRibbonBox, FlowRibbonEdges } from './painter.ts';

type Pair<T> = readonly [T, T];
interface VisiblePair {
  readonly top: number;
  readonly bottom: number;
  readonly nodes: readonly Pair<FlowNodeBox>[];
  readonly ribbons: readonly Pair<FlowRibbonBox>[];
}

const pairs = new WeakMap<FlowLayout, WeakMap<FlowLayout, VisiblePair | null>>();

const reading = (value: number | null) => value !== null && Number.isFinite(value) && value >= 0;

function compatible(current: FlowModel, next: FlowModel, from: FlowLayout, to: FlowLayout): boolean {
  if (current.incomplete || next.incomplete || current.mode !== next.mode || from.bodyTop !== to.bodyTop || from.height !== to.height
    || from.legendHeight !== to.legendHeight || current.notRecordedKey !== next.notRecordedKey
    || current.leftHeader !== next.leftHeader || current.rightHeader !== next.rightHeader || current.unitNote !== next.unitNote
    || from.nodes.length !== to.nodes.length || from.ribbons.length !== to.ribbons.length
    || (from.legendHeight > 0 && !sameFieldValue(current.parts, next.parts))) return false;
  return from.nodes.every(({ node: a }, index) => {
    const { node: b } = to.nodes[index]!;
    const proven = a.others === undefined ? a.holder !== undefined && a.holder === b.holder : a.membership !== undefined && a.membership === b.membership;
    return a.key === b.key && proven && a.tag === b.tag && reading(a.numeric) && reading(b.numeric);
  }) && from.ribbons.every(({ ribbon: a }, index) => {
    const { ribbon: b } = to.ribbons[index]!;
    return a.key === b.key && !a.missing && !b.missing && reading(a.numeric) && reading(b.numeric)
      && a.bands.length === b.bands.length && a.bands.every((band, at) => {
        const other = b.bands[at]!;
        const part = current.parts[band.part];
        const nextPart = next.parts[other.part];
        return part?.key === nextPart?.key && (part?.ordinal ?? band.part) === (nextPart?.ordinal ?? other.part)
          && reading(band.numeric) && reading(other.numeric);
      });
  });
}

function visiblePair(current: FlowModel, next: FlowModel, from: FlowLayout, to: FlowLayout, top: number, bottom: number): VisiblePair | null {
  let ends = pairs.get(from);
  if (!ends) pairs.set(from, ends = new WeakMap());
  const held = ends.get(to);
  if (held === null || (held?.top === top && held.bottom === bottom)) return held;
  if (!held && !compatible(current, next, from, to)) {
    ends.set(to, null);
    return null;
  }
  const nodes: Pair<FlowNodeBox>[] = [];
  const ribbons: Pair<FlowRibbonBox>[] = [];
  for (const [i, a] of from.nodes.entries()) {
    const b = to.nodes[i]!;
    if (Math.min(a.slotTop, b.slotTop) <= bottom && Math.max(a.slotTop + a.slotHeight, b.slotTop + b.slotHeight) >= top) nodes.push([a, b]);
  }
  for (const [i, a] of from.ribbons.entries()) {
    const b = to.ribbons[i]!;
    if (Math.min(a.a0, a.b0, b.a0, b.b0) <= bottom && Math.max(a.a1, a.b1, b.a1, b.b1) >= top) ribbons.push([a, b]);
  }
  const pair = { top, bottom, nodes, ribbons };
  ends.set(to, pair);
  return pair;
}

export function movingFlow(
  current: FlowModel, next: FlowModel, from: FlowLayout, to: FlowLayout,
  fraction: number, scrollTop: number, height: number,
): FlowLayout | false | null {
  const pair = visiblePair(current, next, from, to, scrollTop - 8, scrollTop + height + 8);
  if (!pair) return null;
  let changed = false;
  const blend = (a: number, b: number) => {
    changed ||= a !== b;
    return a + (b - a) * fraction;
  };
  const edges = (a: FlowRibbonEdges, b: FlowRibbonEdges): FlowRibbonEdges => ({
    a0: blend(a.a0, b.a0), a1: blend(a.a1, b.a1), b0: blend(a.b0, b.b0), b1: blend(a.b1, b.b1),
  });
  const nodes = pair.nodes.map(([a, b]) => ({
    ...a, y: blend(a.y, b.y), height: blend(a.height, b.height),
    slotTop: blend(a.slotTop, b.slotTop), slotHeight: blend(a.slotHeight, b.slotHeight),
  }));
  const ribbons = pair.ribbons.map(([a, b]) => ({
    ...a, ...edges(a, b),
    bands: a.bands.map((band, i) => ({ ...band, ...edges(band, b.bands[i]!), visible: band.visible || b.bands[i]!.visible })),
  }));
  return changed ? { ...from, nodes, ribbons } : false;
}
