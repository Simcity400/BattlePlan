#!/usr/bin/env python3
import base64
import re
import zlib
import fcntl
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tarfile
import tempfile
import time
import tomllib

ROOT = Path('/home/user/hoi4')
SRC = ROOT / 'src'
CLAIM = ROOT / 'claim'
STRANDED = ROOT / 'stranded'
MANIFEST = ROOT / 'source-manifest.json'

TARGET = ROOT / 'target-linux'
METADATA = ROOT / 'linux-cache-mtimes.json.gz'
BOOT_MARKER = ROOT / 'linux-cache-mtimes-boot'


def checkpoint():
    mtimes = {}
    for root in (SRC, TARGET, Path('/usr/local/cargo/registry/src')):
        for base, dirs, files in os.walk(root, followlinks=False):
            if root == SRC:
                dirs[:] = [name for name in dirs if name not in {'.git', 'node_modules', '.cargo-target'}]
            for name in ['', *dirs, *files]:
                path = Path(base) / name if name else Path(base)
                try:
                    mtimes[str(path)] = path.lstat().st_mtime_ns
                except FileNotFoundError:
                    pass
    with gzip.open(str(METADATA) + '.tmp', 'wt') as output:
        json.dump(mtimes, output)
    Path(str(METADATA) + '.tmp').replace(METADATA)
    BOOT_MARKER.write_text(Path('/proc/sys/kernel/random/boot_id').read_text())

