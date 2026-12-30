"""Build or verify the pinned x64 AWS-LC archives for Blood."""

import argparse
import hashlib
import json
import platform
import re
import shutil
import subprocess
import tempfile
import zipfile
from pathlib import Path

TAG = "v5.19.0"
COMMIT = "99ba05918ab9a80159d7404f8aefc2c21fb668ed"
SOURCE_SHA256 = "7580d3eae309b7215d3b73ac91f305c18bb87d82d854ed5b0846ad8e757b3e6e"
SOURCE = f"https://codeload.github.com/aws/aws-lc/tar.gz/{COMMIT}"
NASM = "2.16.03"
NASM_SHA256 = "3ee4782247bcb874378d02f7eab4e294a84d3d15f3f6ee2de2f47a46aa7226e6"
NASM_URL = f"https://www.nasm.us/pub/nasm/releasebuilds/{NASM}/win64/nasm-{NASM}-win64.zip"
PACKAGE = Path(__file__).resolve().parent
PACKAGING = PACKAGE.parents[1] / "packaging"
NOTICE = PACKAGING / "licenses" / "aws-lc.txt"
PREFIX = PACKAGE / "aws-lc"
RECEIPT = "build.json"
WINDOWS = platform.system() == "Windows"
LIBRARIES = ("crypto", "ssl")
FLAGS = [
    "-DCMAKE_BUILD_TYPE=Release",
    "-DCMAKE_INSTALL_LIBDIR=lib",
    "-DBUILD_SHARED_LIBS=OFF",
    "-DBUILD_LIBSSL=ON",
    "-DBUILD_TOOL=OFF",
    "-DBUILD_TESTING=OFF",
    "-DDISABLE_GO=ON",
    "-DDISABLE_PERL=ON",
]


def digest(path):
    result = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            result.update(block)
    return result.hexdigest()


def download(url, path, expected):
    subprocess.run([
        "curl", "-fsSL", "--retry", "3", "--proto", "=https", "-o", path, url,
    ], check=True)
    if digest(path) != expected:
        raise SystemExit(f"Archive checksum mismatch for {path.name}")
    print(f"Verified {path.name} SHA-256 {expected}", flush=True)


def sources(work):
    archive = work / "aws-lc.tar.gz"
    download(SOURCE, archive, SOURCE_SHA256)
    source = work / "src"
    source.mkdir()
    subprocess.run(["tar", "-xzf", archive, "-C", source, "--strip-components=1"], check=True)
    if (source / "LICENSE").read_bytes().rstrip() + b"\n" != NOTICE.read_bytes():
        raise SystemExit("The packaged AWS-LC license differs from the pinned source")
    return source


def compiler_flags(work):
    if not WINDOWS:
        return ["-G", "Unix Makefiles", "-DCMAKE_C_COMPILER=gcc", "-DCMAKE_CXX_COMPILER=g++"]
    archive = work / "nasm.zip"
    download(NASM_URL, archive, NASM_SHA256)
    with zipfile.ZipFile(archive) as files:
        assembler = files.extract(f"nasm-{NASM}/nasm.exe", work)
    return [
        "-G", "Ninja", "-DCMAKE_C_COMPILER=cl", "-DCMAKE_CXX_COMPILER=cl",
        "-DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded", f"-DNASM_EXECUTABLE={Path(assembler).as_posix()}",
    ]


def library(name):
    return f"{name}.lib" if WINDOWS else f"lib{name}.a"


def archive_name(name):
    # Distinct names keep the linker from picking the system OpenSSL libraries.
    return library("raktar_aws_" + name)


def build(work, stage, jobs):
    source = sources(work)
    out = work / "out"
    install = work / "install"
    subprocess.run([
        "cmake", "-S", source, "-B", out, *compiler_flags(work), *FLAGS,
        f"-DCMAKE_INSTALL_PREFIX={install.as_posix()}",
    ], check=True)
    subprocess.run(["cmake", "--build", out, "--parallel", str(jobs), "--target", "install"], check=True)
    shutil.copytree(install / "include", stage / "include")
    (stage / "lib").mkdir()
    for name in LIBRARIES:
        shutil.copyfile(install / "lib" / library(name), stage / "lib" / archive_name(name))
    (stage / RECEIPT).write_text(json.dumps(inventory(stage), sort_keys=True), encoding="utf-8")


