import { countryFromKey } from '../../dashboard/countryKey.ts';
import type { TableWidgetDeclaration } from '../../families/table/declaration.ts';
import { declareTableProjection, type DeclarativeColumnSpec, type TableProjection, type TooltipExtraRow } from '../../families/table/model.ts';
import { registerFamilyProjection } from '../../families/registry.ts';
import { behindBarsEnabled, isTrackDisplay, TABLE_SETTINGS_KEY } from '../../families/table/settings.ts';
import { formatDateOnly, formatScalar } from '../../families/valueFormat.ts';
import { knownValue, textValue, notApplicable, valueFromNullable, type Value } from '../../families/value.ts';
import type { NavalRefitsReply, RefitLine, YardShip } from '../../generated/dashboard';
import { COLUMNS, TABLE_BASE } from './definition.ts';
import { childCount, fraction, refitAmounts, refitProgress, shipFillStructure, shipLabel, shipPicture, shipPictureCell, shipStrength, shipTooltip, validateRefits } from './yardsData.ts';
import type { CellArt } from '../../families/table/identityCell.ts';

interface RefitsOptions {
  readonly playFills?: boolean;
  readonly playBars?: boolean;
}
const BAR_COLUMNS = ['dockyards'];

type RefitRow =
  | { readonly kind: 'line'; readonly key: string; readonly line: RefitLine; readonly children: readonly RefitRow[] }
  | { readonly kind: 'ship'; readonly key: string; readonly ship: YardShip; readonly picture: CellArt };

const ON_LINE = 'Shown on the refit line';
const ON_SHIP = 'Shown on each ship';
const PERCENT = { decimals: 0, maxDecimals: 1, percent: true } as const;

const lineName = (line: RefitLine): Value<string> => textValue(line.target, 'Refit design name unavailable');

const [NAME, PROGRESS, STRENGTH, DOCKYARDS] = COLUMNS;

const REFIT_COLUMNS: readonly DeclarativeColumnSpec<RefitRow, RefitsOptions>[] = [
  { ...NAME!, priority: 0, text: true, cellKind: 'item', hideable: false, widest: ['Early Cruiser C Klasse refit line'],
    value: row => row.kind === 'line' ? lineName(row.line) : knownValue(shipLabel(row.ship).name),
    extra: row => (row.kind === 'ship' ? shipPictureCell(row.ship, row.picture) : {}) },
  { ...PROGRESS!, priority: 1, numeric: true, format: PERCENT, widest: ['100.0%'], value: () => notApplicable(ON_LINE) },
  { ...STRENGTH!, priority: 2, numeric: true, format: PERCENT, widest: ['100.0%'], value: () => notApplicable(ON_SHIP) },
  { ...DOCKYARDS!, priority: 3, numeric: true, format: 'integer', widest: ['99'],
    value: row => row.kind === 'line'
      ? valueFromNullable(row.line.dockyards, { kind: 'notRecorded', reason: 'Refit dockyards not recorded' })
      : notApplicable(ON_LINE),
    extra: row => (row.kind === 'ship' ? { blank: true } : {}) },
];

