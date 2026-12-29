"""Exercise the publication and removal sections without invoking either installer.

Run on Windows, on NTFS. The only executable started is a file-only probe made
from makensis /PPO output with tiny, distinct stand-ins. The CLI start is a
witness here. Registration uses a fresh private HKCU key for the whole run.
The release smoke and VM rehearsal start the real programs.
"""
import argparse
import ctypes
from dataclasses import dataclass
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import uuid
from contextlib import contextmanager

from installer_model import COMMON, EMPTY, GRAPHICS, LISTING, walk, worst_removals

ROOT = Path(__file__).resolve().parents[2]
WINDOWS = Path("packaging/windows")
VERSIONS = {"rust": "0.2.0", "blood": "0.2.1"}


def listing(unique):
    import winreg
    assert re.fullmatch(r"BPProof-[a-f0-9]{32}", unique)
    try:
        key = winreg.OpenKey(winreg.HKEY_CURRENT_USER, unique, 0, winreg.KEY_READ | winreg.KEY_WOW64_64KEY)
    except FileNotFoundError:
        return {}
    with key:
        values = {}
        for i in range(winreg.QueryInfoKey(key)[1]):
            name, value, _ = winreg.EnumValue(key, i)
            values[name] = value
        return values


@contextmanager
def private_key():
    import winreg
    unique = "BPProof-" + uuid.uuid4().hex
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, unique, 0, winreg.KEY_READ | winreg.KEY_WOW64_64KEY):
            raise AssertionError("The test key already exists")
    except FileNotFoundError:
        pass
    try:
        yield unique
    finally:
        try:
            winreg.DeleteKeyEx(winreg.HKEY_CURRENT_USER, unique, winreg.KEY_WOW64_64KEY)
        except FileNotFoundError:
            pass


def check_listing(unique, live):
    values = listing(unique)
    if not (live / "battleplan.exe").exists():
        assert not LISTING.intersection(values), values
        return
    assert values["DisplayName"] and values["InstallLocation"] == str(live), values
    assert values["UninstallString"] == f'"{live / "uninstall.exe"}"' and (live / "uninstall.exe").is_file()
    assert values["QuietUninstallString"] == values["UninstallString"] + " /S"
    assert values["DisplayIcon"] == f'"{live / "battleplan.exe"}",0'
    assert values["NoModify"] == values["NoRepair"] == 1 and values["Publisher"] == "BattlePlan"
    if "EstimatedSize" in values:
        kind = "blood" if (live / "SDL3.dll").exists() else "rust"
        assert values["DisplayVersion"] == VERSIONS[kind] and values["EstimatedSize"] > 0, values


@dataclass
class Plan:
    install: str
    remove: str
    steps: list[str]
    undo: list[str]
    retries: list[str]
    deletes: list[str]
    cancel_remove: list[str]
    clean_remove: list[str]

    def commit_at(self):
        return next(i for i, line in enumerate(self.steps, 1) if "::CommitTransaction(" in line)


def files(folder):
    if not folder.exists():
        return {}
    return {p.name: hashlib.sha256(p.read_bytes()).digest() for p in folder.iterdir() if p.is_file()}


def hold(path, mode):
    if mode != "shared":
        return path.open(mode)
    import msvcrt

    # A reader that allows deletion still has its old file object after a
    # successful switch. The live name must be free for the next generation.
    create = ctypes.WinDLL("kernel32", use_last_error=True).CreateFileW
    create.restype = ctypes.c_void_p
    handle = create(str(path), 0x80000000, 7, None, 3, 0, None)
    if handle == ctypes.c_void_p(-1).value:
        raise ctypes.WinError(ctypes.get_last_error())
    return os.fdopen(msvcrt.open_osfhandle(handle, os.O_RDONLY | os.O_BINARY), "rb")


def section(expanded, start, end):
    return expanded.split(start, 1)[1].split(end, 1)[0]


