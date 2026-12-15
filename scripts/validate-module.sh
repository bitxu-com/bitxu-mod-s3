#!/usr/bin/env bash
set -euo pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
python3 - "$ROOT_DIR" <<'PY'
import json, sys
from pathlib import Path

root = Path(sys.argv[1])
manifest = json.loads((root / "bitxu-module.json").read_text())
index = json.loads((root / "index.json").read_text())
assert manifest["schema_version"] == "1.2", "schema_version ha de ser 1.2"
assert manifest["namespace"] == f"mod-{manifest['id']}", "namespace ha de ser mod-<id>"
assert manifest["github_repo"].endswith(f"/bitxu-mod-{manifest['id']}"), "github_repo invàlid"
assert manifest["storage"]["volumes"][0]["filesystem_name"] == "s3-objects"
assert manifest["backup"]["filesystem_name"] == "s3-objects"
assert manifest.get("mcp", {}).get("enabled") is True, "cal bloc mcp.enabled = true"
assert manifest["version"] == "1.2.0", "versió ha de ser 1.2.0"
assert manifest["version"] in index["versions"], "versió absent a index.json"
assert (root / index["versions"][manifest["version"]]["manifest"]).is_file(), "falta manifest v<versió>"
assert (root / "v1.0.0/bitxu-module.json").is_file(), "falta v1.0.0"
assert (root / "v1.1.0/bitxu-module.json").is_file(), "falta v1.1.0"
print("✓ bitxu-module.json i index.json vàlids")
PY
(cd "$ROOT_DIR" && RUSTFLAGS="-D warnings" cargo test)
