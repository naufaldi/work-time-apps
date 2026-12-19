import json
import re
import shutil
import subprocess
import sys
import tarfile
from pathlib import Path


def cargo(*args):
    return subprocess.check_output(["cargo", *args, "--locked"], cwd="rune", text=True)


def notices(destination):
    target = "x86_64-unknown-linux-gnu"
    tree = cargo("tree", "-e", "normal", "--prefix", "none", "--target", target)
    crates = {tuple(line.split()[:2]) for line in tree.splitlines()}
    metadata = json.loads(
        cargo("metadata", "--format-version", "1", "--filter-platform", target)
    )
    inventory = [f"# Third-party notices — {target}", ""]
    texts = destination / "THIRD-PARTY-LICENSES"
    for package in metadata["packages"]:
        name, version, source = package["name"], package["version"], package["source"]
        if (name, f"v{version}") not in crates or not source:
            continue
        label = f"{name}-{version}"
        if source.startswith("registry+"):
            root = Path(package["manifest_path"]).parent
            for path in root.rglob("*"):
                if path.is_file() and re.match(
                    r"(licen[cs]e|copyright|copying|notice)", path.name, re.IGNORECASE
                ):
                    output = texts / label / path.relative_to(root)
                    output.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(path, output)
            if not (texts / label).is_dir():
                raise ValueError(f"No license files for {label}")
            source = f"https://crates.io/crates/{name}/{version}"
        elif source.startswith("git+https://github.com/anomalyco/rune?"):
            folder = "rune-" + source.split("#")[1][:7]
            if not (texts / folder).exists():
                shutil.copytree(
                    Path(__file__).parent
                    / "notices/windows-x64/THIRD-PARTY-LICENSES"
                    / folder,
                    texts / folder,
                )
        else:
            raise ValueError(f"Unexpected source for {label}")
        inventory.append(f"- {label} — {package['license']} — {source}")
    (destination / "THIRD-PARTY-NOTICES.md").write_text("\n".join(inventory) + "\n")


def package(output):
    root = output / "work-time-linux-x64"
    licenses = root / "LICENSES"
    licenses.mkdir(parents=True)
    shutil.copy("rune/target/release/work-time", root)
    shutil.copy("LICENSE", licenses)
    shutil.copy("rune/ui/assets/fonts/OFL.txt", licenses / "FONT-LICENSES.txt")
    shutil.copy("packaging/rune/Rune-LICENSE.txt", licenses / "RUNE-LICENSE.txt")
    shutil.copy(
        "packaging/rune/Rune-THIRD_PARTY_NOTICES.md",
        licenses / "RUNE-THIRD-PARTY-NOTICES.md",
    )
    notices(licenses)
    with tarfile.open(output / f"{root.name}.tar.gz", "w:gz") as archive:
        archive.add(root, arcname=root.name)


if __name__ == "__main__":
    package(Path(sys.argv[1]))
