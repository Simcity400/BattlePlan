const CELL = 9;
export const PAINTED_REACH = 9;

export type PaintedMark = 'stroke' | 'dot';

interface PaintedStroke {
  readonly x0: number;
  readonly y0: number;
  readonly x1: number;
  readonly y1: number;
  readonly from: readonly [x: number, y: number];
  readonly to: readonly [x: number, y: number];
  readonly hour0: number;
  readonly hour1: number;
  readonly series: number;
  readonly step: boolean;
  readonly mark: PaintedMark;
}

interface PaintedBand {
  readonly x0: number;
  readonly x1: number;
  readonly top0: number;
  readonly top1: number;
  readonly bottom0: number;
  readonly bottom1: number;
  readonly hour0: number;
  readonly hour1: number;
  readonly band: number;
  readonly step: boolean;
}

export interface PaintedClip {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
}

export interface PaintedTarget {
  readonly index: number;
  readonly hour: number;
  readonly mark: PaintedMark;
}

type Grid = Map<number, number[]>;

function heldHour(hour: number, step: boolean, first: number, last: number): number {
  return Math.max(Math.min(first, last), Math.min(Math.max(first, last), step ? Math.floor(hour) : Math.round(hour)));
}

function cellKey(cx: number, cy: number): number {
  return (cx + 4096) * 16384 + cy + 8192;
}

function projection(px: number, py: number, x0: number, y0: number, x1: number, y1: number): number {
  const dx = x1 - x0;
  const dy = y1 - y0;
  const length = dx * dx + dy * dy;
  return length > 0 ? Math.max(0, Math.min(1, ((px - x0) * dx + (py - y0) * dy) / length)) : 0;
}

function clipSegment(clip: PaintedClip, x0: number, y0: number, x1: number, y1: number): readonly [number, number, number, number] | null {
  let enter = 0;
  let leave = 1;
  const dx = x1 - x0;
  const dy = y1 - y0;
  for (const [p, q] of [[-dx, x0 - clip.left], [dx, clip.right - x0], [-dy, y0 - clip.top], [dy, clip.bottom - y0]] as const) {
    if (p === 0) {
      if (q < 0) return null;
      continue;
    }
    const t = q / p;
    if (p < 0) enter = Math.max(enter, t);
    else leave = Math.min(leave, t);
    if (enter > leave) return null;
  }
  return [x0 + enter * dx, y0 + enter * dy, x0 + leave * dx, y0 + leave * dy];
}

export class PaintedHits {
  readonly strokes: PaintedStroke[] = [];
  readonly bands: PaintedBand[] = [];
  readonly clip: PaintedClip;
  examined = 0;
  entries = 0;
  private strokeGrid: Grid | null = null;
  private bandGrid: Grid | null = null;
  private lastLine: { readonly px: number; readonly py: number; readonly beyond: boolean; readonly target: PaintedTarget | null } | null = null;
  private lastBand: { readonly px: number; readonly py: number; readonly target: PaintedTarget | null } | null = null;

  constructor(clip: PaintedClip) {
    this.clip = clip;
  }

  get indexed(): boolean {
    return this.strokeGrid !== null || this.bandGrid !== null;
  }

  get lastStroke(): PaintedTarget | null {
    return this.lastLine?.target ?? null;
  }

  stroke(
    series: number, step: boolean, mark: PaintedMark,
    x0: number, y0: number, x1: number, y1: number,
    from: readonly [number, number], to: readonly [number, number], hour0: number, hour1: number,
  ): void {
    const clipped = mark === 'dot' ? [x0, y0, x1, y1] as const : clipSegment(this.clip, x0, y0, x1, y1);
    if (!clipped) return;
    this.strokes.push({ x0: clipped[0], y0: clipped[1], x1: clipped[2], y1: clipped[3], from, to, hour0, hour1, series, step, mark });
  }

  ribbon(band: number, step: boolean, x0: number, top0: number, bottom0: number, hour0: number, x1: number, top1: number, bottom1: number, hour1: number): void {
    if (top0 === bottom0 && top1 === bottom1) return;
    const left = Math.max(x0, this.clip.left);
    const right = Math.min(x1, this.clip.right);
    if (right < left || (step && right === left)) return;
    const at = (from: number, to: number, x: number) => x1 > x0 ? from + (x - x0) / (x1 - x0) * (to - from) : from;
    const piece = {
      x0: left, x1: right, top0: at(top0, top1, left), top1: at(top0, top1, right),
      bottom0: at(bottom0, bottom1, left), bottom1: at(bottom0, bottom1, right), hour0, hour1, band, step,
    };
    const low = Math.min(piece.top0, piece.top1, piece.bottom0, piece.bottom1);
    const high = Math.max(piece.top0, piece.top1, piece.bottom0, piece.bottom1);
    if (high < this.clip.top || low > this.clip.bottom) return;
    this.bands.push(piece);
  }

