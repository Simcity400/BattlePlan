"""Tests for tools/check-feature-unification.py: python tools/check_feature_unification_test.py"""

import importlib.util
import os
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SPEC = importlib.util.spec_from_file_location('check_feature_unification', os.path.join(ROOT, 'tools', 'check-feature-unification.py'))
fu = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(fu)
sys.path.insert(0, os.path.join(ROOT, 'tools'))
import ci

WINDOWS, LINUX = (cfg for _, cfg, _ in fu.PLATFORMS)


def unify_manifest(platforms):
    kept = fu.UNIFY_DIR
    with tempfile.TemporaryDirectory() as folder:
        fu.UNIFY_DIR = Path(folder)
        try:
            fu.write_unify(platforms)
        finally:
            fu.UNIFY_DIR = kept
        return tomllib.loads((Path(folder) / 'Cargo.toml').read_text(encoding='utf-8'))


class UnifyManifest(unittest.TestCase):
    def test_a_version_in_both_tables_has_one_name_when_only_one_table_holds_a_second_version(self):
        target = {('windows-sys', '0.61.2', 'target'): ['Win32'], ('windows-sys', '0.59.0', 'target'): ['Win32']}
        host = {('windows-sys', '0.61.2', 'host'): ['Win32']}
        manifest = unify_manifest({WINDOWS: (target, host)})['target'][WINDOWS]
        named = lambda table: {key for key, spec in manifest[table].items() if spec['version'] == '0.61.2'}
        self.assertEqual(named('dependencies'), named('build-dependencies'))
        self.assertEqual(len(manifest['dependencies']), 2)

    def test_each_platform_builds_only_its_own_crates_and_shares_names_across_platforms(self):
        manifest = unify_manifest({
            WINDOWS: ({('windows-sys', '0.61.2', 'target'): ['Win32'], ('log', '0.4.0', 'target'): ['std']}, {}),
            LINUX: ({('libc', '0.2.0', 'target'): ['std'], ('log', '0.3.0', 'target'): []}, {}),
        })
        self.assertNotIn('dependencies', manifest)
        windows, linux = manifest['target'][WINDOWS]['dependencies'], manifest['target'][LINUX]['dependencies']
        self.assertIn('windows-sys', windows)
        self.assertNotIn('windows-sys', linux)
        self.assertIn('libc', linux)
        self.assertTrue(set(windows).isdisjoint({key for key in linux if key.startswith('log')}))


class MemberTables(unittest.TestCase):
    def test_tables_are_written_per_platform_and_stripped_without_touching_hand_written_ones(self):
        hand = "[package]\nname = \"m\"\n\n[target.'cfg(windows)'.dev-dependencies]\nhand = \"1\"\n"
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / 'Cargo.toml'
            path.write_text(hand, encoding='utf-8')
            fu.write_member(path, {WINDOWS: {'a': '{ workspace = true }'}, LINUX: {'b': '{ workspace = true }'}})
            written = tomllib.loads(path.read_text(encoding='utf-8'))['target']
            self.assertEqual(set(written[WINDOWS]['dev-dependencies']), {'a'})
            self.assertEqual(set(written[LINUX]['dev-dependencies']), {'b'})
            self.assertEqual(set(written['cfg(windows)']['dev-dependencies']), {'hand'})
            path.write_text(path.read_text(encoding='utf-8') + "\n[features]\nx = []\n", encoding='utf-8')
            fu.strip_member(path)
            self.assertEqual(path.read_text(encoding='utf-8'), hand + "\n[features]\nx = []\n")

    def test_the_ci_planner_knows_every_generated_table(self):
        self.assertEqual(ci.UNIFIED, {cfg for _, cfg, _ in fu.PLATFORMS})

    def test_differing_features_across_platforms_get_distinct_workspace_keys(self):
        windows, linux = fu.Platform(), fu.Platform()
        node = ('log', '0.4.0', 'target')
        windows.declared[node] = {'std'}
        linux.declared[node] = {'std', 'kv'}
        keys = fu.declaration_keys({WINDOWS: windows, LINUX: linux})
        self.assertEqual(keys[WINDOWS, node], 'unify-log')
        self.assertEqual(keys[LINUX, node], 'unify-log-linux')
        linux.declared[node] = {'std'}
        self.assertEqual(fu.declaration_keys({WINDOWS: windows, LINUX: linux})[LINUX, node], 'unify-log')


if __name__ == '__main__':
    unittest.main()
