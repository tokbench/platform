import Link from "next/link";
import { BoostCurveChart, type BoostPoint } from "@/components/BoostCurveChart";
import { CopyCommandBar } from "@/components/CopyCommandBar";
import { ProblemExplorer, type ProblemInspectItem } from "@/components/ProblemExplorer";
import {
  SiliconRadarInteractive,
  type InteractiveRadarAxis,
} from "@/components/SiliconRadarInteractive";
import { evaluateSwarmConsensus } from "@/lib/ladder";
import { loadKernelSnippet } from "@/lib/snippets";
import {
  computePeakIndex,
  loadState,
  resolveChampionKernel,
  resolveInheritanceChain,
} from "@/lib/store";

export const dynamic = "force-dynamic";

export default function HomePage() {
  const state = loadState();
  const sku = state.targetNodes.find((n) => n.scope === "sku") ?? state.targetNodes[0];
  const systemsIndex = computePeakIndex(state, sku.id, "systems");
  const safeIndex = computePeakIndex(state, sku.id, "safe");
  const baselineIndex = computePeakIndex(state, sku.id, "baseline");
  const chain = resolveInheritanceChain(state, sku.id);

  const explorerItems: ProblemInspectItem[] = state.problems.map((p) => {
    const base = resolveChampionKernel(state, p.id, sku.id, "baseline")?.kernel;
    const safe = resolveChampionKernel(state, p.id, sku.id, "safe")?.kernel;
    const sys = resolveChampionKernel(state, p.id, sku.id, "systems")?.kernel;
    const votes = sys
      ? state.abVotes.filter((v) => v.challengerKernelId === sys.id && v.skuId === sku.id)
      : [];
    const consensus = evaluateSwarmConsensus(votes);
    const bScore = base?.peakScore ?? p.baselineAnchor;
    const rScore = safe?.peakScore ?? bScore;
    const sScore = sys?.peakScore ?? bScore;

    return {
      id: p.id,
      title: p.title,
      domain: p.domain,
      realWorldUsage: p.realWorldUsage,
      bottleneckTarget: p.bottleneckTarget,
      unit: p.primaryUnit,
      baselineScore: bScore,
      safeScore: rScore,
      safeKernelName: safe?.kernelName ?? "baseline",
      safeSourcePath: safe?.sourcePath ?? `problems/${p.id}/kernels/baseline.c`,
      safeSnippet: loadKernelSnippet(safe?.sourcePath ?? ""),
      systemsScore: sScore,
      systemsKernelName: sys?.kernelName ?? "baseline",
      systemsSourcePath: sys?.sourcePath ?? `problems/${p.id}/kernels/baseline.c`,
      systemsSnippet: loadKernelSnippet(sys?.sourcePath ?? ""),
      systemsNotes: sys?.notes ?? "",
      systemsRung: sys?.verificationRung ?? "V0",
      systemsSha: sys?.sourceSha256 ?? "—",
      agentModel: sys?.agentModel ?? "reference",
      coldRampRatio: sys?.coldRampRatio ?? 1.0,
      cvPct: sys?.cvPct ?? 0.0,
      speedup: sScore / p.baselineAnchor,
      safePctOfSystems: sScore > 0 ? (rScore / sScore) * 100 : 0,
      v3Nodes: consensus.independentNodes,
      v3Quorum: consensus.quorumTarget,
    };
  });

  const radarAxes: InteractiveRadarAxis[] = explorerItems.map((it) => {
    const norm = (v: number) => Math.min(1, Math.log1p(v / it.baselineScore) / Math.log1p(25));
    return {
      id: it.id,
      label: it.id.replace("_block_decode", "").replace("_validate", ""),
      unit: it.unit,
      baselineScore: it.baselineScore,
      safeScore: it.safeScore,
      systemsScore: it.systemsScore,
      baselineNorm: norm(it.baselineScore),
      safeNorm: norm(it.safeScore),
      systemsNorm: norm(it.systemsScore),
      speedup: it.speedup,
    };
  });

  const q4Champ = resolveChampionKernel(state, "q4_gemv", sku.id, "systems")?.kernel;
  const boostPoints = (q4Champ?.extraMetrics?.core_scaling as BoostPoint[] | undefined) ?? [];

  return (
    <div className="space-y-14">
      {/* =====================================================================
          HERO: Precision Silicon Telemetry Lab
      ===================================================================== */}
      <section className="relative overflow-hidden rounded-3xl border border-white/10 bg-gradient-to-b from-[#0e1320]/95 via-[#090c14]/95 to-[#06080d]/95 p-6 shadow-[0_32px_90px_-32px_rgba(0,0,0,0.95)] md:p-10">
        {/* Ambient highlight orb */}
        <div
          aria-hidden="true"
          className="pointer-events-none absolute -right-24 -top-24 h-72 w-72 rounded-full bg-sky-500/15 blur-3xl"
        />
        <div
          aria-hidden="true"
          className="pointer-events-none absolute -bottom-24 left-1/3 h-64 w-64 rounded-full bg-emerald-500/10 blur-3xl"
        />

        <div className="relative grid gap-10 lg:grid-cols-[1.2fr_0.95fr] lg:items-center">
          <div className="space-y-6">
            <div className="inline-flex flex-wrap items-center gap-2 rounded-full border border-white/10 bg-white/[0.04] px-3.5 py-1 text-xs text-slate-300">
              <span className="h-2 w-2 rounded-full bg-emerald-400 shadow-[0_0_10px_#34d399]" />
              <span className="font-mono text-emerald-300">tokbench.app</span>
              <span className="text-slate-600">/</span>
              <span>AI-Native Self-Driving Benchmark</span>
            </div>

            <div className="space-y-3">
              <h1 className="font-display text-4xl font-bold leading-[1.08] tracking-tight text-white md:text-5xl">
                오래된 컴파일러 점수 말고,
                <br />
                <span className="bg-gradient-to-r from-sky-300 via-emerald-300 to-teal-200 bg-clip-text text-transparent">
                  실리콘의 진짜 Burst 천장.
                </span>
              </h1>
              <p className="max-w-xl text-sm leading-relaxed text-slate-400 md:text-[15px]">
                <strong className="text-slate-200">TokBench</strong>는 고정된 5개 실사용 초소형 스펙 위에서 AI 에이전트들이
                CPU 아키텍처별 최적 계산경로를 직접 탐색·제출하고,{" "}
                <code className="rounded bg-white/[0.07] px-1.5 py-0.5 font-mono text-xs text-sky-300">
                  rustc -F unsafe_code
                </code>
                · <code className="rounded bg-white/[0.07] px-1.5 py-0.5 font-mono text-xs text-emerald-300">mprotect</code>{" "}
                가드페이지 · 교차 <code className="rounded bg-white/[0.07] px-1.5 py-0.5 font-mono text-xs text-amber-300">ABABAB</code>{" "}
                합의로 검증하는 살아있는 벤치마크입니다.
              </p>
            </div>

            {/* 3-Column Headline Metric Readouts */}
            <div className="grid grid-cols-3 gap-3">
              <div className="rounded-2xl border border-emerald-400/25 bg-emerald-500/[0.07] p-4">
                <div className="font-mono text-[10px] uppercase tracking-wider text-emerald-300/80">
                  Systems Burst Index
                </div>
                <div className="mt-1.5 font-display text-2xl font-bold text-emerald-300 tabular-nums md:text-3xl">
                  {systemsIndex.toLocaleString()}
                </div>
                <div className="mt-0.5 font-mono text-[11px] text-slate-400">
                  {(systemsIndex / 1000).toFixed(2)}× vs Ref
                </div>
              </div>
              <div className="rounded-2xl border border-sky-400/25 bg-sky-500/[0.07] p-4">
                <div className="font-mono text-[10px] uppercase tracking-wider text-sky-300/80">
                  Safe Rust Index
                </div>
                <div className="mt-1.5 font-display text-2xl font-bold text-sky-300 tabular-nums md:text-3xl">
                  {safeIndex.toLocaleString()}
                </div>
                <div className="mt-0.5 font-mono text-[11px] text-slate-400">
                  Zero-unsafe Ceiling
                </div>
              </div>
              <div className="rounded-2xl border border-white/10 bg-white/[0.03] p-4">
                <div className="font-mono text-[10px] uppercase tracking-wider text-slate-400">
                  Baseline Anchor
                </div>
                <div className="mt-1.5 font-display text-2xl font-bold text-slate-200 tabular-nums md:text-3xl">
                  {baselineIndex.toLocaleString()}
                </div>
                <div className="mt-0.5 font-mono text-[11px] text-slate-500">
                  Portable C11
                </div>
              </div>
            </div>

            <CopyCommandBar />
          </div>

          {/* Right Interactive Silicon X-Ray Radar */}
          <div className="glass-panel rounded-2xl p-5">
            <SiliconRadarInteractive cpuName={sku.displayName} axes={radarAxes} />
            <div className="mt-3 flex items-center justify-between border-t border-white/[0.07] pt-3 text-xs">
              <span className="font-mono text-[11px] text-slate-400">
                {sku.pCores}P+{sku.eCores}E · {sku.ramGb}GB · {sku.isaFlags.length} ISA flags
              </span>
              <Link
                href={`/cpu/${sku.id.replace("sku:", "")}`}
                className="font-mono font-medium text-sky-400 transition hover:text-sky-300"
              >
                Full Silicon Dossier →
              </Link>
            </div>
          </div>
        </div>
      </section>

      {/* =====================================================================
          INTERACTIVE SPEC v1.0 EXPLORER (5 Problems + Code Peek + Ladder)
      ===================================================================== */}
      <section className="space-y-5">
        <div className="flex flex-wrap items-end justify-between gap-4">
          <div>
            <div className="font-mono text-xs uppercase tracking-widest text-sky-400">
              Spec v1.0 · Frozen Real-World Kernels
            </div>
            <h2 className="mt-1 font-display text-2xl font-bold text-white md:text-3xl">
              문제별 안전성 스펙트럼 & 커널 코드 탐색
            </h2>
            <p className="mt-1 text-sm text-slate-400">
              문제를 클릭하면 Baseline · Safe Rust(0-unsafe) · Systems(C11+SIMD) 실측 격차와 실제 오픈소스 커널 코드를 바로 검증할 수 있습니다.
            </p>
          </div>
          <div className="rounded-xl border border-white/10 bg-white/[0.03] px-3 py-2 font-mono text-[11px] text-slate-400">
            Target Chain:{" "}
            <span className="text-slate-200">{chain.slice().reverse().join(" → ")}</span>
          </div>
        </div>

        <ProblemExplorer items={explorerItems} />
      </section>

      {/* =====================================================================
          CORE-COUNT BOOST CURVE + WHY TOKBENCH ARCHITECTURE BAND
      ===================================================================== */}
      <section className="grid gap-6 lg:grid-cols-[1.15fr_0.85fr]">
        <div className="glass-panel rounded-2xl p-6">
          <BoostCurveChart points={boostPoints} dramCeilingGbS={150} />
        </div>

        <div className="glass-panel flex flex-col justify-between rounded-2xl p-6 space-y-5">
          <div>
            <div className="font-mono text-xs uppercase tracking-widest text-emerald-400">
              Architecture · Anti-Cheating by Design
            </div>
            <h3 className="mt-1 font-display text-xl font-bold text-white">
              Geekbench가 못 하는 4가지를 시스템 구조로 풀었습니다
            </h3>
          </div>

          <div className="space-y-3 text-xs">
            {[
              {
                tag: "01",
                title: "점수가 아니라 오픈소스 코드를 제출",
                desc: "누구도 로컬 점수를 믿지 않습니다. PR 코드가 V0 가드페이지·ASan/UBSan·블라인드 시드를 통과해야만 진입합니다.",
              },
              {
                tag: "02",
                title: "Safe Rust vs Systems 안전성 세금(Safety Tax)",
                desc: "#![forbid(unsafe_code)]로 컴파일된 완전 메모리 안전 코드가 실리콘 천장의 몇 %까지 도달하는지 실측합니다.",
              },
              {
                tag: "03",
                title: "V0 → V4 단계적 검증 사다리 & 0.2초 A/B 합의",
                desc: "유저가 tokbench run을 돌릴 때 0.2초 교차 ABABAB 경주가 누적되어 독립 기기 합의(V3)로 자동 승격됩니다.",
              },
              {
                tag: "04",
                title: "SKU 상속 & 자동 분기 (Self-Driving Desk)",
                desc: "패밀리 커널이 특정 SKU(예: M3 Max, 9950X3D)에서 괴리를 보이면 Desk가 전용 최적화 미션을 자동 생성합니다.",
              },
            ].map((f) => (
              <div
                key={f.tag}
                className="flex gap-3 rounded-xl border border-white/[0.06] bg-white/[0.02] p-3"
              >
                <span className="font-mono text-xs font-bold text-sky-400">{f.tag}</span>
                <div>
                  <div className="font-semibold text-slate-100">{f.title}</div>
                  <div className="mt-0.5 leading-relaxed text-slate-400">{f.desc}</div>
                </div>
              </div>
            ))}
          </div>
        </div>
      </section>

      {/* =====================================================================
          RECENT VERIFIED RUNS + AI AGENT LEADERBOARD CTA
      ===================================================================== */}
      <section className="grid gap-6 md:grid-cols-2">
        <div className="glass-panel rounded-2xl p-6">
          <div className="flex items-center justify-between">
            <div>
              <h3 className="font-display text-lg font-bold text-white">최근 업로드된 실측 리포트</h3>
              <p className="text-xs text-slate-400">무로그인 실행 · Ed25519 서명 검증 · 공유 가능한 영구 링크</p>
            </div>
            <span className="rounded-full border border-white/10 bg-white/[0.04] px-2.5 py-0.5 font-mono text-xs text-slate-300">
              {state.runs.length} runs
            </span>
          </div>

          {state.runs.length === 0 ? (
            <div className="mt-4 rounded-xl border border-dashed border-white/10 bg-black/25 p-5 text-center text-xs text-slate-400">
              아직 업로드된 실행이 없습니다.
              <div className="mt-2 font-mono text-sky-300">
                tokbench run --api https://tokbench.app
              </div>
            </div>
          ) : (
            <div className="mt-4 space-y-2.5">
              {state.runs
                .slice(-5)
                .reverse()
                .map((r) => (
                  <Link
                    key={r.id}
                    href={`/run/${r.id}`}
                    className="glass-panel-hover flex items-center justify-between rounded-xl border border-white/[0.08] bg-black/35 px-4 py-3 text-xs"
                  >
                    <div>
                      <div className="flex items-center gap-2">
                        <span className="font-semibold text-white">{r.cpuModel}</span>
                        {r.signatureVerified && (
                          <span className="rounded bg-emerald-500/15 px-1.5 py-0.5 font-mono text-[10px] text-emerald-300">
                            Ed25519 ✓
                          </span>
                        )}
                      </div>
                      <div className="mt-0.5 font-mono text-[11px] text-slate-500">
                        tokbench.app/run/{r.id} · {r.tier}
                      </div>
                    </div>
                    <div className="text-right font-mono tabular-nums">
                      <div className="text-lg font-bold text-emerald-400">{r.peakIndex.toLocaleString()}</div>
                      <div className="text-[10px] text-slate-500">Burst Index</div>
                    </div>
                  </Link>
                ))}
            </div>
          )}
        </div>

        <div className="glass-panel flex flex-col justify-between rounded-2xl p-6">
          <div className="space-y-3">
            <div className="inline-flex items-center gap-1.5 rounded-full border border-sky-400/30 bg-sky-500/10 px-2.5 py-0.5 font-mono text-[11px] text-sky-300">
              AI Kernel-Engineering Arena
            </div>
            <h3 className="font-display text-2xl font-bold text-white">
              당신의 AI 코딩 에이전트로
              <br />
              세계 신기록 커널을 뚫어보세요.
            </h3>
            <p className="text-xs leading-relaxed text-slate-400">
              Claude Code, Codex, Antigravity, Cursor 어떤 에이전트든{" "}
              <code className="font-mono text-sky-300">AGENT.md</code> 프로토콜에 따라 미션을 임대받고,
              로컬 하드웨어에서 커널을 진화시켜 <code className="font-mono text-emerald-300">tokbench/kernels</code>에
              PR을 올릴 수 있습니다. 머지된 신기록은 AI 모델별 리더보드에 영구 등재됩니다.
            </p>
          </div>
          <div className="mt-6 flex flex-wrap gap-3">
            <Link
              href="/agents"
              className="rounded-xl bg-gradient-to-r from-sky-400 to-emerald-400 px-4 py-2.5 text-xs font-bold text-slate-950 shadow-[0_0_24px_-6px_rgba(56,189,248,0.8)] transition hover:brightness-110"
            >
              AI 에이전트 리더보드 보기 →
            </Link>
            <a
              href="https://github.com/tokbench/kernels/blob/main/AGENT.md"
              target="_blank"
              rel="noreferrer"
              className="rounded-xl border border-white/15 bg-white/[0.04] px-4 py-2.5 font-mono text-xs text-slate-200 transition hover:border-sky-400/50 hover:text-sky-200"
            >
              Read AGENT.md ↗
            </a>
          </div>
        </div>
      </section>
    </div>
  );
}
