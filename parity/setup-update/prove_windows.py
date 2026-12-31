"""Build and extract one Windows setup. --rehearse runs private copies of both installers on a new, redirected profile.

Run from the checkout containing the Rust setup and the Blood switch. The output folder must be new.
Only the redirected builds run here. Never publish, fetch, or sign.

--ship DIR exercises the last Rust release, two updates, removal, a fresh installation and the proposed Rust downgrade and removal.
Each Blood install must open the copied recording through its registered command. Run under a card ticket. The app runs headlessly
so its windowed startup cannot register the private installation in the real user's Installed Apps.

    python tools/blood.py ticket card -- python parity/setup-update/prove_windows.py --out NEW --ship DIR
        --rust-release FOLDER_WITH_SETUP_AND_SHA256SUMS --rust-commit COMMIT_OF_THAT_RELEASE --recording FILE
"""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
import uuid
import winreg
import zipfile

ROOT = Path(__file__).resolve().parents[2]
WINDOWS = Path("packaging/windows")
SETUP_FILES = ("BattlePlan.nsi", "setup_coordination.nsh", "setup_recovery.nsh", "user-path.ps1", "uninstall-data.ps1")
EXTRA = {"SDL3.dll", "wgpu_native.dll"}


def need(ok, why):
    if not ok:
        raise RuntimeError(why)


def once(text, before, after):
    need(text.count(before) == 1, f"Setup changed at {before!r}. Check isolation before running.")
    return text.replace(before, after)


def fault(source):
    """Publish the staged app as proof only at the failed, locked licence move."""
    publish = "!macro BP_PUBLISH_FILE name\n"
    source = once(source, publish, publish + r'''  !if "${name}" == "${BP_APP_EXE}"
    InitPluginsDir
    System::Call 'kernel32::CopyFileW(w "$BpStage\${name}", w "$PLUGINSDIR\staged.bin", i 1) i .r0'
    StrCmp $0 1 0 bp_transaction_failed
  !endif
  !if "${name}" == "${BP_LICENSE_FILE}"
    ClearErrors
    FileOpen $9 "$INSTDIR\${name}" a
    IfErrors bp_transaction_failed
  !endif
''')
    move = r"""  System::Call 'kernel32::MoveFileTransactedW(w "$BpStage\${name}", w "$INSTDIR\${name}", p 0, p 0, i 1, p $BpTransaction) i .r0'"""
    return once(source, move, r'''  !if "${name}" == "${BP_LICENSE_FILE}"
    !ifndef BP_PROOF_GRAPHICS
      !error "The licence must follow both graphics DLLs and the app"
    !endif
''' + move[:-1] + r''' ?e'
    Pop $1
    FileClose $9
    StrCmp $0 0 0 bp_transaction_failed
    ; ERROR_SHARING_VIOLATION or ERROR_TRANSACTIONAL_CONFLICT
    StrCmp $1 32 +2
    StrCmp $1 6800 0 bp_transaction_failed
    System::Call 'kernel32::CopyFileW(w "$PLUGINSDIR\staged.bin", w "$EXEDIR\replaced.bin", i 1) i .r0'
    Goto bp_transaction_failed
  !else
''' + move + r'''
    !if "${name}" == "${BP_APP_EXE}"
      !define BP_PROOF_APP
    !else if "${name}" == "${BP_SDL_DLL}"
      !ifdef BP_PROOF_APP
        !define BP_PROOF_SDL
      !endif
    !else if "${name}" == "${BP_GRAPHICS_DLL}"
      !ifdef BP_PROOF_SDL
        !define BP_PROOF_GRAPHICS
      !endif
    !endif
  !endif''')