def drain(process):
    """True once the job's process group is gone within five seconds; it is killed only while its leader is unreaped."""
    deadline = time.monotonic() + 5
    if process.poll() is None:
        try:
            os.killpg(process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        try:
            process.wait(timeout=max(0, deadline - time.monotonic()))
        except subprocess.TimeoutExpired:
            return False
    while time.monotonic() < deadline:
        try:
            os.killpg(process.pid, 0)
        except ProcessLookupError:
            return True
        except PermissionError:
            pass
        time.sleep(0.1)
    return False

def restore_metadata():
    boot = Path('/proc/sys/kernel/random/boot_id').read_text()
    if METADATA.exists() and (not BOOT_MARKER.exists() or BOOT_MARKER.read_text() != boot):
        with gzip.open(METADATA, 'rt') as source:
            mtimes = json.load(source)
        for name, stamp in mtimes.items():
            path = Path(name)
            if path.exists() or path.is_symlink():
                try:
                    os.utime(path, ns=(stamp, stamp), follow_symlinks=False)
                except FileNotFoundError:
                    pass
        BOOT_MARKER.write_text(boot)
        print(f'Restored {len(mtimes)} cached mtimes after clone/resume', file=sys.stderr)

def manifest():
    if MANIFEST.exists():
        expected = json.loads(MANIFEST.read_text())
        return {name: digest if (SRC / name).is_file() and not (SRC / name).is_symlink() and hashlib.sha256((SRC / name).read_bytes()).hexdigest() == digest else None for name, digest in expected.items()}
    result = {}
    for base, dirs, files in os.walk(SRC):
        dirs[:] = [d for d in dirs if d not in {'.git', 'node_modules', '.cargo-target', 'target'}]
        for name in files:
            path = Path(base) / name
            result[path.relative_to(SRC).as_posix()] = hashlib.sha256(path.read_bytes()).hexdigest()
    MANIFEST.write_text(json.dumps(result))
    return result

def owned(token):
    return (CLAIM / 'token').read_text() == token

def job_file(job, kind):
    """A job's `started` file, naming its process, and `outcome` file, its exit code and a build's artifacts: for a run that lost its connection to it."""
    return ROOT / f'job-{job}.{kind}'

def leave(job, kind, value):
    partial = job_file(job, 'part')
    partial.write_text(json.dumps(value))
    partial.replace(job_file(job, kind))

def process_start(pid):
    """When a live process started, which tells it from a later one given the same id; None once it has ended."""
    try:
        fields = (Path('/proc') / str(pid) / 'stat').read_text().rsplit(')', 1)[1].split()
    except (FileNotFoundError, ProcessLookupError):
        return None
    return None if fields[0] == 'Z' else fields[19]

def boot_id():
    return Path('/proc/sys/kernel/random/boot_id').read_text()

def compiling():
    """True while Cargo, a compiler or a compile cache a job left behind still runs."""
    for comm in Path('/proc').glob('[0-9]*/comm'):
        try:
            if comm.read_text().strip() in {'cargo', 'cargo-xwin', 'rustc', 'sccache'}:
                return True
        except OSError:
            pass
    return False

def receive(spec, token):
    """The uploaded source bundle, verified and unpacked; returns its directory."""
    kind, name, digest = spec.split(':')
    if kind == 'parts':
        parts = sorted(ROOT.glob(name + '.b64-*'))
        data = base64.b64decode(''.join(part.read_text() for part in parts))
    else:
        parts = [ROOT / name]
        data = parts[0].read_bytes()
    for part in parts:
        part.unlink()
    if hashlib.sha256(data).hexdigest() != digest:
        raise RuntimeError('Source bundle checksum mismatch')
    incoming = ROOT / ('incoming-' + token)
    incoming.mkdir(exist_ok=True)
    with tarfile.open(fileobj=io.BytesIO(data), mode='r:xz') as archive:
        for member in archive.getmembers():
            path = Path(member.name)
            if not member.isfile() or path.is_absolute() or '..' in path.parts or path.parts[0] not in {'files', 'delta.json'}:
                raise RuntimeError(f'Unexpected source bundle entry: {member.name}')
            destination = incoming / path
            destination.parent.mkdir(parents=True, exist_ok=True)
            with archive.extractfile(member) as source, destination.open('wb') as output:
                shutil.copyfileobj(source, output)
    return incoming

def apply(incoming):
    """Brings the tree to the uploaded manifest; the caller holds the claim and the running lock."""
    delta = json.loads((incoming / 'delta.json').read_text())
    old = manifest()
    deleted = set(delta['deleted'])
    new = {name: digest for name, digest in old.items() if name not in deleted}
    new.update(delta['changed'])
    if hashlib.sha256(json.dumps(new, sort_keys=True).encode()).hexdigest() != delta['digest']:
        raise RuntimeError('The tree and the uploaded changes do not add up to the worktree')
    changed = [name for name, digest in delta['changed'].items() if old.get(name) != digest]
    for name in changed:
        if hashlib.sha256((incoming / 'files' / name).read_bytes()).hexdigest() != new[name]:
            raise RuntimeError(f'Upload checksum mismatch: {name}')
    for name in new:
        safe_path(name)
    MANIFEST.unlink(missing_ok=True)
    for name in old.keys() - new.keys():
        path = safe_path(name)
        if path.exists():
            path.unlink()
    old_dirs = {parent.as_posix() for name in old for parent in Path(name).parents if parent != Path('.')}
    new_dirs = {parent.as_posix() for name in new for parent in Path(name).parents if parent != Path('.')}
    for name in sorted(old_dirs - new_dirs, key=lambda name: name.count('/'), reverse=True):
        path = safe_path(name)
        if path.is_dir():
            shutil.rmtree(path)
    for name in changed:
        path = safe_path(name)
        path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(incoming / 'files' / name, path)
    temporary = MANIFEST.with_suffix('.tmp')
    temporary.write_text(json.dumps(new))
    temporary.replace(MANIFEST)
    print(f'Source synchronized: {len(changed)} changed, {len(old.keys() - new.keys())} deleted, {len(new)} total', file=sys.stderr, flush=True)

def pack(paths, bundle):
    """Packs the named files, by their own names, into an xz tar; returns where it is, its size and SHA-256."""
    with bundle.open('wb') as compressed:
        packer = subprocess.Popen(['xz', '-T0', '-2', '-c'], stdin=subprocess.PIPE, stdout=compressed)
        with tarfile.open(fileobj=packer.stdin, mode='w|') as archive:
            for name in paths:
                path = Path(name)
                archive.add(path, arcname=path.name, recursive=False)
        packer.stdin.close()
        if packer.wait():
            raise RuntimeError('Artifact compression failed')
    return {'path': str(bundle), 'size': bundle.stat().st_size, 'sha256': hashlib.sha256(bundle.read_bytes()).hexdigest()}

def safe_path(name):
    p = SRC / name
    if not name or name.startswith('/') or '..' in Path(name).parts or p.is_symlink():
        raise RuntimeError(f'Unsafe source path: {name}')
    parent = p.parent
    while parent != SRC:
        if parent.is_symlink():
            raise RuntimeError(f'Symlinked source directory: {parent}')
        parent = parent.parent
    return p

def prepare(mode):
    os.environ.update(CARGO_TARGET_DIR=str(TARGET), CARGO_INCREMENTAL='0')
    memory_gib = os.sysconf('SC_PAGE_SIZE') * os.sysconf('SC_PHYS_PAGES') / (1024 ** 3)
    os.environ['CARGO_BUILD_JOBS'] = str(max(1, min(os.cpu_count() or 1, int(memory_gib / (1.2 if mode == 'clippy' else 2.2)))))
    for key in list(os.environ):
        if key.startswith('MBX_') or key in {'RUSTC_WRAPPER', 'RUSTC_WORKSPACE_WRAPPER', 'CARGO_BUILD_TARGET'}:
            del os.environ[key]
    setup = (SRC / 'tools/linux-setup.sh').read_bytes().replace(b'\r\n', b'\n')
    stamp = ROOT / 'linux-packages.sha256'
    digest = hashlib.sha256(setup).hexdigest()
    if not stamp.exists() or stamp.read_text() != digest:
        subprocess.run(['bash', '-s', '--', '--packages'], input=setup, check=True)
        if not shutil.which('xauth'):
            subprocess.run(['sudo', 'apt-get', 'install', '-y', 'xauth'], check=True)
        stamp.write_text(digest)
    channel = tomllib.loads((SRC / 'rust-toolchain.toml').read_text())['toolchain']['channel']
    os.environ['RUSTUP_TOOLCHAIN'] = channel
    if subprocess.run(['cargo', 'clippy', '--version'], cwd=SRC).returncode:
        subprocess.run(['rustup', 'toolchain', 'install', channel, '--profile', 'minimal', '--component', 'clippy'], check=True)


def run_job(mode, args, artifacts):
    command = ['cargo', *args]
    shader = None
    if mode == 'headless':
        command = ['cargo', 'run', '--release', '-p', 'app-shell', '--bin', 'battleplan', '--',
                   '--headless', '--data', str(artifacts / 'data'), '--shot', str(artifacts / 'shot.png'),
                   '--snapshot', str(artifacts / 'snapshot.json'), *args]
    if mode in {'test', 'headless'}:
        command = ['xvfb-run', '--auto-servernum', '--server-args=-screen 0 1920x1080x24 -nolisten tcp -dpi 96 -noreset', *command]
    if mode == 'headless' or mode in {'test', 'build', 'artifacts'} and needs_shader_compiler(args):
        profile = args[args.index('--profile') + 1] if '--profile' in args else 'release' if '--release' in args or mode == 'headless' else 'debug'
        directory = {'dev': 'debug', 'test': 'debug', 'bench': 'release'}.get(profile, profile)
        stage = ['--cargo-profile', directory]
        log = artifacts / 'dxc.log'
        if ci.stage_shader_compiler(stage, log, root=SRC):
            raise RuntimeError(log.read_text(errors='replace'))
        shader = TARGET / directory / 'libdxcompiler.so'
        shutil.copy2(shader.parent / 'deps' / shader.name, shader)
    if mode == 'artifacts':
        command.insert(2, '--message-format=json-render-diagnostics')
    print('Remote command: ' + ' '.join(command), flush=True)
    process = subprocess.Popen(command, cwd=SRC, stdout=subprocess.PIPE, text=True, errors='replace', start_new_session=True)
    matched = 0
    outputs = []
    try:
        for line in process.stdout:
            if mode == 'artifacts':
                event = json.loads(line)
                if event.get('executable'):
                    outputs.append(Path(event['executable']))
                elif event.get('reason') == 'compiler-artifact' and set(event['target']['kind']) & {'cdylib', 'staticlib'}:
                    outputs.extend(Path(path) for path in event['filenames'])
            else:
                print(line, end='', flush=True)
                if mode == 'test' and (summary := re.match(r'^test result: ok\. (\d+) passed;', line)):
                    matched += int(summary[1])
        code = process.wait()
    finally:
        if not drain(process):
            STRANDED.write_text(f'{token}\n{boot_id()}')
    if not code and mode == 'test' and not matched:
        print('The named test did not run.', file=sys.stderr)
        code = 1
    if mode == 'headless':
        outputs = [artifacts / 'shot.png', artifacts / 'snapshot.json']
    elif mode == 'artifacts' and shader:
        outputs.append(shader)
    return code, outputs


def needs_shader_compiler(args):
    crates = ci.crates_from_manifests(SRC)
    platform = ci.load_pipeline((SRC / 'tools/ci.toml').read_text()).platforms['linux']
    graph = ci.platform_graph(crates, platform)
    packages = {args[index + 1] for index, arg in enumerate(args[:-1]) if arg == '-p'}
    reach = ci.test_reach(graph, packages) | packages if args[0] == 'test' else ci.library_reach(graph, packages)
    return 'shader-pipeline' in reach


mode = sys.argv[1]
if mode == 'acquire':
    token = sys.argv[2]
    try:
        CLAIM.mkdir()
    except FileExistsError:
        holder = (CLAIM / 'token').read_text() if (CLAIM / 'token').exists() else None
        with (ROOT / 'running.lock').open('a') as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                print('busy')
                print('VM is still finishing a detached job', file=sys.stderr)
                sys.exit(73)
            if STRANDED.exists() and STRANDED.read_text() == f'{holder}\n{boot_id()}':
                print('VM holds processes a job could not stop; refusing to overlap', file=sys.stderr)
                sys.exit(73)
            if compiling():
                print('busy')
                print('VM is still finishing a detached job', file=sys.stderr)
                sys.exit(73)
            MANIFEST.unlink(missing_ok=True)
            shutil.rmtree(CLAIM)
            CLAIM.mkdir()
            print('Took over the claim of a run that ended without releasing it', file=sys.stderr)
    STRANDED.unlink(missing_ok=True)
    (CLAIM / 'token').write_text(token)
    for leftover in [*ROOT.glob('artifacts-*'), *ROOT.glob('incoming-*'), *ROOT.glob('runner-*.b64-*'), *ROOT.glob('job-*')]:
        if leftover.is_dir() and not leftover.is_symlink():
            shutil.rmtree(leftover)
        else:
            leftover.unlink()
    restore_metadata()
    print(base64.b64encode(zlib.compress(json.dumps(manifest()).encode())).decode())
elif mode == 'release':
    token = sys.argv[2]
    if CLAIM.exists() and owned(token):
        with (ROOT / 'running.lock').open('a') as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                sys.exit(73)
            shutil.rmtree(CLAIM)
elif mode == 'outcome':
    job = sys.argv[2]
    try:
        started = json.loads(job_file(job, 'started').read_text())
    except FileNotFoundError:
        print('The job has not started', file=sys.stderr)
        sys.exit(78)
    if started['boot'] == boot_id() and process_start(started['pid']) == started['start']:
        sys.exit(74)
    path = job_file(job, 'outcome')
    if not path.exists():
        print('The job ended without leaving its outcome', file=sys.stderr)
        sys.exit(1)
    print(path.read_text())
elif mode in {'clippy', 'build', 'artifacts', 'test', 'headless'}:
    token, job, source, *args = sys.argv[2:]
    with (ROOT / 'running.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if not owned(token):
            sys.exit('The job lost its sandbox claim')
        leave(job, 'started', {'pid': os.getpid(), 'start': process_start(os.getpid()), 'boot': boot_id()})
        result = {'exit': 1}
        try:
            incoming = receive(source, token)
            try:
                apply(incoming)
            finally:
                shutil.rmtree(incoming)
            prepare(mode)
            sys.path.insert(0, str(SRC / 'tools'))
            import ci
            with tempfile.TemporaryDirectory(dir=ROOT) as scratch:
                code, outputs = run_job(mode, args, Path(scratch))
                if not code and outputs:
                    if len({path.name for path in outputs}) != len(set(outputs)):
                        raise RuntimeError('The selected Cargo targets produce duplicate artifact names')
                    result['artifacts'] = []
                    for path in sorted(set(outputs)):
                        with path.open('rb') as handle:
                            result['artifacts'].append({'path': str(path), 'sha256': hashlib.file_digest(handle, 'sha256').hexdigest()})
                    result['bundle'] = pack(sorted(set(outputs)), ROOT / ('artifacts-' + token + '.tar.xz'))
                result['exit'] = code
        finally:
            checkpoint()
            leave(job, 'outcome', result)
            if owned(token) and not STRANDED.exists():
                shutil.rmtree(CLAIM)
        sys.exit(result['exit'])
else:
    sys.exit(f'Unknown Boat job {mode}')
