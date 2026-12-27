"""Check package files and compare archive entries with their unpacked bytes."""

import gzip
import os
import re
import stat
import struct
import tarfile
import zipfile

from check_assets import check_desktop_entry, plain_path


PROGRAMS = ("raktar", "raktar-server", "raktar-tool-helper")
LICENSES = "THIRD-PARTY-LICENSES.txt"
DESKTOP = "raktar-code.desktop"
ICON = "raktar-code.png"
MAX_RELEASE_BYTES = 1 << 30
CHUNK = 1 << 16
ZIP_END = struct.Struct("<4s4H2IH")
ZIP_CENTRAL_BYTES = 46
BLOCK = tarfile.BLOCKSIZE
TAR_END = bytes(BLOCK)
TAR_NAME = slice(0, 100)
TAR_MODE = slice(100, 108)
TAR_SIZE = slice(124, 136)
TAR_CHECKSUM = slice(148, 156)
TAR_MAGIC = slice(257, 262)
TAR_PREFIX = slice(345, 500)
PROGRAM_MODE = 0o755
DATA_MODE = 0o644


def program_names(windows, number):
    suffix = ".exe" if windows else ""
    return tuple(name + suffix for name in PROGRAMS[:number + 1])


def file_names(windows, number):
    data = ("LICENSE", LICENSES) if windows else ("LICENSE", LICENSES, DESKTOP, ICON)
    return program_names(windows, number) + data


def check_names(names, expected):
    remaining = set(expected)
    for name in names:
        if name not in remaining:
            raise ValueError(f"Unexpected or duplicate entry {name!r}.")
        remaining.remove(name)
    if remaining:
        raise ValueError(f"Missing entry {min(remaining)}.")


def check_files(files, *, executable=False):
    total = 0
    for name, path in files.items():
        info = plain_path(path)
        total += info.st_size
        if total > MAX_RELEASE_BYTES:
            raise ValueError("Package files exceed one GiB.")
        if executable and os.name != "nt" and name in PROGRAMS and not info.st_mode & stat.S_IXUSR:
            raise ValueError(f"Set the owner execute bit on {name}.")
        if name == DESKTOP:
            check_desktop_entry(path.read_bytes())


def directory_files(folder, names, *, executable=False):
    plain_path(folder, directory=True)
    check_names((entry.name for entry in folder.iterdir()), names)
    files = {name: folder / name for name in names}
    check_files(files, executable=executable)
    return files


def unpacked_files(folder, number):
    return directory_files(folder, file_names(False, number), executable=True)


def compare_entry(stream, size, path):
    if not size or size != path.stat().st_size:
        raise ValueError(f"Invalid size for {path.name}.")
    with path.open("rb") as source:
        while size:
            count = min(size, CHUNK)
            chunk = stream.read(count)
            if len(chunk) != count or chunk != source.read(count):
                raise ValueError(f"Archive contents differ for {path.name}.")
            size -= count


def check_zip_directory(raw, entries, comment):
    # The ZIP reader tolerates trailing bytes and adjusts offsets for self-extracting archives.
    start = raw.tell()
    end = raw.seek(-ZIP_END.size - len(comment), os.SEEK_END)
    signature, disk, first_disk, count, total, size, offset, length = ZIP_END.unpack(raw.read(ZIP_END.size))
    if signature != b"PK\x05\x06" or length != len(comment):
        raise ValueError("Invalid ZIP end record.")
    if disk or first_disk or count != total or total != len(entries):
        raise ValueError("Invalid ZIP disk or entry count.")
    expected = sum(ZIP_CENTRAL_BYTES + len(entry.orig_filename.encode("ascii")) + len(entry.extra)
                   + len(entry.comment) for entry in entries)
    if offset != start or offset + size != end or size != expected:
        raise ValueError("Invalid ZIP directory span.")


