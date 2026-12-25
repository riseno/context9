import { Link } from '@inertiajs/react';
import type { ReactNode } from 'react';

interface Props {
    /** Calls a minute to each route, per client network without a key and per key with one. */
    limits: { anonymous: number; keyed: number };
}

function Section({ id, title, children }: { id: string; title: string; children: ReactNode }) {
    return (
        <section aria-labelledby={id} className="flex flex-col gap-3">
            <h2 id={id} className="font-serif text-2xl">
                {title}
            </h2>
            {children}
        </section>
    );
}

export default function About({ limits }: Props) {
    return (
        <article className="flex max-w-[68ch] flex-col gap-10">
            <h1 className="font-serif text-5xl leading-tight">About context9</h1>

            <Section id="what" title="What it is">
                <p>
                    context9 is a documentation server for coding agents. It reads the docs of open-source libraries
                    from their repositories, one version at a time, and answers two MCP tools at <code>/mcp</code>:{' '}
                    <code>resolve-library-id</code> finds a library from its name, and <code>query-docs</code> returns
                    the passages and code of its documentation that answer a question. The same answers are served over
                    HTTP.
                </p>
            </Section>

            <Section id="sources" title="What it indexes">
                <p>
                    Only public repositories under an OSI-approved open-source licence. What an agent reads is the
                    project&apos;s own documentation, as its repository has it. If you own a project and want it
                    removed, read the <Link href="/takedown">takedown policy</Link>.
                </p>
            </Section>

            <Section id="free" title="Free, and open source">
                <p>
                    Reading is free and stays free: there is no paid tier, and a key unlocks no feature. context9 itself
                    is open source under the MIT licence, so you can run your own.
                </p>
            </Section>

            <Section id="limits" title="How limits work">
                <p>
                    Calls are counted per minute and per route. Without a key they count against your network (an IPv4
                    address, or an IPv6 /48), which may make {limits.anonymous} a minute; with a key they count against
                    the key, which may make {limits.keyed}. Every answer says how many are left in its{' '}
                    <code>X-RateLimit-Remaining</code> header, and past the limit the answer is <code>429</code> with a{' '}
                    <code>Retry-After</code>.
                </p>
                <p>
                    A library nobody has indexed yet is fetched when an agent first asks for it. Those lookups are
                    counted by the hour, and everyone together has an hourly and a daily ceiling that no number of keys
                    lifts.
                </p>
            </Section>

            <Section id="login" title="Logging in is optional">
                <p>
                    You never need an account to read. Log in with GitHub only to make an API key or to submit or report
                    a library. We keep your GitHub id, your login and the date your GitHub account was made (a key needs
                    an account 30 days old), and nothing else: no email address, no name, no token. You can delete your
                    account, and its keys with it, from the account page at any time.
                </p>
            </Section>
        </article>
    );
}
