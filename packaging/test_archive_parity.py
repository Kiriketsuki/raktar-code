"""Compare archive boundary cases with the Blood package checks."""

import gzip
import io
import os
from pathlib import Path
import random
import shutil
import stat
import struct
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch
import zipfile
import zlib


sys.dont_write_bytecode = True
from package_files import verify_tar, verify_zip


SOURCE = Path(__file__).resolve().parent
CENTRAL = b"PK\x01\x02"
END = b"PK\x05\x06"
WORD = struct.Struct("<H")
DWORD = struct.Struct("<I")
PROGRAMS = ("raktar", "raktar-server")
LICENCES = ("LICENSE", "THIRD-PARTY-LICENSES.txt")
DESKTOP = "raktar-code.desktop"
MODE = 0o644
HEADER_CRC = 2
CHUNK = 1 << 16


class Stream(io.BytesIO):
    def seek(self, *args):
        raise io.UnsupportedOperation("Write a ZIP with descriptors.")


def increment(data, at, field=DWORD):
    value, = field.unpack_from(data, at)
    field.pack_into(data, at, value + 1)


class ArchiveFixture(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory(prefix="archive checks ")
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        self.app = self.root / "app"
        self.app.mkdir()
        self.files = {}
        for name in LICENCES:
            self.put(name, b"licence")

    def put(self, name, data):
        path = self.app / name
        path.write_bytes(data)
        path.chmod(0o755 if name in PROGRAMS else MODE)
        self.files[name] = path


class ZipTests(ArchiveFixture):
    def setUp(self):
        super().setUp()
        self.path = self.root / "app.zip"
        for name in PROGRAMS:
            self.put(name + ".exe", b"app")

    def sample(self, method=zipfile.ZIP_DEFLATED, *, streamed=False, extra=b"", comment=b""):
        output = Stream() if streamed else io.BytesIO()
        with zipfile.ZipFile(output, "w") as archive:
            archive.comment = comment
            for name, path in sorted(self.files.items(), reverse=True):
                entry = zipfile.ZipInfo(name)
                entry.create_system = 3
                entry.external_attr = (stat.S_IFREG | MODE) << 16
                entry.extra = extra
                archive.writestr(entry, path.read_bytes(), compress_type=method)
        return bytearray(output.getvalue())

    def check(self, data, valid=False):
        self.path.write_bytes(data)
        if valid:
            verify_zip(self.path, self.files)
        else:
            with self.assertRaises((ValueError, zipfile.BadZipFile)):
                verify_zip(self.path, self.files)

    def test_central_lengths(self):
        original = self.sample()
        self.check(original, True)
        last = original.rindex(CENTRAL)
        for field in (28, 30, 32):
            with self.subTest(field=field):
                data = original.copy()
                increment(data, last + field, WORD)
                self.check(data)
        WORD.pack_into(original, last + 32, 65535)
        self.check(original)

    def test_local_record_bounds(self):
        for field in (0, 18, 26, 28):
            with self.subTest(field=field):
                data = self.sample()
                increment(data, field, WORD)
                self.check(data)
        data = self.sample()
        last = data.rindex(CENTRAL)
        offset, = DWORD.unpack_from(data, last + 42)
        for field in (offset + 18, last + 20):
            DWORD.pack_into(data, field, len(data))
        self.check(data)

    def test_unfinished_deflate(self):
        data = self.sample()
        name, extra = struct.unpack_from("<HH", data, 26)
        start = 30 + name + extra
        self.assertTrue(data[start] & 1)
        data[start] ^= 1
        self.check(data)

    def test_trailing_deflate_byte(self):
        data = self.sample()
        directory = data.index(CENTRAL)
        last = data.rindex(CENTRAL)
        offset, = DWORD.unpack_from(data, last + 42)
        for field in (offset + 18, last + 20, data.rindex(END) + 16):
            increment(data, field)
        data[directory:directory] = b"X"
        self.check(data)

    def test_stored_and_deflated_integrity(self):
        for method in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED):
            with self.subTest(method=method):
                data = self.sample(method)
                self.check(data, True)
                for field in (14, data.index(CENTRAL) + 16):
                    data[field] ^= 1
                self.check(data)
                data = self.sample(method)
                for field in (22, data.index(CENTRAL) + 24):
                    increment(data, field)
                self.check(data)

    def test_streaming_and_release_limit(self):
        self.put("raktar.exe", random.Random(845).randbytes(3 * CHUNK + 1))
        self.put("raktar-server.exe", b"app" * CHUNK)
        for method in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED):
            with self.subTest(method=method):
                data = self.sample(method)
                self.check(data, True)
                size = sum(p.stat().st_size for p in self.files.values())
                with patch("package_files.MAX_RELEASE_BYTES", size - 1):
                    self.check(data)

    def test_descriptors_and_flags(self):
        data = self.sample(streamed=True)
        self.check(data, True)
        data[data.index(b"PK\x07\x08") + 4] ^= 1
        self.check(data)
        for field, mask in ((6, 1), (8, 16)):
            with self.subTest(field=field):
                data = self.sample()
                data[field] ^= mask
                data[data.index(CENTRAL) + field + 2] ^= mask
                self.check(data)

    def test_descriptor_without_signature(self):
        data = self.sample(streamed=True)
        signature = data.rindex(b"PK\x07\x08")
        offset = data.index(END) + 16
        directory, = DWORD.unpack_from(data, offset)
        DWORD.pack_into(data, offset, directory - 4)
        del data[signature:signature + 4]
        self.check(data, True)
        data[signature + 4] ^= 1
        self.check(data)

    def test_directory_order_and_comments(self):
        data = self.sample(comment=b"comment PK\x05\x06")
        start = data.index(CENTRAL)
        second = data.index(CENTRAL, start + 1)
        end = data.index(END)
        data[start:end] = data[second:end] + data[start:second]
        self.check(data, True)

    def test_extra_fields(self):
        self.check(self.sample(extra=b"\x55\x54\x01\x00\x00"), True)
        for extra in (b"\x01\x00\x00\x00", b"up\x00\x00", b"bad", b"UT\x02\x00X"):
            with self.subTest(extra=extra):
                self.check(self.sample(extra=extra))


