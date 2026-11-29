import { SAME, type Entry } from '../dashboard/follow/page.ts';
import type { Picture } from '../dashboard/follow/facts.ts';

export interface VersionReport {
  readonly entries: readonly (readonly [widget: number, entry: number, version: string])[];
  readonly direct: readonly (readonly [widget: number, version: string | null])[];
}

export interface ShownPicture {
  readonly pictures: readonly Picture<unknown>[];
  readonly binding?: number;
  readonly supply?: number;
  readonly mode?: Entry['mode'];
  readonly reason?: string;
}

export interface ShownPlayback {
  readonly draw: { readonly kind: 'exact' | 'interpolated' };
  readonly pictures: readonly Picture<unknown>[];
  readonly next: readonly Picture<unknown>[] | null;
  readonly position: number;
  readonly binding?: number;
  readonly supply?: number;
}

export type ShownSource = ShownPicture | ShownPlayback | null;

export interface DrawnWidget { readonly binding: number; readonly supply: number; readonly installed?: Readonly<Record<string, string>> }

export interface VersionLookups {
  sent(entry: number): ShownPicture | undefined;
  widget(widget: number): DrawnWidget | undefined;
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

export function pictureVersion(drawn: Pick<DrawnWidget, 'binding' | 'supply'>, source: ShownPicture | ShownPlayback): string {
  if ('mode' in source && source.mode !== undefined && source.mode !== 'picture') return `${source.mode}:${source.reason ?? ''}`;
  const exact = `${source.binding ?? drawn.binding}|${source.supply ?? drawn.supply}|${pictureKey(source.pictures)}`;
  const moving = 'draw' in source && source.draw.kind === 'interpolated' && source.next;
  return moving ? `moving:${versionHash(`${exact}>${pictureKey(source.next!)}@${source.position}`)}` : `picture:${versionHash(exact)}`;
}

const KEPT_CONTENTS = 16;

const contents = (content: Readonly<Record<string, string>>) => Object.keys(content).filter(key => key !== 'hour').sort()
  .map(key => `${key}=${content[key]}`).join('|');

const unchanged = (entry: Entry) => entry.mode === 'picture' && !entry.repainted
  && entry.surfaces.every(part => part === SAME) && Object.values(entry.fields).every(value => value === SAME);

export class VisibleVersions {
  private readonly shown = new Map<number, ShownSource>();
  private presented: (readonly Entry[])[] = [];
  private readonly kept = new Map<number, Map<string, string>>();
  private readonly reported = new Map<number, string>();
  private readonly post: (report: VersionReport) => void;

  constructor(post: (report: VersionReport) => void) { this.post = post; }

  show(widget: number, source: ShownSource) { this.shown.set(widget, source); }

  present(entries: readonly Entry[]) { this.presented.push(entries); }

  forget(widget: number) { this.kept.delete(widget); }

  report(lookups: VersionLookups) {
    const entries: [number, number, string][] = [];
    const batches = this.presented;
    this.presented = [];
    for (const batch of batches) for (const entry of batch) {
      if (entry.mode !== 'picture') { entries.push([entry.widget, entry.id, `${entry.mode}:${entry.reason ?? ''}`]); continue; }
      const sent = lookups.sent(entry.id), key = contents(entry.content), drawn = lookups.widget(entry.widget);
      let kept = this.kept.get(entry.widget);
      const held = unchanged(entry) ? kept?.get(key) : undefined;
      const version = held ?? (sent && drawn ? pictureVersion({ binding: entry.binding, supply: drawn.supply }, sent) : undefined);
      if (version === undefined) continue;
      if (!kept) this.kept.set(entry.widget, kept = new Map());
      kept.delete(key);
      kept.set(key, version);
      const installed = drawn?.installed && contents(drawn.installed);
      for (const old of kept.keys()) {
        if (kept.size <= KEPT_CONTENTS) break;
        if (old !== installed && old !== key) kept.delete(old);
      }
      entries.push([entry.widget, entry.id, version]);
    }
    const direct: [number, string | null][] = [];
    for (const [widget, source] of this.shown) {
      const drawn = lookups.widget(widget);
      if (drawn === undefined) continue;
      const version = source === null ? EMPTY_VERSION : pictureVersion(drawn, source);
      if (this.reported.get(widget) === version) continue;
      this.reported.set(widget, version);
      direct.push([widget, version]);
    }
    this.shown.clear();
    for (const widget of this.reported.keys()) {
      if (lookups.widget(widget) !== undefined && lookups.direct(widget)) continue;
      this.reported.delete(widget);
      direct.push([widget, null]);
    }
    if (entries.length || direct.length) this.post({ entries, direct });
  }
}