def instrument(payload):
    """Interrupt before each write, or have that very instruction return a failure."""
    result, steps = [], []
    for line in payload.splitlines():
        op = line.strip().split(" ", 1)[0]
        failed = None
        if op in ("File", "WriteUninstaller"):
            name = line.rsplit("\\", 1)[1].strip('"')
            failed = f'FileOpen $5 "$BpStage\\{name}" w\nFileWrite $5 "partial"\nFileClose $5\nSetErrors'
        elif op == "SetOutPath" and not any("WriteUninstaller" in step for step in steps):
            failed = "SetErrors"
        elif "::CreateDirectoryW(" in line or "::FlushFileBuffers(" in line:
            failed = "StrCpy $1 0"
        elif "::CreateTransaction(" in line:
            failed = "StrCpy $0 -1"
        elif "::MoveFileTransactedW(" in line or "::CommitTransaction(" in line:
            failed = "StrCpy $0 0\nPush 112" if "?e" in line else "StrCpy $0 0"
        elif "::DeleteFileTransactedW(" in line:
            failed = "StrCpy $0 0\nPush 112"
        elif "advapi32::Reg" in line and "i .r0" in line:
            failed = "StrCpy $0 112"
        if failed is None:
            result.append(line)
            continue
        number = len(steps) + 1
        steps.append(line)
        result.extend([f'StrCmp $StopAt "{number}" 0 +2', "System::Call 'kernel32::ExitProcess(i 77)'",
                       f'StrCmp $FullAt "{number}" 0 do_{number}', failed, f"Goto done_{number}",
                       f"do_{number}:", line, f"done_{number}:"])
        if "::CommitTransaction(" in line:
            result.extend(['StrCmp $StopAt "published" 0 +2', "System::Call 'kernel32::ExitProcess(i 77)'"])
    return "\n".join(result), steps


def interrupt_cleanup(section, stops, prefix):
    """Exercise process death both in the transaction and after it has been rolled back."""
    lines = []
    for line in section.splitlines():
        if any(op in line for op in ("::RollbackTransaction(", "::CloseHandle(p $BpTransaction)", 'Delete "$BpStage', 'RMDir "$BpStage')):
            stops.append(f"{prefix}-{len(stops)}")
            lines.extend([f'StrCmp $StopAt "{stops[-1]}" 0 +2', "System::Call 'kernel32::ExitProcess(i 77)'"])
        lines.append(line)
    return "\n".join(lines)


def guard(section, unique):
    begin = section.index("System::Call 'kernel32::CreateMutexW(")
    end = section.index("System::Call 'kernel32::GetCurrentProcessId(", begin)
    code = section[begin:end]
    for scope in ("Local", "Global"):
        name = scope + r"\BattlePlan.Setup"
        assert code.count(name) == 1, name
        code = code.replace(name, scope + "\\" + unique)
    # A different owner can appear between the early check and commit.
    # Exercise the transactional check alone with a conflicting key.
    return re.sub(r"(?m)^Call (un\.)?BpRepairRegistration$",
                  r'StrCmp $StopAt "ownership" +2' + "\n" + r"\g<0>", code)


