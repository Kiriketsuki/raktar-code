"""Run synthetic package tests with the local shells and optional Blood checks."""

import gzip
import hashlib
import io
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile


sys.dont_write_bytecode = True
SOURCE = Path(__file__).resolve().parent
VERSION = "0.3.0-rc.1"
TAG = f"v{VERSION}"
LICENSES = "THIRD-PARTY-LICENSES.txt"
DESKTOP = "raktar-code.desktop"
ICON = "raktar-code.png"
LINUX_DATA = ("LICENSE", LICENSES, DESKTOP, ICON)
PROGRAMS = ("raktar", "raktar-server", "raktar-tool-helper")
BLOOD = None


def bash_command():
    if os.name != "nt":
        return shutil.which("bash")
    # Use the Bash that ships with Git on Windows.
    git = Path(shutil.which("git")).resolve()
    return str(git.parent.parent / "bin/bash.exe")


BASH = bash_command()
POWERSHELL = [path for name in ("powershell", "pwsh") if (path := shutil.which(name))]


def script(path, source):
    path.write_bytes(source.encode())
    path.chmod(0o755)
    return path


def sidecar(archive):
    return archive.with_name(archive.name + ".sha256")


def package_path(folder, windows, release):
    prefix = "raktar-" if release else "raktar-blood-"
    target = "windows-x64.zip" if windows else "linux-x64.tar.gz"
    return folder / f"{prefix}{VERSION}-{target}"


class Fixture(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="package proofs ")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.source = shutil.copytree(SOURCE, self.root / "packaging")
        self.out = self.root / "out files"
        self.work = self.root / "work files"
        self.programs = self.root / "app files"
        self.programs.mkdir()
        self.notices = self.root / "notices.txt"
        self.notices.write_bytes(b"Dependency licences\n")
        (self.root / "LICENSE").write_bytes(b"Test licence\n")
        (self.root / "VERSION").write_bytes(f"{VERSION}\n".encode())
        (self.root / "Cargo.toml").write_bytes(f'[workspace.package]\nversion = "{VERSION}"\n'.encode())

    def invoke(self, args, status=0, **kwargs):
        result = subprocess.run(args, cwd=self.root, capture_output=True, timeout=55, **kwargs)
        output = (result.stdout + result.stderr).decode(errors="replace")
        if status is None:
            self.assertNotEqual(result.returncode, 0, output)
        else:
            self.assertEqual(result.returncode, status, output)
        return result

    def make_programs(self, windows=False, number=1):
        for name in PROGRAMS[:number + 1]:
            path = self.programs / (name + ".exe" if windows else name)
            path.write_bytes(b"\0\xff" + name.encode() + b"\r\n")
            path.chmod(0o755)

    def expected_notices(self):
        notice = (self.source / "licenses/aws-lc.txt").read_bytes()
        self.assertIn(b"AWS Libcrypto (AWS-LC)", notice)
        self.assertIn(b"Copyright Amazon.com", notice)
        return self.notices.read_bytes() + b"\n\n" + notice

    def install_data(self):
        shutil.copyfile(self.root / "LICENSE", self.programs / "LICENSE")
        (self.programs / LICENSES).write_bytes(self.expected_notices())
        for name in (DESKTOP, ICON):
            shutil.copyfile(self.source / "linux" / name, self.programs / name)

    def package(self, windows, args=(), status=0, shell=None):
        if windows:
            cmd = [shell, "-NoProfile", "-NonInteractive", "-File", self.source / "package-windows.ps1",
                   "-ProgramsDir", self.programs, "-ThirdPartyLicenses", self.notices, "-OutDir", self.out]
        else:
            cmd = [BASH, self.source / "package-linux.sh", "--programs-dir", self.programs,
                   "--third-party-licenses", self.notices, "--out-dir", self.out]
        return self.invoke([*cmd, *args], status)

    def verify(self, path, *flags, status=0):
        result = self.invoke([BASH, self.source / "linux-package-proof.sh", "verify-package",
                              *flags, path, self.programs], status)
        if status == 1:
            self.assertTrue(result.stderr.startswith(b"verify_error="), result.stderr)
        return result.stdout

    def assert_sidecar(self, path):
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        self.assertEqual(sidecar(path).read_bytes(), f"{digest}  {path.name}\n".encode("ascii"))


