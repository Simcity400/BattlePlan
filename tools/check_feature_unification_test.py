"""Tests for tools/check-feature-unification.py: python tools/check_feature_unification_test.py"""

import contextlib
import importlib.util
import io
import json
import os
import signal
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest import mock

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
        self.assertEqual(manifest['lints'], {'cargo': {'unused_dependencies': 'allow'}})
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

    def test_a_narrow_crate_only_members_name_themselves_is_not_declared_in_the_workspace(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (root / 'Cargo.toml').write_text(HAND['ws/Cargo.toml'], encoding='utf-8')
        manifests = {}
        for name in ('own', 'shared'):
            (root / name).mkdir()
            manifests[name] = root / name / 'Cargo.toml'
            manifests[name].write_text(PACKAGE.format(name), encoding='utf-8')
        kept = fu.ROOT, fu.UNIFY_DIR
        fu.ROOT, fu.UNIFY_DIR = root, root / fu.UNIFY
        self.addCleanup(lambda: setattr(fu, 'ROOT', kept[0]) or setattr(fu, 'UNIFY_DIR', kept[1]))
        windows, linux = fu.Platform(), fu.Platform()
        named, unnamed = ('windows-sys', '0.52.0', 'target'), ('log', '0.4.0', 'target')
        windows.declared = {named: {'Win32'}, unnamed: {'std'}}
        windows.narrow = {'own': {named}, 'shared': {unnamed}}
        members = {'own': {'direct': {named[:2]: 'windows-sys'}, 'version': '1.0.0', 'manifest_path': str(manifests['own'])},
                   'shared': {'direct': {}, 'version': '1.0.0', 'manifest_path': str(manifests['shared'])}}
        fu.write_all({WINDOWS: windows, LINUX: linux}, members, {})
        declared = tomllib.loads((root / 'Cargo.toml').read_text(encoding='utf-8'))['workspace']['dependencies']
        self.assertEqual(set(declared), {fu.UNIFY, 'unify-log'})
        own = tomllib.loads(manifests['own'].read_text(encoding='utf-8'))['target'][WINDOWS]['dev-dependencies']
        self.assertEqual(own['windows-sys']['version'], '0.52.0')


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


CFG = {WINDOWS_TRIPLE: 'windows\ntarget_os="windows"\n', LINUX_TRIPLE: 'unix\ntarget_os="linux"\n'}
PACKAGE = '[package]\nname = "{}"\nversion = "1.0.0"\nedition = "2021"\n'
HAND = {
    'libs/y/Cargo.toml': PACKAGE.format('y') + '\n[features]\np = []\nq = []\n',
    'ws/Cargo.toml': ('[workspace]\nresolver = "3"\nmembers = ["crates/*"]\n'
                      'exclude = ["crates/test-unify/host-windows", "crates/test-unify/host-linux"]\n\n'
                      '[workspace.package]\nversion = "1.0.0"\nedition = "2021"\nrust-version = "1.80"\n'
                      'publish = false\nlicense = "MIT"\n\n[workspace.dependencies]\n'),
    'ws/crates/x/Cargo.toml': PACKAGE.format('x') + '\n[features]\nf1 = []\nf2 = []\n',
    'ws/crates/a/Cargo.toml': (PACKAGE.format('a') + '\n[dependencies]\nx = { path = "../x", features = ["f1"] }\n'
                               'y = { path = "../../../libs/y", features = ["p"] }\n'),
    'ws/crates/b/Cargo.toml': (PACKAGE.format('b') + '\n[dependencies]\nx = { path = "../x", features = ["f2"] }\n'
                               'y = { path = "../../../libs/y", features = ["q"] }\n'),
    'ws/crates/test-unify/Cargo.toml': PACKAGE.format('test-unify'),
}
MEMBER_TABLES = '''
# Generated by tools/check-feature-unification.py --fix (do not edit): the features
# `cargo test --workspace` resolves for crates these tests build, so `cargo test -p`
# builds them identically.
[target.'cfg(all(windows))'.dev-dependencies]
{0}x = {{ path = "{1}", features = ["f1", "f2"] }}

[target.'cfg(all(target_os = "linux"))'.dev-dependencies]
{0}x = {{ path = "{1}", features = ["f1", "f2"] }}
'''
HOST = '''# Generated by tools/check-feature-unification.py --fix (do not edit). `test-unify` depends on
# this package under `{1}`, so a test build for that target resolves these build-script
# and proc-macro dependencies with the features `cargo test --workspace` resolves.
[package]
name = "test-unify-host-{0}"
version = "1.0.0"
edition = "2021"
rust-version = "1.80"
publish = false
license = "MIT"

[lib]
proc-macro = true
test = false
doctest = false
'''
COMMITTED = {
    'ws/Cargo.toml': HAND['ws/Cargo.toml'] + (
        '# Begin generated declarations (tools/check-feature-unification.py --fix; do not edit).\n'
        'test-unify = { path = "crates/test-unify" }\n# End generated declarations.\n'),
    'ws/crates/a/Cargo.toml': HAND['ws/crates/a/Cargo.toml'] + MEMBER_TABLES.format('test-unify = { workspace = true }\n', '../x'),
    'ws/crates/b/Cargo.toml': HAND['ws/crates/b/Cargo.toml'] + MEMBER_TABLES.format('test-unify = { workspace = true }\n', '../x'),
    'ws/crates/x/Cargo.toml': HAND['ws/crates/x/Cargo.toml'] + MEMBER_TABLES.format('', '.'),
    'ws/crates/test-unify/Cargo.toml': '''# Generated by tools/check-feature-unification.py --fix (do not edit). Each member whose
# tests build one of these crates dev-depends on this package, so its test build resolves
# them with the features `cargo test --workspace` resolves; each platform's host-<os>
# proc-macro package reaches build scripts and proc-macros.
[package]
name = "test-unify"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
publish.workspace = true
license.workspace = true

[lib]
test = false
doctest = false

[target.'cfg(all(windows))'.dependencies]
y = { version = "1.0.0", default-features = false, features = ["p", "q"] }

[target.'cfg(all(target_os = "linux"))'.dependencies]
y = { version = "1.0.0", default-features = false, features = ["p", "q"] }

[lints.cargo]
unused_dependencies = "allow"
''',
    'ws/crates/test-unify/src/lib.rs': '//! Dev-only feature union; see tools/check-feature-unification.py. It has no code.\n',
    'ws/crates/test-unify/host-windows/Cargo.toml': HOST.format('windows', 'cfg(all(windows))'),
    'ws/crates/test-unify/host-windows/src/lib.rs': '',
    'ws/crates/test-unify/host-linux/Cargo.toml': HOST.format('linux', 'cfg(all(target_os = "linux"))'),
    'ws/crates/test-unify/host-linux/src/lib.rs': '',
}


def fake_metadata(root, registry):
    """What `cargo metadata` reports for a path-only fixture; a dependency named by version only
    resolves to `registry[name]`."""
    workspace = tomllib.loads((root / 'Cargo.toml').read_text(encoding='utf-8'))['workspace']
    members = [path.parent for path in sorted(root.glob('crates/*/Cargo.toml'))]
    packages, nodes, queue = {}, {}, list(members)
    while queue:
        folder = queue.pop()
        if folder in packages:
            continue
        manifest = tomllib.loads((folder / 'Cargo.toml').read_text(encoding='utf-8'))
        version = manifest['package']['version']
        name = manifest['package']['name']
        declared = []
        for kind, spec, deps in [(k, None, manifest.get(t, {})) for t, k in DEP_TABLES] + [
                (k, spec, tables.get(t, {})) for spec, tables in manifest.get('target', {}).items() for t, k in DEP_TABLES]:
            for key, dep in deps.items():
                base = folder
                if dep.get('workspace'):
                    shared = workspace['dependencies'][key]
                    dep, base = {**shared, 'features': shared.get('features', []) + dep.get('features', [])}, root
                package = dep.get('package', key)
                path = (base / dep['path']).resolve() if 'path' in dep else registry[package]
                declared.append((path, {'name': package, 'rename': key if package != key else None, 'kind': kind,
                                        'target': spec, 'optional': False, 'features': dep.get('features', []),
                                        'uses_default_features': dep.get('default-features', True)}))
        packages[folder] = {
            'id': f'{name} {version} {folder.as_posix()}', 'name': name,
            'version': version if isinstance(version, str) else workspace['package']['version'],
            'features': manifest.get('features', {}), 'manifest_path': str(folder / 'Cargo.toml'),
            'targets': [{'name': name.replace('-', '_'),
                         'kind': ['proc-macro' if manifest.get('lib', {}).get('proc-macro') else 'lib']}],
            'dependencies': [decl for _, decl in declared]}
        nodes[folder] = [(path, decl) for path, decl in declared if folder in members or decl['kind'] != 'dev']
        queue += [path for path, _ in nodes[folder]]
    resolve = []
    for folder, deps in nodes.items():
        grouped = {}
        for path, decl in deps:
            entry = grouped.setdefault(path, {'name': (decl['rename'] or decl['name']).replace('-', '_'),
                                              'pkg': packages[path]['id'], 'dep_kinds': []})
            entry['dep_kinds'].append({'kind': decl['kind'], 'target': decl['target']})
        resolve.append({'id': packages[folder]['id'], 'deps': list(grouped.values())})
    return {'packages': list(packages.values()), 'workspace_members': [packages[m]['id'] for m in members],
            'resolve': {'nodes': resolve}}


DEP_TABLES = (('dependencies', None), ('dev-dependencies', 'dev'), ('build-dependencies', 'build'))


def snapshot(folder):
    return {path.relative_to(folder).as_posix(): path.read_bytes() if path.is_file() else None
            for path in folder.rglob('*')}


class Fix(unittest.TestCase):
    """`--fix` over a fixture workspace, with `cargo metadata` and `rustc` answered by a double."""

    def setUp(self):
        self.folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        for name, text in (HAND | COMMITTED).items():
            (self.folder / name).parent.mkdir(parents=True, exist_ok=True)
            (self.folder / name).write_bytes(text.encode('utf-8'))
        self.root = self.folder / 'ws'
        self.calls = []
        kept = fu.ROOT, fu.UNIFY_DIR
        fu.ROOT, fu.UNIFY_DIR = self.root, self.root / 'crates' / fu.UNIFY
        self.addCleanup(lambda: setattr(fu, 'ROOT', kept[0]) or setattr(fu, 'UNIFY_DIR', kept[1]))
        fu.platform.cache_clear()
        fu.host_triple.cache_clear()
        self.addCleanup(fu.platform.cache_clear)
        self.addCleanup(fu.host_triple.cache_clear)

    def run_fix(self, metadata=lambda calls, real: real()):
        def run(args, **_):
            program, *rest = args
            if program == 'rustc':
                out = f'host: {WINDOWS_TRIPLE}\n' if rest == ['-vV'] else CFG[rest[rest.index('--target') + 1]]
                return subprocess.CompletedProcess(args, 0, out, '')
            self.assertEqual(rest[:1], ['metadata'], args)
            self.calls.append(args)
            return metadata(len(self.calls), lambda: subprocess.CompletedProcess(
                args, 0, json.dumps(fake_metadata(self.root, {'y': (self.folder / 'libs' / 'y').resolve()})), ''))
        with mock.patch.object(fu.subprocess, 'run', run), contextlib.redirect_stdout(io.StringIO()):
            return fu.fix()

    def test_a_successful_run_writes_the_committed_generated_blocks(self):
        before = snapshot(self.folder)
        self.assertTrue(self.run_fix())
        self.assertGreater(len(self.calls), 1)
        self.assertEqual(snapshot(self.folder), before)

    def test_a_failed_or_interrupted_run_leaves_every_file_as_it_found_it(self):
        failure = 'error: failed to parse manifest: dependency `z` not found in `workspace.dependencies`\n'
        for name, text in COMMITTED.items():
            if name.endswith('/Cargo.toml') and '/crates/' in name:
                (self.folder / name).write_bytes(text.replace('\n', '\r\n').encode('utf-8'))
        unify = self.root / 'crates' / fu.UNIFY
        (unify / 'build.rs').write_bytes(b'fn main() {}\n')
        for path in (unify / 'host-linux' / 'src' / 'lib.rs', unify / 'host-linux' / 'Cargo.toml'):
            path.unlink()
        for folder in (unify / 'host-linux' / 'src', unify / 'host-linux'):
            folder.rmdir()
        before = snapshot(self.folder)
        for failing in (1, 2, 3):
            fail = lambda calls, real: (subprocess.CompletedProcess([], 101, '', failure) if calls == failing else real())
            with self.subTest(failing=failing), self.assertRaises(SystemExit) as stopped:
                self.calls.clear()
                self.run_fix(fail)
            self.assertIn(failure.strip(), stopped.exception.code)
            self.assertTrue(stopped.exception.code.endswith(fu.UNCHANGED))
            self.assertEqual(snapshot(self.folder), before)

        def interrupt(calls, real):
            if calls == 2:
                raise KeyboardInterrupt
            return real()
        self.calls.clear()
        with self.assertRaises(KeyboardInterrupt), contextlib.redirect_stderr(io.StringIO()) as told:
            self.run_fix(interrupt)
        self.assertEqual(told.getvalue().strip(), fu.UNCHANGED)
        self.assertEqual(snapshot(self.folder), before)
        self.assertIs(signal.getsignal(signal.SIGINT), signal.default_int_handler)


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
