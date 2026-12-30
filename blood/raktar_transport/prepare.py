"""Stage the verified AWS-LC cache under the transport package for Blood."""

import runpy
import shutil
import tempfile
from pathlib import Path


def main():
    package = Path(__file__).resolve().parent
    recipe = runpy.run_path(str(package.parent / "raktar_crypto" / "bootstrap.py"))
    source = recipe["PREFIX"]
    target = package / "aws-lc"
    recipe["verify"](source)
    if not target.exists():
        with tempfile.TemporaryDirectory(dir=package) as stage:
            copy = shutil.copytree(source, Path(stage) / "aws-lc")
            recipe["verify"](copy)
            copy.rename(target)
    recipe["verify"](target)
    if (source / recipe["RECEIPT"]).read_bytes() != (target / recipe["RECEIPT"]).read_bytes():
        raise SystemExit("The transport archives differ from the verified crypto cache")


if __name__ == "__main__":
    main()
