import {
  formatMs,
  kernelUrl,
  loadRecordBoard,
  summarizeContributors,
} from "@/lib/records";

const ROW_HEAD =
  "sticky left-0 z-20 w-[124px] min-w-[124px] bg-ink pr-3 text-left sm:w-[228px] sm:min-w-[228px]";

export async function RecordBoard() {
  const { problems, chips, repoUrl } = await loadRecordBoard();
  const contributors = summarizeContributors(chips);

  return (
    <div>
      <div
        role="region"
        aria-label="Records by chip and problem"
        tabIndex={0}
        className="-mr-5 overflow-x-auto pr-5 sm:mr-0 sm:pr-0"
      >
        <table className="w-full border-separate border-spacing-x-0 border-spacing-y-1.5">
          <thead>
            <tr>
              <td className={ROW_HEAD} />
              {problems.map((problem) => (
                <th
                  key={problem.id}
                  scope="col"
                  className="whitespace-nowrap pb-1 pl-5 text-left text-[16px] font-semibold"
                >
                  {problem.label}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            <tr>
              <th
                scope="row"
                className={`${ROW_HEAD} text-[20px] font-extrabold tracking-[-0.04em] text-flag font-stretch-expanded sm:text-[27px]`}
              >
                Your CPU
              </th>
              {problems.map((problem) => (
                <td key={problem.id} className="cell">
                  <div className="whitespace-nowrap bg-flag text-[20px] font-extrabold tracking-[-0.02em] text-ink">
                    Your name
                  </div>
                </td>
              ))}
            </tr>
            {chips.map((chip) => (
              <tr key={chip.name}>
                <th
                  scope="row"
                  className={`${ROW_HEAD} text-[16px] font-bold leading-tight tracking-[-0.02em] sm:text-[19px]`}
                >
                  {chip.name}
                </th>
                {problems.map((problem) => {
                  const record = chip.records[problem.id];
                  const kernelTitle = record
                    ? [
                        record.kernel,
                        record.baseline_ms
                          ? `${(record.baseline_ms / record.ms).toFixed(1)}× vs baseline (${formatMs(record.baseline_ms)})`
                          : null,
                        record.model ? `Model: ${record.model}` : null,
                        record.pr_number ? `PR #${record.pr_number}` : null,
                        record.verification === "lab_verified"
                          ? "Lab verified"
                          : record.verification === "self_reported"
                            ? "Self-reported PR benchmark"
                            : null,
                      ]
                        .filter(Boolean)
                        .join(" · ")
                    : undefined;
                  const profileTitle = record?.github
                    ? [
                        record.github.name
                          ? `${record.github.name} (@${record.github.login})`
                          : `@${record.github.login}`,
                        "View GitHub profile",
                      ].join(" · ")
                    : undefined;

                  return (
                    <td key={problem.id} className="cell">
                      {record ? (
                        <div className="relative bg-white leading-[1.2] text-ink transition-colors hover:bg-flag">
                          <a
                            href={kernelUrl(problem.id, record.kernel, repoUrl)}
                            target="_blank"
                            rel="noopener noreferrer"
                            title={kernelTitle}
                            className="after:absolute after:inset-0 focus-visible:outline-offset-[-3px]"
                          >
                            <span className="block text-[21px] font-extrabold tracking-[-0.02em]">
                              {formatMs(record.ms)}
                            </span>
                          </a>
                          {record.github ? (
                            <a
                              href={record.github.profile_url}
                              target="_blank"
                              rel="noopener noreferrer"
                              title={profileTitle}
                              aria-label={`GitHub profile of @${record.github.login}`}
                              className="relative z-10 mt-1 inline-flex w-fit max-w-full items-center gap-1.5 text-[14px] font-semibold text-ink/85 underline-offset-2 hover:text-ink hover:underline"
                            >
                              {/* eslint-disable-next-line @next/next/no-img-element */}
                              <img
                                src={record.github.avatar_url}
                                alt=""
                                width={16}
                                height={16}
                                loading="lazy"
                                decoding="async"
                                referrerPolicy="no-referrer"
                                className="size-4 shrink-0 rounded-full border border-ink/25 bg-ink/10 object-cover"
                              />
                              <span className="truncate">
                                @{record.github.login}
                              </span>
                            </a>
                          ) : (
                            <span className="mt-1 truncate text-[14px]">
                              {record.holder}
                            </span>
                          )}
                        </div>
                      ) : (
                        <div className="border-2 border-[#6b6b6b] text-[17px] text-[#cfcfcf]">
                          Open
                        </div>
                      )}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>

      {contributors.length > 0 && (
        <div
          aria-label="Current record holders"
          className="mt-6 flex flex-wrap items-center gap-2.5 border-t border-[#2b2b2b] pt-5"
        >
          <span className="mr-1 text-[13px] font-bold uppercase tracking-[0.08em] text-[#9a9a9a]">
            Record holders
          </span>
          {contributors.map((c) => (
            <a
              key={c.login}
              href={c.profile_url}
              target="_blank"
              rel="noopener noreferrer"
              title={
                c.name
                  ? `${c.name} (@${c.login}) · ${c.recordCount} record${c.recordCount === 1 ? "" : "s"}`
                  : `@${c.login} · ${c.recordCount} record${c.recordCount === 1 ? "" : "s"}`
              }
              className="group inline-flex items-center gap-2 border-2 border-[#3a3a3a] bg-[#1a1a1a] px-3 py-1.5 text-[14px] font-bold text-white transition-colors hover:border-flag hover:bg-flag hover:text-ink"
            >
              {/* eslint-disable-next-line @next/next/no-img-element */}
              <img
                src={c.avatar_url}
                alt=""
                width={20}
                height={20}
                loading="lazy"
                decoding="async"
                referrerPolicy="no-referrer"
                className="size-5 shrink-0 rounded-full border border-white/20 bg-white/10 object-cover group-hover:border-ink/30"
              />
              <span>@{c.login}</span>
              <span className="font-mono text-[12px] font-bold text-flag group-hover:text-ink">
                {c.recordCount}
              </span>
            </a>
          ))}
        </div>
      )}
    </div>
  );
}
