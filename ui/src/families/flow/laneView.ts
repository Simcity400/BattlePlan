import type { Revision } from '../../dashboard/follow/payloads.ts';
import { collectArtUrls, type ArtUrlInput } from '../art/provider.ts';
import type { FamilyTheme } from '../contract.ts';
import type { LaneBinding, LaneFamily } from '../laneRuntime.ts';
import { deriveFlowAudit, deriveFlowMirror, deriveFlowNav, findFlowTooltip, type FlowModel } from './model.ts';
import { movingFlow } from './motion.ts';
import { drawFlow, hitFlow, layoutFlow, visibleFlow, type FlowLayout } from './painter.ts';

export interface FamilyFlowBinding<TOptions = unknown> extends LaneBinding<TOptions> {
  readonly family: 'flow';
  readonly width: number;
  readonly height: number;
  readonly reducedMotion?: boolean;
  readonly pauseFlush?: number;
}

const inspectedItem = (inspect: string | null): string | null => (inspect?.startsWith('node:') || inspect?.startsWith('ribbon:') ? inspect : null);
const layouts = new WeakMap<FlowModel, { width: number; height: number; theme: Revision | FamilyTheme; layout: FlowLayout }>();

export const flowLane: LaneFamily<FamilyFlowBinding, FlowModel, FlowLayout> = {
  family: 'flow',
  boundary: () => Infinity,
  redraw: () => Infinity,
  playback: {
    layoutAtReadingHour: true,
    enabled: binding => !binding.motion && !binding.reducedMotion,
    supports: (_model, form) => form === true,
    unavailable: model => model.emptyKind === 'unavailable' || model.refused !== undefined,
    frame(frame, next, fraction, nextLayout, _form, diagnostic) {
      if (frame.model === next) return false;
      const layout = movingFlow(frame.model, next, frame.layout, nextLayout(), fraction, frame.binding.scrollTop, frame.surface.height, diagnostic);
      return layout && { ...frame, layout };
    },
  },
  status: model => (model.refused !== undefined ? { refused: model.refused } : model.emptyKind === 'unavailable' ? 'picture' : 'scene'),
  view: [],
  layout(model, binding, { width, height }, theme) {
    const themeKey = binding.revisions?.theme ?? theme;
    const cached = layouts.get(model);
    if (cached?.width === width && cached.height === height && cached.theme === themeKey) return cached.layout;
    const layout = layoutFlow(model, width, height);
    layouts.set(model, { width, height, theme: themeKey, layout });
    return layout;
  },
  paint(ctx, frame) {
    drawFlow(ctx, {
      model: frame.model,
      layout: visibleFlow(frame.layout, frame.binding.scrollTop, frame.surface.height),
      theme: frame.theme,
      inspected: inspectedItem(frame.inspect),
      focused: frame.binding.focusedKey ?? null,
      artCache: frame.art,
      scrollTop: frame.binding.scrollTop,
    });
    return false;
  },
  hit({ layout, binding: { scrollTop }, surface }, [x, y]) {
    return hitFlow(visibleFlow(layout, scrollTop, surface.height), x, y + scrollTop);
  },
  tooltip(frame, key, focus) {
    const item = focus ? key : inspectedItem(key);
    const payload = item ? findFlowTooltip(frame.model, item) : null;
    return payload && item ? { rowKey: item, payload } : null;
  },
  structure({ model, layout, exactPlayback }) {
    return {
      meta: {
        empty: model.empty ?? null,
        emptyDetail: model.emptyDetail ?? null,
        emptyKind: model.emptyKind ?? 'empty',
        ...(exactPlayback && model.emptyKind === 'unavailable' ? { playbackUnavailable: true } : {}),
        summaryText: model.summaryText ?? null,
        notes: model.notes ?? [],
        warnings: model.warnings ?? [],
      },
      nav: deriveFlowNav(model, layout),
      extent: { width: layout.width, height: layout.height },
    };
  },
  mirror: frame => deriveFlowMirror(frame.model),
  audit: frame => deriveFlowAudit(frame.model),
  visibleArt({ layout, binding, surface }) {
    const visTop = binding.scrollTop - 8;
    const visBottom = binding.scrollTop + surface.height + 8;
    const items: ArtUrlInput[] = [];
    for (const box of layout.nodes) {
      const top = Math.min(box.slotTop, box.y);
      const bottom = Math.max(box.slotTop + box.slotHeight, box.y + box.height);
      if (bottom < visTop || top > visBottom) continue;
      const node = box.node;
      if (node.side === 'centre' || node.others !== undefined || node.unknown !== undefined) continue;
      items.push(node.flag);
    }
    return collectArtUrls(items);
  },
};
