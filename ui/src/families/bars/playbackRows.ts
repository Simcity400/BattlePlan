import { visibleBarsRange, type BarsLayout } from './layout.ts';

const VISIBLE_ROW_MULTIPLE = 3;

export interface PaintedBarsRow {
  readonly index: number;
  readonly top: number;
}

interface Crossing {
  readonly index: number;
  readonly from: number;
  readonly delta: number;
  readonly enters: number;
  readonly leaves: number;
}

interface CrossingTree {
  readonly center: number;
  readonly entering: readonly Crossing[];
  readonly leaving: readonly Crossing[];
  readonly before: CrossingTree | null;
  readonly after: CrossingTree | null;
}

function crossingTree(rows: readonly Crossing[]): CrossingTree | null {
  if (!rows.length) return null;
  const middle = rows[rows.length >>> 1]!;
  const center = (middle.enters + middle.leaves) / 2;
  const before: Crossing[] = [];
  const after: Crossing[] = [];
  const crossing: Crossing[] = [];
  for (const row of rows) {
    if (row.leaves <= center) before.push(row);
    else if (row.enters >= center) after.push(row);
    else crossing.push(row);
  }
  return {
    center,
    entering: crossing.slice().sort((a, b) => a.enters - b.enters),
    leaving: crossing.sort((a, b) => b.leaves - a.leaves),
    before: crossingTree(before),
    after: crossingTree(after),
  };
}

export function barsPlaybackWindow(layout: BarsLayout, next: BarsLayout, indices: readonly number[], scrollTop: number) {
  const rows: Crossing[] = [];
  const edges: { time: number; change: number }[] = [];
  const bottom = scrollTop + layout.bodyHeight;
  for (const [index, toIndex] of indices.entries()) {
    const from = layout.rowTops[index]!;
    const to = next.rowTops[toIndex]!;
    const height = layout.rowHeights[index]!;
    const delta = to - from;
    if (Math.min(from, to) >= bottom || Math.max(from, to) + height <= scrollTop) continue;
    const enterFromTop = (scrollTop - height - from) / delta;
    const enterFromBottom = (bottom - from) / delta;
    const enters = delta === 0 ? -1 : Math.max(-1, Math.min(enterFromTop, enterFromBottom));
    const leaves = delta === 0 ? 2 : Math.min(2, Math.max(enterFromTop, enterFromBottom));
    if (enters >= leaves) continue;
    rows.push({ index, from, delta, enters, leaves });
    edges.push({ time: Math.max(0, enters), change: 1 }, { time: Math.min(1, leaves), change: -1 });
  }
  const { first, last } = visibleBarsRange(layout, scrollTop, 0);
  const limit = VISIBLE_ROW_MULTIPLE * Math.max(1, last - first);
  let count = 0;
  for (const { change } of edges.sort((a, b) => a.time - b.time || a.change - b.change)) {
    count += change;
    if (count > limit) return null;
  }
  const tree = crossingTree(rows.sort((a, b) => a.enters + a.leaves - b.enters - b.leaves));
  return (fraction: number): PaintedBarsRow[] => {
    const visible: PaintedBarsRow[] = [];
    for (let node = tree; node;) {
      const earlier = fraction <= node.center;
      for (const row of earlier ? node.entering : node.leaving) {
        if (earlier ? row.enters >= fraction : row.leaves <= fraction) break;
        const top = row.from + row.delta * fraction;
        if (top < bottom && top + layout.rowHeights[row.index]! > scrollTop) visible.push({ index: row.index, top });
      }
      if (fraction === node.center) break;
      node = earlier ? node.before : node.after;
    }
    return visible.sort((a, b) => a.index - b.index);
  };
}
