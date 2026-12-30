import Link from "next/link";
import { notFound } from "next/navigation";
import { ShareRunButton } from "@/components/ShareRunButton";
import { loadState } from "@/lib/store";

export const dynamic = "force-dynamic";

export default async function RunResultPage({ params }: { params: Promise<{ id: string }> }) {
  const { id } = await params;
  const state = loadState();
  const run = state.runs.find((r) => r.id === id);
  if (!run) notFound();

  return (
    <div className="mx-auto max-w-4xl space-y-6">
      <div className="flex items-center justify-between">
        <Link href="/" className="font-mono text-xs text-sky-400 hover:underline">
          ← Overview
        </Link>
        <ShareRunButton runId={run.id} />
      </div>

      <div className="glass-panel overflow-hidden rounded-3xl">
        <div className="border-b border-white/[0.08] bg-gradient-to-r from-sky-500/10 via-emerald-500/10 to-transparent p-6 md:p-8">
          <div className="flex flex-wrap items-center justify-between gap-4">
            <div>
              <div className="flex items-center gap-2 font-mono text-xs text-slate-400">
                <span>tokbench.app/run/{run.id}</span>
                <span>·</span>
                <span>{new Date(run.createdAt).toLocaleString("ko-KR")}</span>
              </div>
              <h1 className="mt-2 font-display text-3xl font-bold text-white">{run.cpuModel}</h1>
              <div className="mt-2.5 flex flex-wrap gap-2 font-mono text-xs">
                <span className="rounded-lg border border-sky-400/30 bg-sky-500/10 px-2.5 py-0.5 text-sky-300">
                  tier: {run.tier}
                </span>
                <span className="rounded-lg border border-emerald-400/30 bg-emerald-500/10 px-2.5 py-0.5 text-emerald-300">
                  {run.signatureVerified ? "Ed25519 Signed Binaries ✓" : "Local Run"}
                </span>
              </div>
            </div>

            <div className="rounded-2xl border border-emerald-400/35 bg-black/45 px-6 py-4 text-right shadow-[0_0_32px_-12px_rgba(52,211,153,0.7)]">
              <div className="font-mono text-[11px] uppercase tracking-wider text-emerald-300">
                TokBench Burst Index
              </div>
              <div className="mt-1 font-display text-4xl font-bold text-emerald-300 tabular-nums">
                {run.peakIndex.toLocaleString()}
              </div>
            </div>
          </div>
        </div>

        <div className="p-6">
          <div className="overflow-x-auto rounded-2xl border border-white/[0.08]">
            <table className="w-full text-left text-sm">
              <thead className="border-b border-white/[0.08] bg-white/[0.03] font-mono text-[11px] uppercase tracking-wider text-slate-400">
                <tr>
                  <th className="px-4 py-3">Problem</th>
                  <th className="px-4 py-3">Kernel</th>
                  <th className="px-4 py-3 text-right">Peak Throughput</th>
                  <th className="px-4 py-3 text-right">Cold Wake-Up</th>
                  <th className="px-4 py-3 text-right">CV%</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-white/[0.06] font-mono text-xs tabular-nums">
                {run.results.map((r, i) => (
                  <tr key={i} className="hover:bg-white/[0.02]">
                    <td className="px-4 py-3 font-semibold text-white">{String(r.problem)}</td>
                    <td className="px-4 py-3 text-slate-400">{String(r.kernel_name)}</td>
                    <td className="px-4 py-3 text-right font-bold text-emerald-400">
                      {Number(r.score).toFixed(2)} {String(r.unit)}
                    </td>
                    <td className="px-4 py-3 text-right text-slate-300">
                      {Number(r.ramp_ratio).toFixed(2)}×
                    </td>
                    <td className="px-4 py-3 text-right text-slate-400">
                      {Number(r.cv_pct).toFixed(2)}%
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      </div>
    </div>
  );
}