class GzipTests(ArchiveFixture):
    def setUp(self):
        super().setUp()
        self.path = self.root / "app.tar.gz"
        for name in PROGRAMS:
            self.put(name, b"app")
        self.put(DESKTOP, (SOURCE / "linux" / DESKTOP).read_bytes())
        self.put("raktar-code.png", b"icon")
        output = io.BytesIO()
        with tarfile.open(fileobj=output, mode="w", format=tarfile.USTAR_FORMAT) as archive:
            for name, path in self.files.items():
                entry = tarfile.TarInfo(name)
                entry.size = path.stat().st_size
                entry.mode = 0o755 if name in PROGRAMS else MODE
                archive.addfile(entry, io.BytesIO(path.read_bytes()))
        self.tar = output.getvalue()
        self.packed = gzip.compress(self.tar, mtime=0)

    def member(self, flags, fields=b""):
        head = self.packed[:3] + bytes([flags]) + self.packed[4:10] + fields
        if flags & HEADER_CRC:
            head += WORD.pack(zlib.crc32(head) & 0xffff)
        return head + self.packed[10:]

    def check(self, data, valid=False, *, cli=False):
        self.path.write_bytes(data)
        if cli:
            shell = Path(shutil.which("git")).resolve().parents[1] / "bin/bash.exe" if os.name == "nt" else "bash"
            result = subprocess.run([shell, SOURCE / "linux-package-proof.sh", "verify-package", self.path, self.app],
                                    capture_output=True, timeout=15)
            self.assertEqual(result.returncode, 0 if valid else 1, result.stderr)
            if valid:
                self.assertEqual(result.stdout, b"package_verified=true entries=6\n")
            else:
                self.assertTrue(result.stderr.startswith(b"verify_error="), result.stderr)
        if valid:
            verify_tar(self.path, self.files)
        else:
            with self.assertRaises((ValueError, OSError, EOFError, zlib.error, tarfile.TarError)):
                verify_tar(self.path, self.files)

    def test_reserved_flags(self):
        for flag in (0x20, 0x40, 0x80):
            with self.subTest(flag=flag):
                self.check(self.member(flag), cli=True)

    def test_header_checksum(self):
        data = bytearray(self.member(HEADER_CRC))
        self.check(data, True, cli=True)
        data[10] ^= 1
        self.check(data, cli=True)
        self.check(gzip.compress(b"") + data, cli=True)

    def test_optional_header_fields(self):
        fields = WORD.pack(65535) + bytes(65535) + b"name\0comment\0"
        data = bytearray(self.member(31, fields))
        self.check(data, True)
        data[14] ^= 1
        self.check(data)
        for flags, fields in ((4, b"\x10\0abc"), (8, b"name"), (16, b"comment"), (2, b"X")):
            with self.subTest(flags=flags):
                self.check(self.packed[:3] + bytes([flags]) + self.packed[4:10] + fields)

    def test_members_and_padding(self):
        first = gzip.compress(self.tar[:133])
        second = gzip.compress(self.tar[133:])
        self.check(first + second, True, cli=True)
        self.check(first + bytes(CHUNK + 1) + second + b"\0", True)
        self.check(gzip.compress(b"") + self.packed, True)
        self.check(b"\0" + self.packed)
        self.check(self.packed + b"\0X")
        self.check(self.packed + self.member(0x20))
        self.check(first + second[:-1])

    def test_gzip_stream_boundaries(self):
        data = gzip.compress(self.tar + bytes(3 * CHUNK))
        self.check(data, True)
        self.check(data[:-1])
        self.check(data + self.member(HEADER_CRC))

    def test_padding_inside_tar(self):
        data = bytearray(self.tar)
        data[512 + len(b"licence")] = 1
        self.check(gzip.compress(data), True)
        self.check(gzip.compress(data + b"X" + bytes(511)))

    def test_tar_metadata(self):
        for at in (157, 265, 297):
            with self.subTest(offset=at):
                data = bytearray(self.tar)
                data[at] = 255
                self.check(gzip.compress(data))
                data[148:156] = b" " * 8
                data[148:156] = b"%06o\0 " % sum(data[:512])
                self.check(gzip.compress(data), True)

    def test_gzip_integrity_and_limit(self):
        for at in (0, 1, 2, -8, -4):
            with self.subTest(offset=at):
                data = bytearray(self.packed)
                data[at] ^= 1
                self.check(data)
        for cut in (1, 9, 10, len(self.packed) - 9, len(self.packed) - 1):
            with self.subTest(cut=cut):
                self.check(self.packed[:cut])
        with patch("package_files.MAX_RELEASE_BYTES", len(self.tar)):
            self.check(self.packed, True)
            self.check(self.packed + gzip.compress(bytes(512)))


if __name__ == "__main__":
    unittest.main()
