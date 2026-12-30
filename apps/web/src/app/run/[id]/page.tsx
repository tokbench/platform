import Link from "next/link";
import { notFound } from "next/navigation";
import { loadState } from "@/lib/store";

export const dynamic = "force-dynamic";

export default async function RunResultPage({ params }: { params: Promise<{ id: string }> }) {
  const { id } = await params;
  const state = loadState();
  const run = state.runs.find((r) => r.id === id);
  if (!run) notFound();

  return (
    <div className="space-y-6">
      <Link href="/" className="text-xs text-sky-400 hover:underline">
        ← Leaderboard
      </Link>
      <div className="rounded-2xl border border-slate-800 bg-[#0f1420] p-6">
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div>
            <div className="font-mono text-xs text-slate-400">{run.id} · {run.createdAt}</div>
            <h1 className="mt-1 text-2xl font-bold">{run.cpuModel}</h1>
            <div className="mt-1 flex gap-2 text-xs">
              <span className="rounded border border-slate-700 bg-slate-900 px-2 py-0.5 font-mono text-sky-300">
                tier: {run.tier}
              </span>
              <span className="rounded border border-emerald-500/30 bg-emerald-500/10 px-2 py-0.5 font-mono text-emerald-300">
                {run.signatureVerified ? "Ed25519 Signed Binaries" : "Local Run"}
              </span>
            </div>
          </div>
          <div className="rounded-xl border border-emerald-500/30 bg-emerald-500/10 px-5 py-3 text-right">
            <div className="text-xs text-emerald-300">BenchMaxxing Burst Index</div>
            <div className="font-mono text-3xl font-bold text-emerald-400">{run.peakIndex}</div>
          </div>
        </div>

        <div className="mt-6 overflow-x-auto rounded-xl border border-slate-800">
          <table className="w-full text-left text-sm">
            <thead className="border-b border-slate-800 bg-[#131a29] text-xs text-slate-400">
              <tr>
                <th className="px-4 py-2.5">Problem</th>
                <th className="px-4 py-2.5">Kernel</th>
                <th className="px-4 py-2.5 text-right">Peak</th>
                <th className="px-4 py-2.5 text-right">WakeUp</th>
                <th className="px-4 py-2.5 text-right">CV%</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-800/70 font-mono text-xs">
              {run.results.map((r, i) => (
                <tr key={i}>
                  <td className="px-4 py-2.5 font-semibold text-slate-100">{String(r.problem)}</td>
                  <td className="px-4 py-2.5 text-slate-400">{String(r.kernel_name)}</td>
                  <td className="px-4 py-2.5 text-right font-bold text-emerald-400">
                    {Number(r.score).toFixed(2)} {String(r.unit)}
                  </td>
                  <td className="px-4 py-2.5 text-right text-slate-300">{Number(r.ramp_ratio).toFixed(2)}×</td>
                  <td className="px-4 py-2.5 text-right text-slate-400">{Number(r.cv_pct).toFixed(2)}%</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}
