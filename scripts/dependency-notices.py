#!/usr/bin/env python3
"""Generate release notices from the resolved Cargo metadata for the target."""
import json
import pathlib
import sys

metadata = json.load(sys.stdin)
output = pathlib.Path(sys.argv[1])
with output.open("w", encoding="utf-8") as out:
    print("brain — third-party dependency notices", file=out)
    print("Resolved target workspace dependencies (including build/test dependencies).", file=out)
    print("Versioned source packages are linked below; license texts are from those packages.", file=out)
    for package in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        if not package["source"]:
            continue
        name, version = package["name"], package["version"]
        root = pathlib.Path(package["manifest_path"]).parent
        files = {
            f for f in root.iterdir()
            if f.is_file() and f.name.upper().startswith(
                ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE")
            )
        }
        if package["license_file"]:
            files.add(root / package["license_file"])
        if not files:
            raise SystemExit(f"Missing license text for {name} {version}; review before releasing.")
        print(f"\n{'=' * 72}\n{name} {version}", file=out)
        print(f"License expression: {package['license']}", file=out)
        print(f"Source: https://crates.io/crates/{name}/{version}", file=out)
        for file in sorted(files):
            print(f"\n--- {file.relative_to(root)} ---", file=out)
            print(file.read_text(encoding="utf-8", errors="replace"), file=out)
