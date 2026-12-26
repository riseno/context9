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
}

const usd = new Intl.NumberFormat('en-US', { style: 'currency', currency: 'USD' });
const month = new Intl.DateTimeFormat('en-US', { month: 'long', year: 'numeric', timeZone: 'UTC' });

function Line({ name, amount, detail }: { name: string; amount: number; detail?: string }) {
    return (
        <div className="flex flex-col gap-1 border-b border-line py-3">
            <div className="flex justify-between gap-4">
                <dt>{name}</dt>
                <dd className="tabular-nums">{usd.format(amount)}</dd>
            </div>
            {detail && <dd className="text-sm text-muted">{detail}</dd>}
        </div>
    );
}

export default function Funding({ ledger, total, gap }: Props) {
    return (
        <article className="flex max-w-[68ch] flex-col gap-10">
            <div className="flex flex-col gap-3">
                <h1 className="font-serif text-5xl leading-tight">Funding</h1>
                <p>
                    What running context9 costs a month and what covers it, in US dollars, for{' '}
                    {month.format(new Date(`${ledger.updated}-01T00:00:00Z`))}.
                </p>
            </div>

            <section aria-labelledby="cost" className="flex flex-col gap-3">
                <h2 id="cost" className="font-serif text-2xl">
                    Monthly cost
                </h2>
                <dl>
                    {ledger.monthlyCost.map((line) => (
                        <Line key={line.item} name={line.item} amount={line.usd} detail={line.basis} />
                    ))}
                    <Line name="Total" amount={total} />
                    <Line name="Funding received" amount={ledger.receivedMonthlyUsd} />
                    <Line name="Gap" amount={gap} />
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
                            amount={option.monthlyUsd}
                            detail={option.note}
                        />
                    ))}
                </dl>
            </section>
        </article>
    );
}
