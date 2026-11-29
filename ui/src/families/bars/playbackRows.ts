import type { BarsLayout } from './layout.ts';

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
    if (row.leaves < center) before.push(row);
    else if (row.enters > center) after.push(row);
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
  const bottom = scrollTop + layout.bodyHeight;
  for (const [index, toIndex] of indices.entries()) {
    const from = layout.rowTops[index]!;
    const to = next.rowTops[toIndex]!;
    const height = layout.rowHeights[index]!;
    const delta = to - from;
    if (Math.min(from, to) >= bottom || Math.max(from, to) + height <= scrollTop) continue;
    const enterFromTop = (scrollTop - height - from) / delta;
    const enterFromBottom = (bottom - from) / delta;
    rows.push({
      index, from, delta,
      enters: delta === 0 ? 0 : Math.max(0, Math.min(enterFromTop, enterFromBottom)),
      leaves: delta === 0 ? 1 : Math.min(1, Math.max(enterFromTop, enterFromBottom)),
    });
  }
  const tree = crossingTree(rows.sort((a, b) => a.enters + a.leaves - b.enters - b.leaves));
  return (fraction: number): PaintedBarsRow[] => {
    const visible: PaintedBarsRow[] = [];
    for (let node = tree; node;) {
      const earlier = fraction <= node.center;
      for (const row of earlier ? node.entering : node.leaving) {
        if (earlier ? row.enters > fraction : row.leaves < fraction) break;
        const top = row.from + row.delta * fraction;
        if (top < bottom && top + layout.rowHeights[row.index]! > scrollTop) visible.push({ index: row.index, top });
      }
      node = earlier ? node.before : node.after;
    }
    return visible.sort((a, b) => a.index - b.index);
  };
}