def private_setup(pack, sources, stage, version, profile, key, compiler, name, starts=False):
    """Redirect shell folders and every registry target, including PATH. Keep setup's actual file operations. `starts`: setup
    starts the staged program before it publishes it, as it does for a user."""
    folder = profile / name
    folder.mkdir()
    for filename in SETUP_FILES:
        if not (sources / filename).is_file():
            need(name == "released" and filename == "setup_recovery.nsh", f"{sources / filename} is missing")
            continue
        text = (sources / filename).read_text(encoding="utf-8-sig")
        if filename == "user-path.ps1":
            text = once(text, "CreateSubKey('Environment')", f"CreateSubKey('{key}\\Environment')")
        elif filename.endswith((".nsi", ".nsh")):
            for variable in ("LOCALAPPDATA", "APPDATA", "SMPROGRAMS", "DESKTOP"):
                text = text.replace("$" + variable, str(profile / variable))
            text = text.replace("Software\\", key + "\\Software\\")
            need(not re.search(r"\$(?:LOCALAPPDATA|APPDATA|SMPROGRAMS|DESKTOP)\b", text), f"{filename} still names a folder of the user")
            text = text.replace(r"Local\BattlePlan.Setup", "Local\\" + profile.name)
            text = text.replace(r"Global\BattlePlan.Setup", "Global\\" + profile.name)
            text = text.replace(r"\\.\pipe\BattlePlan.", "\\\\.\\pipe\\" + profile.name + ".")
            text = re.sub(r"(?m)^[ \t]*(?:SendMessage .*HWND_BROADCAST|System::Call 'shell32::SHChangeNotify).*", "", text)
            need("HWND_BROADCAST" not in text and "SHChangeNotify" not in text, f"{filename} still notifies the user's shell")
            if filename == "setup_recovery.nsh":
                launch = r"""nsExec::Exec /TIMEOUT=120000 '"$BpStage\${BP_CLI_EXE}" --help'"""
                if not starts:
                    text = once(text, launch, "Push 0")
                if name == "fault":
                    text = fault(text)
                create = "!macro BP_BEGIN_STAGE\n"
                text = once(text, create, create + r'''  ${If} ${FileExists} "$EXEDIR\low-room"
    Delete "$EXEDIR\low-room"
    Goto bp_payload_failed
  ${EndIf}
''')
            elif filename == "setup_coordination.nsh":
                need(text.count("session stop") == 1, "Unexpected call to the installed CLI")
                text = once(text, r'"$INSTDIR\${BP_CLI_EXE}" session stop',
                            f'"{sys.executable}" -I -S "{profile / "session.py"}" session stop')
            else:
                text = once(text, r'${__FILEDIR__}\assets\setup.bmp', str(sources / "assets/setup.bmp"))
                if name not in ("fault", "released"):
                    lay = r'  File "${BP_STAGE_DIR}\${name}"'
                    text = once(text, lay, r'''  !if "${name}" == "${BP_LICENSE_FILE}"
    ${If} ${FileExists} "$EXEDIR\interrupt"
      System::Call 'kernel32::ExitProcess(i 77)'
    ${EndIf}
  !endif
''' + lay)
        (folder / filename).write_text(text, encoding="utf-8-sig")
    _, label, other, vi = pack.parse_version(version)
    exe = folder / "probe.exe"
    icon = sources.parents[1] / pack.load_shipped_spec()["product"]["icons"][label]
    pack.compile_nsis(compiler, folder / "BattlePlan.nsi", stage, icon, exe, version, vi, label, other, None)
    return exe


def remove_key(key):
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as held:
        for _ in range(winreg.QueryInfoKey(held)[0]):
            remove_key(key + "\\" + winreg.EnumKey(held, 0))
    winreg.DeleteKey(winreg.HKEY_CURRENT_USER, key)


def digests(folder):
    result = {}
    for path in folder.iterdir():
        if path.is_file():
            with path.open("rb") as stream:
                result[path.name] = hashlib.file_digest(stream, "sha256").hexdigest()
    return result


def released_rust(pack, smoke, source, target, names):
    """Read the previous setup as an archive. Only its verified install files reach our private NSIS build."""
    listing = json.loads((source / "windows-package-manifest.json").read_text(encoding="utf-8"))
    need(listing["platform"] == "windows-x86_64", "Expected a Windows Rust release")
    setup = listing["installer"]
    name = setup["filename"]
    need(Path(name).name == name and name.endswith(".exe"), "Invalid Rust installer filename")
    installer = source / name
    need(pack.sha256_file(installer) == setup["sha256"], "Rust installer differs from its manifest")
    files = {entry["path"]: entry["sha256"] for entry in listing["entries"]
             if entry["location"] == "install_dir" and entry["origin"] != "nsis_generated"}
    need(files.keys() == names, "The Rust payload differs from the previous setup's file list")
    stage = smoke.extract_installer(installer, target)
    need(digests(stage) == files, "Extracted Rust files differ from the manifest")
    print(f"Verified {len(files)} files from {installer}, SHA-256 {setup['sha256']}", flush=True)
    return stage, listing["version"], files


def setup_scripts(commit, target):
    """Read just the Windows setup from Git, even in a sparse checkout."""
    archive = subprocess.check_output(["git", "archive", "--format=zip", commit, "--", WINDOWS.as_posix()], cwd=ROOT)
    with zipfile.ZipFile(io.BytesIO(archive)) as files:
        files.extractall(target)
    return target / WINDOWS