class PackageTests(Fixture):
    shell = None

    def setUp(self):
        super().setUp()
        self.windows = bool(self.shell)
        self.make_programs(self.windows)

    def build(self, *args, status=0):
        return self.package(self.windows, args, status, self.shell)

    def option(self, name):
        if self.windows:
            return "-" + name.title().replace("-", "")
        return "--" + name

    def check_contents(self, path, number):
        self.assert_sidecar(path)
        names = [name + (".exe" if self.windows else "") for name in PROGRAMS[:number + 1]]
        expected = {name: (self.programs / name).read_bytes() for name in names}
        expected["LICENSE"] = (self.root / "LICENSE").read_bytes()
        expected[LICENSES] = self.expected_notices()
        if self.windows:
            with zipfile.ZipFile(path) as archive:
                self.assertIsNone(archive.testzip())
                self.assertCountEqual(archive.namelist(), expected)
                for entry in archive.infolist():
                    self.assertTrue(stat.S_ISREG(entry.external_attr >> 16))
                    self.assertEqual(archive.read(entry), expected[entry.filename])
        else:
            for name in (DESKTOP, ICON):
                expected[name] = (self.source / "linux" / name).read_bytes()
            with tarfile.open(path, "r:gz") as archive:
                self.assertCountEqual(archive.getnames(), expected)
                for entry in archive:
                    self.assertEqual(entry.type, tarfile.REGTYPE)
                    self.assertFalse(entry.pax_headers)
                    self.assertEqual(entry.mode, 0o755 if entry.name in names else 0o644)
                    self.assertEqual(archive.extractfile(entry).read(), expected[entry.name])

    def test_slices_prefixes_and_reproducible_bytes(self):
        for number in (1, 2):
            self.make_programs(self.windows, number)
            for release in (False, True):
                with self.subTest(number=number, release=release):
                    path = package_path(self.out, self.windows, release)
                    flags = [] if number == 1 else [self.option("slice"), "2"]
                    if release:
                        flags += [self.option("prefix"), "release", self.option("tag"), TAG]
                    self.build(*flags)
                    self.check_contents(path, number)
                    original = path.read_bytes()
                    self.build(*flags, self.option("work-dir"), self.work)
                    self.assertEqual(path.read_bytes(), original)
                    self.assertEqual(self.notices.read_bytes(), b"Dependency licences\n")

    def test_missing_native_notice_blocks_packaging(self):
        (self.source / "licenses/aws-lc.txt").unlink()
        self.build(status=None)
        self.assertFalse(package_path(self.out, self.windows, False).exists())

    def test_invalid_versions_and_tags(self):
        self.build(self.option("tag"), TAG.upper(), status=None)
        (self.root / "Cargo.toml").write_bytes(b'[workspace.package]\nversion = "0.2.0"\n')
        self.build(status=None)
        (self.root / "Cargo.toml").unlink()
        self.build()
        (self.root / "VERSION").write_bytes(b"65536.0.0\n")
        self.build(status=None)

    def test_asset_and_flag_errors(self):
        self.build(self.option("slice"), "3", status=None)
        self.build(self.option("slice"), "02", status=None)
        self.build(self.option("prefix"), "test", status=None)
        desktop = self.source / "linux" / DESKTOP
        desktop.write_bytes(desktop.read_bytes() + b"Hidden=true\n")
        self.build(status=None)

    def test_extra_programs_and_directories(self):
        for name in ("raktar-fake-agent", "window_picture_check", "linux_package_proof",
                     "raktar-tool-helper", "unrelated"):
            with self.subTest(extra=name):
                extra = self.programs / (name + ".exe" if self.windows else name)
                extra.write_bytes(b"extra")
                self.build(status=None)
                extra.unlink()
        (self.programs / "folder").mkdir()
        self.build(status=None)
        self.assertFalse(package_path(self.out, self.windows, False).exists())

    def test_empty_or_missing_inputs(self):
        program = self.programs / ("raktar.exe" if self.windows else "raktar")
        for path in (program, self.notices, self.root / "LICENSE"):
            with self.subTest(name=path.name):
                data = path.read_bytes()
                path.write_bytes(b"")
                self.build(status=None)
                path.unlink()
                self.build(status=None)
                path.write_bytes(data)

    def test_notice_aliases(self):
        alias = self.notices
        self.notices = self.programs / ("raktar.exe" if self.windows else "raktar")
        with self.subTest(case="program"):
            self.assertIn(b"outside the programs directory", self.build(status=1).stderr)
        self.notices = self.programs / "notices.txt"
        self.notices.write_bytes(b"Third-party licences\n")
        with self.subTest(case="inside"):
            self.assertIn(b"outside the programs directory", self.build(status=1).stderr)
        self.notices.unlink()
        self.make_programs(self.windows, 2)
        self.notices = alias
        assets = (self.source / "linux" / DESKTOP, self.source / "linux" / ICON, self.source / "windows/raktar.ico")
        for source in (*self.programs.iterdir(), self.root / "LICENSE", *assets):
            with self.subTest(link=source.name):
                alias.unlink()
                alias.hardlink_to(source)
                result = self.build(self.option("slice"), "2", status=1)
                self.assertIn(b"separate third-party licence file", result.stderr)
        self.assertFalse(self.out.exists())

    def test_redirected_unicode(self):
        self.out /= "\u96ea"
        path = package_path(self.out, self.windows, False)
        with self.subTest(caller="shell"):
            self.build()
            self.check_contents(path, 1)
        with self.subTest(caller="cp1252"):
            target = "windows" if self.windows else "linux"
            cmd = [sys.executable, "-s", "-B", self.source / "package_archive.py", target,
                   "--programs-dir", self.programs, "--third-party-licenses", self.notices, "--out-dir", self.out]
            result = self.invoke(cmd, env={**os.environ, "PYTHONIOENCODING": "cp1252:strict"})
            self.assertIn(str(path).encode("utf-8"), result.stdout)
            self.check_contents(path, 1)

    def test_linked_programs_directory(self):
        target = self.programs
        self.programs = self.root / "linked"
        if os.name == "nt":
            self.invoke(["powershell", "-NoProfile", "-Command",
                         "New-Item -ItemType Junction -Path linked -Target 'app files'"])
        else:
            self.programs.symlink_to(target, target_is_directory=True)
        self.build(status=None)

    def test_corrupt_checksum_and_archive(self):
        from package_archive import verify_sidecar
        self.build()
        path = package_path(self.out, self.windows, False)
        verify_sidecar(path)
        line = sidecar(path).read_bytes()
        for wrong in (line.upper(), b"0" * 64 + line[64:], line.replace(b"  ", b" "), line + b"\n"):
            with self.subTest(sidecar=wrong):
                sidecar(path).write_bytes(wrong)
                with self.assertRaises(ValueError):
                    verify_sidecar(path)
        sidecar(path).write_bytes(line)
        path.write_bytes(path.read_bytes()[:-1])
        with self.assertRaises(ValueError):
            verify_sidecar(path)

    def test_output_does_not_pollute_programs(self):
        self.build(self.option("work-dir"), self.programs / "scratch", status=None)
        self.assertFalse((self.programs / "scratch").exists())
        self.out = self.programs
        self.build(status=None)
        self.assertEqual(len(list(self.programs.iterdir())), 2)