def inventory(prefix):
    header = (prefix / "include/openssl/base.h").read_text(encoding="utf-8")
    if f'#define AWSLC_VERSION_NUMBER_STRING "{TAG[1:]}"' not in header:
        raise SystemExit("The AWS-LC header version differs from the pin")
    for name in LIBRARIES:
        with (prefix / "lib" / archive_name(name)).open("rb") as archive:
            if archive.read(8) != b"!<arch>\n":
                raise SystemExit(f"Invalid static archive for {name}")
    files = {}
    for path in prefix.rglob("*"):
        if path.is_symlink():
            raise SystemExit("Unexpected link in the AWS-LC cache")
        if path.is_file() and path != prefix / RECEIPT:
            files[path.relative_to(prefix).as_posix()] = digest(path)
    return {
        "tag": TAG, "commit": COMMIT, "sha256": SOURCE_SHA256, "os": platform.system(),
        "recipe": digest(Path(__file__)), "license": digest(NOTICE), "files": files,
    }


def verify(prefix):
    if prefix.is_symlink() or not (prefix / RECEIPT).is_file():
        raise SystemExit(f"Missing AWS-LC build receipt in {prefix}")
    if json.loads((prefix / RECEIPT).read_text(encoding="utf-8")) != inventory(prefix):
        raise SystemExit("Stale or damaged AWS-LC cache. Remove the generated aws-lc directory and rebuild.")
    print(f"Verified AWS-LC {TAG} {COMMIT} for {platform.system()} x64")


def check_binary(binary):
    if WINDOWS:
        command = ["dumpbin", "/dependents", binary]
    else:
        subprocess.run(["bash", PACKAGING / "check-linux-elf.sh", binary], check=True)
        command = ["readelf", "-dW", binary]
    report = subprocess.check_output(command, text=True)
    if re.search(r"\b(?:lib)?(?:crypto|ssl|aws[-_]?lc|raktar_aws_)\S*\.(?:so|dll)\b", report, re.I):
        raise SystemExit(f"Unexpected shared crypto dependency in {binary.name}")
    print(f"{binary.name} has no shared crypto or SSL dependency.")


def prove(work):
    source = PACKAGE / "native/link_test.cc"
    include = PREFIX / "include"
    libs = [PREFIX / "lib" / archive_name(name) for name in reversed(LIBRARIES)]
    if WINDOWS:
        output = work / "aws-lc.exe"
        command = ["cl", "/nologo", "/EHsc", "/MT", f"/I{include}", source, *libs, "ws2_32.lib", f"/Fe:{output}"]
    else:
        output = work / "aws-lc"
        command = ["g++", "-I", include, source, *libs, "-pthread", "-ldl", "-o", output]
    subprocess.run(command, cwd=work, check=True)
    subprocess.run([output, "AWS-LC " + TAG[1:]], check=True)
    check_binary(output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--verify", action="store_true", help="Check an existing build without downloading")
    parser.add_argument("--prove", action="store_true", help="Link both archives and check the release requirements")
    parser.add_argument("--check-binary", type=Path, help="Check the dependencies of a built application")
    parser.add_argument("--jobs", type=int, default=2)
    args = parser.parse_args()
    if platform.system() not in ("Windows", "Linux") or platform.machine().lower() not in ("x86_64", "amd64"):
        parser.error("AWS-LC requires Linux x64 or Windows x64")
    if args.jobs < 1:
        parser.error("Use at least one build job")
    if args.check_binary:
        check_binary(args.check_binary.resolve(strict=True))
        return
    if not args.verify and not PREFIX.exists():
        with tempfile.TemporaryDirectory() as work, tempfile.TemporaryDirectory(dir=PACKAGE) as stage:
            output = Path(stage) / "aws-lc"
            build(Path(work), output, args.jobs)
            verify(output)
            output.rename(PREFIX)
    verify(PREFIX)
    if args.prove:
        with tempfile.TemporaryDirectory() as work:
            prove(Path(work))


if __name__ == "__main__":
    main()
