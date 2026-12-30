"use client";

import { useEffect, useRef, useState } from "react";

const PROMPT =
  "Read https://tokbench.app/llms.txt and solve a problem for my CPU.";

type CopyState = "idle" | "copied" | "selected";

const LABEL: Record<CopyState, string> = {
  idle: "Copy prompt",
  copied: "Copied",
  selected: "Text selected",
};

export function CopyPrompt() {
  const [state, setState] = useState<CopyState>("idle");
  const promptRef = useRef<HTMLParagraphElement>(null);
  const timer = useRef<number | undefined>(undefined);

  useEffect(() => () => window.clearTimeout(timer.current), []);

  const copy = async () => {
    let next: CopyState = "copied";
    try {
      await navigator.clipboard.writeText(PROMPT);
    } catch {
      // Clipboard access can be blocked. Select the text so it can be copied by hand.
      if (promptRef.current) {
        window.getSelection()?.selectAllChildren(promptRef.current);
      }
      next = "selected";
    }
    setState(next);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setState("idle"), 2500);
  };

  return (
    <div className="flex flex-col bg-white sm:flex-row">
      <p
        ref={promptRef}
        className="flex-1 px-5 py-5 text-[18px] font-semibold leading-[1.4] [overflow-wrap:anywhere] sm:px-6 sm:text-[19px]"
      >
        {PROMPT}
      </p>
      <button
        type="button"
        onClick={copy}
        className="min-h-14 shrink-0 cursor-pointer bg-ink px-6 text-[19px] font-bold text-white hover:bg-[#333] focus-visible:-outline-offset-6 focus-visible:outline-white sm:w-[190px]"
      >
        <span aria-live="polite">{LABEL[state]}</span>
      </button>
    </div>
  );
}