  private add(grid: Grid, item: number, x0: number, y0: number, x1: number, y1: number): void {
    const { left, top, right, bottom } = this.clip;
    const clampX = (x: number) => Math.max(left, Math.min(right, x));
    const clampY = (y: number) => Math.max(top, Math.min(bottom, y));
    for (let cx = Math.floor(clampX(Math.min(x0, x1)) / CELL); cx <= Math.floor(clampX(Math.max(x0, x1)) / CELL); cx++) {
      for (let cy = Math.floor(clampY(Math.min(y0, y1)) / CELL); cy <= Math.floor(clampY(Math.max(y0, y1)) / CELL); cy++) {
        const key = cellKey(cx, cy);
        const cell = grid.get(key);
        if (!cell) grid.set(key, [item]);
        else if (cell.at(-1) !== item) cell.push(item);
        else continue;
        this.entries++;
      }
    }
  }

  nearestStroke(px: number, py: number, hour: number, beyond: boolean): PaintedTarget | null {
    if (this.lastLine?.px === px && this.lastLine.py === py && this.lastLine.beyond === beyond) {
      this.examined = 0;
      return this.lastLine.target;
    }
    if (!this.strokeGrid) {
      const grid: Grid = new Map();
      this.strokes.forEach((stroke, i) => {
        const pieces = Math.max(1, Math.ceil(Math.hypot(stroke.x1 - stroke.x0, stroke.y1 - stroke.y0) / CELL));
        for (let k = 0; k < pieces; k++) {
          const a = k / pieces;
          const b = (k + 1) / pieces;
          this.add(grid, i, stroke.x0 + a * (stroke.x1 - stroke.x0), stroke.y0 + a * (stroke.y1 - stroke.y0),
            stroke.x0 + b * (stroke.x1 - stroke.x0), stroke.y0 + b * (stroke.y1 - stroke.y0));
        }
      });
      this.strokeGrid = grid;
    }
    const cx = Math.floor(px / CELL);
    const cy = Math.floor(py / CELL);
    const seen = new Set<number>();
    let best: { index: number; dist: number } | null = null;
    for (let dx = -1; dx <= 1; dx++) {
      for (let dy = -1; dy <= 1; dy++) {
        for (const index of this.strokeGrid.get(cellKey(cx + dx, cy + dy)) ?? []) {
          if (seen.has(index)) continue;
          seen.add(index);
          const stroke = this.strokes[index]!;
          const dist = beyond
            ? Math.min(Math.hypot(px - stroke.x0, py - stroke.y0), Math.hypot(px - stroke.x1, py - stroke.y1))
            : (() => {
              const along = projection(px, py, stroke.x0, stroke.y0, stroke.x1, stroke.y1);
              return Math.hypot(px - (stroke.x0 + along * (stroke.x1 - stroke.x0)), py - (stroke.y0 + along * (stroke.y1 - stroke.y0)));
            })();
          if (dist <= PAINTED_REACH && (!best || dist < best.dist || (dist === best.dist && index > best.index))) best = { index, dist };
        }
      }
    }
    this.examined = seen.size;
    let target: PaintedTarget | null = null;
    if (best) {
      const stroke = this.strokes[best.index]!;
      const along = projection(px, py, stroke.from[0], stroke.from[1], stroke.to[0], stroke.to[1]);
      target = {
        index: stroke.series, mark: stroke.mark,
        hour: stroke.from[1] === stroke.to[1] ? heldHour(hour, stroke.step, stroke.hour0, stroke.hour1) : along <= .5 ? stroke.hour0 : stroke.hour1,
      };
    }
    this.lastLine = { px, py, beyond, target };
    return target;
  }

  topBand(px: number, py: number, hour: number): PaintedTarget | null {
    if (this.lastBand?.px === px && this.lastBand.py === py) {
      this.examined = 0;
      return this.lastBand.target;
    }
    if (py < this.clip.top || py > this.clip.bottom || px < this.clip.left || px > this.clip.right) return null;
    if (!this.bandGrid) {
      const grid: Grid = new Map();
      this.bands.forEach((band, i) => this.add(grid, i, band.x0, Math.min(band.top0, band.top1, band.bottom0, band.bottom1),
        band.x1, Math.max(band.top0, band.top1, band.bottom0, band.bottom1)));
      this.bandGrid = grid;
    }
    const cell = this.bandGrid.get(cellKey(Math.floor(px / CELL), Math.floor(py / CELL))) ?? [];
    this.examined = cell.length;
    let target: PaintedTarget | null = null;
    for (let k = cell.length - 1; k >= 0; k--) {
      const band = this.bands[cell[k]!]!;
      if (px < band.x0 || px > band.x1 || (band.step && px === band.x1)) continue;
      const along = band.x1 > band.x0 ? (px - band.x0) / (band.x1 - band.x0) : 0;
      const top = band.top0 + along * (band.top1 - band.top0);
      const bottom = band.bottom0 + along * (band.bottom1 - band.bottom0);
      if (py < Math.min(top, bottom) || py > Math.max(top, bottom)) continue;
      const flat = band.top0 === band.top1 && band.bottom0 === band.bottom1;
      target = { index: band.band, mark: 'stroke', hour: flat ? heldHour(hour, band.step, band.hour0, band.hour1) : along <= .5 ? band.hour0 : band.hour1 };
      break;
    }
    this.lastBand = { px, py, target };
    return target;
  }
}

const painted = new WeakMap<object, PaintedHits>();

export function beginPaintedHits(frame: object, clip: PaintedClip): PaintedHits {
  const hits = new PaintedHits(clip);
  painted.set(frame, hits);
  return hits;
}

export function paintedHitsOf(frame: object): PaintedHits | undefined {
  return painted.get(frame);
}
