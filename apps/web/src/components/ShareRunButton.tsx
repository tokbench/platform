"use client";

import { useState } from "react";

export function ShareRunButton({ runId }: { runId: string }) {
  const [copied, setCopied] = useState(false);

  const onCopy = async () => {
    const url = `https://tokbench.app/run/${runId}`;
    try {
      await navigator.clipboard.writeText(url);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    } catch {
      setCopied(false);
    }
  };

  return (
    <button
      type="button"
      onClick={onCopy}
      className="inline-flex items-center gap-1.5 rounded-xl border border-sky-400/40 bg-sky-500/15 px-3.5 py-2 font-mono text-xs font-medium text-sky-200 transition hover:bg-sky-500/25 cursor-pointer"
    >
      {copied ? "Copied tokbench.app link ✓" : "Share tokbench.app/run link"}
    </button>
  );
}
