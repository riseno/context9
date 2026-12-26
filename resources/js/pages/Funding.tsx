interface Props {
    /** `funding/ledger.json`. */
    ledger: {
        /** `YYYY-MM`. */
        updated: string;
        monthlyCost: { item: string; usd: number; basis: string }[];
        receivedMonthlyUsd: number;
        libraryCap: number;
        capOptions: { libraryCap: number; monthlyUsd: number; note: string }[];
    };
    total: number;
    gap: number;
    /** Totals, up to an hour old. */
    usage: { libraries: number; queriesPerDay: number; librariesRequested: number };
}

const usd = new Intl.NumberFormat('en-US', { style: 'currency', currency: 'USD' });
const count = new Intl.NumberFormat('en-US');
const month = new Intl.DateTimeFormat('en-US', { month: 'long', year: 'numeric', timeZone: 'UTC' });

function Line({ name, amount, detail }: { name: string; amount: string; detail?: string }) {
    return (
        <div className="flex flex-col gap-1 border-b border-line py-3">
            <div className="flex justify-between gap-4">
                <dt>{name}</dt>
                <dd className="tabular-nums">{amount}</dd>
            </div>
            {detail && <dd className="text-sm text-muted">{detail}</dd>}
        </div>
    );
}

export default function Funding({ ledger, total, gap, usage }: Props) {
    return (
        <article className="flex max-w-[68ch] flex-col gap-10">
            <div className="flex flex-col gap-3">
                <h1 className="font-serif text-5xl leading-tight">Funding</h1>
                <p>
                    What running context9 costs a month and what covers it, in US dollars, for{' '}
                    {month.format(new Date(`${ledger.updated}-01T00:00:00Z`))}.
                </p>
            </div>

            <section aria-labelledby="usage" className="flex flex-col gap-3">
                <h2 id="usage" className="font-serif text-2xl">
                    Usage
                </h2>
                <dl>
                    <Line name="Libraries indexed" amount={count.format(usage.libraries)} />
                    <Line
                        name="Queries a day"
                        amount={count.format(usage.queriesPerDay)}
                        detail="Documentation queries answered, averaged over the last 7 complete days (UTC)."
                    />
                    <Line
                        name="Libraries requested"
                        amount={count.format(usage.librariesRequested)}
                        detail="Libraries an agent's lookup added or a user submitted."
                    />
                </dl>
            </section>

            <section aria-labelledby="cost" className="flex flex-col gap-3">
                <h2 id="cost" className="font-serif text-2xl">
                    Monthly cost
                </h2>
                <dl>
                    {ledger.monthlyCost.map((line) => (
                        <Line key={line.item} name={line.item} amount={usd.format(line.usd)} detail={line.basis} />
                    ))}
                    <Line name="Total" amount={usd.format(total)} />
                    <Line name="Funding received" amount={usd.format(ledger.receivedMonthlyUsd)} />
                    <Line name="Gap" amount={usd.format(gap)} />
                </dl>
            </section>

            <section aria-labelledby="cap" className="flex flex-col gap-3">
                <h2 id="cap" className="font-serif text-2xl">
                    Raising the library cap
                </h2>
                <p>
                    The library cap is {ledger.libraryCap}. These are the estimated monthly costs of today&apos;s plan,
                    of other caps and of roomier hosting.
                </p>
                <dl>
                    {ledger.capOptions.map((option) => (
                        <Line
                            key={option.note}
                            name={`${option.libraryCap} libraries`}
                            amount={usd.format(option.monthlyUsd)}
                            detail={option.note}
                        />
                    ))}
                </dl>
            </section>
        </article>
    );
}
