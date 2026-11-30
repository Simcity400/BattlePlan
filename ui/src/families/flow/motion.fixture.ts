import type { CountryFlowReply, FlowLink, FlowSide } from '../../generated/dashboard.ts';
import type { IdentitySnapshot } from '../identity/types.ts';

const tags = ['ENG', 'GER', 'FRA'];
const link = (from: number | null, to: number | null, oil: number, steel = 0): FlowLink => ({
  from, to, total: String(oil + steel), others: null, missing: null, folded: null, pairs: null,
  amounts: [{ part: 0, amount: String(oil) }, { part: 1, amount: String(steel) }],
});
const side = (...links: FlowLink[]): FlowSide => ({
  links, total: String(links.reduce((total, item) => total + Number(item.total), 0)), missing: null, unranked: null,
});

export function flowReply(value: number, bipartite = false): CountryFlowReply {
  const first = link(1, 0, 100, 50);
  const second = link(2, 0, value);
  const third = link(1, 2, 12, 48);
  return {
    endpoints: tags.map((tag, slot) => ({ key: `s${slot}`, slot, tag, collective: false, unknown: null })),
    parts: ['Oil', 'Steel'].map((name, ordinal) => ({ key: name.toLowerCase(), name, nameMissing: null, ordinal, icon: null })),
    subject: bipartite ? null : 0, decimals: 0,
    incoming: bipartite ? side() : side(first, second),
    outgoing: bipartite ? side() : side(link(0, 1, 12, 48)),
    links: bipartite ? [first, second, third] : [],
    senders: bipartite ? side(link(1, null, 112, 98), link(2, null, value)) : side(),
    receivers: bipartite ? side(link(null, 0, value + 100, 50), link(null, 2, 12, 48)) : side(),
    table: [], unresolved: [], largest: String(bipartite ? 210 : 150 + value), largestLink: '150', missing: null, warnings: [],
  };
}

export function flowIdentitySnapshot(sourceId: string, { replace = false, unresolved = false, bounds = [100, 110] as [number, number], replaceAt = 101, replaced = 2 } = {}): IdentitySnapshot {
  const [first, last] = bounds;
  return {
    scope: { sourceId, revision: 'fixture', branchId: '1', content: 1 },
    branchBounds: [first, last],
    facts: {
      branchId: '1', known: [[first, last]], names: ['United Kingdom', 'Germany', 'France'], reasons: [], flags: [], warnings: [],
      countries: tags.map((tag, slot) => ({ tag, runs: [[first, slot, -1, -1, -1]] })),
    },
    identities: {
      branchId: '1', known: [{ firstHour: first, lastHour: last }], unknown: [], warnings: [],
      countries: tags.map((tag, slot) => ({
        tag, unresolved: [],
        identities: slot === replaced && unresolved ? [] : slot === replaced && replace
          ? [{ slot, countryId: 3, firstHour: first, lastHour: replaceAt - 1 }, { slot, countryId: 4, firstHour: replaceAt, lastHour: last }]
          : [{ slot, countryId: slot + 1, firstHour: first, lastHour: last }],
      })),
    },
  };
}