def build(compiler, out, kind, env, unique, *, locked_license=False):
    assert re.fullmatch(r"BPProof-[a-f0-9]{32}", unique)
    source = ROOT / ("blood/switch/new" if kind == "blood" else "") / WINDOWS
    folder = out / kind
    folder.mkdir()
    names = COMMON + (GRAPHICS if kind == "blood" else [])
    for name in names:
        (folder / name).write_bytes(f"{kind}:{name}".encode())
    for name in ("BattlePlan.nsi", "setup_coordination.nsh", "setup_recovery.nsh", "user-path.ps1", "uninstall-data.ps1"):
        path = source / name
        if not path.exists():
            path = ROOT / WINDOWS / name
        text = path.read_text(encoding="utf-8-sig")
        if locked_license and name == "setup_recovery.nsh":
            from prove_windows import fault
            text = fault(text)
        text = text.replace(r"${__FILEDIR__}\assets\setup.bmp", str(ROOT / WINDOWS / "assets/setup.bmp"))
        (folder / name).write_text(text, encoding="utf-8-sig")
    version = VERSIONS[kind]
    args = [compiler, "/V2", "/WX", f"/DBP_VERSION={version}", f"/DBP_VI_VERSION={version}.0",
            "/DBP_CHANNEL_LABEL=Alpha", "/DBP_OTHER_CHANNEL_LABEL=Nightly", f"/DBP_STAGE_DIR={folder}",
            f"/DBP_ICON={ROOT / WINDOWS}/assets/icon.ico", f"/DBP_OUT_FILE={folder}/compile-only.exe", folder / "BattlePlan.nsi"]
    subprocess.run(args, check=True, cwd=folder, env=env, timeout=30)
    expanded = subprocess.check_output([compiler, "/OUTPUTCHARSET", "UTF8", "/PPO", *args[1:]], cwd=folder, env=env, encoding="utf-8", timeout=30)
    install = section(expanded, 'Section "BattlePlan"', 'SectionEnd')
    first = install.index('CreateDirectory "$INSTDIR"')
    last = install.index(r'Delete "$INSTDIR\replay-desktop.exe"')
    original = install[first:last]
    payload = original
    uninstall = section(expanded, 'Section "Uninstall"', 'SectionEnd')
    removal = section(uninstall, 'SetOutPath "$PLUGINSDIR"', 'ReadRegStr $0 HKCU')
    removed, deletes = instrument(removal)
    cancel_remove, clean_remove = [], []
    before, rollback_remove = removed.split("bp_transaction_failed:", 1)
    rollback_remove, cleanup_remove = rollback_remove.split("bp_removed:", 1)
    removed = (before + "bp_transaction_failed:" + interrupt_cleanup(rollback_remove, cancel_remove, "cancel")
               + "\nbp_removed:" + interrupt_cleanup(cleanup_remove, clean_remove, "clean"))
    launch = r"""nsExec::Exec /TIMEOUT=120000 '"$BpStage\battleplan-cli.exe" --help'"""
    if payload.count(launch) != 1:
        raise AssertionError("Expected one start of the staged app through the CLI")
    ready = [f'IfFileExists "$BpStage\\{name}" +3 0\nSetErrorLevel 48\nQuit' for name in names + ["uninstall.exe"]]
    payload = payload.replace(launch, "\n".join([*ready, "Push $StartResult"]))
    payload, steps = instrument(payload)
    rollback = section(expanded, 'Function .onInstFailed', 'FunctionEnd')
    retries, stops = [], []
    begin = payload.index("::CreateDirectoryW(")
    payload = interrupt_cleanup(payload[:begin], retries, "retry") + payload[begin:]
    failed_at = payload.index("bp_transaction_failed:")
    payload = payload[:failed_at] + interrupt_cleanup(payload[failed_at:], stops, "undo")
    # The explicit rollback closes its handle before the failure hook runs.
    cleanup = rollback.index('SetOutPath "$INSTDIR"')
    rollback = rollback[:cleanup] + interrupt_cleanup(rollback[cleanup:], stops, "undo")
    variables = "\n".join(line for line in expanded.splitlines() if line.startswith("Var Bp"))
    script = rf"""
Unicode true
RequestExecutionLevel user
SilentInstall silent
VIProductVersion "{version}.0"
VIAddVersionKey "ProductName" "BattlePlan (Alpha)"
VIAddVersionKey "ProductVersion" "{version}"
VIAddVersionKey "BattlePlanAtomicSetup" "1"
OutFile "{out / (kind + '.exe')}"
{variables}
Var StopAt
Var FullAt
Var StartResult
Function BpRepairRegistration
  {section(expanded, "Function BpRepairRegistration", "FunctionEnd")}
FunctionEnd
Function un.BpRepairRegistration
  {section(expanded, "Function un.BpRepairRegistration", "FunctionEnd")}
FunctionEnd
Function BpLaunchExe
  SetErrorLevel 41
  Quit
FunctionEnd
Section "BattlePlan" SecMain
  StrCpy $INSTDIR "$EXEDIR\isolated"
  SetRegView 64
  StrCpy $BpAppKey "{unique}"
  StrCpy $BpClosing 1
  StrCpy $BpOlderDir "$EXEDIR\older"
  System::Call 'kernel32::GetCurrentProcessId() i .r0'
  StrCpy $BpMyPid $0
  ReadEnvStr $StopAt BP_STOP_AT
  ReadEnvStr $FullAt BP_FULL_AT
  ReadEnvStr $StartResult BP_START_RESULT
  {guard(install, unique)}
  {payload}
SectionEnd
Function .onInstFailed
  {rollback}
FunctionEnd
Section "Uninstall"
  StrCpy $INSTDIR "$EXEDIR\isolated"
  SetRegView 64
  StrCpy $BpAppKey "{unique}"
  ReadEnvStr $StopAt BP_STOP_AT
  ReadEnvStr $FullAt BP_FULL_AT
  {guard(uninstall, unique)}
  SetOutPath "$EXEDIR"
  {removed}
  Goto done
  bp_remove_failed:
    SetErrorLevel 1603
  done:
SectionEnd
"""
    checked = script.replace('SetRegView 64', '')
    checked = re.sub(r'(?m)^\s*ReadRegStr \$\w+ HKCU "\$BpAppKey" "\w+"$', '', checked)
    assert checked.count(f'StrCpy $BpAppKey "{unique}"') == checked.count("StrCpy $BpAppKey") == 2
    if re.search(r'(?mi)^\s*(\w*Reg\w*|Exec\w*|nsExec::\w+|CreateShortCut)\b|\$(?:LOCALAPPDATA|APPDATA|DESKTOP|SMPROGRAMS)|SHChangeNotify|Software\\|HKCU|HKLM', checked):
        raise AssertionError("The probe can only touch its own files and private registration")
    probe = folder / "files.nsi"
    probe.write_text(script, encoding="utf-8-sig")
    subprocess.run([compiler, "/V1", probe], cwd=folder, env=env, check=True, timeout=30)
    return Plan(original, removal, steps, stops, retries, deletes, cancel_remove, clean_remove)


