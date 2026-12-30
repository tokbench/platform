import { NextResponse } from "next/server";

export async function GET() {
  const script = `#!/usr/bin/env bash
set -euo pipefail

# TokBench CLI installer — https://tokbench.app
# Downloads the prebuilt native binary for your OS/arch (or falls back to cargo build).

RELEASE_REPO="\${TOKBENCH_RELEASE_REPO:-tokbench/platform}"
INSTALL_DIR="\${TOKBENCH_INSTALL_DIR:-\$HOME/.local/bin}"
TAG="\${TOKBENCH_VERSION:-latest}"

OS_RAW="$(uname -s)"
ARCH_RAW="$(uname -m)"

case "$OS_RAW" in
  Darwin) OS="macos" ;;
  Linux)  OS="linux" ;;
  MINGW*|MSYS*|CYGWIN*) OS="windows" ;;
  *) echo "Unsupported OS: $OS_RAW" >&2; exit 1 ;;
esac

case "$ARCH_RAW" in
  arm64|aarch64) ARCH="arm64" ;;
  x86_64|amd64)  ARCH="x86_64" ;;
  *) echo "Unsupported architecture: $ARCH_RAW" >&2; exit 1 ;;
esac

ARTIFACT="tokbench-\${OS}-\${ARCH}"
EXT="tar.gz"
BIN="tokbench"
if [ "$OS" = "windows" ]; then
  EXT="zip"
  BIN="tokbench.exe"
fi

if [ "$TAG" = "latest" ]; then
  BASE_URL="https://github.com/\${RELEASE_REPO}/releases/latest/download"
else
  BASE_URL="https://github.com/\${RELEASE_REPO}/releases/download/\${TAG}"
fi

ARCHIVE_URL="\${BASE_URL}/\${ARTIFACT}.\${EXT}"
SUMS_URL="\${BASE_URL}/SHA256SUMS.txt"

TMPDIR="$(mktemp -d)"
trap 'rm -rf "$TMPDIR"' EXIT

mkdir -p "$INSTALL_DIR"

echo "Installing TokBench CLI (\${OS}/\${ARCH}) -> \${INSTALL_DIR}/\${BIN}"
if curl -fsSL "$ARCHIVE_URL" -o "\${TMPDIR}/\${ARTIFACT}.\${EXT}"; then
  if curl -fsSL "$SUMS_URL" -o "\${TMPDIR}/SHA256SUMS.txt" 2>/dev/null; then
    EXPECTED="$(grep " \${ARTIFACT}.\${EXT}\$" "\${TMPDIR}/SHA256SUMS.txt" | awk '{print \$1}' || true)"
    if [ -n "$EXPECTED" ]; then
      if command -v sha256sum >/dev/null 2>&1; then
        ACTUAL="$(sha256sum "\${TMPDIR}/\${ARTIFACT}.\${EXT}" | awk '{print \$1}')"
      else
        ACTUAL="$(shasum -a 256 "\${TMPDIR}/\${ARTIFACT}.\${EXT}" | awk '{print \$1}')"
      fi
      if [ "$EXPECTED" != "$ACTUAL" ]; then
        echo "ERROR: SHA-256 mismatch (expected $EXPECTED, got $ACTUAL)" >&2
        exit 1
      fi
      echo "SHA-256 verified."
    fi
  fi

  if [ "$EXT" = "tar.gz" ]; then
    tar -xzf "\${TMPDIR}/\${ARTIFACT}.\${EXT}" -C "$TMPDIR"
  else
    unzip -qo "\${TMPDIR}/\${ARTIFACT}.\${EXT}" -d "$TMPDIR"
  fi
  install -m 0755 "\${TMPDIR}/\${BIN}" "\${INSTALL_DIR}/\${BIN}"
else
  echo "Prebuilt binary not yet published at \${ARCHIVE_URL}." >&2
  if [ -f "crates/tokbench-cli/Cargo.toml" ] && command -v cargo >/dev/null 2>&1; then
    echo "Building from local crates/tokbench-cli..."
    cargo build --release --manifest-path crates/tokbench-cli/Cargo.toml
    install -m 0755 "crates/tokbench-cli/target/release/\${BIN}" "\${INSTALL_DIR}/\${BIN}"
  else
    echo "Install from source with Cargo, or publish a cli-v* release to \${RELEASE_REPO}." >&2
    exit 1
  fi
fi

case ":\$PATH:" in
  *":\${INSTALL_DIR}:"*) ;;
  *)
    echo ""
    echo "Add \${INSTALL_DIR} to your PATH:"
    echo "  export PATH=\"\${INSTALL_DIR}:\$PATH\""
    ;;
esac

echo ""
echo "Installed: \${INSTALL_DIR}/\${BIN}"
"\${INSTALL_DIR}/\${BIN}" probe
`;

  return new NextResponse(script, {
    status: 200,
    headers: {
      "Content-Type": "text/plain; charset=utf-8",
      "Cache-Control": "public, max-age=300",
    },
  });
}
