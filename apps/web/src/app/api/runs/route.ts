import crypto from "crypto";
import { NextRequest, NextResponse } from "next/server";
import { loadState, saveState, type BenchmarkRunRecord } from "@/lib/store";

export const dynamic = "force-dynamic";

export async function GET() {
  const state = loadState();
  return NextResponse.json({ runs: state.runs.slice(-25).reverse() });
}

/** Zero-login end-user run upload -> returns permanent shareable /run/[id] URL. */
export async function POST(req: NextRequest) {
  try {
    const body = await req.json();
    const hw = (body.hardware ?? {}) as Record<string, unknown>;
    const skuId = String(hw.sku_id ?? body.skuId ?? "unknown_sku");
    const cpuModel = String(hw.cpu_model ?? body.cpuModel ?? "Unknown CPU");
    const tier = String(body.tier ?? "systems");
    const peakIndex = Number(body.peak_index ?? body.peakIndex ?? 0);
    const results = Array.isArray(body.results) ? body.results : [];

    if (!Number.isFinite(peakIndex) || peakIndex <= 0 || results.length === 0) {
      return NextResponse.json({ error: "Invalid run payload" }, { status: 400 });
    }

    const state = loadState();
    const id = `run_${crypto.randomBytes(6).toString("hex")}`;
    const rec: BenchmarkRunRecord = {
      id,
      skuId: skuId.startsWith("sku:") ? skuId : `sku:${skuId}`,
      cpuModel,
      tier,
      signatureVerified: Boolean(body.signature_verified ?? body.signatureVerified),
      peakIndex,
      hardware: hw,
      results,
      createdAt: new Date().toISOString(),
    };
    state.runs.push(rec);
    saveState(state);

    return NextResponse.json({
      ok: true,
      id,
      shareUrl: `/run/${id}`,
      run: rec,
    });
  } catch (err) {
    return NextResponse.json({ error: `Bad request: ${String(err)}` }, { status: 400 });
  }
}
