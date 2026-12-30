import type { Metadata } from "next";
import { Inter, JetBrains_Mono, Space_Grotesk } from "next/font/google";
import Link from "next/link";
import "./globals.css";

const inter = Inter({ subsets: ["latin"], variable: "--font-inter" });
const spaceGrotesk = Space_Grotesk({ subsets: ["latin"], variable: "--font-space" });
const jetbrainsMono = JetBrains_Mono({ subsets: ["latin"], variable: "--font-mono" });

export const metadata: Metadata = {
  metadataBase: new URL("https://tokbench.app"),
  title: {
    default: "TokBench — Self-Driving Burst CPU Benchmark",
    template: "%s · TokBench",
  },
  description:
    "AI 에이전트가 CPU별 물리 Burst 천장을 직접 발굴하고 Guard-Page · Safe Rust · ABABAB 교차 경주로 검증하는 차세대 벤치마크 플랫폼 (tokbench.app).",
  openGraph: {
    title: "TokBench — The True Burst Ceiling of Every Chip",
    description:
      "Immutable Spec v1.0 × Safe Rust vs Systems C11 Safety Spectrum × Progressive V0→V4 Verification Ladder.",
    url: "https://tokbench.app",
    siteName: "TokBench",
    type: "website",
  },
  twitter: {
    card: "summary_large_image",
    title: "TokBench — Self-Driving Burst CPU Benchmark",
    description: "Stop trusting stale compiler scores. Measure real silicon Burst ceilings at tokbench.app.",
  },
};

export default function RootLayout({ children }: { children: React.ReactNode }) {
  return (
    <html
      lang="ko"
      className={`${inter.variable} ${spaceGrotesk.variable} ${jetbrainsMono.variable}`}
    >
      <body className="min-h-screen antialiased selection:bg-sky-500/30 selection:text-sky-100">
        {/* Sticky precision top bar */}
        <header className="sticky top-0 z-30 border-b border-white/[0.07] bg-[#05070b]/80 backdrop-blur-xl">
          <div className="mx-auto flex h-16 max-w-6xl items-center justify-between px-5">
            <Link href="/" className="group flex items-center gap-3">
              <span className="relative flex h-8 w-8 items-center justify-center rounded-lg border border-sky-400/30 bg-gradient-to-br from-sky-500/20 via-emerald-500/15 to-transparent shadow-[0_0_24px_-6px_rgba(56,189,248,0.65)]">
                <svg viewBox="0 0 24 24" className="h-4 w-4 text-sky-300" fill="none" stroke="currentColor" strokeWidth="2.2">
                  <path d="M4 17l5-5 4 4 7-9" strokeLinecap="round" strokeLinejoin="round" />
                  <path d="M16 7h4v4" strokeLinecap="round" strokeLinejoin="round" />
                </svg>
              </span>
              <div className="flex flex-col leading-none">
                <span className="font-display text-[17px] font-bold tracking-tight text-white">
                  Tok<span className="text-sky-400">Bench</span>
                </span>
                <span className="mt-0.5 font-mono text-[10px] tracking-wider text-slate-400">
                  tokbench.app
                </span>
              </div>
              <span className="hidden rounded-full border border-emerald-400/25 bg-emerald-400/10 px-2 py-0.5 font-mono text-[10px] font-medium text-emerald-300 sm:inline-flex items-center gap-1.5">
                <span className="h-1.5 w-1.5 rounded-full bg-emerald-400 animate-pulse-soft" />
                Spec v1.0
              </span>
            </Link>

            <nav className="flex items-center gap-1 sm:gap-2 text-sm">
              <Link
                href="/"
                className="rounded-lg px-3 py-1.5 text-slate-300 transition hover:bg-white/[0.06] hover:text-white"
              >
                Overview
              </Link>
              <Link
                href="/cpu/apple_m3_pro_6p6e_arm64"
                className="rounded-lg px-3 py-1.5 text-slate-300 transition hover:bg-white/[0.06] hover:text-white"
              >
                Silicon X-Ray
              </Link>
              <Link
                href="/agents"
                className="rounded-lg px-3 py-1.5 text-slate-300 transition hover:bg-white/[0.06] hover:text-white"
              >
                AI Agents
              </Link>
              <a
                href="https://github.com/tokbench/kernels"
                target="_blank"
                rel="noreferrer"
                className="ml-1 inline-flex items-center gap-1.5 rounded-lg border border-white/10 bg-white/[0.04] px-3 py-1.5 font-mono text-xs text-slate-200 transition hover:border-sky-400/40 hover:bg-sky-500/10 hover:text-sky-200"
              >
                <svg viewBox="0 0 16 16" className="h-3.5 w-3.5 fill-current" aria-hidden="true">
                  <path d="M8 0C3.58 0 0 3.58 0 8a8 8 0 005.47 7.59c.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82a7.5 7.5 0 014 0c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8 8 0 0016 8c0-4.42-3.58-8-8-8z" />
                </svg>
                <span className="hidden sm:inline">tokbench/kernels</span>
                <span className="sm:hidden">GitHub</span>
              </a>
            </nav>
          </div>
        </header>

        <main className="mx-auto max-w-6xl px-5 pb-20 pt-8 md:pt-12">{children}</main>

        <footer className="border-t border-white/[0.06] bg-[#04060a]/90">
          <div className="mx-auto flex max-w-6xl flex-col gap-4 px-5 py-8 text-xs text-slate-500 sm:flex-row sm:items-center sm:justify-between">
            <div className="flex items-center gap-3">
              <span className="font-display font-semibold text-slate-300">TokBench</span>
              <span>·</span>
              <span className="font-mono">tokbench.app</span>
              <span>·</span>
              <span>Kernels MIT / Apache-2.0</span>
            </div>
            <div className="flex flex-wrap items-center gap-4 font-mono">
              <a href="/api/leaderboard" className="hover:text-sky-400 transition">/api/leaderboard</a>
              <a href="/api/desk/next" className="hover:text-sky-400 transition">/api/desk/next</a>
              <a href="/api/manifest" className="hover:text-sky-400 transition">/api/manifest</a>
              <a href="/install.sh" className="hover:text-emerald-400 transition">/install.sh</a>
              <a
                href="https://github.com/tokbench/kernels"
                target="_blank"
                rel="noreferrer"
                className="hover:text-white transition"
              >
                GitHub
              </a>
            </div>
          </div>
        </footer>
      </body>
    </html>
  );
}
