import { Link } from '@inertiajs/react';
import { useState } from 'react';

import InstallSnippet from '../components/InstallSnippet';
import Search from '../components/Search';

interface Client {
    name: string;
    hint: string;
    config: string;
    /** The same configuration, sending a key. */
    keyed: string;
}

interface Props {
    stats: { libraries: number; snippets: number };
    clients: Client[];
}

const count = new Intl.NumberFormat('en');

export default function Home({ stats, clients }: Props) {
    const [withKey, setWithKey] = useState(false);

    return (
        <div className="flex flex-col gap-20">
            <section className="flex flex-col gap-8">
                <div className="flex flex-col gap-5">
                    <h1 className="font-serif text-5xl leading-[1.05] text-balance sm:text-6xl">
                        Up-to-date library docs for coding agents.
                    </h1>
                    <p className="max-w-[62ch] text-lg text-muted">
                        context9 indexes the documentation of open-source libraries, version by version, and serves it
                        to coding agents over MCP. Your agent looks a library up, then reads the part of its docs that
                        answers the question in front of it.
                    </p>
                </div>
                <Search />
                <p className="text-sm text-muted">
                    <span className="text-ink tabular-nums">{count.format(stats.libraries)}</span> libraries and{' '}
                    <span className="text-ink tabular-nums">{count.format(stats.snippets)}</span> snippets indexed.
                </p>
            </section>

            <section aria-labelledby="connect" className="flex flex-col gap-8">
                <div className="flex flex-col gap-3">
                    <h2 id="connect" className="font-serif text-3xl">
                        Connect your agent
                    </h2>
                    <p className="max-w-[62ch] text-muted">
                        Reading needs no key and no account. A free API key raises your limits; see{' '}
                        <Link href="/about#limits">how limits work</Link>.
                    </p>
                    <label className="flex items-center gap-2 self-start text-sm">
                        <input
                            type="checkbox"
                            checked={withKey}
                            onChange={(event) => setWithKey(event.target.checked)}
                            className="size-4"
                        />
                        Send an API key
                    </label>
                    {withKey && (
                        <p className="text-sm text-muted">
                            Replace <code>ctx9sk-…</code> with a key from <Link href="/account">your account</Link>.
                        </p>
                    )}
                </div>
                <div className="flex flex-col gap-10">
                    {clients.map((client) => (
                        <InstallSnippet
                            key={client.name}
                            name={client.name}
                            hint={client.hint}
                            config={withKey ? client.keyed : client.config}
                        />
                    ))}
                </div>
            </section>
        </div>
    );
}
