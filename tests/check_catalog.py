"""Verify the settings shipped in Rust against a live native registry export."""

import argparse
import json
from pathlib import Path

CATALOG = Path(__file__).resolve().parents[1] / "src/client-core/modules.json"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("export", type=Path)
    parser.add_argument("--write", action="store_true", help="refresh the Rust catalog")
    args = parser.parse_args()
    modules = json.loads(args.export.read_text(encoding="utf-8"))
    if args.write:
        # Keep each setting on its own line so the generated data can be reviewed.
        lines = []
        for module in modules:
            data = {k: v for k, v in module.items() if k != "settings"}
            header = json.dumps(data, ensure_ascii=False, indent=2)[:-2]
            settings = [json.dumps(s, ensure_ascii=False) for s in module["settings"]]
            rows = ",\n    ".join(settings)
            lines.append(header + ',\n  "settings": [\n    ' + rows + '\n  ]\n}')
        CATALOG.write_text("[\n" + ",\n".join(lines) + "\n]\n", encoding="utf-8")

    catalog = json.loads(CATALOG.read_text(encoding="utf-8"))
    if catalog != modules:
        raise SystemExit("Launcher catalog is stale. Review the export and rerun with --write.")
    print(f"{len(modules)} modules, {sum(len(m['settings']) for m in modules)} settings")


if __name__ == "__main__":
    main()
