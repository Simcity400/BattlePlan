import assert from 'node:assert/strict';
import { test } from 'node:test';
import { SAME, type Entry } from '../dashboard/follow/page.ts';
import type { Picture } from '../dashboard/follow/facts.ts';
import { pictureVersion, VisibleVersions, type DrawnWidget, type VersionReport } from './visibleVersions.ts';

const picture = (...versions: number[]) => ({ parts: versions.map(version => ({ version })) }) as unknown as Picture<unknown>;
const entry = (id: number, fields: Record<string, unknown>, content: Record<string, string>, surfaces: Entry['surfaces'] = [SAME]) =>
  ({ widget: 1, id, binding: 3, mode: 'picture', surfaces, fields, content: { hour: String(id), ...content } }) as unknown as Entry;
const drawn: DrawnWidget = { binding: 3, supply: 1 };

test('S20: a placement changed and changed back within one report keeps its version, and new supplied data is a new version', () => {
  const reports: VersionReport[] = [];
  const versions = new VisibleVersions(report => reports.push(report));
  let widget = drawn;
  const lookups = { sent: () => undefined, widget: () => widget, direct: () => true };
  versions.show(1, { pictures: [picture(1)] });
  versions.report(lookups);
  assert.deepEqual(reports.splice(0), [{ entries: [], direct: [[1, pictureVersion(drawn, { pictures: [picture(1)] })]] }]);
  versions.show(1, { pictures: [picture(2)] });
  versions.show(1, { pictures: [picture(1)] });
  versions.report(lookups);
  assert.deepEqual(reports.splice(0), []);
  widget = { ...drawn, supply: 2 };
  versions.show(1, { pictures: [picture(1)] });
  versions.report(lookups);
  assert.equal(reports.flatMap(report => report.direct).length, 1, 'the same readings drawn with new statics are new content');
});

test('S23: a live-only page update is a new version, and an entry that changes nothing keeps the version of the content it keeps', () => {
  const reports: VersionReport[] = [];
  const versions = new VisibleVersions(report => reports.push(report));
  const sent = new Map([[1, picture(1, 10)], [2, picture(1, 11)], [3, picture(1, 12)], [4, picture(1, 13)]]);
  let installed: Record<string, string> | undefined;
  const lookups = { sent: (id: number) => sent.has(id) ? { pictures: [sent.get(id)!], mode: 'picture' as const } : undefined,
    widget: () => ({ ...drawn, ...installed ? { installed } : {} }), direct: () => false };
  versions.present([entry(1, { model: 'm', live: 'a' }, { model: 'c1', live: 'c2' }, [null])]);
  versions.present([entry(2, { model: SAME, live: 'b' }, { model: 'c1', live: 'c3' })]);
  versions.present([entry(3, { model: SAME, live: SAME }, { model: 'c1', live: 'c3' })]);
  versions.present([entry(4, { model: SAME, live: SAME }, { model: 'c1', live: 'c2' })]);
  versions.report(lookups);
  const [first, live] = [picture(1, 10), picture(1, 11)].map(shown => pictureVersion(drawn, { pictures: [shown] }));
  assert.notEqual(first, live);
  assert.deepEqual(reports.splice(0).flatMap(report => report.entries), [[1, 1, first], [1, 2, live], [1, 3, live], [1, 4, first]],
    'after the page refuses the live update, an entry extending the installed picture keeps that picture’s version');

  installed = { hour: '1', model: 'c1', live: 'c2' };
  for (let id = 10; id < 40; id++) {
    sent.set(id, picture(1, id + 100));
    versions.present([entry(id, { model: SAME, live: String(id) }, { model: 'c1', live: `r${id}` })]);
  }
  versions.present([entry(40, { model: SAME, live: SAME }, { model: 'c1', live: 'c2' })]);
  versions.report(lookups);
  assert.deepEqual(reports.flatMap(report => report.entries).at(-1), [1, 40, first], 'refused offers never evict the installed content’s version');
});