def last_release(pack, smoke, folder, commit, target):
    """The last Rust release as its users have it: the files of the published setup, checked by its SHA256SUMS, and the scripts of its commit."""
    sums = {}
    for line in (folder / "SHA256SUMS").read_text(encoding="utf-8").splitlines():
        if line.strip():
            digest, filename = line.split(maxsplit=1)
            sums[filename] = digest
    names = [name for name in sums if re.fullmatch(r"\*?battleplan-[0-9A-Za-z.-]+-x64-setup\.exe", name)]
    need(len(names) == 1, f"{folder / 'SHA256SUMS'} names {len(names)} Windows setups")
    installer = folder / names[0].removeprefix("*")
    need(pack.sha256_file(installer) == sums[names[0]], f"{installer} is not the published file")
    version = re.fullmatch(r"battleplan-(.+)-x64-setup\.exe", installer.name)[1]
    pack.parse_version(version)
    tag = f"refs/tags/v{version}"
    revision = subprocess.check_output(["git", "rev-parse", "--verify", "--end-of-options", f"{commit}^{{commit}}"], cwd=ROOT, text=True).strip()
    tagged = subprocess.check_output(["git", "rev-parse", "--verify", f"{tag}^{{commit}}"], cwd=ROOT, text=True).strip()
    need(revision == tagged, f"The supplied setup sources differ from {tag}")
    unpacked = smoke.extract_installer(installer, target / "files")
    stage = target / "stage"
    stage.mkdir()
    for path in unpacked.iterdir():
        if path.is_file() and path.name != "uninstall.exe":
            shutil.copyfile(path, stage / path.name)
    scripts = setup_scripts(revision, target / "scripts")
    files = digests(stage)
    spec = pack.load_shipped_spec(scripts / "shipped.json")
    expected = {entry["path"] for entry in spec["entries"]
                if entry["location"] == "install_dir" and entry["origin"] != "nsis_generated"}
    need(files.keys() == expected, f"Unexpected Rust payload: {files.keys()}")
    print(f"{installer.name}, SHA-256 {sums[names[0]]}: {len(files)} files, scripts of {revision}", flush=True)
    return stage, version, files, scripts