def check_removal(run, live, old, new, plans, expected, edges, unique):
    remove = "remove-" + old
    good = expected[old]
    run(old)
    deletes = plans[old].deletes
    commit = next(i for i, line in enumerate(deletes, 1) if "::CommitTransaction(" in line)
    for index, line in enumerate(deletes, 1):
        for _ in range(2):
            run(remove, stop=index)
            assert files(live) == good, (old, "interrupted removal", line)
        run(remove, full=index)
        assert files(live) == good, (old, "failed removal", line)
    for stop in plans[old].cancel_remove:
        for _ in range(2):
            run(remove, stop=stop, full=commit)
            assert files(live) == good, (old, "undo removal", stop)
    for stop in plans[old].clean_remove:
        # Both a current stage and an older setup's abandoned backup.
        run(new, stop=plans[new].commit_at())
        backup = live / "recovery-1-2"
        backup.mkdir(exist_ok=True)
        (backup / "battleplan.exe").write_bytes(b"previous")
        for _ in range(2):
            run(remove, stop=stop)
            assert not files(live), (old, "post-removal cleanup", stop)
        run(new, full=1)
        assert not files(live)
        run(old)
    print(f"PASS {old} removal: {len(deletes)} write failures, two exits at each write, "
          f"{len(plans[old].cancel_remove)} undo and {len(plans[old].clean_remove)} cleanup steps", flush=True)

    for mode in ("rb", "r+b", "shared"):
        for name in good:
            with hold(live / name, mode) as held:
                status = run(remove, locked=True)
                assert hashlib.sha256(held.read()).digest() == good[name]
                assert files(live) == (good if status else {}), (old, name, mode, status)
            if status == 0:
                run(old)

    # Simulate another login by holding only the global guard, then a
    # previous local setup by holding only its original guard.
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateMutexW.restype = ctypes.c_void_p
    for scope in ("Global", "Local"):
        mutex = kernel.CreateMutexW(None, 0, scope + "\\" + unique)
        assert mutex
        try:
            for name in (new, old, remove):
                assert run(name, locked=True) == 1603
                assert files(live) == good
        finally:
            kernel.CloseHandle(ctypes.c_void_p(mutex))
    print(f"PASS {old} removal: every open file, both setup guards", flush=True)

    for path in worst_removals(edges, old):
        run(old)
        for action, state in path:
            if action == "remove locked":
                with (live / "battleplan.exe").open("r+b"):
                    assert run(remove, locked=True) == 1603
            elif action == "remove interrupted":
                run(remove, stop=commit)
            elif action == "remove exit after commit":
                run(remove, stop="published")
            elif action == "remove":
                run(remove)
            elif action.endswith(" interrupted"):
                run(new, stop=plans[new].commit_at())
            elif action.endswith(" full"):
                run(new, full=1)
            else:
                raise AssertionError(action)
            assert files(live) == expected[state.live], (old, action, state, files(live))
        print(f"PASS {old}: " + ", ".join(action for action, _ in path), flush=True)
    # A stale copy of the other generation's uninstaller can also acquire
    # the guard after a switch. It must leave neither generation's files.
    run(old)
    run("remove-" + new)
    assert not files(live)
    run(new, full=1)
    assert not files(live)
    run(new)
    assert files(live) == expected[new]


