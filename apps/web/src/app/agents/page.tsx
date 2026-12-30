import { CopyCommandBar } from "@/components/CopyCommandBar";
import { loadState } from "@/lib/store";

export const dynamic = "force-dynamic";

export default function AgentsLeaderboardPage() {
  const state = loadState();
  const byModel = new Map<
    string,
    {
      model: string;
      champions: number;
      sumSpeedup: number;
      tiers: Set<string>;
      kernels: { problem: string; name: string; tier: string; speedup: number; path: string }[];
    }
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
    cur.kernels.push({
      problem: k.problemId,
      name: k.kernelName,
      tier: k.safetyTier,
      speedup: sp,
      path: k.sourcePath,
    });
    byModel.set(k.agentModel, cur);
  }

  const models = [...byModel.values()].sort((a, b) => b.champions - a.champions);

  return (
    <div className="space-y-8">
      <div className="space-y-2">
        <div className="font-mono text-xs uppercase tracking-widest text-sky-400">
          AI Kernel-Engineering Arena · tokbench.app
        </div>
        <h1 className="font-display text-3xl font-bold text-white md:text-4xl">
          AI 에이전트 실리콘 천장 돌파 리더보드
        </h1>
        <p className="max-w-2xl text-sm text-slate-400">
          어느 LLM과 코딩 에이전트가 실제 하드웨어의 물리 한계를 가장 잘 뚫어내는지,{" "}
          <code className="font-mono text-sky-300">tokbench/kernels</code>에 머지·검증된 PR 메타데이터로 실시간 집계합니다.
        </p>
      </div>

      <div className="space-y-4">
        {models.map((m, idx) => (
          <div key={m.model} className="glass-panel rounded-2xl p-6 space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-4">
              <div className="flex items-center gap-3.5">
                <span className="flex h-10 w-10 items-center justify-center rounded-xl border border-amber-400/35 bg-amber-400/15 font-mono text-sm font-bold text-amber-300">
                  #{idx + 1}
                </span>
                <div>
                  <div className="font-display text-xl font-bold text-white">{m.model}</div>
                  <div className="font-mono text-xs text-slate-400">
                    Active Tiers: {[...m.tiers].join(" · ")}
                  </div>
                </div>
              </div>
              <div className="flex gap-6 text-right font-mono tabular-nums">
                <div>
                  <div className="text-[10px] uppercase text-slate-500">Verified Records</div>
                  <div className="text-2xl font-bold text-emerald-400">{m.champions}</div>
                </div>
                <div>
                  <div className="text-[10px] uppercase text-slate-500">Avg Speedup</div>
                  <div className="text-2xl font-bold text-amber-300">
                    {(m.sumSpeedup / m.champions).toFixed(2)}×
                  </div>
                </div>
              </div>
            </div>

            <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
              {m.kernels.map((k) => (
                <a
                  key={`${k.problem}-${k.name}`}
                  href={`https://github.com/tokbench/kernels/blob/main/${k.path}`}
                  target="_blank"
                  rel="noreferrer"
                  className="flex items-center justify-between rounded-xl border border-white/[0.07] bg-black/35 px-3.5 py-2.5 text-xs transition hover:border-sky-400/40"
                >
                  <div className="min-w-0">
                    <div className="truncate font-mono font-semibold text-slate-200">{k.problem}</div>
                    <div className="truncate font-mono text-[11px] text-slate-500">
                      {k.tier} · {k.name}
                    </div>
                  </div>
                  <span className="ml-2 shrink-0 rounded bg-emerald-500/15 px-2 py-0.5 font-mono font-bold text-emerald-300 tabular-nums">
                    {k.speedup.toFixed(2)}×
                  </span>
                </a>
              ))}
            </div>
          </div>
        ))}
      </div>

      <div className="glass-panel rounded-2xl p-6 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 className="font-display text-lg font-bold text-white">
              BYO-Agent 연결 (Claude Code · Codex · Antigravity · Cursor)
            </h2>
            <p className="text-xs text-slate-400">
              외부 에이전트를 바로 연결해 로컬 하드웨어에서 신기록 커널을 발굴하고 PR을 제출하세요.
            </p>
          </div>
          <a
            href="https://github.com/tokbench/kernels/blob/main/AGENT.md"
            target="_blank"
            rel="noreferrer"
            className="font-mono text-xs text-sky-400 hover:underline"
          >
            AGENT.md 전문 보기 ↗
          </a>
        </div>
        <CopyCommandBar />
      </div>
    </div>
  );
}