def rehearse(pack, fixtures, smoke, out, laid, compiler, manifest, uninstall_first, rust_package, life=None):
    profile = out / ("BPProof-" + uuid.uuid4().hex)
    need(all(c not in str(profile) + sys.executable for c in "$'"), "Choose a simple path for the NSIS rehearsal")
    profile.mkdir()
    key = "Software\\" + profile.name
    env = {name: held for name, held in os.environ.items() if not name.upper().startswith("BATTLEPLAN_")}
    env.update(USERPROFILE=str(profile), TMP=str(profile), TEMP=str(profile))
    for name in ("LOCALAPPDATA", "APPDATA", "SMPROGRAMS", "DESKTOP"):
        (profile / name).mkdir()
        env[name] = str(profile / name)
    install = profile / "LOCALAPPDATA/Programs/BattlePlan"
    receipt = profile / "session.txt"
    (profile / "session.py").write_text('''import os, sys
from pathlib import Path
root = Path(__file__).parent
assert Path(os.environ["LOCALAPPDATA"]) == root / "LOCALAPPDATA"
assert Path(os.environ["APPDATA"]) == root / "APPDATA"
with (root / "session.txt").open("a", encoding="utf-8") as log:
    print(" ".join(sys.argv[1:]), file=log)
''', encoding="utf-8")
    receipt.touch()
    kept = {profile / "LOCALAPPDATA/BattlePlan/captures/test.battleplan": b"recording",
            profile / "LOCALAPPDATA/BattlePlan/agent/sessions/test/out/result.json": b"{}",
            profile / "APPDATA/BattlePlan/settings.json": b'{"version":2,"document":{}}',
            profile / "APPDATA/BattlePlan/pages.json": b'{"version":1,"pages":[]}',
            profile / "APPDATA/BattlePlan/campaign-notes.json": b'{"version":1,"notes":[]}'}
    if life:
        release, commit, recording, stage = life
        documents = json.loads((ROOT / "e2e/defaults.json").read_text(encoding="utf-8"))
        kept[profile / "LOCALAPPDATA/BattlePlan/captures/test.battleplan"] = recording.read_bytes()
        for name, version, held in (("settings.json", 2, "settings"), ("pages.json", 3, "layouts"), ("campaign-notes.json", 1, "notes")):
            kept[profile / "APPDATA/BattlePlan" / name] = json.dumps({"version": version, "document": documents[held]}).encode()
    for path, content in kept.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
    if life:
        old, old_version, expected, scripts = last_release(pack, smoke, release, commit, profile / "release")
    else:
        previous_version = "0.1.0" if manifest["version"] != "0.1.0" else "0.0.1"
        prior = profile / "old"
        stage = out / "package/stage"
        fixtures.create_synthetic_prebuilt(prior, previous_version, "Alpha")
        for name in ("dxil.dll", "dxcompiler.dll"):
            shutil.copyfile(prior / "SDL3.dll", prior / name)
        for name in ("LICENSE", "THIRD-PARTY-NOTICES.txt"):
            shutil.copyfile(stage / name, prior / name)
        prior_files = digests(prior)
        expected = {name: digest for name, digest in prior_files.items() if name not in EXTRA}
        scripts = ROOT / WINDOWS if (ROOT / WINDOWS).is_dir() else setup_scripts("HEAD", profile / "rust-scripts")
        if rust_package:
            old, old_version, expected = released_rust(pack, smoke, rust_package, profile / "rust-stage", expected.keys())
        else:
            old, old_version = prior, previous_version
            print(f"Rehearsing the Rust setup with {old_version} stand-ins on {profile}", flush=True)
    rust = private_setup(pack, scripts, old, old_version, profile, key, compiler, "released" if life else "rust")
    new = private_setup(pack, laid / WINDOWS, stage, manifest["version"], profile, key, compiler, "new", starts=bool(life))
    if life:
        proposed = setup_scripts("HEAD", profile / "proposed")
        downgrade = private_setup(pack, proposed, old, old_version, profile, key, compiler, "rust")
    broken = None if life else private_setup(pack, laid / WINDOWS, stage, manifest["version"], profile, key, compiler, "fault")
    expected_new = {entry["path"]: entry["sha256"] for entry in manifest["entries"]
                    if entry["location"] == "install_dir" and entry["origin"] != "nsis_generated"}
    uninstall = install / "uninstall.exe"

    def value(subkey, name):
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key + "\\" + subkey) as handle:
                return winreg.QueryValueEx(handle, name)[0]
        except FileNotFoundError:
            return None

    def run(exe, *, stop=None, remove_settings=False, extra_flags=()):
        log = profile / (exe.parent.name + ".log")
        flags = ["/S", "/P", f"/LOG={log}", *extra_flags]
        if remove_settings:
            flags.append("/REMOVESETTINGS")
        command = [exe, *flags]
        if exe == uninstall:
            copy = shutil.copyfile(uninstall, profile / "remove.exe")
            command = subprocess.list2cmdline([copy, *flags]) + f" _?={install}"
        wanted = receipt.read_text(encoding="utf-8")
        if (install / "battleplan-cli.exe").is_file():
            wanted += "session stop --all --keep\n"
        proof = exe.parent / "replaced.bin"
        if exe == broken:
            need(not proof.exists(), f"Old rollback proof: {proof}")
        if stop:
            (exe.parent / stop).touch(exist_ok=False)
        try:
            status = subprocess.run(command, cwd=profile, env=env, timeout=120).returncode
            if stop == "low-room":
                need(not (exe.parent / stop).exists(), "Setup stopped before the low-room check")
        finally:
            if stop:
                (exe.parent / stop).unlink(missing_ok=True)
        expected_codes = (77,) if stop == "interrupt" else (1603, 2) if exe == broken or stop else (0,)
        need(status in expected_codes, f"{exe} returned {status}, see {log}")
        if exe == broken:
            need(proof.is_file() and pack.sha256_file(proof) == expected_new["battleplan.exe"],
                 f"Missing or wrong staged app at the locked licence move, see {log}")
            proof.unlink()
        need(receipt.read_text(encoding="utf-8") == wanted, f"{exe} sent the wrong session stop command")
        for path, content in kept.items():
            if remove_settings and path.parent == profile / "APPDATA/BattlePlan":
                need(not path.exists(), f"{path} survived uninstall with /REMOVESETTINGS")
            else:
                need(path.read_bytes() == content, f"{path} changed")

    def verify(files, version):
        need(uninstall.is_file(), "No uninstaller")
        need(set(install.iterdir()) == {install / n for n in files} | {uninstall}, f"Wrong files: {list(install.iterdir())}")
        actual = digests(install)
        need(all(actual[n] == v for n, v in files.items()), "Installed bytes differ")
        need(value(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\BattlePlan", "DisplayVersion") == version, "Wrong version")
        need(value(r"Software\Classes\BattlePlan.Recording\shell\open\command", "") ==
             f'"{install / "battleplan.exe"}" --recording "%1"', "Wrong recording association")
        need(value(r"Software\Classes\.battleplan\OpenWithProgids", "BattlePlan.Recording") == "", "Missing OpenWith")
        need(value(r"Software\Classes\BattlePlan.Recording\DefaultIcon", "") == f'"{install / "battleplan.exe"}",0',
             "Wrong recording icon")
        need(value(r"Software\BattlePlan\Capabilities\FileAssociations", ".battleplan") == "BattlePlan.Recording",
             "Missing Default Apps association")
        need(value("Environment", "Path") == str(install), "Wrong private CLI path")

    def shortcuts(version, *, create=False):
        """Keep one shortcut in each place across both channel changes, and leave the other two off."""
        _, label, _, _ = pack.parse_version(version)
        links = {profile / "SMPROGRAMS" / f"BattlePlan ({label}).lnk": install / "battleplan.exe",
                 profile / "DESKTOP" / f"BattlePlan Recorder ({label}).lnk": install / "battleplan-recorder.exe"}
        command = r"""
$ErrorActionPreference = 'Stop'
$shell = New-Object -ComObject WScript.Shell
foreach ($item in ($env:BP_LINKS | ConvertFrom-Json)) {
    $link = $shell.CreateShortcut($item.path)
    if ($env:BP_CREATE -eq 'yes') {
        $link.TargetPath = $item.target
        $link.Save()
    } elseif ($link.TargetPath -ine $item.target) { throw "Wrong target for $($item.path)" }
}
"""
        items = [{"path": str(path), "target": str(target)} for path, target in links.items()]
        subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-Command", command],
                       env=dict(env, BP_LINKS=json.dumps(items), BP_CREATE="yes" if create else "no"),
                       cwd=profile, timeout=30, check=True)
        found = {link for folder in ("DESKTOP", "SMPROGRAMS") for link in (profile / folder).rglob("*.lnk")}
        need(found == links.keys(), f"Wrong shortcuts: {found}")

    def recovery(first, other, files, version):
        run(first, stop="interrupt")
        need(not digests(install), "Interrupted first install published partial files")
        run(other)
        verify(files, version)
        good = digests(install)
        for retry in (first, other):
            run(first, stop="interrupt")
            need(good == digests(install), "Interrupted extraction changed the live installation")
            run(retry, stop="low-room")
            need(good == digests(install), "Retry with insufficient space damaged the fallback")
            run(retry, stop="interrupt")
            need(good == digests(install), "Second interruption lost the last complete installation")
            run(broken)
            need(good == digests(install), "A locked file exposed a mixed generation")
        run(uninstall)
        need(not install.exists(), "Removal left an interrupted update")
        print(f"PASS {first.parent.name} interrupted, {other.parent.name} installed, low room, "
              f"two interruptions, failed retry, removal ({len(good)} originals)", flush=True)

    def gone():
        need(not install.exists(), "Install folder survived removal")
        need(value("Environment", "Path") is None, "CLI path survived removal")
        need(value(r"Software\Classes\BattlePlan.Recording\shell\open\command", "") is None, "Recording association survived removal")
        need(value(r"Software\Classes\.battleplan\OpenWithProgids", "BattlePlan.Recording") is None, "OpenWith survived removal")
        need(value(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\BattlePlan", "DisplayVersion") is None, "Version survived removal")
        need(not any(link for folder in ("DESKTOP", "SMPROGRAMS") for link in (profile / folder).rglob("*.lnk")), "Shortcuts survived removal")

    def started(turn):
        """Starts what is installed, each program by its version and the app by the command behind a recording's icon."""
        versions = smoke.compiled_versions(install, manifest["version"], profile)
        installed_bytes = sum(path.stat().st_size for path in install.iterdir())
        print(f"{installed_bytes:,} bytes installed including the uninstaller, {versions}", flush=True)
        campaign = profile / "LOCALAPPDATA/BattlePlan/captures/test.battleplan"
        script, shot, snapshot = (profile / f"{turn}.{kind}" for kind in ("json", "png", "snapshot.json"))
        script.write_text(json.dumps(["settle"]), encoding="utf-8")
        opened = value(r"Software\Classes\BattlePlan.Recording\shell\open\command", "").replace("%1", str(campaign))
        isolated = dict(env, APPDATA=str(profile / "empty-roaming"), LOCALAPPDATA=str(profile / "empty-local"))
        words = subprocess.list2cmdline(["--headless", "--data", profile / "APPDATA", "--script", script,
                                       "--snapshot", snapshot, "--shot", shot, "--size", "1280x720"])
        began = time.monotonic()
        done = subprocess.run(f"{opened} {words}", cwd=profile, env=isolated, capture_output=True, timeout=120)
        (profile / f"{turn}.log").write_bytes(done.stdout + done.stderr)
        need(done.returncode == 0 and shot.is_file() and snapshot.is_file(), f"The installed app ended with {done.returncode}, see {profile / f'{turn}.log'}")
        shown = json.loads(snapshot.read_text(encoding="utf-8"))["app"].get("shown")
        need(shown and Path(shown["path"]).samefile(campaign), f"The installed app did not show the requested recording: {shown}")
        need(shot.read_bytes().startswith(b"\x89PNG\r\n\x1a\n"), "The installed app did not draw a PNG")
        for path, content in kept.items():
            need(path.read_bytes() == content, f"{path} changed when the installed app opened it")
        print(f"PASS {turn}: three programs say {manifest['version']}, the app opened the recording in {time.monotonic() - began:.1f} s, picture {shot.stat().st_size:,} bytes", flush=True)

    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, key):
        pass
    try:
        if life:
            run(rust)
            verify(expected, old_version)
            shortcuts(old_version, create=True)
            print(f"PASS {old_version} installed by its own setup", flush=True)
            for turn in ("update-over-the-last-release", "update-over-itself"):
                run(new)
                verify(expected_new, manifest["version"])
                shortcuts(manifest["version"])
                started(turn)
            run(uninstall)
            gone()
            run(new)
            verify(expected_new, manifest["version"])
            started("first-installation")
            run(downgrade)
            verify(expected, old_version)
            print("PASS proposed Rust downgrade removed both graphics libraries", flush=True)
            run(uninstall)
            gone()
            print("PASS Blood and Rust removed, preserved settings, pages, notes and the recording", flush=True)
            return
        recovery(new, rust, expected, old_version)
        recovery(rust, new, expected_new, manifest["version"])
        run(rust)
        verify(expected, old_version)
        before = digests(install)
        run(new, stop="interrupt")
        need(before == digests(install), "Interrupted extraction modified live files")
        run(broken)
        during = expected_new["battleplan.exe"]
        need(during != before["battleplan.exe"], "The new app is identical to the old app")
        verify(expected, old_version)
        need(before == digests(install), "Rollback changed the original files")
        print(f"PASS interrupted upgrade and failed retry, staged {during}, kept all {len(before)} originals", flush=True)
        (install / "WebView2Loader.dll").write_bytes(b"old loader")
        run(new, stop="interrupt")
        for name in ("recovery-44-123", "recovery-44--765"):
            leftover = install / name
            leftover.mkdir()
            (leftover / "battleplan.exe").write_bytes(b"incomplete")
        (install / "recovery-44-123/restore.pending").mkdir()
        foreign = install / "recovery-mine/battleplan.exe"
        foreign.parent.mkdir()
        foreign.write_bytes(b"mine")
        any_left = set()
        for turn in range(2):
            if turn == 0 or uninstall_first:
                shortcuts(old_version, create=True)
            run(new)
            if turn == 0:
                need(foreign.read_bytes() == b"mine", "Setup modified an unrelated folder")
                foreign.parent.rename(profile / "recovery-mine")
            verify(expected_new, manifest["version"])
            shortcuts(manifest["version"])
            notices = (install / "THIRD-PARTY-NOTICES.txt").read_text(encoding="utf-8")
            for filename in ("bgpu-LICENSE-MIT.txt", "bgpu-THIRD-PARTY-NOTICES.txt"):
                need((laid / "LICENSES" / filename).read_text(encoding="utf-8") in notices, filename)
            print("PASS upgrade, installed hashes, obsolete loader removed, notices, version, icon, associations, CLI path", flush=True)
            if uninstall_first:
                run(uninstall)
                need(not install.exists(), "Blood files survived before downgrade")
            run(rust)
            if not uninstall_first:
                shortcuts(old_version)
            leftovers = {p for p in EXTRA if (install / p).exists()}
            any_left.update(leftovers)
            verify(expected | {p: expected_new[p] for p in leftovers}, old_version)
            print(f"Rust downgrade {turn + 1}, extra files: {sorted(leftovers)}", flush=True)
        run(uninstall)
        remaining = set(digests(install)) if install.is_dir() else set()
        need(remaining == leftovers, f"Unexpected removal result {remaining}")
        print(f"PASS shortcut choices and targets. Rust removal, extra files: {sorted(remaining)}", flush=True)
        previous = private_setup(pack, laid / WINDOWS, prior, previous_version, profile, key, compiler, "previous")
        run(previous)
        verify({name: prior_files[name] for name in expected_new}, previous_version)
        run(new)
        verify(expected_new, manifest["version"])
        print("PASS Blood update over the previous version", flush=True)
        listing = key + r"\Software\Microsoft\Windows\CurrentVersion\Uninstall\BattlePlan"
        log = profile / "foreign.log"
        good = digests(install)
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, listing, access=winreg.KEY_SET_VALUE) as held:
            winreg.SetValueEx(held, "Publisher", 0, winreg.REG_SZ, "Somebody else")
        status = subprocess.run([new, "/S", "/P", f"/LOG={log}"], cwd=profile, env=env, timeout=120).returncode
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, listing, access=winreg.KEY_SET_VALUE) as held:
            winreg.SetValueEx(held, "Publisher", 0, winreg.REG_SZ, "BattlePlan")
        said = log.read_text(encoding="mbcs") if log.is_file() else ""
        need(status == 1603 and good == digests(install), f"Setup returned {status} over another publisher's entry")
        need("Installed Apps entry" in said and "HKEY_CURRENT_USER\\" + listing in said, f"The log of a refused silent setup says {said!r}")
        run(uninstall)
        gone()
        custom = profile / "custom"
        for turn in ("first", "again"):
            command = subprocess.list2cmdline([new, "/S", "/P", f"/LOG={profile / 'custom.log'}"]) + (f" /D={custom}" if turn == "first" else "")
            need(subprocess.run(command, cwd=profile, env=env, timeout=120).returncode == 0, f"Setup in a folder of the user's own failed, {turn}")
            need(not install.exists() and digests(custom).items() >= expected_new.items(), f"Setup left the folder of the user's own, {turn}")
            need(not (custom / "replay-desktop.exe").exists(), "The leftover program stayed")
            (custom / "replay-desktop.exe").write_bytes(b"leftover")
        copy = shutil.copyfile(custom / "uninstall.exe", profile / "remove.exe")
        command = subprocess.list2cmdline([copy, "/S", "/P"]) + f" _?={custom}"
        need(subprocess.run(command, cwd=profile, env=env, timeout=120).returncode == 0 and not custom.exists(), "Removal from a folder of the user's own failed")
        gone()
        run(new)
        verify(expected_new, manifest["version"])
        print("PASS refusal of a foreign entry is in the log with its key, update in a folder of the user's own beside a leftover program", flush=True)
        leftover = install / "recovery-12-200"
        leftover.mkdir()
        (leftover / "battleplan.exe").write_bytes(b"previous")
        run(uninstall)
        gone()
        print("PASS Blood removal (keep settings), private session stop calls, preserved session output, settings and recording", flush=True)
        run(new)
        verify(expected_new, manifest["version"])
        run(uninstall, extra_flags=("/REMOVESETTINGS=0",))
        gone()
        print("PASS /REMOVESETTINGS=0 preserves settings, pages, notes and recording", flush=True)
        run(new)
        verify(expected_new, manifest["version"])
        local_settings = profile / "LOCALAPPDATA/BattlePlan/folders.json"
        local_settings.parent.mkdir(parents=True, exist_ok=True)
        local_settings.write_bytes(b"{}")
        cache_file = profile / "LOCALAPPDATA/BattlePlan/library-index.json"
        cache_file.write_bytes(b"{}")
        webview_file = profile / "LOCALAPPDATA/local.battleplan.replay/EBWebView/Default/Local Storage/leveldb/000003.ldb"
        webview_file.parent.mkdir(parents=True, exist_ok=True)
        webview_file.write_bytes(b"leveldb")
        run(uninstall, remove_settings=True)
        gone()
        need(not local_settings.exists() and not cache_file.exists() and not webview_file.exists(), "Settings or cache survived /REMOVESETTINGS")
        for path, content in kept.items():
            if path.parent == profile / "APPDATA/BattlePlan":
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(content)
        run(new)
        verify(expected_new, manifest["version"])
        run(uninstall)
        gone()
        print("PASS Blood removal (/REMOVESETTINGS) + clean reinstall: settings, pages, notes and caches removed, recording preserved", flush=True)
        need(not any_left, f"Point 165: the Rust installer left {sorted(any_left)}")
    finally:
        remove_key(key)