PATHS = ("InstallLocation", "UninstallString", "QuietUninstallString", "DisplayIcon")

# Setup commits after the repair has looked and before it writes.
RACE = r"""
#include <windows.h>
void (*before_first_write)(void);
static LSTATUS set_after_setup(HKEY key, const wchar_t *name, DWORD zero, DWORD type, const BYTE *data, DWORD bytes) {
    if (before_first_write) {
        void (*setup)(void) = before_first_write;
        before_first_write = NULL;
        setup();
    }
    return RegSetValueExW(key, name, zero, type, data, bytes);
}
#define RegSetValueExW set_after_setup
#include "SOURCE"
"""


@contextmanager
def writing(unique):
    import winreg
    with winreg.CreateKeyEx(winreg.HKEY_CURRENT_USER, unique, 0, winreg.KEY_WRITE | winreg.KEY_WOW64_64KEY) as key:
        yield lambda name, value: winreg.SetValueEx(key, name, 0, winreg.REG_DWORD if type(value) is int else winreg.REG_SZ, value)


def lay(unique, values):
    """The private entry holds exactly these values."""
    import winreg
    try:
        winreg.DeleteKeyEx(winreg.HKEY_CURRENT_USER, unique, winreg.KEY_WOW64_64KEY)
    except FileNotFoundError:
        pass
    if values:
        with writing(unique) as put:
            for name, value in values.items():
                put(name, value)


def without(values, *names):
    return {name: value for name, value in values.items() if name not in names}


def of_folder(values, folder):
    """The same entry, written by a copy in another folder."""
    remove = f'"{folder / "uninstall.exe"}"'
    return values | {"InstallLocation": str(folder), "UninstallString": remove, "QuietUninstallString": remove + " /S",
                     "DisplayIcon": f'"{folder / "battleplan.exe"}",0'}


def not_ours(own, other):
    """Entries that a copy may not touch, with what makes each of them somebody else's."""
    theirs = of_folder(own, other)
    yield "another copy's", theirs
    for name in PATHS:
        yield "another copy's without " + name, without(theirs, name)
        yield "ours but for " + name, own | {name: theirs[name]}
        yield "only their " + name, without(theirs, *(path for path in PATHS if path != name))
    yield "no path left", without(own, *PATHS)
    for name in ("DisplayName", "Publisher", "DisplayVersion"):
        yield "only a " + name, {name: own[name]}
    for name in ("DisplayName", "Publisher"):
        yield "another " + name, own | {name: "Another product"}


def gaps(own):
    """Entries that are ours by what is left of them."""
    for name in PATHS + ("DisplayName", "Publisher", "DisplayVersion"):
        yield "without " + name, without(own, name)
    for name in PATHS:
        yield "only our " + name, without(own, *(path for path in PATHS if path != name), "DisplayName", "Publisher", "DisplayVersion")


