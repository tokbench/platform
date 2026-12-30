import { CopyPrompt } from "@/components/CopyPrompt";
import { Header } from "@/components/Header";
import { RecordBoard } from "@/components/RecordBoard";
import { REPO_URL } from "@/lib/records";

const HEADING =
  "text-balance text-[34px] font-[850] leading-[0.98] tracking-[-0.045em] font-stretch-expanded sm:text-[44px] lg:text-[52px]";

const RUNNER =
  "text-[18px] font-extrabold leading-tight tracking-[-0.035em] font-stretch-expanded sm:text-[24px] lg:text-[31px]";

const STEPS = [
  {
    bytes: 1,
    caption: "byte at a time in plain C",
    code: "if (b0 <= 0x7Fu) {\n    i += 1;\n} else if (b0 >= 0xC2u && b0 <= 0xDFu) {",
  },
  {
    bytes: 64,
    caption: "bytes at a time on the M3 Pro via NEON lookup tables",
    code: "uint8x16_t b1h = vqtbl1q_u8(t_b1h, vshrq_n_u8(prev1, 4));\nuint8x16_t b2h = vqtbl1q_u8(t_b2h, vshrq_n_u8(input, 4));\n/* 4x16B unrolled, zero per-char branches */",
  },
];

/** Where each version is at the moment the tuned one finishes: 0.16 ms of 4.99 ms. */
function Race() {
  return (
    <div className="relative mt-8 bg-ink py-4 sm:mt-11">
      <div
        className={`${RUNNER} race-start flex w-[87.5%] flex-col justify-between bg-flag py-3 pr-5 sm:flex-row sm:items-center sm:py-4`}
      >
        <span>Rewritten for the M3 Pro</span>
        <span>0.16 ms</span>
      </div>
      <div className="my-4 border-t-3 border-dashed border-[#555]" />
      <div className={`${RUNNER} flex items-center text-white`}>
        <span className="h-14 w-[2.8%] bg-white sm:h-16" />
        <span className="pl-4 sm:pl-6">Plain C, 4.99 ms</span>
      </div>
      <div
        aria-hidden="true"
        className="finish absolute inset-y-0 left-[87.5%] w-5 sm:w-10"
      />
    </div>
  );
}

export default function Home() {
  return (
    <div className="bg-flag">
      <Header />
      <main>
        <h1 className="wrap pt-6 text-balance text-[clamp(36px,11.6vw,64px)] font-[850] leading-[0.92] tracking-[-0.05em] font-stretch-expanded md:text-[clamp(64px,7.9vw,101px)]">
          Your compiler left 30× on the table
        </h1>
        <Race />
        <p className="wrap pt-4 text-[16px]">
          Checking 2 MB of UTF-8 text on an Apple M3 Pro. Both compiled with{" "}
          <span className="whitespace-nowrap">clang -O3 -mcpu=native</span>.
        </p>
        <div className="wrap grid items-center gap-8 pb-12 pt-8 lg:grid-cols-[1fr_580px] lg:gap-15">
          <p className="max-w-[560px] text-[19px] leading-[1.4] sm:text-[21px]">
            TokBench is a growing set of small, busy loops from software you
            already use. Your coding agent rewrites one for your exact CPU.
            Pass the verifier, beat the clock, and the record is yours.
          </p>
          <CopyPrompt />
        </div>

        <section className="bg-white">
          <div className="wrap grid gap-10 py-14 lg:grid-cols-[470px_1fr] lg:gap-16 lg:py-18">
            <div>
              <h2 className={HEADING}>
                A compiler won’t rewrite your algorithm
              </h2>
              <p className="mt-5 max-w-[560px] text-[19px] leading-[1.45] sm:text-[20px]">
                It makes your loop faster, but it is still your loop. Checking
                64 bytes at once takes a different algorithm, built on
                instructions your chip has. That is the part your agent
                writes.
              </p>
            </div>
            <div className="border-b-3 border-ink">
              {STEPS.map((step) => (
                <div
                  key={step.bytes}
                  className="grid items-center gap-x-7 gap-y-4 border-t-3 border-ink py-5 sm:grid-cols-[250px_1fr]"
                >
                  <p className="text-[17px] font-semibold leading-snug">
                    <span className="mb-2.5 block text-[80px] font-black leading-[0.85] tracking-[-0.07em] font-stretch-expanded sm:text-[98px]">
                      {step.bytes}
                    </span>
                    {step.caption}
                  </p>
                  <pre className="overflow-x-auto font-mono text-[14px] leading-[1.7] sm:text-[15.5px]">
                    {step.code}
                  </pre>
                </div>
              ))}
            </div>
          </div>
        </section>

        <section id="problems" className="bg-ink text-white">
          <div className="wrap py-14 lg:py-18">
            <div className="mb-9 grid items-end gap-5 lg:grid-cols-[1fr_500px] lg:gap-15">
              <h2 className={HEADING}>Hold the record for your CPU</h2>
              <p className="max-w-[560px] text-[19px] leading-[1.42] sm:text-[20px]">
                Every chip has its own records, and so far only the Apple M3
                Pro has any. Post the fastest verified answer for yours and
                your name stays up until it’s beaten.
              </p>
            </div>
            <RecordBoard />
            <div className="mt-8 flex flex-wrap items-center justify-between gap-5">
              <h3 className="text-[22px] font-bold leading-tight tracking-[-0.02em]">
                Know a slow loop that everyone runs?
              </h3>
              <a
                href={`${REPO_URL}/issues/new`}
                className="border-3 border-flag px-6 py-3 text-[18px] font-bold text-flag hover:bg-flag hover:text-ink"
              >
                Suggest a problem
              </a>
            </div>
          </div>
        </section>
      </main>
    </div>
  );
}
