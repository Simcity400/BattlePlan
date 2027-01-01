"""The bridge a type check and an import library alone cannot verify."""
import contextlib
import io
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import blood
import glibc_test
import native_names
from tickets import Refused


class NativeNames(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.tree = Path(folder.name)
        self.enterContext(mock.patch.object(blood, "TREE", self.tree))
        self.write("workspace.blood", 'Workspace { members: ["pkg/*"] }')
        self.write("pkg/wgpu/package.blood", 'Package { name: "wgpu" ffi: Ffi { symbols: ["wgpu*"] } }')
        self.write("pkg/window/package.blood", 'Package { name: "window" ffi: Ffi { symbols: ["SDL_*"] } }')

    def write(self, relative, contents):
        path = self.tree / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(contents if isinstance(contents, bytes) else contents.encode())
        return path

    def test_only_the_public_dynamic_definition_satisfies_an_import(self):
        self.write("pkg/wgpu/calls.blood", '''pub shareable extern service Calls {
    // fn spare() = "wgpuSpare"
    @target(os: "windows") fn windows() = "wgpuOther"
    @c_symbol("wgpu_callback") fn ready() -> std.ffi.CFn<u64>
    priv fn write_time_within(pass: u64, set: u64,
                              index: u32) = "wgpuRenderPassEncoderWriteTimestamp"
}
const LABEL: str = "wgpuThing"
''')
        native_names.check(self.tree)
        symbol = "wgpuRenderPassEncoderWriteTimestamp"
        library = self.write("pkg/wgpu/lib/libwgpu_native.so", glibc_test.elf_with_dynamic(symbols=[(symbol, 1, False)]))
        for command in (["check", "pkg/wgpu"], ["build", "x1.main"]):
            with self.subTest(command=command), contextlib.redirect_stderr(io.StringIO()) as said:
                self.assertNotEqual(blood.main(command), 0)
                self.assertIn(f"{symbol} imported by pkg/wgpu/calls.blood:6 (Calls.write_time_within)", said.getvalue())
        library.write_bytes(glibc_test.elf_with_dynamic(symbols=[(symbol, 1, True)]))
        native_names.check(self.tree)

    def test_recheck_the_extracted_library_even_if_the_build_copy_is_present(self):
        self.write("pkg/window/video.blood", 'extern service Video { fn init() = "SDL_Init" }')
        self.write("pkg/window/native/sdl/SDL3.dll", b"built")
        extracted = self.write("setup/SDL3.dll", b"other")
        with mock.patch.object(native_names, "exports", return_value=set()) as names:
            with self.assertRaisesRegex(Refused, "SDL_Init"):
                native_names.check(self.tree, windows_package=extracted.parent)
        names.assert_called_once_with(extracted)

    def test_linux_archives_must_have_the_actual_names_and_no_old_traps(self):
        self.write("pkg/window/video.blood", 'extern service Video { fn init() = "SDL_Init" }')
        self.write("pkg/wgpu/calls.blood", 'extern service Calls { fn start() = "wgpuCreateInstance" }')

        def archive(name):
            index = b"\0\0\0\1\0\0\0\x80" + name.encode() + b"\0"
            return b"!<arch>\n" + f"{'/':48}{len(index):<10}".encode() + b"`\n" + index

        sdl = self.write("pkg/window/native/sdl-linux/libSDL3.a", archive("SDL_Other"))
        self.write("pkg/wgpu/lib/libwgpu_native.a", archive("wgpuCreateInstance"))
        with self.assertRaisesRegex(Refused, "SDL_Init imported by pkg/window/video.blood:1"):
            native_names.check(self.tree)
        sdl.write_bytes(archive("SDL_Init"))
        native_names.check(self.tree)
        self.write("pkg/wgpu/lib/libwgpu_native.names", "void wgpuCreateInstance(void) { __builtin_trap(); }")
        with self.assertRaisesRegex(Refused, "test traps"):
            native_names.check(self.tree)

    @unittest.skipUnless(blood.llvm("lld-link") and blood.llvm("clang") and blood.llvm("llvm-objdump"), "link a DLL")
    def test_a_dll_tells_us_the_names_that_it_tells_llvm(self):
        source, obj, dll = self.write("a.c", "void one(void) {}\nvoid two(void) {}"), self.tree / "a.obj", self.tree / "a.dll"
        subprocess.run([blood.llvm("clang"), "--target=x86_64-pc-windows-msvc", "-c", source, "-o", obj], check=True)
        subprocess.run([blood.llvm("lld-link"), "/nodefaultlib", "/dll", "/noentry", obj, "/export:one", "/export:second=two,@9", "/export:passed=OTHER.there", f"/out:{dll}"], check=True)
        self.assertEqual(native_names.dll_exports(dll), {"one", "second"})
        self.assertEqual(native_names.dll_exports(dll), native_names.pe_exports(native_names.pe_headers(dll)))
        whole = dll.read_bytes()
        head = int.from_bytes(whole[0x3C:0x40], "little")
        dll.write_bytes(whole[:head + 132] + bytes(4) + whole[head + 136:])
        self.assertEqual(native_names.dll_exports(dll), set(), "a library that says it has no tables")
        for broken in (b"", whole[:200], b"XX" + whole[2:]):
            dll.write_bytes(broken)
            with self.assertRaises(Refused):
                native_names.exports(dll)

    def test_the_installed_dll_and_the_one_beside_the_program_must_both_export_the_name(self):
        path = self.write("pkg/window/sdl/calls.blood", 'extern service Video { fn init() = "SDL_Init" }')
        source = self.write("sdl.c", "void SDL_Init(void) {}\nvoid SDL_Other(void) {}")
        obj, library = self.tree / "sdl.obj", self.tree / "SDL3.lib"
        dll = self.tree / "pkg/window/native/sdl/SDL3.dll"
        dll.parent.mkdir(parents=True)
        clang = [blood.llvm("clang"), "--target=x86_64-pc-windows-msvc", "-c"]
        link = [blood.llvm("lld-link"), "/nodefaultlib", "/dll", "/noentry"]
        subprocess.run([*clang, source, "-o", obj], check=True)
        subprocess.run([*link, obj, "/export:SDL_Init", f"/out:{dll}", f"/implib:{library}"], check=True)
        native_names.check(self.tree)
        path.write_text(path.read_text().replace("SDL_Init", "SDL_Missing"))
        with self.assertRaisesRegex(Refused, r"SDL_Missing imported by pkg/window/sdl/calls.blood:1 \(Video.init\)"):
            native_names.check(self.tree)

        caller = self.write("app.c", "__declspec(dllimport) void SDL_Init(void);\nvoid start(void) { SDL_Init(); }")
        program, other = self.tree / "app.dll", self.tree / "app.obj"
        subprocess.run([*clang, caller, "-o", other], check=True)
        subprocess.run([*link, other, library, "/export:start", f"/out:{program}"], check=True)
        staged = program.parent / dll.name
        staged.write_bytes(dll.read_bytes())
        native_names.check_beside(program, [dll.name])
        subprocess.run([*link, obj, "/export:SDL_Other", f"/out:{staged}"], check=True)
        with self.assertRaisesRegex(Refused, "SDL_Init imported by app.dll"):
            native_names.check_beside(program, [dll.name])


if __name__ == "__main__":
    unittest.main()
