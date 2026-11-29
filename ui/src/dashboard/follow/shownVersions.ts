import type { VersionReport } from '../../draw/visibleVersions.ts';
import type { WidgetView } from './page.ts';

export type VersionRoute = 'page' | 'worker' | 'pinned';
export interface VersionRecord {
  at: number; widget: string; placement: number; generation: number; route?: VersionRoute; version: string | null; lost?: true;
}
export interface VersionPlacement { id: number; widget: string }

type Capture = { at: number; widget: string; route: VersionRoute; version?: string; entry?: number; dim: string } | { at: number; gone: true } | { restart: true };

export const MAX_PENDING_FRAMES = 240;
export const MAX_UNADOPTED_ENTRIES = 64;

export class ShownVersions {
  private readonly entries = new Map<number, Map<number, string>>();
  private readonly direct = new Map<number, string>();
  private readonly shown = new Map<number, { widget: string; version: string }>();
  private readonly pending = new Map<number, Capture[]>();
  private readonly installed = new Map<number, number>();
  private readonly generation: number;
  private readonly emit: (record: VersionRecord) => void;

  constructor(generation: number, emit: (record: VersionRecord) => void) {
    this.generation = generation;
    this.emit = emit;
  }

  take(report: VersionReport, mounted: (placement: number) => boolean) {
    for (const [widget, entry, version] of report.entries) {
      if (!mounted(widget)) continue;
      let held = this.entries.get(widget);
      if (!held) this.entries.set(widget, held = new Map());
      held.set(entry, version);
      if (held.size > MAX_UNADOPTED_ENTRIES) this.retire(widget, held);
    }
    for (const [widget, version] of report.direct) {
      if (version === null || !mounted(widget)) this.direct.delete(widget);
      else this.direct.set(widget, version);
    }
    this.drain();
  }

  forget(placement: number) {
    this.entries.delete(placement);
    this.direct.delete(placement);
    this.installed.delete(placement);
  }

  restart() {
    this.shown.clear();
    for (const queued of this.pending.values()) queued.push({ restart: true });
  }

  finish() {
    this.drain();
    for (const [id, queued] of this.pending) this.lose(id, queued);
    this.pending.clear();
  }

  private retire(id: number, held: Map<number, string>) {
    const kept = new Set(this.referenced(id));
    const installed = this.installed.get(id);
    if (installed !== undefined) kept.add(installed);
    for (const entry of held.keys()) {
      if (held.size <= MAX_UNADOPTED_ENTRIES) break;
      if (!kept.has(entry)) held.delete(entry);
    }
  }

  private referenced(id: number): number[] {
    return (this.pending.get(id) ?? []).flatMap(capture => 'entry' in capture && capture.entry !== undefined ? [capture.entry] : []);
  }

  private lose(id: number, queued: readonly Capture[]) {
    const first = queued.find(capture => 'at' in capture);
    if (!first || !('at' in first)) return;
    this.emit({ at: first.at, widget: 'widget' in first ? first.widget : this.shown.get(id)?.widget ?? '', placement: id, generation: this.generation, version: null, lost: true });
    this.shown.delete(id);
  }

  capture(at: number, placements: Iterable<VersionPlacement>, view: (id: number) => WidgetView | null, pinned: (id: number) => string | undefined) {
    const seen = new Set<number>();
    for (const { id, widget } of placements) {
      const shown = view(id);
      if (!shown) continue;
      seen.add(id);
      const held = this.entries.get(id);
      if (shown.id !== undefined) this.installed.set(id, shown.id);
      if (held && shown.id !== undefined) {
        const floor = Math.min(shown.id, ...this.referenced(id));
        for (const entry of held.keys()) if (entry < floor) held.delete(entry);
      }
      const answered = pinned(id), dim = shown.dim ? '|dim' : '';
      const direct = this.direct.get(id);
      this.queue(id, answered !== undefined ? { at, widget, route: 'pinned', version: answered, dim: '' }
        : shown.mode !== 'picture' ? { at, widget, route: 'page', version: `${shown.mode}:${shown.reason ?? ''}`, dim: '' }
        : direct !== undefined ? { at, widget, route: 'worker', version: direct, dim }
        : { at, widget, route: 'page', ...shown.id !== undefined ? { entry: shown.id } : { version: 'picture:' }, dim });
    }
    for (const id of new Set([...this.shown.keys(), ...this.pending.keys()])) if (!seen.has(id)) this.queue(id, { at, gone: true });
    this.drain();
  }

  private queue(id: number, capture: Capture) {
    let queued = this.pending.get(id);
    if (!queued) this.pending.set(id, queued = []);
    queued.push(capture);
  }

  private drain() {
    for (const [id, queued] of this.pending) {
      while (queued.length) {
        const capture = queued[0]!;
        if ('restart' in capture) {
          this.shown.delete(id);
        } else if ('gone' in capture) {
          const shown = this.shown.get(id);
          if (shown) this.emit({ at: capture.at, widget: shown.widget, placement: id, generation: this.generation, version: null });
          this.shown.delete(id);
        } else {
          const version = capture.version ?? (capture.entry === undefined ? undefined : this.entries.get(id)?.get(capture.entry));
          if (version === undefined) break;
          const visible = version + capture.dim;
          if (this.shown.get(id)?.version !== visible) {
            this.shown.set(id, { widget: capture.widget, version: visible });
            this.emit({ at: capture.at, widget: capture.widget, placement: id, generation: this.generation, route: capture.route, version: visible });
          }
        }
        queued.shift();
      }
      if (queued.length > MAX_PENDING_FRAMES) {
        this.lose(id, queued);
        queued.length = 0;
      }
      if (!queued.length) this.pending.delete(id);
    }
  }
}
