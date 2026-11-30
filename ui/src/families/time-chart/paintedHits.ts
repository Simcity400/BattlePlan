const CELL = 9;
export const PAINTED_REACH = 9;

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

function heldHour(hour: number, step: boolean, first: number, last: number): number {
  return Math.max(Math.min(first, last), Math.min(Math.max(first, last), step ? Math.floor(hour) : Math.round(hour)));
}

export interface PaintedTarget {
  readonly index: number;
  readonly hour: number;
}

type Grid = Map<number, number[]>;

function cellKey(cx: number, cy: number): number {
  return (cx + 4096) * 16384 + cy + 8192;
}

function addCells(grid: Grid, item: number, x0: number, y0: number, x1: number, y1: number): void {
  for (let cx = Math.floor(Math.min(x0, x1) / CELL); cx <= Math.floor(Math.max(x0, x1) / CELL); cx++) {
    for (let cy = Math.floor(Math.min(y0, y1) / CELL); cy <= Math.floor(Math.max(y0, y1) / CELL); cy++) {
      const key = cellKey(cx, cy);
      const cell = grid.get(key);
      if (!cell) grid.set(key, [item]);
      else if (cell.at(-1) !== item) cell.push(item);
    }
  }
}

function projection(px: number, py: number, x0: number, y0: number, x1: number, y1: number): number {
  const dx = x1 - x0;
  const dy = y1 - y0;
  const length = dx * dx + dy * dy;
  return length > 0 ? Math.max(0, Math.min(1, ((px - x0) * dx + (py - y0) * dy) / length)) : 0;
}

function segmentDistance(px: number, py: number, stroke: PaintedStroke): number {
  const along = projection(px, py, stroke.x0, stroke.y0, stroke.x1, stroke.y1);
  return Math.hypot(px - (stroke.x0 + along * (stroke.x1 - stroke.x0)), py - (stroke.y0 + along * (stroke.y1 - stroke.y0)));
}

export class PaintedHits {
  readonly strokes: PaintedStroke[] = [];
  readonly bands: PaintedBand[] = [];
  examined = 0;
  private strokeGrid: Grid | null = null;
  private bandGrid: Grid | null = null;
  private lastLine: { readonly px: number; readonly py: number; readonly target: PaintedTarget | null } | null = null;
  private lastBand: { readonly px: number; readonly py: number; readonly target: PaintedTarget | null } | null = null;

  readonly left: number;
  readonly right: number;

  constructor(left: number, right: number) {
    this.left = left;
    this.right = right;
  }

  get indexed(): boolean {
    return this.strokeGrid !== null || this.bandGrid !== null;
  }

  stroke(series: number, step: boolean, x0: number, y0: number, hour0: number, x1: number, y1: number, hour1: number): void {
    if (Math.max(x0, x1) < this.left || Math.min(x0, x1) > this.right) return;
    const clip = (x: number) => Math.max(this.left, Math.min(this.right, x));
    const at = (x: number, y: number) => x1 === x0 || clip(x) === x ? y : y0 + (clip(x) - x0) / (x1 - x0) * (y1 - y0);
    this.strokes.push({ x0: clip(x0), y0: at(x0, y0), x1: clip(x1), y1: at(x1, y1), from: [x0, y0], to: [x1, y1], hour0, hour1, series, step });
  }

  ribbon(band: number, step: boolean, x0: number, top0: number, bottom0: number, hour0: number, x1: number, top1: number, bottom1: number, hour1: number): void {
    if (x1 < this.left || x0 > this.right || x1 < x0) return;
    this.bands.push({ x0, x1, top0, top1, bottom0, bottom1, hour0, hour1, band, step });
  }

  nearestStroke(px: number, py: number, hour: number): PaintedTarget | null {
    if (this.lastLine?.px === px && this.lastLine.py === py) {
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
          addCells(grid, i, stroke.x0 + a * (stroke.x1 - stroke.x0), stroke.y0 + a * (stroke.y1 - stroke.y0),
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
          const dist = segmentDistance(px, py, this.strokes[index]!);
          if (dist <= PAINTED_REACH && (!best || dist < best.dist || (dist === best.dist && index > best.index))) best = { index, dist };
        }
      }
    }
    this.examined = seen.size;
    let target: PaintedTarget | null = null;
    if (best) {
      const stroke = this.strokes[best.index]!;
      const along = projection(px, py, stroke.from[0], stroke.from[1], stroke.to[0], stroke.to[1]);
      target = { index: stroke.series, hour: stroke.from[1] === stroke.to[1] ? heldHour(hour, stroke.step, stroke.hour0, stroke.hour1)
        : stroke.step || along <= .5 ? stroke.hour0 : stroke.hour1 };
    }
    this.lastLine = { px, py, target };
    return target;
  }

  topBand(px: number, py: number, hour: number): PaintedTarget | null {
    if (this.lastBand?.px === px && this.lastBand.py === py) {
      this.examined = 0;
      return this.lastBand.target;
    }
    if (!this.bandGrid) {
      const grid: Grid = new Map();
      this.bands.forEach((band, i) => addCells(grid, i, band.x0, Math.min(band.top0, band.top1, band.bottom0, band.bottom1),
        band.x1, Math.max(band.top0, band.top1, band.bottom0, band.bottom1)));
      this.bandGrid = grid;
    }
    const cell = this.bandGrid.get(cellKey(Math.floor(px / CELL), Math.floor(py / CELL))) ?? [];
    this.examined = cell.length;
    let target: PaintedTarget | null = null;
    for (let k = cell.length - 1; k >= 0; k--) {
      const band = this.bands[cell[k]!]!;
      if (px < band.x0 || px > band.x1) continue;
      const along = band.x1 > band.x0 ? (px - band.x0) / (band.x1 - band.x0) : 0;
      const top = band.top0 + along * (band.top1 - band.top0);
      const bottom = band.bottom0 + along * (band.bottom1 - band.bottom0);
      if (py < Math.min(top, bottom) || py > Math.max(top, bottom)) continue;
      const flat = band.top0 === band.top1 && band.bottom0 === band.bottom1;
      target = { index: band.band, hour: flat ? heldHour(hour, band.step, band.hour0, band.hour1) : along <= .5 ? band.hour0 : band.hour1 };
      break;
    }
    this.lastBand = { px, py, target };
    return target;
  }
}

const painted = new WeakMap<object, PaintedHits>();

export function beginPaintedHits(frame: object, left: number, right: number): PaintedHits {
  const hits = new PaintedHits(left, right);
  painted.set(frame, hits);
  return hits;
}

export function paintedHitsOf(frame: object): PaintedHits | undefined {
  return painted.get(frame);
}