class WindowsTests(PackageTests):
    @unittest.skipUnless(os.name == "nt", "Windows directory arguments")
    def test_trailing_separators(self):
        command = r"""
$paths = @{ ProgramsDir = 'app files\'
            OutDir = 'out files\'
            WorkDir = 'work files\' }
. ./packaging/package-windows.ps1 @paths -ThirdPartyLicenses 'notices.txt' -Prefix release
if ((Get-PackageDirectoryArgument 'C:\') -cne 'C:\') { throw 'Changed the drive root.' }
if ((Get-PackageDirectoryArgument '\\host\share name\') -cne '\\host\share name') { throw 'Changed the share root.' }
if ((Get-PackageDirectoryArgument 'mixed path/\/') -cne 'mixed path') { throw 'Kept trailing separators.' }
"""
        self.invoke([self.shell, "-NoProfile", "-NonInteractive", "-Command", command])
        self.assertTrue(self.work.is_dir())
        self.check_contents(package_path(self.out, True, True), 1)

    def test_resource_compiler(self):
        sdk = Path(os.environ.get("ProgramFiles(x86)", "")) / "Windows Kits/10/bin"
        compilers = sorted(sdk.glob("*/x64/rc.exe"))
        compiler = shutil.which("rc.exe") or (compilers[-1] if compilers else None)
        if compiler:
            self.build("-CompileResource", "-WorkDir", self.work, "-RcPath", compiler)
            self.assertGreater((self.work / "raktar.res").stat().st_size, 0)
        if os.name == "nt":
            shim = script(self.root / "shim.cmd", '@echo off\nif not exist raktar.ico exit /b 5\n'
                          'if not "%1 %2 %3 %4"=="/nologo /i . /fo" exit /b 6\ncopy /y "%~6" "%~5" > nul\n')
        else:
            shim = script(self.root / "shim", '#!/bin/sh\nset -e\ntest -f raktar.ico\n'
                          'test "$1 $2 $3 $4" = "/nologo /i . /fo"\ncp "$6" "$5"\n')
        self.build("-CompileResource", "-WorkDir", self.work, "-RcPath", shim)
        expected = ["#define RAKTAR_VERSION_MAJOR 0", "#define RAKTAR_VERSION_MINOR 3",
                    "#define RAKTAR_VERSION_PATCH 0", "#define RAKTAR_VERSION_BUILD 0",
                    f'#define RAKTAR_VERSION_TEXT "{VERSION}"', '#include "raktar.rc"']
        self.assertEqual((self.work / "raktar.res").read_text("ascii").splitlines(), expected)
        self.assertFalse((self.work / "version.rc").exists())
        other = self.root / "link" / "app.res"
        self.build("-CompileResource", "-ResourceOut", other, "-RcPath", shim)
        self.assertEqual(other.read_text("ascii").splitlines(), expected)

    def test_compiler_failure(self):
        shim = script(self.root / "fail.cmd", "@exit /b 7\n") if os.name == "nt" else script(
            self.root / "fail", "#!/bin/sh\nexit 7\n")
        self.build("-CompileResource", "-WorkDir", self.work, "-RcPath", shim, status=None)
        self.assertFalse((self.work / "version.rc").exists())
        self.assertFalse(package_path(self.out, True, False).exists())

    def test_corrupt_zip_record(self):
        from package_files import verify_zip
        self.build()
        path = package_path(self.out, True, False)
        files = {file.name: file for file in self.programs.iterdir()}
        self.install_data()
        files.update({"LICENSE": self.root / "LICENSE", LICENSES: self.programs / LICENSES})
        original = path.read_bytes()
        with zipfile.ZipFile(path) as archive:
            directory = archive.start_dir
        for offset in (0, 14, 30, directory + 34, directory + 38):
            with self.subTest(offset=offset):
                data = bytearray(original)
                data[offset] ^= stat.FILE_ATTRIBUTE_DIRECTORY
                path.write_bytes(data)
                with self.assertRaises((ValueError, zipfile.BadZipFile)):
                    verify_zip(path, files)

    def test_zip_directory_end(self):
        from package_files import verify_zip
        self.build()
        path = package_path(self.out, True, False)
        files = {file.name: file for file in self.programs.iterdir()}
        self.install_data()
        files.update({"LICENSE": self.root / "LICENSE", LICENSES: self.programs / LICENSES})
        plain = path.read_bytes()
        with zipfile.ZipFile(path, "a") as archive:
            archive.comment = b"release"
        verify_zip(path, files)
        original = path.read_bytes()
        end = original.rindex(b"PK\x05\x06")
        for offsets in ((4,), (6,), (8,), (10,), (8, 10), (12,), (16,), (20,)):
            with self.subTest(offsets=offsets):
                data = bytearray(original)
                for offset in offsets:
                    data[end + offset] ^= 1
                path.write_bytes(data)
                with self.assertRaises((ValueError, zipfile.BadZipFile)):
                    verify_zip(path, files)
        for data, at in ((original, end), (original, len(original)), (plain, len(plain))):
            with self.subTest(extra=at):
                path.write_bytes(data[:at] + b"X" + data[at:])
                with self.assertRaises((ValueError, zipfile.BadZipFile)):
                    verify_zip(path, files)


