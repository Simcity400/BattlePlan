"""Translate Boat jobs into Windows Cargo commands and select their deliverables."""
from pathlib import Path
import subprocess

TARGET = 'x86_64-pc-windows-msvc'


def cargo_command(mode, args):
    split = args.index('--') if '--' in args else len(args)
    options = ['--target', TARGET]
    if mode in {'artifacts', 'test'}:
        options.append('--message-format=json-render-diagnostics')
    if mode == 'test':
        return ['cargo', 'xwin', *args[:split], '--no-run', *options]
    return ['cargo', 'xwin', *args[:split], *options, *args[split:]]


def rust_runtime(source):
    sysroot = subprocess.check_output(['rustc', '--print', 'sysroot'], cwd=source, text=True).strip()
    return sorted((Path(sysroot) / 'lib' / 'rustlib' / TARGET / 'lib').glob('std-*.dll'))


def windows_outputs(event, target, runtime):
    if event.get('reason') == 'compiler-artifact':
        if 'dylib' in event['target']['kind']:
            yield from runtime
        for name in event['filenames']:
            path = Path(name)
            if not path.is_relative_to(target) or path.relative_to(target).parts[1:2] == ('build',):
                continue
            if path.suffix.lower() in {'.exe', '.dll', '.pdb'}:
                yield path
                pdb = path.with_suffix('.pdb')
                if pdb.is_file() and pdb != path:
                    yield pdb


def test_programs(events, packages, source):
    """From Cargo's messages and `cargo metadata` packages by id: the test programs, each with the package facts a test run sets; the binaries tests name; the files to send."""
    scripts = {event['package_id']: event.get('env', []) for event in events if event['reason'] == 'build-script-executed'}
    built = [event for event in events if event['reason'] == 'compiler-artifact' and event.get('executable')]
    programs = [event for event in built if event['profile'].get('test')]
    binaries = [event for event in built if not event['profile'].get('test') and 'bin' in event['target']['kind']]

    def package(event):
        found = packages[event['package_id']]
        facts = {key: found.get(key) for key in ('name', 'version', 'authors', 'description', 'homepage', 'repository', 'license', 'license_file', 'rust_version', 'readme')}
        return {**facts, 'manifest': Path(found['manifest_path']).relative_to(source).as_posix(), 'env': scripts.get(event['package_id'], [])}

    tests = [{'package': package(event), 'target': event['target']['name'], 'kind': event['target']['kind'], 'executable': Path(event['executable']).name, 'path': event['executable']} for event in programs]
    named = [{'package': packages[event['package_id']]['name'], 'name': event['target']['name'], 'executable': Path(event['executable']).name, 'path': event['executable']} for event in binaries]
    files = [item['path'] for item in tests + named]
    return files, tests, named
