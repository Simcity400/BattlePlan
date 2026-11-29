import type { VersionReport } from '../../draw/visibleVersions.ts';
import type { WidgetView } from './page.ts';

export type VersionRoute = 'page' | 'worker' | 'pinned';
export interface PlacementVersion { widget: string; placement: number; route: VersionRoute; version: string | undefined }
export interface VersionPlacement { id: number; widget: string }

export class ShownVersions {
  private readonly entries = new Map<number, Map<number, string>>();
  private readonly direct = new Map<number, string>();

  take(report: VersionReport) {
    for (const [widget, entry, version] of report.entries) {
      let held = this.entries.get(widget);
      if (!held) this.entries.set(widget, held = new Map());
      held.set(entry, version);
    }
    for (const [widget, version] of report.direct) {
      if (version === null) this.direct.delete(widget);
      else this.direct.set(widget, version);
    }
  }

  forget(placement: number) {
    this.entries.delete(placement);
    this.direct.delete(placement);
  }

  sample(placements: Iterable<VersionPlacement>, view: (id: number) => WidgetView | null,
    pinned: (id: number) => string | undefined): PlacementVersion[] {
    const out: PlacementVersion[] = [];
    for (const { id, widget } of placements) {
      const answered = pinned(id);
      if (answered !== undefined) { out.push({ widget, placement: id, route: 'pinned', version: answered }); continue; }
      const shown = view(id);
      if (!shown) continue;
      const dim = shown.dim ? '|dim' : '';
      const direct = this.direct.get(id);
      if (direct !== undefined) { out.push({ widget, placement: id, route: 'worker', version: direct + dim }); continue; }
      if (shown.mode !== 'picture') { out.push({ widget, placement: id, route: 'page', version: `${shown.mode}:${shown.reason ?? ''}` }); continue; }
      const held = shown.id === undefined ? undefined : this.entries.get(id);
      const version = held?.get(shown.id!);
      if (version !== undefined) for (const entry of held!.keys()) if (entry < shown.id!) held!.delete(entry);
      out.push({ widget, placement: id, route: 'page', version: version === undefined ? undefined : version + dim });
    }
    return out;
  }
}