class LinuxTests(PackageTests):
    def test_tar_checksum(self):
        self.build()
        self.install_data()
        path = package_path(self.out, False, False)
        data = bytearray(gzip.decompress(path.read_bytes()))
        self.assertEqual(data[154:156], b"\0 ")
        data[155] = ord("X")
        path.write_bytes(gzip.compress(data))
        with self.subTest(case="after NUL"):
            self.verify(path, status=1)
        data[511] = 255
        data[148:156] = b" " * 8
        unsigned = sum(data[:512])
        data[148:156] = b"%06o\0 " % (unsigned - 256)
        path.write_bytes(gzip.compress(data))
        with self.subTest(case="signed sum"):
            self.verify(path, status=1)
        data[148:156] = b" %05o\0 " % unsigned
        path.write_bytes(gzip.compress(data))
        self.verify(path)

    def test_verify_both_slices_and_repeated_flags(self):
        for number in (1, 2):
            with self.subTest(number=number):
                self.make_programs(number=number)
                self.build("--slice", str(number))
                self.install_data()
                path = package_path(self.out, False, False)
                flags = [] if number == 1 else ["--slice", "1", "--slice", "2"]
                self.assertEqual(self.verify(path, *flags), f"package_verified=true entries={number + 5}\n".encode())
                self.verify(path, "--slice", str(3 - number), status=1)
                for name in LINUX_DATA:
                    (self.programs / name).unlink()

    def test_verify_rejects_bad_unpacked_files(self):
        self.build()
        self.install_data()
        path = package_path(self.out, False, False)
        for name, data in ((DESKTOP, b"Hidden=true\n"), ("LICENSE", b""), ("raktar", b"different")):
            file = self.programs / name
            original = file.read_bytes()
            file.write_bytes(data)
            self.verify(path, status=1)
            file.write_bytes(original)
        if os.name != "nt":
            app = self.programs / "raktar"
            app.chmod(0o645)
            if not app.stat().st_mode & stat.S_IXUSR:
                self.verify(path, status=1)
            app.chmod(0o755)
        (self.programs / "extra").touch()
        self.verify(path, status=1)

    def test_invalid_proof_arguments(self):
        proof = [BASH, self.source / "linux-package-proof.sh"]
        for args in ([], ["unknown"], ["verify-package"], ["verify-package", "--slice", "0", "a", "b"],
                     ["verify-package", "--other", "2", "a", "b"], ["run", "--app-dir", "a"]):
            with self.subTest(args=args):
                self.invoke([*proof, *args], 2)

    def test_malformed_archives(self):
        self.install_data()
        path = self.root / "bad.tar.gz"
        for defect in ("duplicate", "link", "extra", "absolute", "dot", "directory", "missing",
                       "execute", "empty", "desktop", "pax", "trailing", "truncated"):
            with self.subTest(defect=defect):
                self.write_bad_tar(path, defect)
                self.verify(path, status=1)

    def write_bad_tar(self, path, defect):
        with tarfile.open(path, "w:gz") as archive:
            for file in self.programs.iterdir():
                if defect == "missing" and file.name == ICON:
                    continue
                data = file.read_bytes()
                entry = tarfile.TarInfo(file.name)
                entry.mode = 0o755 if file.name in PROGRAMS else 0o644
                if file.name == "raktar":
                    if defect == "execute":
                        entry.mode = 0o645
                    if defect == "link":
                        entry.type, entry.linkname, data = tarfile.SYMTYPE, "raktar-server", b""
                    if defect == "pax":
                        entry.pax_headers = {"path": file.name}
                    entry.name = {"absolute": "/raktar", "dot": "./raktar"}.get(defect, file.name)
                if defect == "empty" and file.name == "LICENSE":
                    data = b""
                if defect == "desktop" and file.name == DESKTOP:
                    data = data.replace(b"Icon=raktar-code", b"Icon=wrong")
                entry.size = len(data)
                archive.addfile(entry, io.BytesIO(data))
            if defect in ("duplicate", "extra", "directory"):
                entry = tarfile.TarInfo("LICENSE" if defect == "duplicate" else "extra")
                if defect == "directory":
                    entry.type = tarfile.DIRTYPE
                else:
                    entry.size = 1
                archive.addfile(entry, io.BytesIO(b"1"))
        if defect == "trailing":
            path.write_bytes(gzip.compress(gzip.decompress(path.read_bytes()) + b"X" * 512))
        if defect == "truncated":
            path.write_bytes(path.read_bytes()[:-4])

    def test_nonregular_file(self):
        self.notices.unlink()
        self.notices.mkdir()
        self.build(status=None)
        if os.name != "nt":
            self.notices.rmdir()
            self.notices.symlink_to(self.root / "LICENSE")
            self.build(status=None)
            alias = self.root / "input-link"
            alias.symlink_to(self.root, target_is_directory=True)
            self.notices = alias / "LICENSE"
            self.build(status=None)

    def test_empty_argument(self):
        self.build("--work-dir", "", status=None)


