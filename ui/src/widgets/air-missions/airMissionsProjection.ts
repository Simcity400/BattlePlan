import { liveKey } from '../../charts/live.ts';
import { countryFromKey } from '../../dashboard/countryKey.ts';
import type { TableWidgetDeclaration } from '../../families/table/declaration.ts';
import { behindBarPlayback, declareTableProjection, type DeclarativeColumnSpec, type TableProjection } from '../../families/table/model.ts';
import { registerFamilyProjection } from '../../families/registry.ts';
import { behindBarsEnabled, TABLE_SETTINGS_KEY } from '../../families/table/settings.ts';
import { knownValue, textValue, valueFromLive, zeroValue } from '../../families/value.ts';
import { formatDateOnly } from '../../families/valueFormat.ts';
import type { AirMissionChoice, AirMissionRegion, AirMissionsReply } from '../../generated/dashboard';
import { validateAirMissions } from './airMissionsData.ts';
import { REGION_COLUMN as REGION, SETTINGS_COLUMNS, TABLE_BASE, WINGS_COLUMN, missionDefaults, missionKey } from './definition.ts';

interface AirMissionOptions { readonly playBars?: boolean; readonly country?: string | null }

const BAR_COLUMNS = SETTINGS_COLUMNS.filter(column => column.key !== REGION.key).map(column => column.key);

type MissionRow = { readonly region: AirMissionRegion; readonly flown: ReadonlySet<string> };

const REGION_COLUMN: DeclarativeColumnSpec<MissionRow, AirMissionOptions> = {
  ...REGION, priority: 0, text: true, cellKind: 'item', hideable: false, widest: ['Eastern Poland'],
  value: row => textValue(row.region.name, row.region.missing ?? 'Region name unavailable'),
};

const WINGS: DeclarativeColumnSpec<MissionRow, AirMissionOptions> = {
  ...WINGS_COLUMN, priority: 1, numeric: true, format: 'integer', widest: ['999'], liveField: 'wings',
};

function missionColumn(mission: AirMissionChoice, at: number): DeclarativeColumnSpec<MissionRow, AirMissionOptions> {
  const field = missionKey(mission.id);
  return {
    ...missionDefaults(mission.id, mission.name),
    priority: at + 2,
    numeric: true,
    format: 'integer',
    widest: ['9,999'],
    unit: 'aircraft',
    value: (row, live) => row.flown.has(mission.id) ? valueFromLive(live, liveKey(row.region.region, field)) : zeroValue(0),
  };
}

const columnsCache = new WeakMap<readonly AirMissionChoice[], readonly DeclarativeColumnSpec<MissionRow, AirMissionOptions>[]>();

function missionColumns(reply: AirMissionsReply): readonly DeclarativeColumnSpec<MissionRow, AirMissionOptions>[] {
  let held = columnsCache.get(reply.missions);
  if (!held) {
    held = [REGION_COLUMN, ...reply.missions.map(missionColumn), WINGS];
    columnsCache.set(reply.missions, held);
  }
  return held;
}

export const airMissionsProjection: TableProjection<AirMissionOptions> = registerFamilyProjection(
  declareTableProjection<AirMissionsReply, MissionRow, AirMissionOptions>({
    kind: 'air-missions',
    validate: validateAirMissions,
    playback: options => options.playBars === true,
    columns: missionColumns,
    rows: (reply, _live, _hour, options, readView) => {
      if (reply.missing !== null) return { rows: [], empty: reply.missing, emptyKind: 'unavailable', warnings: reply.warnings };
      const rows = reply.regions.map(region => ({ region, flown: new Set(region.missions) }));
      const holder = options.playBars && options.country ? readView.who('country', options.country).countryHolderKey : undefined;
      return {
        rows,
        ...(holder !== undefined && reply.readHour !== null ? {
          fillPlayback: behindBarPlayback(BAR_COLUMNS, [holder, reply.missions, Object.fromEntries(reply.regions.map(region => [
            region.region, [region.name, region.missions],
          ]))]),
        } : {}),
        ...(!rows.length ? { empty: 'No air missions at this date', emptyKind: 'empty' as const } : {}),
        warnings: reply.warnings,
      };
    },
    rowKey: row => row.region.region,
    rowName: row => row.region.name ?? `Region ${row.region.region}`,
    rowNameRecorded: row => !!row.region.name,
    tooltipExtra: (_row, reply) => reply.readHour === null ? undefined : [{ label: 'Read', value: knownValue(formatDateOnly(reply.readHour)), divider: true }],
  }),
);

export const airMissionsDeclaration: TableWidgetDeclaration<AirMissionOptions> = {
  family: 'table',
  kind: 'air-missions',
  label: 'Air missions by region',
  subject: 'air missions',
  emptyCampaign: 'Load a campaign to see air missions.',
  icon: 'chart-line',
  countries: { mode: 'single', choose: 'Choose a country to see its air missions.' },
  sources: ctx => {
    const params = ctx.countryTag ? { branchId: ctx.branch.id, country: countryFromKey(ctx.countryTag) } : null;
    return {
      owner: `air-missions:${ctx.track.source.id}:${ctx.track.source.revision}:${ctx.branch.id}:${ctx.countryTag ?? ''}`,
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
              product: 'air-missions',
              followQuery: { panel: 'air-missions', ...params },
              params,
              validate: validateAirMissions,
            },
          }]
        : [],
    };
  },
  projection: airMissionsProjection,
  columns: SETTINGS_COLUMNS.map((column, at) => ({ ...column, priority: column.key === 'region' ? 0 : column.key === 'wings' ? 1 : at + 1 })),
  settings: { kind: 'table', key: TABLE_SETTINGS_KEY, base: TABLE_BASE },
  projectionOptions: ctx => ({ country: ctx.countryTag, playBars: behindBarsEnabled(ctx.settings, BAR_COLUMNS) }),
  jumpToDate: true,
};