def check_app_repair(clang, out, live, unique, env):
    """Call the same native routine the windowed app calls, with our private key."""
    source = ROOT / "pkg/update/native/windows/setup.c"
    race = out / "race.c"
    race.write_text(RACE.replace("SOURCE", source.as_posix()), encoding="utf-8")
    dll = out / "repair.dll"
    subprocess.run([clang, "-std=c17", "-Wall", "-Wextra", "-Werror", "-shared", "-Wl,/export:update_repair_registration",
                    "-Xlinker", "/export:before_first_write,DATA", race, "-lversion", "-ladvapi32", "-lktmw32", "-o", dll], cwd=out, env=env, check=True)
    library = ctypes.CDLL(str(dll))
    call = library.update_repair_registration
    call.argtypes = [ctypes.c_wchar_p] * 4
    call.restype = ctypes.c_ulong
    current, older = VERSIONS["blood"], "0.0.1"

    def start(folder=live, version=current):
        return call(unique, str(folder), "BattlePlan (Alpha)", version)

    # The app's version stands in its resources. The uninstaller stand-in has the same ones.
    program = (live / "battleplan.exe").read_bytes()
    shutil.copyfile(live / "uninstall.exe", live / "battleplan.exe")
    other = out / "Copy"
    other.mkdir()
    for name in ("uninstall.exe", "battleplan.exe"):
        shutil.copyfile(live / name, other / name)

    lay(unique, {})
    assert start(folder=out) == 0 and not listing(unique), "a folder without an installation listed itself"
    assert start(version=older) == 0 and not listing(unique), "an older process listed the installation"
    assert start() == 0
    check_listing(unique, live)
    own = listing(unique)
    assert own["DisplayVersion"] == current

    for what, entry in gaps(own):
        lay(unique, entry)
        assert start(folder=other) == 1307 and listing(unique) == entry, (what, "the other copy wrote", listing(unique))
        assert start(version=older) == 0 and listing(unique) == entry, (what, "an older process wrote", listing(unique))
        assert start() == 0 and listing(unique) == own, (what, "not repaired", listing(unique))
        assert start() == 0 and listing(unique) == own, what
    for what, entry in not_ours(own, other):
        lay(unique, entry)
        for version in (current, older):
            assert start(version=version) == 1307 and listing(unique) == entry, (what, version, listing(unique))
    # What is there is never written over, also when a newer version wrote it.
    for name, value in (("DisplayVersion", "0.9.9"), ("DisplayName", "BattlePlan (Nightly)")):
        for missing in ((), ("QuietUninstallString",)):
            lay(unique, without(own | {name: value}, *missing))
            assert start() == 0 and listing(unique) == own | {name: value}, (name, missing, listing(unique))
    # Records of a removed installation are no entry.
    records = {"AddedToPath": str(other), "MigratedProgId": "BattlePlan.Old"}
    lay(unique, records)
    assert start() == 0 and listing(unique) == own | records

    # Another version's setup commits while this app repairs.
    wanted = own | {"DisplayVersion": VERSIONS["rust"]}
    seen = []

    @ctypes.CFUNCTYPE(None)
    def setup():
        shutil.copyfile(out / "remove-rust.exe", live / "battleplan.exe")
        with writing(unique) as put:
            put("DisplayVersion", wanted["DisplayVersion"])
        seen.append(True)

    lay(unique, without(own, "DisplayVersion"))
    ctypes.c_void_p.in_dll(library, "before_first_write").value = ctypes.cast(setup, ctypes.c_void_p).value
    code = start()
    assert seen and listing(unique) == wanted, ("the repair undid a setup", code, listing(unique))

    (live / "battleplan.exe").write_bytes(program)
    lay(unique, own)
    print("PASS app repair: every gap, two copies, older processes, foreign entries, a setup in between", flush=True)


def check_ownership(run, live, unique):
    own = listing(unique)
    before = files(live)
    other = live.parent / "Original"
    kinds = ("rust", "blood", "remove-rust", "remove-blood")
    for what, entry in not_ours(own, other):
        lay(unique, entry)
        for kind in kinds:
            for stop in ("", "ownership"):
                run(kind, stop=stop, conflict=True)
                assert listing(unique) == entry and files(live) == before, (kind, what, stop, listing(unique))
    print("PASS both setups and both removers refuse entries that are not shown to be theirs", flush=True)
    # Older and newer setup alike: the words are those of the installed program.
    program = (live / "battleplan.exe").read_bytes()
    shutil.copyfile(live / "uninstall.exe", live / "battleplan.exe")
    before = files(live)
    for what, entry in gaps(own):
        for kind in kinds:
            lay(unique, entry)
            run(kind, full=1)
            assert listing(unique) == own and files(live) == before, (kind, what, listing(unique))
    (live / "battleplan.exe").write_bytes(program)
    # The WebView app's entry keeps its words until the new files are committed.
    # Neither remover may touch it, and neither setup when it is another folder's.
    run("remove-blood")
    for kind in ("rust", "blood"):
        for folder in (live.parent / "older", other):
            entry = {"DisplayName": "BattlePlan (Nightly)", "DisplayVersion": "0.1.1", "Publisher": "BattlePlan",
                     "InstallLocation": f'"{folder}"', "UninstallString": f'"{folder / "uninstall.exe"}"',
                     "DisplayIcon": f'"{folder / "replay-desktop.exe"}"', "NoModify": 1, "NoRepair": 1, "EstimatedSize": 1}
            lay(unique, entry)
            for remover in kinds[2:]:
                run(remover, conflict=True)
                assert listing(unique) == entry, (remover, listing(unique))
            run(kind, full=1, conflict=True)
            assert listing(unique) == entry, (kind, "a failed setup changed the older entry", listing(unique))
            run(kind, conflict=folder == other)
            if folder == other:
                assert listing(unique) == entry and not files(live), (kind, listing(unique))
            else:
                check_listing(unique, live)
                run("remove-" + kind)
    print("PASS both setups take over the entry of the older BattlePlan they move, and no other", flush=True)
    # Records of a removed installation are no entry.
    records = {"AddedToPath": str(other), "MigratedProgId": "BattlePlan.Old"}
    lay(unique, records)
    run("blood")
    assert listing(unique) == own | records
    lay(unique, own)
    print("PASS both setups and both removers repair every gap with the installed version's words", flush=True)


