import json
import re
import shutil
import subprocess
import sys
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


def stage_licenses(output):
    root = Path(output) / "LICENSES"
    if root.exists():
        shutil.rmtree(root)
    root.mkdir(parents=True)
    shutil.copy("LICENSE", root / "LICENSE")
    shutil.copy("rune/ui/assets/fonts/OFL.txt", root / "FONT-LICENSES.txt")
    shutil.copy("packaging/rune/Rune-LICENSE.txt", root / "RUNE-LICENSE.txt")
    shutil.copy(
        "packaging/rune/Rune-THIRD_PARTY_NOTICES.md",
        root / "RUNE-THIRD-PARTY-NOTICES.md",
    )
    notices(root)
    return root


if __name__ == "__main__":
    stage_licenses(Path(sys.argv[1]))
