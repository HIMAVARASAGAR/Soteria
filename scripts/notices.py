"""Collect the actual target's normal and build dependencies, including macros."""
import json
import re
import shutil
from pathlib import Path
from subprocess import check_output


def read(*args):
    return check_output(args, text=True).strip()


def collect(dest, target, version):
    metadata = json.loads(read("cargo", "metadata", "--locked", "--format-version", "1",
                               "--filter-platform", target))
    tree = read("cargo", "tree", "--locked", "--target", target, "-p", "soteria-cli",
                "--edges", "normal,build", "--prefix", "none", "--format", "{p}")
    selected = {tuple(line.split()[:2]) for line in tree.splitlines()}
    texts = {}
    index = []
    for pkg in metadata["packages"]:
        key = (pkg["name"], "v" + pkg["version"])
        if key not in selected:
            continue
        selected.remove(key)
        name = " ".join(key)
        if pkg["id"] in metadata["workspace_members"]:
            if pkg["version"] != version:
                raise ValueError(f"Version mismatch for {name}")
            continue
        if pkg["source"] != "registry+https://github.com/rust-lang/crates.io-index":
            raise ValueError(f"Review non-registry dependency {name}")
        root = Path(pkg["manifest_path"]).parent
        files = sorted(f for f in root.rglob("*") if f.is_file() and
                       re.match(r"(licen[cs]e|unlicense|copying|copyright|notices?|authors)", f.name, re.I))
        if not files or not pkg["license"]:
            raise ValueError(f"Missing license for {name}")
        refs = []
        for path in files:
            body = path.read_text().strip()
            if not body:
                raise ValueError(f"Empty notice for {name}")
            number = texts.setdefault(body, len(texts) + 1)
            refs.append(f"[{number}] {path.relative_to(root)}")
        index.append(f"{name} | {pkg['license']} | " + ", ".join(refs))
    if selected:
        raise ValueError(f"Missing metadata for {selected}")
    with (dest / "Cargo.txt").open("w") as out:
        print("Cargo dependencies (including build tools) and license references", file=out)
        print(*sorted(index), sep="\n", file=out)
        for body, number in texts.items():
            print(f"\n--- [{number}] ---\n{body}", file=out)
    print(f"Collected {len(index)} dependency records and {len(texts)} distinct texts")
    rust = Path(read("rustc", "--print", "sysroot")) / "share/doc/rust"
    shutil.copyfile(rust / "COPYRIGHT-library.html", dest / "Rust-library.html")
    for license_id in ["Apache-2.0", "MIT", "LLVM-exception"]:
        shutil.copyfile(rust / "licenses" / (license_id + ".txt"), dest / f"Rust-{license_id}.txt")
