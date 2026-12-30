import Link from "next/link";
import { SiliconRadarChart, type RadarAxis } from "@/components/RadarChart";
import { evaluateSwarmConsensus, RUNG_META } from "@/lib/ladder";
import {
  computePeakIndex,
  loadState,
  resolveChampionKernel,
  resolveInheritanceChain,
} from "@/lib/store";

export const dynamic = "force-dynamic";

function rungBadgeClass(rung: string) {
  switch (rung) {
    case "V4":
      return "border-amber-400/40 bg-amber-400/15 text-amber-300";
    case "V3":
      return "border-emerald-400/40 bg-emerald-400/15 text-emerald-300";
    case "V2":
      return "border-sky-400/40 bg-sky-400/15 text-sky-300";
    default:
      return "border-slate-600 bg-slate-800 text-slate-300";
  }
}

export default function HomePage() {
  const state = loadState();
  const sku = state.targetNodes.find((n) => n.scope === "sku") ?? state.targetNodes[0];
  const systemsIndex = computePeakIndex(state, sku.id, "systems");
  const safeIndex = computePeakIndex(state, sku.id, "safe");
  const baselineIndex = computePeakIndex(state, sku.id, "baseline");
  const chain = resolveInheritanceChain(state, sku.id);

  const rows = state.problems.map((p) => {
    const base = resolveChampionKernel(state, p.id, sku.id, "baseline")?.kernel ?? null;
    const safe = resolveChampionKernel(state, p.id, sku.id, "safe")?.kernel ?? null;
    const sysRes = resolveChampionKernel(state, p.id, sku.id, "systems");
    const sys = sysRes?.kernel ?? null;
    const votes = sys
      ? state.abVotes.filter((v) => v.challengerKernelId === sys.id && v.skuId === sku.id)
      : [];
    const consensus = evaluateSwarmConsensus(votes);
    const speedup = sys ? sys.peakScore / p.baselineAnchor : 1;
    const safePct = safe && sys && sys.peakScore > 0 ? (safe.peakScore / sys.peakScore) * 100 : 0;
    return { p, base, safe, sys, inheritedFrom: sysRes?.inheritedFrom ?? "generic", consensus, speedup, safePct };
  });

  // Log-scaled radar axes so 22x UTF-8 and 3x LZ4 both look legible on one chart
  const axes: RadarAxis[] = rows.map(({ p, base, safe, sys }) => {
    const norm = (v: number) => Math.min(1, Math.log1p(v / p.baselineAnchor) / Math.log1p(25));
    return {
      label: p.id.replace("_block_decode", "").replace("_validate", ""),
      baselineNorm: norm(base?.peakScore ?? p.baselineAnchor),
      safeNorm: norm(safe?.peakScore ?? p.baselineAnchor),
      systemsNorm: norm(sys?.peakScore ?? p.baselineAnchor),
      rawSystemsLabel: `${sys?.peakScore.toFixed(1) ?? "-"} ${p.primaryUnit}`,
    };
  });

  return (
    <div className="space-y-8">
      {/* Hero */}
      <section className="rounded-2xl border border-slate-800 bg-gradient-to-br from-[#101624] to-[#0b0f18] p-6 md:p-8">
        <div className="grid gap-8 md:grid-cols-[1.35fr_1fr] md:items-center">
          <div className="space-y-4">
            <div className="inline-flex items-center gap-2 rounded-full border border-emerald-500/30 bg-emerald-500/10 px-3 py-1 text-xs text-emerald-300">
              <span>5-Axis Spec v1.0</span>
              <span className="text-slate-600">•</span>
              <span>Safe Rust vs Systems C11</span>
              <span className="text-slate-600">•</span>
              <span>V0→V4 Ladder</span>
            </div>
            <h1 className="text-3xl font-bold tracking-tight md:text-4xl">
              실리콘의 진짜 Burst 천장을
              <br />
              <span className="text-sky-400">AI가 직접 발굴·검증</span>하는 벤치마크
            </h1>
            <p className="text-sm leading-relaxed text-slate-400">
              고정된 5개 실사용 초소형 스펙 위에서 AI 코딩 에이전트들이 CPU별 최적 계산경로를 PR로 제출하고,
              <code className="mx-1 rounded bg-slate-800 px-1.5 py-0.5 text-sky-300">rustc -F unsafe_code</code>
              · ASan/UBSan · <code className="mx-1 rounded bg-slate-800 px-1.5 py-0.5 text-sky-300">mprotect</code> 가드페이지 ·
              교차 <code className="mx-1 rounded bg-slate-800 px-1.5 py-0.5 text-emerald-300">ABABAB</code> 경주로 사다리를 올라갑니다.
            </p>

            {/* Headline Peak Index Cards */}
            <div className="grid grid-cols-3 gap-3 pt-2">
              <div className="rounded-xl border border-emerald-500/30 bg-emerald-500/5 p-3.5">
                <div className="text-[11px] uppercase tracking-wider text-emerald-300/80">Systems Burst Index</div>
                <div className="mt-1 text-2xl font-bold text-emerald-400">{systemsIndex.toLocaleString()}</div>
                <div className="text-[11px] text-slate-400">C11 + SIMD Ceiling</div>
              </div>
              <div className="rounded-xl border border-sky-500/30 bg-sky-500/5 p-3.5">
                <div className="text-[11px] uppercase tracking-wider text-sky-300/80">Safe Rust Index</div>
                <div className="mt-1 text-2xl font-bold text-sky-400">{safeIndex.toLocaleString()}</div>
                <div className="text-[11px] text-slate-400">Zero-unsafe Ceiling</div>
              </div>
              <div className="rounded-xl border border-slate-700 bg-slate-900/70 p-3.5">
                <div className="text-[11px] uppercase tracking-wider text-slate-400">Portable Baseline</div>
                <div className="mt-1 text-2xl font-bold text-slate-200">{baselineIndex.toLocaleString()}</div>
                <div className="text-[11px] text-slate-500">Ref Anchor = 1,000</div>
              </div>
            </div>
          </div>

          <div className="rounded-xl border border-slate-800 bg-[#0b101b] p-4">
            <div className="mb-1 flex items-center justify-between text-xs">
              <span className="font-semibold text-slate-200">{sku.displayName} — 5-Axis Silicon X-Ray</span>
              <Link
                href={`/cpu/${sku.id.replace("sku:", "")}`}
                className="font-mono text-sky-400 hover:underline"
              >
                상세 보기 →
              </Link>
            </div>
            <SiliconRadarChart axes={axes} />
          </div>
        </div>
      </section>

      {/* Target Inheritance & 5-Problem Spec Table */}
      <section className="space-y-4">
        <div className="flex flex-wrap items-end justify-between gap-3">
          <div>
            <h2 className="text-xl font-bold">Spec v1.0 — Safety Tier & Verification Ladder</h2>
            <p className="text-xs text-slate-400">
              상속 체인:{" "}
              <span className="font-mono text-slate-300">{chain.slice().reverse().join(" → ")}</span>
            </p>
          </div>
          <div className="flex gap-2 text-xs">
            {(["V0", "V2", "V3", "V4"] as const).map((r) => (
              <span key={r} className={`rounded-full border px-2.5 py-0.5 font-mono ${rungBadgeClass(r)}`}>
                {RUNG_META[r].short}
              </span>
            ))}
          </div>
        </div>

        <div className="overflow-x-auto rounded-2xl border border-slate-800 bg-[#0f1420]">
          <table className="w-full text-left text-sm">
            <thead className="border-b border-slate-800 bg-[#131a29] text-xs uppercase tracking-wider text-slate-400">
              <tr>
                <th className="px-4 py-3">Problem (Real-World Hot Loop)</th>
                <th className="px-4 py-3 text-right">Baseline</th>
                <th className="px-4 py-3 text-right text-sky-300">Safe (Rust 0-unsafe)</th>
                <th className="px-4 py-3 text-right text-emerald-300">Systems (C11+SIMD)</th>
                <th className="px-4 py-3">Safe / Systems Ratio</th>
                <th className="px-4 py-3">Ladder Status</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-800/70">
              {rows.map(({ p, base, safe, sys, consensus, speedup, safePct }) => (
                <tr key={p.id} className="hover:bg-slate-800/30 transition">
                  <td className="px-4 py-3.5">
                    <div className="font-mono font-semibold text-slate-100">{p.id}</div>
                    <div className="text-xs text-slate-400">{p.realWorldUsage}</div>
                  </td>
                  <td className="px-4 py-3.5 text-right font-mono text-slate-400">
                    {base ? `${base.peakScore.toFixed(2)} ${p.primaryUnit}` : "—"}
                  </td>
                  <td className="px-4 py-3.5 text-right">
                    <div className="font-mono font-semibold text-sky-300">
                      {safe ? `${safe.peakScore.toFixed(2)} ${p.primaryUnit}` : "—"}
                    </div>
                    <div className="font-mono text-[11px] text-slate-500">{safe?.kernelName}</div>
                  </td>
                  <td className="px-4 py-3.5 text-right">
                    <div className="font-mono font-bold text-emerald-400">
                      {sys ? `${sys.peakScore.toFixed(2)} ${p.primaryUnit}` : "—"}
                    </div>
                    <div className="text-[11px] text-amber-300">
                      {speedup.toFixed(2)}× vs Base · <span className="font-mono text-slate-400">{sys?.kernelName}</span>
                    </div>
                  </td>
                  <td className="px-4 py-3.5">
                    <div className="flex items-center gap-2">
                      <div className="h-2 w-24 overflow-hidden rounded-full bg-slate-800">
                        <div
                          className="h-full rounded-full bg-gradient-to-r from-sky-400 to-emerald-400"
                          style={{ width: `${Math.min(100, safePct)}%` }}
                        />
                      </div>
                      <span className="font-mono text-xs text-slate-300">{safePct.toFixed(0)}%</span>
                    </div>
                  </td>
                  <td className="px-4 py-3.5">
                    <div className="flex items-center gap-2">
                      <span
                        className={`rounded-md border px-2 py-0.5 font-mono text-xs ${rungBadgeClass(
                          sys?.verificationRung ?? "V0"
                        )}`}
                      >
                        {sys?.verificationRung ?? "V0"}
                      </span>
                      <span className="font-mono text-[11px] text-slate-400">
                        V3 {consensus.independentNodes}/{consensus.quorumTarget}
                      </span>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>

      {/* Recent Zero-Login End-User Runs + CLI Quickstart */}
      <section className="grid gap-6 md:grid-cols-2">
        <div className="rounded-2xl border border-slate-800 bg-[#0f1420] p-5">
          <h3 className="text-base font-bold">Zero-Compiler End-User CLI</h3>
          <p className="mt-1 text-xs text-slate-400">
            일반 유저는 컴파일러 없이 Ed25519 서명된 커널로 5초 만에 내 기기의 Burst 지수를 측정하고,
            동시에 0.2초 <code className="text-emerald-300">ABABAB</code> 경주로 V3 군중 검증에 기여합니다.
          </p>
          <pre className="mt-3 overflow-x-auto rounded-xl border border-slate-800 bg-[#080b10] p-3 font-mono text-xs text-slate-300">
{`tokbench probe
tokbench run --manifest release_manifest.json --pubkey peakbench_signing.pub --api http://localhost:3000`}
          </pre>
        </div>

        <div className="rounded-2xl border border-slate-800 bg-[#0f1420] p-5">
          <div className="flex items-center justify-between">
            <h3 className="text-base font-bold">최근 업로드된 실행 결과</h3>
            <span className="font-mono text-xs text-slate-400">{state.runs.length} runs</span>
          </div>
          {state.runs.length === 0 ? (
            <p className="mt-3 text-xs text-slate-500">
              아직 업로드된 실행이 없습니다. CLI에서 <code className="text-sky-300">tokbench run --api http://localhost:3000</code>을 실행하면 여기에 공유 링크가 생성됩니다.
            </p>
          ) : (
            <div className="mt-3 space-y-2">
              {state.runs.slice(-4).reverse().map((r) => (
                <Link
                  key={r.id}
                  href={`/run/${r.id}`}
                  className="flex items-center justify-between rounded-xl border border-slate-800 bg-[#131a29] px-3.5 py-2.5 text-xs hover:border-sky-500/40 transition"
                >
                  <div>
                    <div className="font-semibold text-slate-200">{r.cpuModel}</div>
                    <div className="font-mono text-[11px] text-slate-400">
                      {r.id} · {r.tier} · {r.signatureVerified ? "Ed25519 Verified" : "Local"}
                    </div>
                  </div>
                  <div className="text-right">
                    <div className="font-mono text-base font-bold text-emerald-400">{r.peakIndex}</div>
                    <div className="text-[10px] text-slate-400">Peak Index</div>
                  </div>
                </Link>
              ))}
            </div>
          )}
        </div>
      </section>
    </div>
  );
}
