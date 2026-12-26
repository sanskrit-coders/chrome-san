#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HOST_NAME="org.sanskrit_coders.chrome_san"
EXT_ID="lidpadhohogmfnedefpofgcmbjblpkjj"
REUSE_EXT_ID="mblcdecfdejcjdmjdidlfbboleodogdn"
BIN_DIR="${HOME}/.cargo/bin"
BIN_PATH="${BIN_DIR}/chrome-san-host"

echo "Building chrome-san-host (release)..."
nice -n 19 ionice -c3 cargo build --release -j2 --manifest-path "${REPO_DIR}/host/Cargo.toml"

mkdir -p "${BIN_DIR}"
install -m 755 "${REPO_DIR}/host/target/release/chrome-san-host" "${BIN_PATH}"
echo "Installed ${BIN_PATH}"

write_manifest() {
  local target_dir="$1"
  mkdir -p "${target_dir}"
  cat > "${target_dir}/${HOST_NAME}.json" <<EOF
{
  "name": "${HOST_NAME}",
  "description": "chrome-san Native Messaging host (OpenCode / custom AI)",
  "path": "${BIN_PATH}",
  "type": "stdio",
  "allowed_origins": [
    "chrome-extension://${EXT_ID}/",
    "chrome-extension://${REUSE_EXT_ID}/"
  ]
}
EOF
  echo "Registered native messaging host: ${target_dir}/${HOST_NAME}.json"
}

write_manifest "${HOME}/.config/google-chrome/NativeMessagingHosts"
if [[ -d "${HOME}/.config/chromium" ]]; then
  write_manifest "${HOME}/.config/chromium/NativeMessagingHosts"
fi

echo "Testing host connectivity (--ping)..."
if "${BIN_PATH}" --ping; then
  echo ""
  echo "Ready! Load the unpacked extension(s) in your Chrome profile (e.g. vvasuki / Default or Profile 1):"
  echo "  1. Open chrome://extensions in that Chrome profile and enable 'Developer mode'"
  echo "  2. Click 'Load unpacked' and select: ${REPO_DIR}/extension   (ID: ${EXT_ID}) -> 'Save to my notes'"
  echo "  3. Optional direct top-level reuse item (no submenu): also load ${REPO_DIR}/extension-reuse   (ID: ${REUSE_EXT_ID}) -> 'Save to my notes (reuse session)'"
else
  echo ""
  echo "Host installed, though OpenCode ping reported an issue (see above)." >&2
  exit 1
fi