def verify_zip(path, files):
    with zipfile.ZipFile(path) as archive, path.open("rb") as raw:
        entries = archive.infolist()
        check_names((entry.orig_filename for entry in entries), files)
        for entry in entries:
            mode = entry.external_attr >> 16
            if not stat.S_ISREG(mode) or entry.external_attr & stat.FILE_ATTRIBUTE_DIRECTORY:
                raise ValueError(f"Expected a regular ZIP entry for {entry.filename}.")
            if entry.volume or entry.extra or entry.flag_bits or entry.compress_type != zipfile.ZIP_DEFLATED:
                raise ValueError(f"Unexpected ZIP metadata for {entry.filename}.")
            # This writer never streams descriptors or leaves gaps between local records.
            header = entry.FileHeader()
            if raw.tell() != entry.header_offset or raw.read(len(header)) != header:
                raise ValueError(f"Invalid local ZIP header for {entry.filename}.")
            raw.seek(entry.compress_size, os.SEEK_CUR)
            with archive.open(entry) as member:
                compare_entry(member, entry.file_size, files[entry.filename])
        if raw.tell() != archive.start_dir:
            raise ValueError("Invalid ZIP directory offset.")
        check_zip_directory(raw, entries, archive.comment)


def tar_header(header):
    if len(header) != BLOCK or header[TAR_MAGIC] != b"ustar" or any(header[TAR_PREFIX]):
        raise ValueError("Expected a flat ustar header.")
    entry = tarfile.TarInfo.frombuf(header, "ascii", "strict")
    if entry.type not in (tarfile.REGTYPE, tarfile.AREGTYPE):
        raise ValueError(f"Expected a regular tar entry for {entry.name}.")
    if header[TAR_NAME] != entry.name.encode("ascii").ljust(TAR_NAME.stop, b"\0"):
        raise ValueError("Invalid tar entry name.")
    checksum = header[TAR_CHECKSUM]
    for field in (header[TAR_MODE], header[TAR_SIZE], checksum):
        if not re.fullmatch(rb" *[0-7]+[\0 ]*", field):
            raise ValueError("Invalid tar mode, size or checksum.")
    # The tar reader also accepts a signed sum. The package requires unsigned bytes.
    if entry.chksum != sum(header) - sum(checksum) + len(checksum) * ord(" "):
        raise ValueError("Invalid tar checksum.")
    return entry


def check_tar_end(stream, size):
    if stream.read(BLOCK) != TAR_END:
        raise ValueError("Missing second tar end block.")
    size += 2 * BLOCK
    # Read through the gzip trailer so the decoder checks its checksum.
    while chunk := stream.read(CHUNK):
        size += len(chunk)
        if any(chunk) or size > MAX_RELEASE_BYTES:
            raise ValueError("Unexpected data after the tar end blocks.")
    if size % BLOCK or size > MAX_RELEASE_BYTES:
        raise ValueError("Invalid tar length.")


def verify_tar(path, files, *, exact_modes=False):
    remaining = files.copy()
    size = 0
    with gzip.open(path, "rb") as stream:
        while (header := stream.read(BLOCK)) != TAR_END:
            entry = tar_header(header)
            source = remaining.pop(entry.name, None)
            if source is None:
                raise ValueError(f"Unexpected or duplicate entry {entry.name!r}.")
            program = entry.name in PROGRAMS
            if program and not entry.mode & stat.S_IXUSR:
                raise ValueError(f"Set the owner execute bit on {entry.name}.")
            if exact_modes and entry.mode != (PROGRAM_MODE if program else DATA_MODE):
                raise ValueError(f"Invalid mode for {entry.name}.")
            padding = -entry.size % BLOCK
            size += BLOCK + entry.size + padding
            if size > MAX_RELEASE_BYTES:
                raise ValueError("The tar archive exceeds one GiB.")
            compare_entry(stream, entry.size, source)
            if stream.read(padding) != bytes(padding):
                raise ValueError(f"Invalid tar padding for {entry.name}.")
        check_tar_end(stream, size)
    if remaining:
        raise ValueError(f"Missing entry {min(remaining)}.")
