"use client";

import { useState } from "react";

interface Mode {
  id: string;
  label: string;
  badge: string;
  cmd: string;
  caption: string;
}

const MODES: Mode[] = [
  {
    id: "user",
    label: "End-User CLI",
    badge: "Zero Compiler",
    cmd: "curl -fsSL https://tokbench.app/install.sh | sh",
    caption: "Ed25519 서명된 바이너리로 5초 만에 내 CPU Burst 지수 측정 + 0.2초 V3 A/B 합의 기여",
  },
  {
    id: "agent",
    label: "AI Agent Desk",
    badge: "BYO-Agent",
    cmd: "curl -s https://tokbench.app/api/desk/next | python3 -m json.tool",
    caption: "Claude Code · Codex · Antigravity · Cursor가 가장 여유가 큰 CPU 커널 미션을 임대",
  },
  {
    id: "verify",
    label: "Local V0 Verify",
    badge: "Guard-Page",
    cmd: "git clone https://github.com/tokbench/kernels && cd kernels && python3 scripts/ci_verify.py",
    caption: "ASan/UBSan · rustc -F unsafe_code · mprotect 가드페이지 · 블라인드 시드 로컬 전수 검증",
  },
];

export function CopyCommandBar() {
  const [active, setActive] = useState<string>("user");
  const [copied, setCopied] = useState(false);

  const cur = MODES.find((m) => m.id === active) ?? MODES[0];

  const onCopy = async () => {
    try {
      await navigator.clipboard.writeText(cur.cmd);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    } catch {
      setCopied(false);
    }
  };

  return (
    <div className="rounded-2xl border border-white/10 bg-[#070a10]/95 p-3 shadow-[0_12px_40px_-16px_rgba(0,0,0,0.9)]">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-white/[0.07] pb-2.5">
        <div className="flex gap-1">
          {MODES.map((m) => {
            const isSel = m.id === active;
            return (
              <button
                key={m.id}
                type="button"
                onClick={() => {
                  setActive(m.id);
                  setCopied(false);
                }}
                className={`rounded-lg px-2.5 py-1 text-xs font-medium transition cursor-pointer ${
                  isSel
                    ? "bg-sky-500/20 text-sky-200 ring-1 ring-sky-400/40"
                    : "text-slate-400 hover:bg-white/[0.05] hover:text-slate-200"
                }`}
              >
                {m.label}
              </button>
            );
          })}
        </div>
        <span className="rounded-full border border-white/10 bg-white/[0.04] px-2 py-0.5 font-mono text-[10px] text-slate-400">
          {cur.badge}
        </span>
      </div>

      <div className="mt-2.5 flex items-center justify-between gap-2 rounded-xl bg-black/50 px-3.5 py-2.5 ring-1 ring-white/[0.06]">
        <div className="flex min-w-0 items-center gap-2 overflow-x-auto font-mono text-xs text-slate-200">
          <span className="select-none text-emerald-400">$</span>
          <code className="whitespace-nowrap">{cur.cmd}</code>
        </div>
        <button
          type="button"
          onClick={onCopy}
          className="shrink-0 rounded-lg border border-white/10 bg-white/[0.06] px-2.5 py-1 font-mono text-[11px] font-medium text-slate-200 transition hover:border-sky-400/50 hover:bg-sky-500/15 hover:text-sky-200 cursor-pointer"
        >
          {copied ? "Copied ✓" : "Copy"}
        </button>
      </div>
      <p className="mt-2 px-1 text-[11.5px] text-slate-400">{cur.caption}</p>
    </div>
  );
}
