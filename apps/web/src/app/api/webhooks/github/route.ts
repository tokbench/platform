import crypto from "crypto";
import { NextRequest, NextResponse } from "next/server";
import { loadState, saveState } from "@/lib/store";

export const dynamic = "force-dynamic";

/** Receives HMAC-SHA256 signed post-merge release manifests & V4 Lab results from peakbench-kernels CI. */
export async function POST(req: NextRequest) {
  const rawBody = await req.text();
  const secret = process.env.GITHUB_WEBHOOK_SECRET ?? "";
  if (secret) {
    const gotSig = req.headers.get("x-peakbench-signature-256") ?? "";
    const expected = "sha256=" + crypto.createHmac("sha256", secret).update(rawBody).digest("hex");
    const a = Buffer.from(gotSig);
    const b = Buffer.from(expected);
    if (a.length !== b.length || !crypto.timingSafeEqual(a, b)) {
      return NextResponse.json({ error: "Invalid HMAC signature" }, { status: 401 });
    }
  }

  try {
    const payload = JSON.parse(rawBody) as {
      target?: string;
      artifacts?: { problem: string; tier: string; kernel_name: string; sha256: string; ed25519_sig?: string }[];
    };
    const state = loadState();
    let updated = 0;

    for (const art of payload.artifacts ?? []) {
      const existing = state.kernels.find(
        (k) => k.problemId === art.problem && k.kernelName === art.kernel_name
      );
      if (existing) {
        existing.sourceSha256 = art.sha256.slice(0, 12);
        if (art.ed25519_sig) existing.ed25519Sig = art.ed25519_sig;
        updated += 1;
      }
    }
    saveState(state);
    return NextResponse.json({ ok: true, syncedArtifacts: updated });
  } catch (err) {
    return NextResponse.json({ error: String(err) }, { status: 400 });
  }
}
