#!/usr/bin/env python3
"""Make and smoke-test both archives without publishing or running npm scripts."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile

from notices import collect, read

ROOT = Path(__file__).resolve().parents[1]
os.chdir(ROOT)
TARGET = "aarch64-apple-darwin"
BINARY = ROOT / "target/beta" / TARGET / "release/soteria"
MANIFEST = json.loads(Path("release/package.json").read_text())
VERSION = MANIFEST["version"]
NAME = f"soteria-v{VERSION}-darwin-arm64"
OUT = ROOT / "target/dist" / VERSION


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def checksums(base, files):
    lines = [f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.relative_to(base)}"
             for path in sorted(files)]
    (base / "SHA256SUMS").write_text("\n".join(lines) + "\n")


def smoke(exe, cwd):
    actual = exe.read_bytes()
    require(actual == BINARY.read_bytes(), "Executable changed in transit")
    require(os.fsencode(Path.home()) not in actual, "Local home path in release")
    run("codesign", "--verify", "--strict", exe)
    env = {"PATH": "/usr/bin:/bin", "HOME": str(cwd), "SOTERIA_CONFIG_DIR": str(cwd / "config")}
    for arg in ["--version", "--help", "scan"]:
        args = [exe, arg] + (["--help"] if arg == "scan" else [])
        output = subprocess.check_output(args, cwd=cwd, text=True, env=env, timeout=15)
        if arg == "--version":
            require(output.strip() == f"soteria {VERSION}", output)
            print(output.strip())
        else:
            require("Usage:" in output, output)


def inspect(archive, folder, prefix, expected):
    with tarfile.open(archive) as tar:
        items = tar.getmembers()
        require(sorted(m.name for m in items) == sorted(f"{prefix}/{f}" for f in expected),
                f"Unexpected archive contents in {archive}")
        for item in items:
            require(item.isfile(), f"Invalid member {item.name}")
            relative = Path(item.name).relative_to(prefix)
            require(tar.extractfile(item).read() == (folder / relative).read_bytes(),
                    f"Content mismatch in {item.name}")
            print(item.name, item.size)
            if relative == Path("bin/soteria"):
                require(item.mode & 0o111, "Executable bit missing")


def package(work):
    require(read("uname", "-sm") == "Darwin arm64", "Requires Apple Silicon")
    require(re.fullmatch(r"\d+\.\d+\.\d+-beta\.\d+", VERSION), "Expected a beta version")
    require(read("lipo", "-archs", BINARY) == "arm64", "Wrong architecture")
    require(read("node", "-p", "process.arch") == "arm64", "Use arm64 npm")
    require(MANIFEST["name"] == "@himavarasagar/soteria", "Wrong npm package")
    folder = work / NAME
    (folder / "bin").mkdir(parents=True)
    licenses = folder / "licenses"
    for file in ["LICENSE", "THIRD_PARTY_NOTICES.txt", "THIRD_PARTY_NOTICES.md", "release/README.md"]:
        shutil.copyfile(file, folder / Path(file).name)
    for name in ["PolyForm-Noncommercial-1.0.0", "Cua-MIT", "Hybrid-Computer-Use-MIT", "OpenComputer-MIT", "legacy-NOTICE",
                 "initial-NOTICE", "syntect/Base16", "syntect/CSharp", "syntect/InspiredGitHub.tmtheme",
                 "syntect/JavaScriptNext", "syntect/Packages", "syntect/Rust", "syntect/Solarized",
                 "syntect/YAML", "syntect/spacegray"]:
        dest = licenses / (name + ".txt")
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(Path("licenses") / (name + ".txt"), dest)
    shutil.copyfile("crates/soteria-agent-s/LICENSE", licenses / "Agent-S-Apache-2.0.txt")
    shutil.copyfile("crates/soteria-agent-s/NOTICE", licenses / "Agent-S-NOTICE.txt")
    collect(licenses, TARGET, VERSION)
    shutil.copyfile(BINARY, folder / "bin/soteria")
    (folder / "bin/soteria").chmod(0o755)
    files = sorted(path for path in folder.rglob("*") if path.is_file())
    checksums(folder, files)
    expected = [p.relative_to(folder) for p in files] + [Path("SHA256SUMS")]
    native = work / (NAME + ".tar.gz")
    with tarfile.open(native, "w:gz") as tar:
        for f in expected:
            info = tar.gettarinfo(folder / f, str(Path(NAME) / f))
            info.uid = info.gid = info.mtime = 0
            info.uname = info.gname = ""
            info.mode = 0o755 if f == Path("bin/soteria") else 0o644
            with (folder / f).open("rb") as content:
                tar.addfile(info, content)
    inspect(native, folder, NAME, expected)
    with tarfile.open(native) as tar:
        tar.extractall(work / "extracted", filter="data")
    unpacked = work / "extracted" / NAME
    run("shasum", "-a", "256", "-c", "SHA256SUMS", cwd=unpacked)
    smoke(unpacked / "bin/soteria", work)
    shutil.copyfile("release/package.json", folder / "package.json")
    run("gitleaks", "dir", "--redact", "--no-banner", folder)
    result = subprocess.check_output(["npm", "pack", "--ignore-scripts", "--json",
                                      "--pack-destination", work], cwd=folder)
    npm = work / json.loads(result)[0]["filename"]
    inspect(npm, folder, "package", expected + [Path("package.json")])
    prefix = work / "install"
    run("npm", "install", "--global", "--prefix", prefix, "--offline", "--ignore-scripts",
        "--no-fund", "--no-audit", npm, cwd=work)
    smoke(prefix / "bin/soteria", work)
    checksums(work, [native, npm])
    OUT.mkdir(parents=True, exist_ok=True)
    for file in [native, npm, work / "SHA256SUMS"]:
        shutil.copyfile(file, OUT / file.name)
    run("shasum", "-a", "256", "-c", "SHA256SUMS", cwd=OUT)
    print(OUT)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        package(Path(tmp))