class ElfTests(Fixture):
    def setUp(self):
        super().setUp()
        self.make_programs()
        self.cmd = [BASH, self.source / "check-linux-elf.sh", "--readelf", "./elf", "--ldd", "./links"]
        self.app = "app files/raktar"

    def inspect(self, readelf, ldd="echo libc", status=0, args=()):
        script(self.root / "elf", '#!/bin/bash\n[[ "$1 $2" == "--version-info --wide" && -f $3 ]] || exit 3\n'
               + readelf + "\n")
        script(self.root / "links", '#!/bin/bash\n[[ -f $1 ]] || exit 4\n' + ldd + "\n")
        return self.invoke([*self.cmd, *args, self.app], status)

    def test_ceiling_and_numeric_order(self):
        for version, status in (("2.34", 0), ("2.35", 0), ("2.35.1", 1), ("2.36", 1), ("2.38", 1)):
            with self.subTest(version=version):
                self.inspect(f"echo GLIBC_{version} GLIBC_2.9 GLIBC_2.2.5", status=status)
        self.inspect("echo GLIBC_2.36", args=("--max-glibc", "GLIBC_2.36", "app files/raktar-server"))

    def test_tool_and_dependency_errors(self):
        for elf, links in (("echo GLIBC_PRIVATE", "true"), ("echo GLIBC_2.35\nexit 1", "true"),
                           ("echo GLIBC_2.35", "echo 'libx => not found' >&2"),
                           ("echo GLIBC_2.35", "exit 1")):
            with self.subTest(elf=elf, links=links):
                self.inspect(elf, links, 1)
        self.inspect("echo GLIBC_2.35", args=("nonexistent",), status=1)
        self.invoke(self.cmd, 2)
        self.invoke([*self.cmd, "--max-glibc", "2.35", self.app], 2)


