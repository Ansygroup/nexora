#!/usr/bin/env python3
"""NX-017 drift check: every route core-api serves must be documented in docs/blueprint/openapi.yaml
with the same method + path. Input: output of `nexora-core routes` ("METHOD /path" per line).
Exits 1 on drift. Routes in the spec that are not implemented yet (later phases) are listed, not failed."""

import sys
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]
METHODS = {"get", "post", "put", "patch", "delete"}


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: check-openapi-routes.py <routes.txt>", file=sys.stderr)
        return 2
    spec = yaml.safe_load((ROOT / "docs/blueprint/openapi.yaml").read_text(encoding="utf-8"))
    documented = {f"{m.upper()} {p}" for p, ops in spec["paths"].items() for m in ops if m in METHODS}
    implemented = [ln.strip() for ln in Path(sys.argv[1]).read_text().splitlines() if ln.strip()]
    missing = [r for r in implemented if r not in documented]
    if missing:
        print("Implemented but not in openapi.yaml (update the contract):")
        for r in missing:
            print("  " + r)
        return 1
    later = sorted(documented - set(implemented))
    print(f"OK: {len(implemented)} implemented routes documented; {len(later)} spec routes are later phases.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
