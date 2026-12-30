import { kernelUrl, loadRecordBoard } from "@/lib/records";

const ROW_HEAD =
  "sticky left-0 z-10 w-[124px] min-w-[124px] bg-ink pr-3 text-left sm:w-[228px] sm:min-w-[228px]";

export async function RecordBoard() {
  const { problems, chips, repoUrl } = await loadRecordBoard();

  return (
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
                const title = record
                  ? [
                      record.kernel,
                      record.baseline_ms
                        ? `${(record.baseline_ms / record.ms).toFixed(1)}× vs baseline (${record.baseline_ms.toFixed(2)} ms)`
                        : null,
                      record.verification === "lab_verified"
                        ? "Lab verified"
                        : record.verification === "self_reported"
                          ? "Self-reported PR benchmark"
                          : null,
                    ]
                      .filter(Boolean)
                      .join(" · ")
                  : undefined;
                return (
                  <td key={problem.id} className="cell">
                    {record ? (
                      <a
                        href={kernelUrl(problem.id, record.kernel, repoUrl)}
                        title={title}
                        className="bg-white leading-[1.2] text-ink hover:bg-flag"
                      >
                        <span className="text-[21px] font-extrabold tracking-[-0.02em]">
                          {record.ms.toFixed(2)} ms
                        </span>
                        <span className="text-[15px]">{record.holder}</span>
                      </a>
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
  );
}