# Keep all display tools on the same private display and exercise actual process exits.
PROOF_SHIM = r'''#!/usr/bin/env python3
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

tool = Path(sys.argv[0]).name
args = sys.argv[1:]
data = Path(os.environ["XDG_DATA_HOME"])
close = data / "close"
failure = os.environ.get("FAIL_CHECK")
if tool == "Xvfb":
    assert args[args.index("-displayfd") + 1] == "1"
    print(107, flush=True)
    time.sleep(60)
assert os.environ["DISPLAY"] == ":107"
if tool == "openbox":
    startup = args[args.index("--startup") + 1]
    assert startup.startswith("xprop -root ")
    (data / "startup").touch()
    time.sleep(60)
elif tool == "xprop":
    print("_NET_SUPPORTING_WM_CHECK(WINDOW): window id # 0x1")
    print("_NET_CLIENT_LIST(WINDOW): window id #")
    if "_RAKTAR_PROOF_READY" in args and (data / "startup").exists() and (data / "probed").exists():
        print("_RAKTAR_PROOF_READY(CARDINAL) = 1")
        (data / "managed").touch()
    (data / "probed").touch()
elif tool == "raktar":
    assert (data / "managed").exists()
    print("App started", flush=True)
    server = subprocess.Popen([Path(sys.argv[0]).with_name("raktar-server")],
                              start_new_session=failure == "stray")
    while not close.exists():
        time.sleep(0.02)
    if failure != "stray":
        server.wait(timeout=2)
    sys.exit(9 if failure == "exit" else 0)
elif tool == "raktar-server":
    logs = data / "raktar-code/logs"
    logs.mkdir(parents=True, exist_ok=True)
    marker = "server_starting" if failure == "timeout" else "server_ready"
    (logs / "server-log-1.log").write_text('{"event":"' + marker + '"}\n')
    (data / "server.pid").write_text(str(os.getpid()))
    while not close.exists() or failure == "stray":
        time.sleep(0.02)
    if failure == "missing-log":
        (logs / "server-log-1.log").unlink()
elif tool == "xdotool":
    if args[0] == "search":
        if not (data / "server.pid").is_file():
            sys.exit(1)
        print(123)
    elif args[0] == "getwindowgeometry":
        print("WINDOW=123\nX=20\nY=10\nWIDTH=1024\nHEIGHT=768\nSCREEN=0")
    elif args[0] == "help":
        if failure != "legacy":
            print("  windowquit")
    elif args == ["windowquit", "123"] and failure != "legacy":
        close.touch()
    elif failure == "legacy" and args == ["key", "--clearmodifiers", "--delay", "120", "Alt_L+F4"]:
        close.touch()
    else:
        assert args[0] == "windowactivate"
elif tool == "scrot":
    shutil.copyfile(Path(__file__).with_name("picture.png"), args[-1])
elif tool == "window_picture_check":
    check = args[0]
    with Path(__file__).with_name("called").open("a") as calls:
        print(check, file=calls)
    if check == "window-size":
        assert args[1:] == ["1024", "768"]
    elif check in ("welcome", "colors"):
        assert Path(args[1]).read_bytes().startswith(b"\x89PNG")
        assert args[2:] == ["20", "10", "1024", "768"]
    elif check == "logs":
        files = [Path(path).read_bytes() for path in args[1:]]
        assert any(b"App started" in data for data in files)
        if failure != "missing-log":
            assert any(b"server_ready" in data for data in files)
    else:
        sys.exit(2)
    if failure == check:
        sys.exit("Check failed")
    if check == "welcome":
        print("21 99")
        print("welcome_ok=true\nsecond line", file=sys.stderr)
    else:
        print(check + "=ok")
else:
    sys.exit(3)
'''


