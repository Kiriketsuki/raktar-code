"""Check package files and compare archive entries with their unpacked bytes."""

import os
import re
import stat
import struct
import tarfile
from typing import NamedTuple
import zipfile
import zlib

from check_assets import check_desktop_entry, plain_path


PROGRAMS = ("raktar", "raktar-server", "raktar-tool-helper")
LICENSES = "THIRD-PARTY-LICENSES.txt"
DESKTOP = "raktar-code.desktop"
ICON = "raktar-code.png"
MAX_RELEASE_BYTES = 1 << 30
CHUNK = 1 << 16
ZIP_END = struct.Struct("<4s4H2IH")
ZIP_CENTRAL = struct.Struct("<4s4xHH4xIIIHHHH2xII")
ZIP_LOCAL = struct.Struct("<4s2xHH4xIIIHH")
ZIP_EXTRA = struct.Struct("<HH")
ZIP_SIZES = struct.Struct("<III")
ZIP_MAX_COMMENT = 65535
ZIP_FLAGS = 0x080e
ZIP_STREAMED = 0x0008
ZIP64 = 0x0001
ZIP_UNICODE_PATH = 0x7075
GZIP_HEADER_SIZE = 10
GZIP_RESERVED = 0xe0
GZIP_EXTRA = 0x04
GZIP_NAME = 0x08
GZIP_COMMENT = 0x10
GZIP_HEADER_CRC = 0x02
GZIP_WORD = struct.Struct("<H")
GZIP_TRAILER = struct.Struct("<II")
BLOCK = tarfile.BLOCKSIZE
TAR_END = bytes(BLOCK)
TAR_NAME = slice(0, 100)
TAR_MODE = slice(100, 108)
TAR_SIZE = slice(124, 136)
TAR_CHECKSUM = slice(148, 156)
TAR_TYPE = slice(156, 157)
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


def read_exact(stream, count, end=None):
    if end is not None and stream.tell() + count > end:
        raise ValueError("Archive record exceeds its boundary.")
    data = stream.read(count)
    if len(data) != count:
        raise ValueError("Truncated archive record.")
    return data


def blocks(stream, size):
    while size:
        data = read_exact(stream, min(size, CHUNK))
        size -= len(data)
        yield data


def inflate(raw, limit, packed=None):
    decoder = zlib.decompressobj(-zlib.MAX_WBITS)
    pending = b""
    while not decoder.eof:
        if not pending:
            pending = raw.read(CHUNK if packed is None else min(packed, CHUNK))
            if packed is not None:
                packed -= len(pending)
        try:
            data = decoder.decompress(pending, min(CHUNK, limit + 1))
        except zlib.error as error:
            raise ValueError("Invalid DEFLATE stream.") from error
        if not data and not decoder.eof and len(pending) == len(decoder.unconsumed_tail):
            raise ValueError("Incomplete DEFLATE stream.")
        if len(data) > limit:
            raise ValueError("DEFLATE output exceeds the size limit.")
        limit -= len(data)
        pending = decoder.unconsumed_tail
        if data:
            yield data
    if packed is None:
        # A gzip member has no compressed length. Return its trailer to the reader.
        raw.seek(-len(decoder.unused_data), os.SEEK_CUR)
    elif packed or pending or decoder.unused_data:
        raise ValueError("Trailing data in a compressed ZIP entry.")


def compare_entry(chunks, size, path, checksum=None):
    if not size or size != path.stat().st_size:
        raise ValueError(f"Invalid size for {path.name}.")
    crc = 0
    with path.open("rb") as source:
        for chunk in chunks:
            if chunk != source.read(len(chunk)):
                raise ValueError(f"Archive contents differ for {path.name}.")
            if checksum is not None:
                crc = zlib.crc32(chunk, crc)
            size -= len(chunk)
    if size or (checksum is not None and crc != checksum):
        raise ValueError(f"Invalid size or checksum for {path.name}.")


class ZipEntry(NamedTuple):
    name: str
    offset: int
    flags: int
    method: int
    crc: int
    packed: int
    size: int


