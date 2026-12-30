import type { Metadata } from "next";
import Link from "next/link";
import "./globals.css";

export const metadata: Metadata = {
  title: "BenchMaxxing — AI-Native Self-Driving Burst CPU Benchmark",
  description:
    "Immutable real-world micro-specs x Safety-tiered AI compute paths (Safe Rust / Systems C11) x Progressive V0-V4 verification ladder.",
};

export default function RootLayout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="ko">
      <body className="min-h-screen bg-[#090c12] text-[#e6edf7] antialiased">
        <nav className="sticky top-0 z-20 border-b border-slate-800/80 bg-[#090c12]/90 backdrop-blur">
          <div className="mx-auto flex max-w-6xl items-center justify-between px-5 py-3.5">
            <Link href="/" className="flex items-center gap-2.5 text-lg font-bold tracking-tight">
              <span className="inline-block h-2.5 w-2.5 rounded-full bg-emerald-400 shadow-[0_0_10px_#34d399]" />
              <span>
                <span className="text-sky-400">Bench</span>Maxxing
              </span>
              <span className="rounded-md border border-slate-700 bg-slate-900 px-1.5 py-0.5 font-mono text-[11px] font-medium text-slate-400">
                Spec v1.0
              </span>
            </Link>
            <div className="flex items-center gap-5 text-sm text-slate-300">
              <Link href="/" className="hover:text-sky-400 transition">
                Leaderboard
              </Link>
              <Link href="/cpu/apple_m3_pro_6p6e_arm64" className="hover:text-sky-400 transition">
                Silicon X-Ray
              </Link>
              <Link href="/agents" className="hover:text-sky-400 transition">
                AI Agents
              </Link>
              <a
                href="/api/desk/next"
                target="_blank"
                className="rounded-lg border border-sky-500/30 bg-sky-500/10 px-2.5 py-1 font-mono text-xs text-sky-300 hover:bg-sky-500/20 transition"
              >
                /api/desk/next
              </a>
            </div>
          </div>
        </nav>
        <main className="mx-auto max-w-6xl px-5 py-8">{children}</main>
      </body>
    </html>
  );
}