def disposable(out):
    for name, folder in (("APPDATA", "BattlePlan"), ("LOCALAPPDATA", "BattlePlan"), ("LOCALAPPDATA", "Programs/BattlePlan")):
        if name in os.environ:
            need(not out.is_relative_to((Path(os.environ[name]) / folder).resolve()), "Choose a disposable output folder outside BattlePlan")
    out.mkdir(parents=True)
    return out


def life(args):
    made = args.ship.resolve()
    laid = made / "root" if (made / "root").is_dir() else ROOT
    sys.path.insert(0, str(laid / "tools"))
    import release_pack_windows as pack
    import release_smoke_windows as smoke

    compiler = args.makensis or next((made / "inputs").glob("nsis-*/makensis.exe"))
    manifest = json.loads((made / "package/windows-package-manifest.json").read_text(encoding="utf-8"))
    receipt = json.loads((made / "ship.json").read_text(encoding="utf-8"))
    need(receipt["version"] == manifest["version"] and receipt["setup"]["sha256"] == manifest["installer"]["sha256"],
         "The release check and setup manifest differ")
    stage = made / "package/stage"
    expected = {entry["path"]: entry["sha256"] for entry in manifest["entries"]
                if entry["location"] == "install_dir" and entry["origin"] != "nsis_generated"}
    need(digests(stage) == expected, "Staged programs differ from the checked setup")
    rehearse(pack, None, smoke, disposable(args.out.resolve()), laid, compiler.resolve(), manifest, False, None,
             life=(args.rust_release.resolve(), args.rust_commit, args.recording.resolve(), stage))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--laid-root", type=Path)
    parser.add_argument("--version")
    parser.add_argument("--makensis", type=Path)
    parser.add_argument("--prebuilt-dir", type=Path)
    parser.add_argument("--feed", default="none")
    parser.add_argument("--fixtures", action="store_true")
    parser.add_argument("--collector", type=Path, help="Include a real release DLL in a fixture build")
    parser.add_argument("--rehearse", action="store_true")
    parser.add_argument("--rust-package", type=Path, help="Previous Rust installer and windows-package-manifest.json in one folder")
    parser.add_argument("--uninstall-first", action="store_true", help="Remove Blood before going back to the Rust setup")
    parser.add_argument("--vm-fault", action="store_true", help="Also build, but never run, the fault installer for the disposable VM judge")
    parser.add_argument("--ship", type=Path, help="What tools/blood.py ship made: live one user's life with it")
    parser.add_argument("--rust-release", type=Path, help="A folder with the last published Rust setup and its SHA256SUMS")
    parser.add_argument("--rust-commit", help="The commit of that release")
    parser.add_argument("--recording", type=Path)
    args = parser.parse_args()
    if args.ship:
        need(args.rust_release and args.rust_commit and args.recording, "--ship needs --rust-release, --rust-commit and --recording")
        return life(args)
    need(args.version, "Pass --version")
    need(args.rehearse or not (args.uninstall_first or args.rust_package), "--rust-package and --uninstall-first need --rehearse")
    if args.fixtures:
        need(not args.prebuilt_dir and args.feed == "none", "Keep fixture inputs separate")
    else:
        need(args.prebuilt_dir and not args.collector, "Pass --prebuilt-dir or --fixtures")
    out = disposable(args.out.resolve())
    laid = args.laid_root.resolve() if args.laid_root else out / "switched"
    if not args.laid_root:
        subprocess.run([sys.executable, ROOT / "tools/blood/switch.py", "--into", laid], check=True)
    if args.laid_root and args.rehearse:
        for filename in SETUP_FILES:
            source = ROOT / "blood/switch/new" / WINDOWS / filename
            if not source.is_file():
                source = ROOT / WINDOWS / filename
            need((laid / WINDOWS / filename).read_text(encoding="utf-8-sig") == source.read_text(encoding="utf-8-sig"),
                 f"Stale setup script {filename}. Use a fresh switched tree.")
    sys.path.insert(0, str(laid / "tools"))
    import release_pack_windows as pack
    import release_pack_windows_test as fixtures
    import release_smoke_windows as smoke

    compiler = args.makensis or fixtures.find_local_makensis()
    need(compiler, "Pass --makensis")
    compiler = compiler.resolve()
    _, label, _, _ = pack.parse_version(args.version)
    binaries = args.prebuilt_dir
    if args.fixtures:
        binaries = fixtures.create_synthetic_prebuilt(out / "standins", args.version, label)
        if args.collector:
            shutil.copyfile(args.collector, binaries / "collector.dll")
    commit, date = subprocess.check_output(["git", "show", "-s", "--format=%H %ct", "HEAD"], cwd=ROOT, text=True).split()
    target = out / "package"
    subprocess.run([sys.executable, laid / "tools/package_release.py", "pack", "--platform", "windows-x86_64",
                    "--commit", commit, "--source-date", date, "--version", args.version, "--profile", "release-lto",
                    "--feed", args.feed, "--prebuilt-dir", binaries, "--out", target,
                    "--makensis", compiler, *(["--allow-unpinned-fixtures"] if args.fixtures else [])], check=True)
    listing = target / "windows-package-manifest.json"
    manifest = json.loads(listing.read_text())
    installer = target / manifest["installer"]["filename"]
    report = smoke.smoke_windows(manifest_path=listing, installer=installer, out_dir=out / "smoke",
                                 require_gui_subsystem=True, require_resources=True,
                                 release=None if args.fixtures else args.version)
    print(f"PASS {installer}: {report['verified_payload_count']} files", flush=True)
    if args.vm_fault:
        folder = out / "vm-fault"
        shutil.copytree(laid / WINDOWS, folder)
        recovery = folder / "setup_recovery.nsh"
        recovery.write_text(fault(recovery.read_text(encoding="utf-8-sig")), encoding="utf-8-sig")
        script = folder / "BattlePlan.nsi"
        _, label, other, vi = pack.parse_version(args.version)
        icon = laid / pack.load_shipped_spec()["product"]["icons"][label]
        vm_only = folder / "VM-ONLY-modifies-real-installation.exe"
        pack.compile_nsis(compiler, script, target / "stage", icon, vm_only, args.version, vi, label, other, None)
    if args.rehearse:
        rehearse(pack, fixtures, smoke, out, laid, compiler, manifest, args.uninstall_first, args.rust_package)


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
    except (OSError, RuntimeError) as error:
        sys.exit(str(error))
