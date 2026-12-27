"""Validate the release inputs for both packaging commands."""

import os
from pathlib import Path
import re
import stat
import sys


ASSETS = Path(__file__).resolve().parent
ROOT = ASSETS.parent
DESKTOP = "linux/raktar-code.desktop"
SHARED = ("windows/raktar.ico", "linux/raktar-code.png", DESKTOP)
MAX_VERSION_FIELD = 65535


def plain_path(path, *, directory=False):
    info = path.lstat()
    kind = stat.S_ISDIR if directory else stat.S_ISREG
    attributes = getattr(info, "st_file_attributes", 0)
    if (not kind(info.st_mode) or attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT
            or path.resolve() != Path(os.path.abspath(path))):
        raise ValueError(f"Use a plain {'directory' if directory else 'file'} for {path}.")
    if not directory and not info.st_size:
        raise ValueError(f"Empty file {path}.")
    return info


def read_version():
    # Read bytes to preserve the final LF and any invalid CR or NUL.
    try:
        path = ROOT / "VERSION"
        plain_path(path)
        text = path.read_bytes().decode("ascii")
    except UnicodeDecodeError as error:
        raise ValueError("Use ASCII without a byte order mark in VERSION.") from error
    number = r"(?:0|[1-9][0-9]*)"
    identifier = rf"(?:{number}|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*)"
    pattern = rf"({number})\.({number})\.({number})(?:-{identifier}(?:\.{identifier})*)?\n"
    match = re.fullmatch(pattern, text)
    if not match:
        raise ValueError("Use one SemVer value with an optional prerelease and one final LF in VERSION.")
    for field in match.groups():
        if len(field) > len(str(MAX_VERSION_FIELD)) or int(field) > MAX_VERSION_FIELD:
            raise ValueError(f"Each numeric field in VERSION must be between 0 and {MAX_VERSION_FIELD}.")
    return text[:-1]


def check_workspace_version(version):
    # The clean Linux proof reads desktop entries without a build host TOML parser.
    try:
        import tomllib
    except ImportError as error:
        raise ValueError("The packaging checks require Python 3.11 or later with tomllib.") from error
    path = ROOT / "Cargo.toml"
    try:
        plain_path(path)
    except FileNotFoundError:
        return
    try:
        with path.open("rb") as manifest:
            workspace_version = tomllib.load(manifest)["workspace"]["package"]["version"]
    except (tomllib.TOMLDecodeError, UnicodeDecodeError) as error:
        raise ValueError(f"Invalid Cargo.toml. {error}") from error
    except (KeyError, TypeError) as error:
        raise ValueError("Set workspace.package.version in Cargo.toml.") from error
    if workspace_version != version:
        raise ValueError(f"The workspace version in Cargo.toml must match VERSION ({version}).")


def check_assets():
    for asset in (*SHARED, "windows/raktar.rc", "windows/make-icon.ps1"):
        path = ASSETS / asset
        plain_path(path.parent, directory=True)
        plain_path(path)
    originals = ROOT / "crates/raktar-app"
    if originals.exists():
        for asset in SHARED:
            if (ASSETS / asset).read_bytes() != (originals / asset).read_bytes():
                raise ValueError(f"File packaging/{asset} differs from crates/raktar-app/{asset}.")


def check_desktop_entry(data):
    expected = {
        "Type": "Application",
        "Version": "1.5",
        "Name": "Raktar Code",
        "Comment": "Native control plane for coding agents",
        "Exec": "raktar",
        "Icon": "raktar-code",
        "Terminal": "false",
        "Categories": "Development;IDE;",
        "StartupWMClass": "raktar-code",
    }
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError as error:
        raise ValueError("Use UTF-8 for raktar-code.desktop.") from error
    if "\ufeff" in text or "\r" in text or "\0" in text:
        raise ValueError("Use LF without a byte order mark, CR or NUL in raktar-code.desktop.")
    lines = [line for line in text.split("\n") if line and not line.startswith("#")]
    if not lines or lines[0] != "[Desktop Entry]":
        raise ValueError("Missing [Desktop Entry] group in raktar-code.desktop.")
    for line in lines[1:]:
        key, _, value = line.partition("=")
        if key not in expected:
            raise ValueError(f"Duplicate or unexpected key {key} in raktar-code.desktop.")
        required = expected.pop(key)
        if value != required:
            raise ValueError(f"Expected {key}={required} in raktar-code.desktop.")
    if expected:
        raise ValueError(f"Missing key {next(iter(expected))} in raktar-code.desktop.")


# Match quoted strings before comments so a string cannot hide a directive.
RC_TOKEN = re.compile(r'"(?:\\[^\n]|[^"\\\n])*"|//[^\n]*|/\*.*?\*/|/\*|\w+|.', re.DOTALL)


def resource_statements(source):
    tokens = []
    for match in RC_TOKEN.finditer(source.replace("\\\n", "") + "\n"):
        token = match.group()
        if token == "#":
            raise ValueError("Keep all preprocessor directives outside raktar.rc.")
        if token in ('"', "/*"):
            raise ValueError("Close each string and block comment in raktar.rc.")
        if token.startswith(("//", "/*")):
            continue
        if token == "\n" and tokens:
            yield tuple(tokens)
            tokens = []
        elif not token.isspace():
            tokens.append(token)


def check_windows_resource():
    fields = (
        "RAKTAR_VERSION_MAJOR", ",", "RAKTAR_VERSION_MINOR", ",",
        "RAKTAR_VERSION_PATCH", ",", "RAKTAR_VERSION_BUILD",
    )
    required = {
        ("1", "ICON"): ('"raktar.ico"',),
        ("1", "VERSIONINFO"): (),
        ("FILEVERSION",): fields,
        ("PRODUCTVERSION",): fields,
        ("VALUE", '"FileVersion"'): (",", "RAKTAR_VERSION_TEXT"),
        ("VALUE", '"OriginalFilename"'): (",", '"raktar.exe"'),
        ("VALUE", '"ProductName"'): (",", '"Raktar Code"'),
        ("VALUE", '"ProductVersion"'): (",", "RAKTAR_VERSION_TEXT"),
    }
    source = (ASSETS / "windows/raktar.rc").read_text(encoding="utf-8")
    if "\0" in source:
        raise ValueError("Remove NUL bytes from raktar.rc.")
    statements = list(resource_statements(source))
    for key, value in required.items():
        matches = [line for line in statements if line[:len(key)] == key]
        if matches != [key + value]:
            raise ValueError(f"Expected one {' '.join(key + value)} in raktar.rc.")


def main(args):
    if args and (len(args) != 2 or args[0] != "--tag"):
        raise ValueError("Use the optional --tag argument with one release tag.")
    version = read_version()
    check_workspace_version(version)
    if args and args[1] != f"v{version}":
        raise ValueError(f"The release tag must equal v{version}.")
    check_assets()
    check_desktop_entry((ASSETS / DESKTOP).read_bytes())
    check_windows_resource()
    print(f"Packaging assets match version {version}.")


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except (OSError, ValueError) as error:
        sys.exit(str(error))