class ProofTests(Fixture):
    def setUp(self):
        super().setUp()
        self.install_data()
        self.bin = self.root / "display"
        self.bin.mkdir()
        for name in ("Xvfb", "openbox", "xprop", "xdotool", "scrot", "window_picture_check"):
            script(self.bin / name, PROOF_SHIM)
        for name in PROGRAMS[:2]:
            script(self.programs / name, PROOF_SHIM)
        shutil.copyfile(self.programs / ICON, self.bin / "picture.png")
        for tool in ("python3", "dirname"):
            (self.bin / tool).symlink_to(shutil.which(tool))
        self.cmd = [BASH, self.source / "linux-package-proof.sh", "run", "--mode", "startup",
                    "--app-dir", self.programs, "--out-dir", self.out, "--work-dir", self.work,
                    "--check-bin", self.bin / "window_picture_check"]
        self.summary = self.out / "summary.md"
        self.logs = self.out / "logs"

    def run_proof(self, *args, failure="", status=0):
        result = self.invoke([*self.cmd, *args], status,
                             env={**os.environ, "PATH": str(self.bin), "FAIL_CHECK": failure})
        if status == 1:
            self.assertTrue(result.stderr.startswith(b"proof_error="), result.stderr)
        if status != 2:
            self.assertTrue(self.summary.stat().st_size)
            self.assertTrue(self.logs.is_dir())
        return result

    def test_startup_and_picture(self):
        for mode in ("startup", "picture"):
            with self.subTest(mode=mode):
                for directory in (self.out, self.work):
                    directory.mkdir(exist_ok=True)
                    (directory / "old").touch()
                calls = self.bin / "called"
                calls.write_bytes(b"")
                flags = ["--mode", mode, "--require-clean-root"]
                if mode == "picture":
                    script(self.programs / PROGRAMS[2], PROOF_SHIM)
                    flags += ["--slice", "2"]
                self.run_proof(*flags)
                self.assertFalse((self.out / "old").exists())
                self.assertFalse((self.work / "old").exists())
                self.assertTrue(list(self.logs.rglob("server-log-1.log")))
                self.assertEqual((self.out / "linux-package-window.png").exists(), mode == "picture")
                expected = ["window-size", "logs"]
                if mode == "picture":
                    expected[1:1] = ["welcome", "colors"]
                    summary = self.summary.read_text()
                    self.assertIn("welcome_ok=true", summary)
                    self.assertNotIn("second line", summary)
                    self.assertNotIn("21 99", summary)
                self.assertEqual(calls.read_text().splitlines(), expected)

    def test_preserve_failed_proofs(self):
        for failure in ("window-size", "colors", "welcome", "logs", "exit", "stray"):
            with self.subTest(failure=failure):
                self.run_proof("--mode", "picture", failure=failure, status=1)
                self.assertTrue(list(self.logs.rglob("server-log-1.log")))
                self.assertIn("fail", self.summary.read_text().lower())
                if failure == "colors":
                    self.assertTrue((self.out / "linux-package-window.png").exists())

    def test_root_with_compilers(self):
        for name in ("rustc", "cargo", "blood"):
            with self.subTest(name=name):
                compiler = script(self.bin / name, "#!/bin/sh\nexit 1\n")
                self.assertIn(name.encode(), self.run_proof("--require-clean-root", status=1).stderr)
                compiler.unlink()

    def test_readiness_timeout(self):
        self.assertIn(b"30 seconds", self.run_proof(failure="timeout", status=1).stderr)
        self.assertTrue(list(self.logs.rglob("server-log-1.log")))

    def test_old_window_tool(self):
        self.run_proof(failure="legacy")

    def test_missing_server_logs_after_close(self):
        result = self.run_proof(failure="missing-log", status=1)
        self.assertIn(b"server log", result.stderr)
        self.assertIn(b"App started", (self.logs / "app.log").read_bytes())

    def test_reject_unsafe_paths_before_cleanup(self):
        self.out.mkdir()
        sentinel = self.out / "keep"
        sentinel.touch()
        alias = self.root / "alias"
        alias.symlink_to(self.out, target_is_directory=True)
        helper = self.out / "check-link"
        helper.symlink_to(self.bin / "window_picture_check")
        for args in (("--work-dir", self.out), ("--out-dir", self.work / "nested"),
                     ("--work-dir", alias / "nested"), ("--work-dir", self.programs),
                     ("--out-dir", self.root), ("--out-dir", alias), ("--mode", "unknown"),
                     ("--mode",), ("--bad", "value"), ("--check-bin", helper)):
            with self.subTest(args=args):
                self.run_proof(*args, status=2)
                self.assertTrue(sentinel.exists())