def check_registration(run, live, unique, plans, expected, only):
    """Two formerly broken orders. Also start with a pre-transaction setup's missing entry."""
    import winreg
    for old, new in (("rust", "blood"), ("blood", "rust")):
        remove = "remove-" + old
        run(remove)
        run(old, stop="published")
        run(new, full=1)
        assert files(live) == expected[old]
        winreg.DeleteKeyEx(winreg.HKEY_CURRENT_USER, unique, winreg.KEY_WOW64_64KEY)
        run(new, full=1)
        assert files(live) == expected[old]
        run(old)
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, unique, 0, winreg.KEY_WRITE | winreg.KEY_WOW64_64KEY) as key:
            winreg.DeleteValue(key, "QuietUninstallString")
            winreg.SetValueEx(key, "AddedToPath", 0, winreg.REG_SZ, str(live))
        run(new, full=1)
        before = listing(unique)
        if only:
            # The full sweep below already includes these steps.
            for operation, steps in ((new, plans[new].steps), (remove, plans[old].deletes)):
                cuts = [i for i, line in enumerate(steps, 1) if "advapi32::Reg" in line]
                # Open, seven ownership reads, ten writes/deletions, close.
                assert len(cuts) == len(LISTING) + 9
                for i in cuts:
                    for _ in range(2):
                        run(operation, stop=i)
                        assert files(live) == expected[old] and listing(unique) == before
                    run(operation, full=i)
                    assert files(live) == expected[old] and listing(unique) == before
                print(f"PASS {operation}: two exits and a failure at {len(cuts)} registry steps", flush=True)
        run(remove, stop="published")
        run(new, full=1)
        assert not files(live) and listing(unique) == {"AddedToPath": str(live)}
        print(f"PASS {old} install and removal exits after commit, failed retries and repair", flush=True)


def check_rollback_witness(compiler, out):
    """An unrelated abort after moving the app must not prove the locked licence case."""
    out.mkdir(parents=True)
    env = dict(os.environ, TEMP=str(out), TMP=str(out), LOCALAPPDATA=str(out), APPDATA=str(out),
               USERPROFILE=str(out), BP_STOP_AT="", BP_FULL_AT="", BP_START_RESULT="0")
    with private_key() as unique:
        build(compiler, out, "rust", env, unique)
        plan = build(compiler, out, "blood", env, unique, locked_license=True)
        subprocess.run([out / "rust.exe", "/S"], cwd=out, env=env, timeout=30, check=True)
        live = out / "isolated"
        before = files(live)
        proof = out / "replaced.bin"
        moves = {line.split('\\')[-1].split('"')[0]: str(i) for i, line in enumerate(plan.steps, 1)
                 if "::MoveFileTransactedW(" in line}
        for cut in (moves["wgpu_native.dll"], moves["LICENSE"], ""):
            trial = subprocess.run([out / "blood.exe", "/S"], cwd=out, timeout=30,
                                   env=dict(env, BP_FULL_AT=cut))
            assert trial.returncode in (1603, 2) and files(live) == before
            check_listing(unique, live)
            assert not list(live.glob("stage-*"))
            if cut:
                assert not proof.exists(), f"Disk full at move {cut} passed as the locked licence"
            else:
                assert proof.read_bytes() == b"blood:battleplan.exe"
    print("PASS only the locked licence produced the staged app, all three failures restored every file", flush=True)


def exercise(compiler, out, registration_only=False, clang=None):
    with private_key() as unique:
        exercise_in(compiler, out, unique, registration_only, clang)
    if not registration_only:
        check_rollback_witness(compiler, out / "witness")


