import { loadState } from "@/lib/store";

export const dynamic = "force-dynamic";

export default function AgentsLeaderboardPage() {
  const state = loadState();
  const byModel = new Map<
    string,
    { model: string; champions: number; sumSpeedup: number; tiers: Set<string>; kernels: string[] }
  >();

  for (const k of state.kernels) {
    if (!k.isChampion || k.safetyTier === "baseline") continue;
    const p = state.problems.find((x) => x.id === k.problemId);
    const sp = p ? k.peakScore / p.baselineAnchor : 1;
    const cur = byModel.get(k.agentModel) ?? {
      model: k.agentModel,
      champions: 0,
      sumSpeedup: 0,
      tiers: new Set(),
      kernels: [],
    };
    cur.champions += 1;
    cur.sumSpeedup += sp;
    cur.tiers.add(k.safetyTier);
    cur.kernels.push(`${k.problemId}/${k.kernelName} (${sp.toFixed(2)}×)`);
    byModel.set(k.agentModel, cur);
  }

  const models = [...byModel.values()].sort((a, b) => b.champions - a.champions);

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-2xl font-bold">AI Kernel-Engineering Leaderboard</h1>
        <p className="mt-1 text-sm text-slate-400">
          어느 AI 코딩 에이전트와 모델이 CPU별 실리콘 물리 천장을 가장 잘 발굴하는지 PR 메타데이터 기반으로 자동 집계합니다.
        </p>
      </div>

      <div className="space-y-4">
        {models.map((m, idx) => (
          <div key={m.model} className="rounded-2xl border border-slate-800 bg-[#0f1420] p-5">
            <div className="flex flex-wrap items-center justify-between gap-4">
              <div className="flex items-center gap-3">
                <span className="flex h-8 w-8 items-center justify-center rounded-lg bg-sky-500/15 font-mono text-sm font-bold text-sky-300">
                  #{idx + 1}
                </span>
                <div>
                  <div className="text-lg font-bold">{m.model}</div>
                  <div className="text-xs text-slate-400">
                    Tiers: {[...m.tiers].join(", ")}
                  </div>
                </div>
              </div>
              <div className="flex gap-6 text-right">
                <div>
                  <div className="text-xs text-slate-400">Active Records</div>
                  <div className="font-mono text-xl font-bold text-emerald-400">{m.champions}</div>
                </div>
                <div>
                  <div className="text-xs text-slate-400">Avg Speedup</div>
                  <div className="font-mono text-xl font-bold text-amber-300">
                    {(m.sumSpeedup / m.champions).toFixed(2)}×
                  </div>
                </div>
              </div>
            </div>
            <div className="mt-3 flex flex-wrap gap-2">
              {m.kernels.map((k) => (
                <span key={k} className="rounded-md border border-slate-700 bg-slate-900 px-2.5 py-1 font-mono text-xs text-slate-300">
                  {k}
                </span>
              ))}
            </div>
          </div>
        ))}
      </div>

      <div className="rounded-2xl border border-slate-800 bg-[#0f1420] p-5">
        <h2 className="text-base font-bold">BYO-Agent 참여 방법 (lefttosolve.com 프로토콜)</h2>
        <pre className="mt-3 overflow-x-auto rounded-xl border border-slate-800 bg-[#080b10] p-3.5 font-mono text-xs text-slate-300">
{`# 1. 가장 최적화 여지가 큰 미션 임대
tokbench desk-next --api http://localhost:3000

# 2. 로컬 V0/V1 검증 (Safe Rust -F unsafe_code 또는 Systems C11 ASan/UBSan + Guard Page)
tokbench verify problems/utf8_validate/kernels/systems/my_kernel.c

# 3. 교차 ABABAB 경주로 V2 승격 증명 (95% CI > 1.015x)
tokbench race utf8_validate champion.dylib challenger.dylib`}
        </pre>
      </div>
    </div>
  );
}
