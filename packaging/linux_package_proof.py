"""Verify Linux packages and run the installed app in disposable directories."""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zlib

from check_assets import plain_path
from package_files import unpacked_files, verify_tar


ERRORS = (OSError, EOFError, ValueError, RuntimeError, subprocess.SubprocessError, tarfile.TarError, zlib.error)


def arguments():
    parser = argparse.ArgumentParser(prog="linux-package-proof.sh", allow_abbrev=False)
    commands = parser.add_subparsers(dest="command", required=True)
    verify = commands.add_parser("verify-package", allow_abbrev=False)
    verify.add_argument("--slice", default="1")
    verify.add_argument("archive", type=Path)
    verify.add_argument("app_dir", type=Path)
    run = commands.add_parser("run", allow_abbrev=False)
    run.add_argument("--mode", required=True)
    run.add_argument("--slice", default="1")
    run.add_argument("--require-clean-root", action="store_true")
    for flag in ("--app-dir", "--check-bin", "--out-dir", "--work-dir"):
        run.add_argument(flag, type=Path, required=True)
    if any(not arg or (arg.startswith("--") and "=" in arg) for arg in sys.argv[1:]):
        parser.error("Pass each flag and its value as separate arguments.")
    args = parser.parse_args()
    if args.slice not in ("1", "2"):
        parser.error("Use slice 1 or 2.")
    args.slice = int(args.slice)
    if args.command == "run":
        if args.mode not in ("startup", "picture"):
            parser.error("Use startup or picture mode.")
        check_paths(run, args)
    return args


def overlap(left, right):
    return left.is_relative_to(right) or right.is_relative_to(left)


def check_paths(parser, args):
    # Check all aliases before deleting either directory.
    inputs = (Path.cwd(), Path.home(), Path(tempfile.gettempdir()), Path(__file__),
              Path(sys.executable), args.check_bin, args.app_dir)
    protected = {location for item in inputs for location in (Path(os.path.abspath(item)), item.resolve())}
    for folder in (args.out_dir, args.work_dir):
        path = folder.resolve()
        if path != Path(os.path.abspath(folder)) or folder.is_symlink() or folder.is_mount():
            parser.error("Use plain disposable directories without links or mount points.")
        if path.is_relative_to(args.app_dir.resolve()) or any(item.is_relative_to(path) for item in protected):
            parser.error("Keep disposable directories separate from the proof inputs and host directories.")
    args.out_dir = args.out_dir.resolve()
    args.work_dir = args.work_dir.resolve()
    if overlap(args.out_dir, args.work_dir):
        parser.error("Use separate output and work directories.")


def recreate(folder):
    if folder.exists():
        plain_path(folder, directory=True)
        shutil.rmtree(folder)
    folder.mkdir(parents=True, mode=0o700)


def verify_package(args):
    plain_path(args.archive)
    files = unpacked_files(args.app_dir, args.slice)
    verify_tar(args.archive, files)
    sys.stdout.buffer.write(f"package_verified=true entries={len(files)}\n".encode("ascii"))


def run_proof(args):
    recreate(args.out_dir)
    logs = args.out_dir / "logs"
    logs.mkdir()
    summary = [f"# Linux package proof for {args.mode}", "", f"Slice {args.slice}", ""]
    try:
        recreate(args.work_dir)
        if args.require_clean_root:
            for tool in ("cargo", "rustc", "blood"):
                if shutil.which(tool):
                    raise ValueError(f"Found {tool} on PATH in the clean root.")
        if sys.platform != "linux":
            raise ValueError("Run the display proof on Linux.")
        from linux_session import Session

        unpacked_files(args.app_dir, args.slice)
        plain_path(args.check_bin)
        session = Session(args, logs, summary)
        try:
            session.run()
        finally:
            session.save_logs()
        session.check_logs()
        summary.append("Proof passed.")
    except ERRORS as error:
        summary.append(f"Proof failed. {error}")
        raise
    finally:
        (args.out_dir / "summary.md").write_text("\n".join(summary) + "\n", encoding="utf-8")


if __name__ == "__main__":
    try:
        options = arguments()
        if options.command == "verify-package":
            verify_package(options)
        else:
            run_proof(options)
    except ERRORS as error:
        prefix = "verify_error" if sys.argv[1:2] == ["verify-package"] else "proof_error"
        sys.exit(f"{prefix}={error}")