def zip_directory(raw, expected):
    # A comment can contain an end signature. Only its declared length locates the end record.
    length = raw.seek(0, os.SEEK_END)
    start = raw.seek(max(0, length - ZIP_END.size - ZIP_MAX_COMMENT))
    tail = raw.read()
    signature = b"PK\x05\x06"
    stop = len(tail) - ZIP_END.size + len(signature)
    while stop >= len(signature):
        at = tail.rfind(signature, 0, stop)
        if at < 0:
            break
        _, disk, first_disk, count, total, size, offset, comment = ZIP_END.unpack_from(tail, at)
        if at + ZIP_END.size + comment == len(tail):
            if disk or first_disk or count != total or total != expected:
                raise ValueError("Invalid ZIP disk or entry count.")
            if offset + size != start + at or size < total * ZIP_CENTRAL.size:
                raise ValueError("Invalid ZIP directory span.")
            return offset, start + at
        stop = at
    raise ValueError("Invalid ZIP end record.")


def zip_name(raw, end, name_size, extra_size):
    name = read_exact(raw, name_size, end).decode("utf-8")
    extra = read_exact(raw, extra_size, end)
    at = 0
    while at < len(extra):
        if at + ZIP_EXTRA.size > len(extra):
            raise ValueError("Truncated ZIP extra field.")
        kind, length = ZIP_EXTRA.unpack_from(extra, at)
        at += ZIP_EXTRA.size + length
        if kind in (ZIP64, ZIP_UNICODE_PATH) or at > len(extra):
            raise ValueError("Invalid ZIP extra field.")
    return name


def central_entry(raw, end):
    record = read_exact(raw, ZIP_CENTRAL.size, end)
    signature, flags, method, crc, packed, size, names, extra, comment, disk, attrs, offset = ZIP_CENTRAL.unpack(record)
    if signature != b"PK\x01\x02" or disk or flags & ~ZIP_FLAGS:
        raise ValueError("Invalid ZIP directory record.")
    name = zip_name(raw, end, names, extra)
    read_exact(raw, comment, end)
    if stat.S_IFMT(attrs >> 16) not in (0, stat.S_IFREG) or attrs & stat.FILE_ATTRIBUTE_DIRECTORY:
        raise ValueError(f"Expected a regular ZIP entry for {name}.")
    if method not in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED):
        raise ValueError(f"Unsupported compression for {name}.")
    if method == zipfile.ZIP_STORED and packed != size:
        raise ValueError(f"Invalid stored length for {name}.")
    return ZipEntry(name, offset, flags, method, crc, packed, size)


def local_entry(raw, entry, end, source):
    if raw.tell() != entry.offset:
        raise ValueError(f"Invalid ZIP offset for {entry.name}.")
    record = read_exact(raw, ZIP_LOCAL.size, end)
    signature, flags, method, crc, packed, size, names, extra = ZIP_LOCAL.unpack(record)
    name = zip_name(raw, end, names, extra)
    if signature != b"PK\x03\x04" or (flags, method, name) != (entry.flags, entry.method, entry.name):
        raise ValueError(f"Invalid local ZIP header for {entry.name}.")
    expected = (entry.crc, entry.packed, entry.size)
    streamed = flags & ZIP_STREAMED
    if (crc, packed, size) != expected and not (streamed and (crc, packed, size) == (0, 0, 0)):
        raise ValueError(f"Invalid local ZIP sizes for {entry.name}.")
    if raw.tell() + entry.packed > end:
        raise ValueError(f"Truncated ZIP payload for {entry.name}.")
    if method == zipfile.ZIP_STORED:
        chunks = blocks(raw, entry.packed)
    else:
        chunks = inflate(raw, entry.size, entry.packed)
    compare_entry(chunks, entry.size, source, entry.crc)
    if streamed:
        descriptor = read_exact(raw, ZIP_SIZES.size, end)
        if descriptor != ZIP_SIZES.pack(*expected) and descriptor.startswith(b"PK\x07\x08"):
            descriptor = descriptor[4:] + read_exact(raw, 4, end)
        if ZIP_SIZES.unpack(descriptor) != expected:
            raise ValueError(f"Invalid ZIP descriptor for {entry.name}.")
    if raw.tell() != end:
        raise ValueError(f"Unexpected data after {entry.name}.")