def exercise_in(compiler, out, unique, registration_only, clang):
    out.mkdir(parents=True)
    env = dict(os.environ, TEMP=str(out), TMP=str(out), LOCALAPPDATA=str(out), APPDATA=str(out), USERPROFILE=str(out))
    live = out / "isolated"
    plans = {kind: build(compiler, out, kind, env, unique) for kind in ("rust", "blood")}
    edges = walk({kind: (plan.install, plan.remove) for kind, plan in plans.items()}, out)

    def run(kind, stop="", full="", start=0, locked=False, conflict=False):
        command = [out / (kind + ".exe"), "/S"]
        if kind.startswith("remove-"):
            # Run a copy of the generated uninstaller itself, synchronously.
            command = f'"{command[0]}" /S _?={out}'
        result = subprocess.run(command, cwd=out, timeout=30,
                                env=dict(env, BP_STOP_AT=str(stop), BP_FULL_AT=str(full), BP_START_RESULT=str(start)))
        if conflict:
            assert result.returncode == 1603, (kind, "expected ownership refusal", result.returncode, listing(unique))
            return
        wanted = (77,) if stop else (1603, 2) if full or start else (0, 1603, 2) if locked else (0,)
        if result.returncode not in wanted:
            raise AssertionError((kind, stop, full, start, result.returncode, wanted))
        check_listing(unique, live)
        return result.returncode

    expected = {}
    for kind in plans:
        run(kind)
        shutil.copyfile(live / "uninstall.exe", out / ("remove-" + kind + ".exe"))
        expected[kind] = files(live)
        names = COMMON + (GRAPHICS if kind == "blood" else [])
        assert set(expected[kind]) == {*names, "uninstall.exe"}
        for name in names:
            assert (live / name).read_bytes() == f"{kind}:{name}".encode()

    expected[EMPTY] = {}
    check_ownership(run, live, unique)
    if clang:
        check_app_repair(clang, out, live, unique, env)
    check_registration(run, live, unique, plans, expected, registration_only)
    if registration_only:
        return
    for old, new in (("rust", "blood"), ("blood", "rust")):
        run(old)
        good = expected[old]
        run(new, start=1)
        assert files(live) == good
        for mode in ("rb", "r+b", "shared"):
            for path in good:
                # NTFS can retain a reader's old object while giving the name to a new one.
                with hold(live / path, mode) as held:
                    status = run(new, locked=True)
                    assert hashlib.sha256(held.read()).digest() == good[path], (old, path, mode)
                    assert files(live) == (good if status else expected[new]), (old, path, mode)
                if status == 0:
                    run(old)
        print(f"PASS {old} -> {new}: each of {len(good)} files opened for reading and writing after the setup wait", flush=True)
        plan = plans[new]
        steps, stops, retries = plan.steps, plan.undo, plan.retries
        commit = plan.commit_at()
        for stop in retries:
            run(new, stop=commit)
            for _ in range(2):
                run(new, stop=stop)
                assert files(live) == good, (old, stop)
            run(old, full=1)
            assert files(live) == good and not list(live.glob("stage-*")), (old, stop, "low room")
        print(f"PASS {old} -> {new}: two exits at each of {len(retries)} retry cleanup steps and a full retry", flush=True)
        for stop in stops:
            for _ in range(2):
                run(new, full=commit, stop=stop)
                assert files(live) == good, (old, stop)
            run(old, full=1)
            assert files(live) == good and not list(live.glob("stage-*")), (old, stop, "low room")
        print(f"PASS {old} -> {new}: two exits at each of {len(stops)} rollback steps and a full retry", flush=True)
        for index, line in enumerate(steps, 1):
            for _ in range(2):
                run(new, stop=index)
                assert files(live) == good, (old, "interrupted", line)
            run(new, full=index)
            assert files(live) == good, (old, "full", line)
        run(new, stop="published")
        assert files(live) == expected[new]
        run(new, stop="published")
        assert files(live) == expected[new]
        print(f"PASS {old} -> {new}: two exits and a failed write at each of {len(steps)} steps, failed start, two exits after commit", flush=True)
        check_removal(run, live, old, new, plans, expected, edges, unique)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--registration-only", action="store_true", help="Run the registration cuts without repeating every file cut")
    parser.add_argument("--clang", type=Path, help="Also exercise the app's native repair with Windows clang")
    parser.add_argument("--makensis", type=Path, default=shutil.which("makensis") or Path(os.environ["LOCALAPPDATA"]) / "tauri/NSIS/makensis.exe")
    args = parser.parse_args()
    exercise(args.makensis.resolve(), args.out.resolve() / ("files-" + uuid.uuid4().hex[:8]), args.registration_only, args.clang)
