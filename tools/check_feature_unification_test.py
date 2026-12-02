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


def unify_manifests(platforms):
    kept = fu.UNIFY_DIR
    with tempfile.TemporaryDirectory() as folder:
        fu.UNIFY_DIR = Path(folder)
        try:
            fu.write_unify(platforms)
        finally:
            fu.UNIFY_DIR = kept
        return {path.parent.relative_to(folder).as_posix(): tomllib.loads(path.read_text(encoding='utf-8'))
                for path in Path(folder).rglob('Cargo.toml')} | {'build.rs': (Path(folder) / 'build.rs').exists()}


def unify_manifest(platforms):
    return unify_manifests(platforms)['.']


class UnifyManifest(unittest.TestCase):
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

    def test_host_crates_are_gated_by_the_target_platform_not_the_host_that_builds(self):
        written = unify_manifests({
            WINDOWS: ({('log', '0.4.0', 'target'): ['std']}, {}),
            LINUX: ({}, {('syn', '2.0.0', 'host'): ['visit-mut'], ('syn', '3.0.0', 'host'): []}),
        })
        unify = written['.']
        self.assertFalse(written['build.rs'])
        self.assertNotIn('build-dependencies', unify['target'][WINDOWS] | unify['target'][LINUX])
        self.assertNotIn('test-unify-host-windows', unify['target'][WINDOWS]['dependencies'])
        self.assertEqual(unify['target'][LINUX]['dependencies']['test-unify-host-linux'], {'path': 'host-linux'})
        host = written['host-linux']
        self.assertEqual(host['package']['name'], 'test-unify-host-linux')
        self.assertTrue(host['lib']['proc-macro'])
        self.assertNotIn('target', host)
        self.assertIsInstance(host['package']['edition'], str)
        self.assertEqual(fu.unexcluded_hosts(), [])
        self.assertEqual({spec['version']: spec['features'] for spec in host['dependencies'].values()},
                         {'2.0.0': ['visit-mut'], '3.0.0': []})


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


LIBS = {
    'x': '[features]\na = []\nb = []\nc = []\ndev = []\nwin = []\nlin = []\n',
    'x2': '[features]\ntwo = []\n',
    'y': ('[dependencies]\nz = { path = "../z", optional = true }\nw = { path = "../w", optional = true }\n\n'
          '[features]\nz = ["dep:z"]\nzf = ["z?/f"]\nstrong = ["z/g"]\nww = ["w/h"]\n'),
    'z': '[features]\nf = []\ng = []\n',
    'w': '[features]\nh = []\n',
    'pm': '[lib]\nproc-macro = true\n\n[dependencies]\nx = { path = "../x", features = ["c"] }\n',
}
MEMBERS = {
    'a': ('[dependencies]\nx = { path = "../../../libs/x", features = ["a"] }\npm = { path = "../../../libs/pm" }\n'
          'y = { path = "../../../libs/y", features = ["zf"] }\n'
          'x2 = { package = "x", version = "2", path = "../../../libs/x2", features = ["two"] }\n'
          'renamed = { package = "w", path = "../../../libs/w", optional = true }\n\n'
          '[build-dependencies]\nx = { path = "../../../libs/x", features = ["b"] }\n\n'
          '[dev-dependencies]\nx = { path = "../../../libs/x", features = ["dev"] }\n\n'
          "[target.'cfg(windows)'.dependencies]\nx = { path = \"../../../libs/x\", features = [\"win\"] }\n\n"
          "[target.'cfg(target_os = \"linux\")'.dependencies]\nx = { path = \"../../../libs/x\", features = [\"lin\"] }\n\n"
          '[target.x86_64-unknown-linux-gnu.dependencies]\nz = { path = "../../../libs/z", features = ["f"] }\n\n'
          '[features]\ndefault = ["on"]\non = ["renamed/h"]\n'),
    'b': '[dependencies]\na = { path = "../a" }\ny = { path = "../../../libs/y", features = ["z", "ww"] }\n',
    'c': '[dependencies]\ny = { path = "../../../libs/y", features = ["strong"] }\n',
}
LINUX_TRIPLE, WINDOWS_TRIPLE = 'x86_64-unknown-linux-gnu', 'x86_64-pc-windows-msvc'


def write_crate(folder, name, body):
    folder.mkdir(parents=True)
    version = '2.0.0' if name == 'x2' else '1.0.0'
    package = 'x' if name == 'x2' else name
    (folder / 'Cargo.toml').write_text(f'[package]\nname = "{package}"\nversion = "{version}"\nedition = "2021"\n\n{body}',
                                       encoding='utf-8')
    (folder / 'src').mkdir()
    (folder / 'src' / 'lib.rs').write_text('', encoding='utf-8')


