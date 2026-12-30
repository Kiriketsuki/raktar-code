"""Build one verified archive and checksum from a closed set of build inputs."""

import argparse
import gzip
import hashlib
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import zipfile
import zlib

from check_assets import ASSETS, ROOT, SHARED, plain_path, read_version
from package_files import (
    DATA_MODE, DESKTOP, ICON, LICENSES, PROGRAM_MODE, PROGRAMS, check_files, directory_files,
    file_names, program_names, verify_tar, verify_zip,
)


PREFIX = {"candidate": "raktar-blood-", "release": "raktar-"}
TARGET = {"windows": "windows-x64.zip", "linux": "linux-x64.tar.gz"}


def arguments():
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("target", choices=TARGET)
    parser.add_argument("--programs-dir", type=Path, required=True)
    parser.add_argument("--third-party-licenses", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    parser.add_argument("--slice", choices=("1", "2"), default="1")
    parser.add_argument("--prefix", choices=PREFIX, default="candidate")
    parser.add_argument("--tag")
    parser.add_argument("--work-dir", type=Path)
    parser.add_argument("--compile-resource", action="store_true")
    parser.add_argument("--rc-path")
    parser.add_argument("--resource-out", type=Path)
    if any(not value or (value.startswith("--") and "=" in value) for value in sys.argv[1:]):
        parser.error("Pass each flag and a nonempty value as separate arguments.")
    args = parser.parse_args()
    args.slice = int(args.slice)
    if args.target != "windows" and (args.compile_resource or args.rc_path or args.resource_out):
        parser.error("Only Windows packages use resources.")
    if not args.compile_resource and (args.rc_path or args.resource_out):
        parser.error("Select resource compilation before setting the compiler or output.")
    return args


def inputs(args, windows):
    notices = args.third_party_licenses
    if notices.resolve().is_relative_to(args.programs_dir.resolve()):
        raise ValueError("Keep the third-party licence file outside the programs directory.")
    files = directory_files(args.programs_dir, program_names(windows, args.slice))
    files["LICENSE"] = ROOT / "LICENSE"
    assets = (ASSETS / name for name in SHARED)
    if any(os.path.samefile(notices, source) for source in (*files.values(), *assets)):
        raise ValueError("Use a separate third-party licence file.")
    files[LICENSES] = notices
    if not windows:
        files[DESKTOP] = ASSETS / "linux" / DESKTOP
        files[ICON] = ASSETS / "linux" / ICON
    check_files(files)
    return files


def prepare_directory(folder, programs):
    if folder.resolve().is_relative_to(programs.resolve()):
        raise ValueError("Keep the output and work directories outside the programs directory.")
    folder.mkdir(parents=True, exist_ok=True)
    plain_path(folder, directory=True)


def stage(folder, files, names):
    folder.mkdir()
    for name, path in files.items():
        shutil.copyfile(path, folder / name)
    notice = ASSETS / "licenses/aws-lc.txt"
    plain_path(notice)
    with (folder / LICENSES).open("ab") as output, notice.open("rb") as source:
        output.write(b"\n\n")
        shutil.copyfileobj(source, output)
    return directory_files(folder, names)


def compile_resource(args, version, work):
    compiler = shutil.which(args.rc_path or "rc.exe")
    if not compiler:
        raise ValueError("Cannot find the Windows resource compiler.")
    major, minor, patch = version.partition("-")[0].split(".")
    source = work / "version.rc"
    source.write_bytes((
        f"#define RAKTAR_VERSION_MAJOR {major}\n"
        f"#define RAKTAR_VERSION_MINOR {minor}\n"
        f"#define RAKTAR_VERSION_PATCH {patch}\n"
        "#define RAKTAR_VERSION_BUILD 0\n"
        f'#define RAKTAR_VERSION_TEXT "{version}"\n'
        '#include "raktar.rc"\n'
    ).encode("ascii"))
    resource = work / "raktar.res"
    subprocess.run([Path(compiler).absolute(), "/nologo", "/i", ".", "/fo", resource, source],
                   cwd=ASSETS / "windows", check=True)
    plain_path(resource)
    target = args.resource_out or (args.work_dir or args.out_dir) / resource.name
    prepare_directory(target.parent, args.programs_dir)
    if target.suffix.lower() != ".res" or target.resolve() == args.third_party_licenses.resolve():
        raise ValueError("Use a separate .res file for the Windows resource.")
    with tempfile.TemporaryDirectory(dir=target.parent) as directory:
        copy = Path(directory) / resource.name
        shutil.copyfile(resource, copy)
        os.replace(copy, target)


def write_zip(path, files):
    with zipfile.ZipFile(path, "x", allowZip64=False) as archive:
        for name, source in files.items():
            entry = zipfile.ZipInfo(name)
            entry.create_system = 3
            entry.external_attr = (stat.S_IFREG | DATA_MODE) << 16
            entry.compress_type = zipfile.ZIP_DEFLATED
            entry.file_size = source.stat().st_size
            with source.open("rb") as file, archive.open(entry, "w") as member:
                shutil.copyfileobj(file, member)
    verify_zip(path, files)


def write_tar(path, files):
    # Omit the host file name, clock and account from both layers.
    with path.open("xb") as raw, gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as packed:
        with tarfile.open(fileobj=packed, mode="w", format=tarfile.USTAR_FORMAT) as archive:
            for name, source in files.items():
                entry = tarfile.TarInfo(name)
                entry.size = source.stat().st_size
                entry.mode = PROGRAM_MODE if name in PROGRAMS else DATA_MODE
                with source.open("rb") as file:
                    archive.addfile(entry, file)
    verify_tar(path, files, exact_modes=True)


def checksum(path):
    with path.open("rb") as file:
        digest = hashlib.file_digest(file, "sha256").hexdigest()
    return f"{digest}  {path.name}\n".encode("ascii")


def sidecar(path):
    return path.with_name(path.name + ".sha256")


def verify_sidecar(path):
    plain_path(path)
    plain_path(sidecar(path))
    if sidecar(path).read_bytes() != checksum(path):
        raise ValueError(f"Invalid SHA-256 checksum for {path.name}.")


def publish(args, name, files):
    target = args.out_dir / name
    for output in (target, sidecar(target)):
        if output.resolve() == args.third_party_licenses.resolve():
            raise ValueError("Keep the licence input separate from both output files.")
        if output.is_symlink() or (output.exists() and not output.is_file()):
            raise ValueError(f"Invalid output file {output}.")
    with tempfile.TemporaryDirectory(dir=args.out_dir) as directory:
        archive = Path(directory) / name
        if args.target == "windows":
            write_zip(archive, files)
        else:
            write_tar(archive, files)
        sidecar(archive).write_bytes(checksum(archive))
        verify_sidecar(archive)
        os.replace(archive, target)
        os.replace(sidecar(archive), sidecar(target))
    print(f"Verified {target} and {sidecar(target).name}.")


def main():
    args = arguments()
    version = read_version()
    if args.tag is not None and args.tag != "v" + version:
        raise ValueError(f"The release tag must equal v{version}.")
    windows = args.target == "windows"
    files = inputs(args, windows)
    name = PREFIX[args.prefix] + version + "-" + TARGET[args.target]
    prepare_directory(args.out_dir, args.programs_dir)
    if args.work_dir:
        prepare_directory(args.work_dir, args.programs_dir)
    with tempfile.TemporaryDirectory(dir=args.work_dir) as directory:
        work = Path(directory).absolute()
        staged = stage(work / "files", files, file_names(windows, args.slice))
        if args.compile_resource:
            compile_resource(args, version, work)
        publish(args, name, staged)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
    sys.stderr.reconfigure(encoding="utf-8", errors="backslashreplace")
    try:
        main()
    except (OSError, ValueError, EOFError, subprocess.CalledProcessError, tarfile.TarError,
            zipfile.BadZipFile, zlib.error) as error:
        sys.exit(f"Package failed. {error}")