def verify_zip(path, files):
    with path.open("rb") as raw:
        start, end = zip_directory(raw, len(files))
        raw.seek(start)
        entries = [central_entry(raw, end) for _ in files]
        if raw.tell() != end or sum(entry.size for entry in entries) > MAX_RELEASE_BYTES:
            raise ValueError("Invalid ZIP directory or package size.")
        check_names((entry.name for entry in entries), files)
        entries.sort(key=lambda entry: entry.offset)
        if not entries or entries[-1].offset >= start:
            raise ValueError("Invalid ZIP local record offsets.")
        raw.seek(0)
        for index, entry in enumerate(entries):
            stop = entries[index + 1].offset if index + 1 < len(entries) else start
            local_entry(raw, entry, stop, files[entry.name])


def gzip_string(raw, crc):
    while data := raw.peek(1):
        stop = data.find(b"\0")
        crc = zlib.crc32(raw.read(len(data) if stop < 0 else stop + 1), crc)
        if stop >= 0:
            return crc
    raise ValueError("Unterminated gzip header field.")


def gzip_header(raw):
    header = read_exact(raw, GZIP_HEADER_SIZE)
    flags = header[3]
    if header[:3] != b"\x1f\x8b\x08" or flags & GZIP_RESERVED:
        raise ValueError("Invalid gzip header or reserved flags.")
    crc = zlib.crc32(header)
    if flags & GZIP_EXTRA:
        field = read_exact(raw, GZIP_WORD.size)
        length, = GZIP_WORD.unpack(field)
        crc = zlib.crc32(read_exact(raw, length), zlib.crc32(field, crc))
    for flag in (GZIP_NAME, GZIP_COMMENT):
        if flags & flag:
            crc = gzip_string(raw, crc)
    if flags & GZIP_HEADER_CRC and read_exact(raw, GZIP_WORD.size) != GZIP_WORD.pack(crc & 0xffff):
        raise ValueError("Invalid gzip header checksum.")


def gzip_chunks(raw):
    remaining = MAX_RELEASE_BYTES
    while True:
        gzip_header(raw)
        size = crc = 0
        for data in inflate(raw, remaining):
            size += len(data)
            crc = zlib.crc32(data, crc)
            yield data
        remaining -= size
        if read_exact(raw, GZIP_TRAILER.size) != GZIP_TRAILER.pack(crc, size):
            raise ValueError("Invalid gzip checksum or member size.")
        # Blood accepts zero padding after each complete member, including the last one.
        while data := raw.peek(1):
            padding = len(data) - len(data.lstrip(b"\0"))
            raw.read(padding)
            if padding < len(data):
                break
        else:
            return


class GzipReader:
    """A tar record can cross a DEFLATE block or a gzip member boundary."""

    def __init__(self, raw):
        self.chunks = gzip_chunks(raw)
        self.buffer = bytearray()

    def read(self, size):
        while len(self.buffer) < size:
            chunk = next(self.chunks, None)
            if chunk is None:
                break
            self.buffer.extend(chunk)
        data = bytes(self.buffer[:size])
        del self.buffer[:size]
        return data


class TarEntry(NamedTuple):
    name: str
    mode: int
    size: int
    chksum: int


def tar_octal(field):
    if not re.fullmatch(rb" *[0-7]+[\0 ]*", field):
        raise ValueError("Invalid tar mode, size or checksum.")
    return int(field.rstrip(b"\0 "), 8)


def tar_header(header):
    if len(header) != BLOCK or header[TAR_MAGIC] != b"ustar" or any(header[TAR_PREFIX]):
        raise ValueError("Expected a flat ustar header.")
    # The checksum includes owner and group bytes even when they have no text encoding.
    field = header[TAR_CHECKSUM]
    checksum = tar_octal(field)
    if checksum != sum(header) - sum(field) + len(field) * ord(" "):
        raise ValueError("Invalid tar checksum.")
    name = header[TAR_NAME].rstrip(b"\0").decode("utf-8")
    if not name or "\0" in name:
        raise ValueError("Invalid tar entry name.")
    if header[TAR_TYPE] not in (tarfile.REGTYPE, tarfile.AREGTYPE):
        raise ValueError(f"Expected a regular tar entry for {name}.")
    return TarEntry(name, tar_octal(header[TAR_MODE]), tar_octal(header[TAR_SIZE]), checksum)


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
    with path.open("rb") as raw:
        stream = GzipReader(raw)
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
            compare_entry(blocks(stream, entry.size), entry.size, source)
            read_exact(stream, padding)
        check_tar_end(stream, size)
    if remaining:
        raise ValueError(f"Missing entry {min(remaining)}.")
