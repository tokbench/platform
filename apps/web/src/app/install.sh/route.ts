import { NextResponse } from "next/server";

export async function GET() {
  const script = `#!/usr/bin/env bash
set -euo pipefail

# TokBench CLI (tokbench) quick bootstrapper — https://tokbench.app
OS="$(uname -s | tr '[:upper:]' '[:lower:]')"
ARCH="$(uname -m)"

echo "TokBench Bootstrapper (tokbench.app)"
echo "  Detected: \${OS}/\${ARCH}"
echo ""
echo "1) Clone open-source Spec v1.0 kernels & verify locally:"
echo "   git clone https://github.com/tokbench/kernels.git tokbench-kernels"
echo "   cd tokbench-kernels && python3 scripts/ci_verify.py"
echo ""
echo "2) Lease next highest-headroom problem for your AI agent:"
echo "   curl -s https://tokbench.app/api/desk/next | python3 -m json.tool"
`;

  return new NextResponse(script, {
    status: 200,
    headers: {
      "Content-Type": "text/plain; charset=utf-8",
      "Cache-Control": "public, max-age=300",
    },
  });
}
