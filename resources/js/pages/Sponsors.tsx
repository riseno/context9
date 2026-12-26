interface Props {
    /** `funding/sponsors.json`, each entry with only what its tier shows. */
    sponsors: { name: string; tier: number; url: string | null; logo: string | null }[];
    tiers: { usd: number; name: string; gets: string }[];
    rule: string;
}

function Sponsor({ name, url, logo }: Props['sponsors'][number]) {
    const content = (
        <>
            {logo && <img src={logo} alt="" className="h-8 w-auto" />}
            {name}
        </>
    );

    return url ? (
        <a href={url} rel="sponsored noopener" className="flex items-center gap-3">
            {content}
        </a>
    ) : (
        <span className="flex items-center gap-3">{content}</span>
    );
}

export default function Sponsors({ sponsors, tiers, rule }: Props) {
    return (
        <article className="flex max-w-[68ch] flex-col gap-10">
            <div className="flex flex-col gap-3">
                <h1 className="font-serif text-5xl leading-tight">Sponsors</h1>
                <p>{rule}</p>
            </div>

            <section aria-labelledby="current" className="flex flex-col gap-3">
                <h2 id="current" className="font-serif text-2xl">
                    Current sponsors
                </h2>
                {sponsors.length === 0 ? (
                    <p>No sponsors are listed yet.</p>
                ) : (
                    <ul className="flex flex-col gap-3">
                        {sponsors.map((sponsor) => (
                            <li key={sponsor.name}>
                                <Sponsor {...sponsor} />
                            </li>
                        ))}
                    </ul>
                )}
            </section>

            <section aria-labelledby="tiers" className="flex flex-col gap-3">
                <h2 id="tiers" className="font-serif text-2xl">
                    Monthly tiers
                </h2>
                <dl>
                    {tiers.map((tier) => (
                        <div key={tier.usd} className="flex flex-col gap-1 border-b border-line py-3">
                            <dt>
                                ${tier.usd} · {tier.name}
                            </dt>
                            <dd className="text-sm text-muted">{tier.gets}</dd>
                        </div>
                    ))}
                </dl>
            </section>
        </article>
    );
}
