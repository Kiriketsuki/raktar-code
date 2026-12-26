"""Run the packaging command against disposable copies of the release inputs."""

import codecs
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


SOURCE = Path(__file__).resolve().parent
DESKTOP = Path("linux/raktar-code.desktop")
ICON = '1 ICON "raktar.ico"'
PACKAGE = "[workspace.package]\n"
VERSION = 'version = "0.1.0"\n'


class PackagingTests(unittest.TestCase):
    shell = "powershell" if sys.platform == "win32" else "bash"

    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="packaging checks ")
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.assets = shutil.copytree(SOURCE, self.root / "packaging")
        self.originals = self.root / "crates/raktar-app"
        for asset in ("windows/raktar.ico", "linux/raktar-code.png", DESKTOP):
            (self.originals / asset).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(self.assets / asset, self.originals / asset)
        self.manifest = self.root / "Cargo.toml"
        self.resource = self.assets / "windows/raktar.rc"
        self.write_version("0.1.0")

    def write_version(self, version):
        (self.root / "VERSION").write_bytes(f"{version}\n".encode())
        self.manifest.write_bytes(f'{PACKAGE}version = "{version}"\n'.encode())

    def check(self, valid, tag=None, diagnostic=None):
        if Path(self.shell).stem.lower() == "bash":
            command = [self.shell, self.assets / "check-assets.sh"]
            option = "--tag"
        else:
            command = [self.shell, "-NoProfile", "-NonInteractive", "-File",
                       self.assets / "check-assets.ps1"]
            option = "-Tag"
        if tag is not None:
            command.extend([option, tag])
        result = subprocess.run(command, capture_output=True, timeout=30)
        output = (result.stdout + result.stderr).decode(errors="replace")
        self.assertEqual(result.returncode == 0, valid, output)
        self.assertEqual("Packaging assets match version" in output, valid, output)
        if diagnostic:
            self.assertIn(diagnostic, output)

    def test_valid_manifest_forms(self):
        for manifest in (
            "[ workspace . package ] # release\n" + VERSION,
            '["workspace".\'package\']\n"version" = \'0.1.0\' # release\n',
            'workspace.package.version = "0.1.0"\n',
            'workspace = { package = { version = "0.1.0" } }\n',
            '[workspace]\npackage . "version" = "0.1.0"\n',
            PACKAGE + 'description = "text # \\"quoted\\""\n' + VERSION,
            PACKAGE + "description = 'text # \"quoted\"'\n" + VERSION,
        ):
            with self.subTest(manifest=manifest):
                self.manifest.write_bytes(manifest.encode())
                self.check(True)

    def test_multiline_descriptions(self):
        for quotes in ('"""', "'''"):
            description = f"description = {quotes}\n{VERSION}[dependencies]\n{quotes}\n"
            for version in ("0.1.0", "9.9.9"):
                with self.subTest(quotes=quotes, version=version):
                    manifest = f'{PACKAGE}{description}version = "{version}"\n'
                    self.manifest.write_bytes(manifest.encode())
                    self.check(version == "0.1.0")

    def test_invalid_manifests(self):
        for body in (
            VERSION + VERSION,
            VERSION + '"version" = "0.1.0"\n',
            VERSION + 'description = """unfinished\n',
            'version = ["0.1.0"]\n',
            'version = { workspace = true }\n',
            'version = "0.1.0" extra\n',
            '# version = "0.1.0"\n',
        ):
            with self.subTest(body=body):
                self.manifest.write_bytes((PACKAGE + body).encode())
                self.check(False, diagnostic="Cargo.toml")

    def test_resource_directives_and_comments(self):
        source = self.resource.read_text(encoding="utf-8")
        for replacement, valid in (
            (f"#if 0\n{ICON}\n#endif", False),
            (f'#undef RAKTAR_VERSION_TEXT\n#define RAKTAR_VERSION_TEXT "9.9.9"\n{ICON}', False),
            (f' /* prefix */ #include "version.rc"\n{ICON}', False),
            (f"/*\n{ICON}\n*/", False),
            (f"// {ICON}", False),
            (f"// icon \\\n{ICON}", False),
            (f"// icon\0\n{ICON}", False),
            (f"{ICON}\n/* unfinished", False),
            (f"// #if 0\n/* #define name\n#endif */\n{ICON} // icon", True),
            ('1 /* icon */ ICON "raktar.ico"', True),
        ):
            with self.subTest(replacement=replacement):
                self.resource.write_bytes(source.replace(ICON, replacement).encode())
                self.check(valid)

    def test_resource_strings(self):
        source = self.resource.read_text(encoding="utf-8")
        source = source.replace('"CompanyName", "Raktar Code"', '"CompanyName", "a // b /* # c"')
        self.resource.write_bytes(source.encode())
        self.check(True)
        self.resource.write_bytes((source + "\n#pragma once\n").encode())
        self.check(False, diagnostic="directive")

    def test_inactive_version_fields(self):
        source = self.resource.read_text(encoding="utf-8")
        for line in source.splitlines():
            if "RAKTAR_VERSION_" in line or "VERSIONINFO" in line:
                with self.subTest(line=line):
                    self.resource.write_bytes(source.replace(line, f"/*\n{line}\n*/").encode())
                    self.check(False)

    def test_desktop_bytes_and_keys(self):
        data = (self.assets / DESKTOP).read_bytes()
        for name, invalid in {
            "crlf": data.replace(b"\n", b"\r\n"),
            "cr": data + b"#\r",
            "bom": codecs.BOM_UTF8 + data,
            "utf16-le": codecs.BOM_UTF16_LE + data.decode().encode("utf-16-le"),
            "utf16-be": codecs.BOM_UTF16_BE + data.decode().encode("utf-16-be"),
            "nul": data + b"#\x00\n",
            "invalid utf8": data + b"#\xff\n",
            "case": data + b"exec=other\n",
            "duplicate": data + b"Exec=raktar\n",
            "extra": data + b"Other=value\n",
            "value": data.replace(b"Exec=raktar", b"Exec=other"),
        }.items():
            with self.subTest(name=name):
                for base in (self.assets, self.originals):
                    (base / DESKTOP).write_bytes(invalid)
                self.check(False)

    def test_asset_parity(self):
        with (self.assets / DESKTOP).open("ab") as desktop:
            desktop.write("# caf\u00e9\n".encode())
        self.check(False, diagnostic="differs")
        shutil.copyfile(self.assets / DESKTOP, self.originals / DESKTOP)
        self.check(True)
        (self.assets / DESKTOP).write_bytes(b"\xff")
        self.check(False, diagnostic="differs")

    def test_invalid_version_bytes(self):
        self.manifest.unlink()
        for data in (
            b"0.1.0", b"0.1.0\n\n", b"0.1.0\r\n", b"0.1.0\0\n",
            codecs.BOM_UTF8 + b"0.1.0\n", b"0.01.0\n", b"0.1.0+build\n",
            b"0.1.0-rc.01\n", b"0.1.0-rc..\n",
        ):
            with self.subTest(data=data):
                (self.root / "VERSION").write_bytes(data)
                self.check(False, diagnostic="VERSION")

    def test_windows_field_limits(self):
        for version, valid in (
            ("0.1.65535", True),
            ("65535.65535.65535-rc.65536", True),
            ("0.1.65536", False),
            ("0.65536.0", False),
            ("65536.0.0-rc.1", False),
            ("18446744073709551616.1.0", False),
        ):
            with self.subTest(version=version):
                self.write_version(version)
                self.check(valid)

    def test_exact_tag(self):
        self.check(True, "v0.1.0")
        self.check(False, 'v0."1".0')
        self.check(False, "v0.1.0 ")

    def test_release_tag_after_transition(self):
        self.write_version("0.2.0-rc.1")
        self.manifest.unlink()
        self.originals.rename(self.root / "originals")
        self.check(True, "v0.2.0-rc.1")
        self.check(False, "v0.2.0-RC.1")
        (self.assets / "windows/raktar.ico").write_bytes(b"")
        self.check(False, diagnostic="raktar.ico")


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit("Usage: test_check_assets.py <bash|powershell|pwsh>")
    PackagingTests.shell = sys.argv.pop(1)
    unittest.main()
