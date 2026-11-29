import { SAME, type Entry } from '../dashboard/follow/page.ts';
import type { Picture } from '../dashboard/follow/facts.ts';

export interface VersionReport {
  readonly entries: readonly (readonly [widget: number, entry: number, version: string])[];
  readonly direct: readonly (readonly [widget: number, version: string | null])[];
}

export interface ShownPicture {
  readonly pictures: readonly Picture<unknown>[];
  readonly binding?: number;
  readonly mode?: Entry['mode'];
  readonly reason?: string;
}

export interface ShownPlayback {
  readonly draw: { readonly kind: 'exact' | 'interpolated' };
  readonly pictures: readonly Picture<unknown>[];
  readonly next: readonly Picture<unknown>[] | null;
  readonly position: number;
}

export type ShownSource = ShownPicture | ShownPlayback | null;

export interface VersionLookups {
  sent(entry: number): ShownPicture | undefined;
  binding(widget: number): number | undefined;
  direct(widget: number): boolean;
}

export const EMPTY_VERSION = 'empty';

const pictureKey = (pictures: readonly Picture<unknown>[]) =>
  pictures.map(picture => picture.parts.map(part => part.version).join('.')).join('/');

export function versionHash(text: string): string {
  let a = 0xdeadbeef, b = 0x41c6ce57;
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    a = Math.imul(a ^ code, 2654435761);
    b = Math.imul(b ^ code, 1597334677);
  }
  a = Math.imul(a ^ (a >>> 16), 2246822507) ^ Math.imul(b ^ (b >>> 13), 3266489909);
  b = Math.imul(b ^ (b >>> 16), 2246822507) ^ Math.imul(a ^ (a >>> 13), 3266489909);
  return (4294967296 * (2097151 & b) + (a >>> 0)).toString(36);
}

export function pictureVersion(binding: number, source: ShownPicture | ShownPlayback): string {
  if ('mode' in source && source.mode !== undefined && source.mode !== 'picture') return `${source.mode}:${source.reason ?? ''}`;
  const exact = `${'binding' in source && source.binding !== undefined ? source.binding : binding}|${pictureKey(source.pictures)}`;
  const moving = 'draw' in source && source.draw.kind === 'interpolated' && source.next;
  return moving ? `moving:${versionHash(`${exact}>${pictureKey(source.next!)}@${source.position}`)}` : `picture:${versionHash(exact)}`;
}

const unchanged = (entry: Entry) => entry.mode === 'picture' && !entry.repainted
  && entry.surfaces.every(part => part === SAME) && Object.values(entry.fields).every(value => value === SAME);

export class VisibleVersions {
  private readonly shown = new Map<number, ShownSource>();
  private presented: (readonly Entry[])[] = [];
  private readonly lastEntry = new Map<number, string>();
  private readonly reported = new Map<number, string>();
  private readonly post: (report: VersionReport) => void;

  constructor(post: (report: VersionReport) => void) { this.post = post; }

  show(widget: number, source: ShownSource) { this.shown.set(widget, source); }

  present(entries: readonly Entry[]) { this.presented.push(entries); }

  forget(widget: number) { this.lastEntry.delete(widget); }

  report(lookups: VersionLookups) {
    const entries: [number, number, string][] = [];
    const batches = this.presented;
    this.presented = [];
    for (const batch of batches) for (const entry of batch) {
      const sent = lookups.sent(entry.id);
      const held = this.lastEntry.get(entry.widget);
      const version = entry.mode !== 'picture' ? `${entry.mode}:${entry.reason ?? ''}`
        : held !== undefined && unchanged(entry) ? held
        : sent ? pictureVersion(entry.binding, sent) : undefined;
      if (version === undefined) continue;
      this.lastEntry.set(entry.widget, version);
      entries.push([entry.widget, entry.id, version]);
    }
    const direct: [number, string | null][] = [];
    for (const [widget, source] of this.shown) {
      const binding = lookups.binding(widget);
      if (binding === undefined) continue;
      const version = source === null ? EMPTY_VERSION : pictureVersion(binding, source);
      if (this.reported.get(widget) === version) continue;
      this.reported.set(widget, version);
      direct.push([widget, version]);
    }
    this.shown.clear();
    for (const widget of this.reported.keys()) {
      if (lookups.binding(widget) !== undefined && lookups.direct(widget)) continue;
      this.reported.delete(widget);
      direct.push([widget, null]);
    }
    if (entries.length || direct.length) this.post({ entries, direct });
  }
}
