#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT_DIR="${REPO_DIR}/dist"
STAGE_DIR="/tmp/opencode/chrome-san-cws-stage"
OUT_ZIP="${OUT_DIR}/chrome-san-cws.zip"

rm -rf "${STAGE_DIR}"
mkdir -p "${STAGE_DIR}" "${OUT_DIR}"

cp -a "${REPO_DIR}/extension/." "${STAGE_DIR}/"

# Chrome Web Store rejects packages that include the unpacked manifest "key" field.
python3 -c '
import json, pathlib
p = pathlib.Path("'"${STAGE_DIR}"'/manifest.json")
data = json.loads(p.read_text(encoding="utf-8"))
data.pop("key", None)
p.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
'

rm -f "${OUT_ZIP}"
(cd "${STAGE_DIR}" && zip -r -q "${OUT_ZIP}" .)
rm -rf "${STAGE_DIR}"

echo "Built Chrome Web Store package: ${OUT_ZIP}"
unzip -l "${OUT_ZIP}"