class BloodTests(Fixture):
    def test_release_archives(self):
        checks = SOURCE.parent / "blood/raktar_checks"
        package = self.root / "raktar_checks"
        package.mkdir()
        (self.root / "workspace.blood").write_bytes(
            b'Workspace { members: ["raktar_checks"], toolchain: "0.0.23" }\n')
        for name in ("package", "archive", "zip_archive", "tar_archive", "desktop_package"):
            shutil.copyfile(checks / f"{name}.blood", package / f"{name}.blood")
        tests = ["namespace raktar_checks"]
        for windows in (False, True):
            for number in (1, 2):
                self.make_programs(windows, number)
                self.out = self.root / f"slice-{number}"
                if windows:
                    self.package(True, ["-Prefix", "release", "-Slice", str(number), "-Tag", TAG],
                                 shell=POWERSHELL[0])
                else:
                    self.package(False, ["--prefix", "release", "--slice", str(number), "--tag", TAG])
                target = ".Windows" if windows else ".Linux"
                release = ".First" if number == 1 else ".Second"
                archive = package_path(self.out, windows, True).as_posix()
                version = (self.root / "VERSION").as_posix()
                tests += [f'test "read {target} {release} from disk" {{',
                          '    provide { std.sys.SystemFs } {',
                          f'        inspect_release(r#"{version}"#, "{TAG}", r#"{archive}"#, {target}, {release})?',
                          '    }', '}']
            for path in self.programs.iterdir():
                path.unlink()
        (package / "release_tests.blood").write_bytes(("\n".join(tests) + "\n").encode())
        scratch = tempfile.TemporaryDirectory(prefix="archive checks ")
        self.addCleanup(scratch.cleanup)
        base = Path(scratch.name)
        state = {"BLOOD_DB": str(base / "db"), "BLOOD_CACHE_DIR": str(base / "cache"),
                 "BLOOD_NO_VERDICT_CACHE": "1"}
        version = self.invoke([BLOOD, "--version"], env={**os.environ, **state})
        self.assertIn(b"blood 0.0.23 ", version.stdout + version.stderr)
        result = self.invoke([BLOOD, "test", "raktar_checks"], env={**os.environ, **state})
        report = (result.stdout + result.stderr).decode(errors="replace")
        self.assertIn("picked=4 executed=4 passed=4 failed=0 skipped=0 refused=0", report)
        print(report)


def load_tests(loader, tests, pattern):
    import test_archive_parity

    suite = unittest.TestSuite()
    suite.addTests(loader.loadTestsFromModule(test_archive_parity))
    for shell in POWERSHELL:
        case = type(Path(shell).stem + "Tests", (WindowsTests,), {"shell": shell})
        suite.addTests(loader.loadTestsFromTestCase(case))
    for case in (LinuxTests, ElfTests):
        suite.addTests(loader.loadTestsFromTestCase(case))
    if sys.platform == "linux":
        suite.addTests(loader.loadTestsFromTestCase(ProofTests))
    if BLOOD:
        suite.addTests(loader.loadTestsFromTestCase(BloodTests))
    return suite


if __name__ == "__main__":
    if len(sys.argv) > 2 and sys.argv[1] == "--blood":
        BLOOD = sys.argv[2]
        del sys.argv[1:3]
    unittest.main()
