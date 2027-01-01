"""Verify the two native Lite builds without changing the upstream updater release contract."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from collect_release import RECEIPT, receipt
from verify_desktop_zip import verify_package

GROUPS = {
    "lite-macos-arm64": ["clipboardx-macos-aarch64.dmg", "clipboardx-macos-aarch64.zip"],
    "lite-windows-x64": ["clipboardx-windows-x86_64-setup.exe", "clipboardx-windows-x86_64-portable.zip"],
}


def verify_version(version):
    data = subprocess.check_output([
        "cargo", "metadata", "--locked", "--offline", "--no-deps", "--format-version", "1"
    ])
    versions = {p["name"]: p["version"] for p in json.loads(data)["packages"]}
    for name in ("cbx-app", "cbx-host", "cbx-ui-settings", "cbx-updater"):
        if versions[name] != version:
            raise ValueError(f"Unexpected {name} version: {versions[name]}")


def verify_group(folder, group, version, identity, *, recorded):
    names = GROUPS[group]
    expected = set(names) | ({RECEIPT} if recorded else set())
    if folder.is_symlink() or {p.name for p in folder.iterdir()} != expected:
        raise ValueError(f"Unexpected or missing Lite package in {group}")
    for name in expected:
        path = folder / name
        if path.is_symlink() or not path.is_file() or not path.stat().st_size:
            raise ValueError(f"Invalid Lite package: {name}")
        if path.suffix == ".zip":
            verify_package(path, "v" + version)
    data = receipt(folder, names, group, *identity)
    if recorded:
        with (folder / RECEIPT).open("rb") as stream:
            if stream.read(len(data) + 1) != data:
                raise ValueError(f"Mismatched Lite build receipt: {group}")
    else:
        with (folder / RECEIPT).open("xb") as stream:
            stream.write(data)
    return json.loads(data)["assets"]


def collect(source, output, version, identity):
    if source.is_symlink() or {p.name for p in source.iterdir()} != GROUPS.keys():
        raise ValueError("Expected exactly one macOS ARM64 and one Windows x64 build")
    if output.exists() or output.is_symlink():
        raise ValueError("Release directory already exists")
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        staging = Path(temp) / "release"
        staging.mkdir()
        hashes = []
        for group, names in GROUPS.items():
            folder = source / group
            assets = verify_group(folder, group, version, identity, recorded=True)
            for name in names:
                shutil.copyfile(folder / name, staging / name)
                hashes.append(f"{assets[name]['sha256']}  {name}\n")
        (staging / "SHA256SUMS.txt").write_text("".join(sorted(hashes)), encoding="ascii")
        staging.rename(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=["check", "collect", *GROUPS])
    args = parser.parse_args()
    version = os.environ["LITE_VERSION"]
    sha = os.environ["GITHUB_SHA"]
    tag = os.environ["LITE_TAG"]
    if os.environ["GITHUB_REF"] != f"refs/heads/lite/v{version}":
        raise ValueError("Expected the matching Lite version branch")
    if tag != f"lite-v{version}-r{os.environ['GITHUB_RUN_NUMBER']}":
        raise ValueError("Unexpected Lite release tag")
    if subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip() != sha:
        raise ValueError("Checkout does not match the push")
    identity = (tag, sha, os.environ["GITHUB_RUN_ID"])
    if args.action == "check":
        verify_version(version)
    elif args.action == "collect":
        collect(Path("inputs"), Path("release"), version, identity)
    else:
        verify_group(Path("dist"), args.action, version, identity, recorded=False)
