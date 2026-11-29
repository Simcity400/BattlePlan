const VISIBLE_ROW_MULTIPLE = 3;

export interface PaintedPlaybackRow {
  readonly index: number;
  readonly top: number;
}

interface Crossing {
  readonly index: number;
  readonly from: number;
  readonly delta: number;
  readonly height: number;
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

export function playbackRowWindow(
  rowCount: number,
  geometry: (index: number) => { from: number; to: number; height: number },
  scrollTop: number,
  viewportHeight: number,
  stillCount: number,
) {
  const rows: Crossing[] = [];
  const edges: { time: number; change: number }[] = [];
  const bottom = scrollTop + viewportHeight;
  for (let index = 0; index < rowCount; index++) {
    const { from, to, height } = geometry(index);
    const delta = to - from;
    if (Math.min(from, to) >= bottom || Math.max(from, to) + height <= scrollTop) continue;
    const enterFromTop = (scrollTop - height - from) / delta;
    const enterFromBottom = (bottom - from) / delta;
    const enters = delta === 0 ? -1 : Math.max(-1, Math.min(enterFromTop, enterFromBottom));
    const leaves = delta === 0 ? 2 : Math.min(2, Math.max(enterFromTop, enterFromBottom));
    if (enters >= leaves) continue;
    rows.push({ index, from, delta, height, enters, leaves });
    edges.push({ time: Math.max(0, enters), change: 1 }, { time: Math.min(1, leaves), change: -1 });
  }
  const limit = VISIBLE_ROW_MULTIPLE * Math.max(1, stillCount);
  let count = 0;
  for (const { change } of edges.sort((a, b) => a.time - b.time || a.change - b.change)) {
    count += change;
    if (count > limit) return null;
  }
  const tree = crossingTree(rows.sort((a, b) => a.enters + a.leaves - b.enters - b.leaves));
  return (fraction: number): PaintedPlaybackRow[] => {
    const visible: PaintedPlaybackRow[] = [];
    for (let node = tree; node;) {
      const earlier = fraction <= node.center;
      for (const row of earlier ? node.entering : node.leaving) {
        if (earlier ? row.enters >= fraction : row.leaves <= fraction) break;
        const top = row.from + row.delta * fraction;
        if (top < bottom && top + row.height > scrollTop) visible.push({ index: row.index, top });
      }
      if (fraction === node.center) break;
      node = earlier ? node.before : node.after;
    }
    return visible.sort((a, b) => a.index - b.index);
  };
}
