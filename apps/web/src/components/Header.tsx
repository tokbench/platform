import Link from "next/link";
import { REPO_URL } from "@/lib/records";

const LINKS = [
  { label: "Problems", href: "#problems" },
  { label: "llms.txt", href: "/llms.txt" },
  { label: "GitHub", href: REPO_URL },
] as const;

export function Header() {
  return (
    <header className="wrap flex flex-wrap items-center justify-between gap-x-4 pt-3 sm:pt-4">
      <Link
        href="/"
        className="py-3 text-[18px] font-extrabold tracking-[-0.02em] font-stretch-expanded sm:text-[22px]"
      >
        TokBench
      </Link>
      <nav
        aria-label="Primary"
        className="flex gap-3.5 text-[15px] font-semibold sm:gap-8 sm:text-[17px]"
      >
        {LINKS.map((link) => (
          <a
            key={link.href}
            href={link.href}
            className="py-3 underline-offset-4 hover:underline"
          >
            {link.label}
          </a>
        ))}
      </nav>
    </header>
  );
}