class Resolver(unittest.TestCase):
    """The metadata resolver against `cargo tree` on a path-only workspace (no registry, no network)."""

    @classmethod
    def setUpClass(cls):
        cls.resolved = {}
        with tempfile.TemporaryDirectory() as folder:
            workspace = Path(folder) / 'ws'
            for name, body in LIBS.items():
                write_crate(Path(folder) / 'libs' / name, name, body)
            for name, body in MEMBERS.items():
                write_crate(workspace / 'crates' / name, name, body)
            (workspace / 'Cargo.toml').write_text('[workspace]\nresolver = "3"\nmembers = ["crates/*"]\n', encoding='utf-8')
            kept = fu.ROOT
            fu.ROOT = workspace
            try:
                for triple in (WINDOWS_TRIPLE, LINUX_TRIPLE):
                    cls.resolved[triple] = fu.scan(triple)[2:], fu.scan(triple, oracle=True)[2:]
            finally:
                fu.ROOT = kept

    def features(self, triple, selection, name, side='target', version='1.0.0'):
        workspace, members = self.resolved[triple][0]
        nodes = workspace if selection is None else members[selection]
        return nodes.get((name, version, side))

    def test_the_resolver_agrees_with_cargo_tree_for_every_selection(self):
        for triple, (mine, oracle) in self.resolved.items():
            self.assertEqual(mine, oracle, triple)

    def test_dev_dependency_features_reach_only_their_own_member(self):
        self.assertIn('dev', self.features(WINDOWS_TRIPLE, None, 'x'))
        self.assertIn('dev', self.features(WINDOWS_TRIPLE, 'a', 'x'))
        self.assertNotIn('dev', self.features(WINDOWS_TRIPLE, 'b', 'x'))

    def test_build_dependencies_and_proc_macros_resolve_apart_from_the_target(self):
        self.assertEqual(self.features(WINDOWS_TRIPLE, 'a', 'x', 'host'), {'b', 'c'})
        self.assertNotIn('b', self.features(WINDOWS_TRIPLE, 'a', 'x'))
        self.assertEqual(self.features(WINDOWS_TRIPLE, 'a', 'pm', 'host'), set())

    def test_target_specific_dependencies_count_only_for_their_platform(self):
        self.assertEqual(self.features(WINDOWS_TRIPLE, 'a', 'x'), {'a', 'win', 'dev'})
        self.assertEqual(self.features(LINUX_TRIPLE, 'a', 'x'), {'a', 'lin', 'dev'})
        self.assertEqual(self.features(LINUX_TRIPLE, 'a', 'z'), {'f'})

    def test_optional_dependencies_follow_dep_and_weak_features(self):
        self.assertIsNone(self.features(WINDOWS_TRIPLE, 'a', 'z'))
        self.assertEqual(self.features(WINDOWS_TRIPLE, 'b', 'z'), {'f'})
        self.assertEqual(self.features(WINDOWS_TRIPLE, 'c', 'z'), {'g'})
        self.assertEqual(self.features(WINDOWS_TRIPLE, 'c', 'y'), {'strong', 'z'})
        self.assertEqual(self.features(WINDOWS_TRIPLE, 'b', 'y'), {'z', 'zf', 'ww', 'w'})

    def test_renamed_packages_and_two_versions_of_one_crate(self):
        self.assertEqual(self.features(WINDOWS_TRIPLE, 'a', 'w'), {'h'})
        self.assertEqual(self.features(WINDOWS_TRIPLE, 'a', 'x', version='2.0.0'), {'two'})


class Platforms(unittest.TestCase):
    def test_cfg_expressions_match_as_cargo_matches_them(self):
        atoms = frozenset({'windows', ('target_os', 'windows'), ('target_feature', 'sse2')})
        cases = {
            'cfg(windows)': True, 'cfg(unix)': False, 'cfg(all())': True, 'cfg(any())': False,
            'cfg(all(windows))': True, 'cfg(not(any(unix, target_os = "linux")))': True,
            'cfg(all(target_os = "windows", target_feature = "sse2", not(miri)))': True,
            'cfg(any(target_os = "linux", all(windows, target_feature = "avx")))': False,
            'x86_64-pc-windows-msvc': True, 'x86_64-pc-windows-gnu': False,
        }
        for spec, expected in cases.items():
            self.assertEqual(fu.platform_matches(spec, 'x86_64-pc-windows-msvc', atoms), expected, spec)


if __name__ == '__main__':
    unittest.main()