export const refitsProjection: TableProjection<RefitsOptions> = registerFamilyProjection(
  declareTableProjection<NavalRefitsReply, RefitRow, RefitsOptions>({
    kind: 'refits',
    validate: validateRefits,
    playback: options => options.playFills === true || options.playBars === true,
    columns: (reply, _options) => [
      REFIT_COLUMNS[0]!,
      { ...REFIT_COLUMNS[1]!, value: (row, live) => row.kind === 'line' ? refitProgress(reply, row.line, live) : notApplicable(ON_LINE),
        extra: row => (row.kind === 'ship' ? { blank: true } : {}),
        bar: (row, live) => row.kind === 'line' ? { fraction: fraction(refitProgress(reply, row.line, live)) } : null },
      { ...REFIT_COLUMNS[2]!, value: (row, live) => row.kind === 'ship' ? shipStrength(row.ship, live) : notApplicable(ON_SHIP),
        extra: row => (row.kind === 'line' ? { blank: true } : {}),
        bar: (row, live) => row.kind === 'ship' ? { fraction: fraction(shipStrength(row.ship, live)) } : null },
      REFIT_COLUMNS[3]!,
    ],
    rows: (reply, _live, _hour, options, readView) => {
      if (reply.missing !== null) return { rows: [], empty: reply.missing, emptyKind: 'unavailable', warnings: reply.warnings };
      const rows: RefitRow[] = reply.lines.map(line => ({
        kind: 'line',
        key: line.handle,
        line,
        children: line.ships.map(ship => ({ kind: 'ship', key: `${line.handle}|${ship.handle}`, ship, picture: shipPicture(ship, readView) })),
      }));
      const complete = reply.censusComplete && reply.lines.every(line => line.shipsMissing === null);
      return {
        rows,
        ...(options.playFills || options.playBars ? {
          fillPlayback: {
            columns: options.playFills ? ['progress', 'strength'] : [],
            ...(options.playBars ? {
              behindColumns: BAR_COLUMNS,
              behindStructure: complete ? { fields: [Object.fromEntries(reply.lines.map(line => [
                line.handle, [line.target, line.ships.map(ship => [ship.handle, shipLabel(ship).name])],
              ]))] } : null,
            } : {}),
            structure: complete
              ? { fields: reply.lines.map(line => [line.handle, line.target, line.cost, line.ships.map(shipFillStructure)]) } : null,
          },
        } : {}),
        ...(!rows.length
          ? reply.censusComplete
            ? { empty: 'No refits at this date', emptyKind: 'empty' as const }
            : { empty: 'Refits were not fully recorded at this date', emptyKind: 'unavailable' as const }
          : {}),
        titleSummary: reply.dockyards === null ? null : `${formatScalar(reply.dockyards, 'integer')} ${reply.dockyards === 1 ? 'dockyard' : 'dockyards'}`,
        warnings: reply.warnings,
      };
    },
    rowKey: row => row.key,
    rowName: row => row.kind === 'line' ? (row.line.target ?? 'Refit design name unavailable') : shipLabel(row.ship).name,
    rowNameRecorded: row => row.kind === 'line' ? !!row.line.target : !!row.ship.name,
    children: row => row.kind === 'line' ? row.children : undefined,
    initiallyOpen: () => false,
    tooltipExtra: (row, reply, live): TooltipExtraRow[] => {
      if (row.kind === 'ship') return shipTooltip(row.ship, live);
      const amounts = refitAmounts(reply, row.line, live);
      return [
          { label: 'Work done', value: amounts.done, divider: true },
          { label: 'Cost', value: amounts.cost },
          { label: 'Remaining cost', value: amounts.remaining },
          { label: 'Ships', value: childCount(row.line.ships.length, row.line.shipsMissing) },
          ...(reply.costRead === null ? [] : [{ label: 'Cost read', value: knownValue(formatDateOnly(reply.costRead)) }]),
        ];
    },
  }),
);

export const refitsDeclaration: TableWidgetDeclaration<RefitsOptions> = {
  family: 'table',
  kind: 'refits',
  label: 'Refits',
  subject: 'refits',
  emptyCampaign: 'Load a campaign to see refits.',
  icon: 'cube',
  countries: { mode: 'single', choose: 'Choose a country to see its refits.' },
  sources: ctx => {
    const params = ctx.countryTag ? { branchId: ctx.branch.id, country: countryFromKey(ctx.countryTag) } : null;
    return {
      owner: `refits:${ctx.track.source.id}:${ctx.track.source.revision}:${ctx.branch.id}:${ctx.countryTag ?? ''}`,
      entries: params
        ? [{
            name: 'main',
            source: ctx.track.source,
            branch: ctx.branch.id,
            offset: ctx.track.axisOffset,
            read: {
              shape: 'point',
              channel: 'panel',
              coverage: { mode: 'keyed', keys: [ctx.countryTag!] },
              product: 'naval-refits',
              followQuery: { panel: 'naval-refits', ...params },
              params,
              validate: validateRefits,
            },
          }]
        : [],
    };
  },
  projection: refitsProjection,
  columns: REFIT_COLUMNS,
  settings: { kind: 'table', key: TABLE_SETTINGS_KEY, base: TABLE_BASE },
  projectionOptions: ctx => ({
    playBars: behindBarsEnabled(ctx.settings, BAR_COLUMNS),
    playFills: ['progress', 'strength'].some(key => {
      const setting = ctx.settings.columns[key];
      return setting?.show && isTrackDisplay(setting.as);
    }),
  }),
  jumpToDate: true,
};
