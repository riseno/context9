import { Link } from '@inertiajs/react';

import StatusPill, { type Status } from '../../components/StatusPill';
import TrustBadge, { type Reputation } from '../../components/TrustBadge';

interface Library {
    id: string;
    title: string;
    description: string;
    /** Null unless it is a public https URL. */
    repoUrl: string | null;
    license: string | null;
    stars: number | null;
    trust: number | null;
    reputation: Reputation;
    state: Status;
}

type VersionState = 'queued' | 'indexing' | 'finalized' | 'error';

interface Version {
    name: string;
    isDefault: boolean;
    snippets: number;
    state: VersionState;
    lastIndexedAt: string | null;
    /** 0 until a run first finalizes it. */
    generation: number;
}

type RunState = 'fetch' | 'embed' | 'finalized' | 'failed';

interface Run {
    state: RunState;
    /** One line, without paths or credentials. */
    lastError: string | null;
    startedAt: string;
}

interface Props {
    library: Library;
    versions: Version[];
    /** The default version's latest run. */
    run: Run | null;
    /** Where the context9 source documents an owner's `context9.json`. */
    help: { contextJson: string };
}

const VERSION_STATES: Record<VersionState, string> = {
    queued: 'Queued',
    indexing: 'Indexing',
    finalized: 'Indexed',
    error: 'Failed',
};

const RUN_STATES: Record<RunState, string> = {
    fetch: 'Fetching',
    embed: 'Embedding',
    finalized: 'Finished',
    failed: 'Failed',
};

const count = new Intl.NumberFormat('en');
const day = new Intl.DateTimeFormat('en', { dateStyle: 'medium' });
const moment = new Intl.DateTimeFormat('en', { dateStyle: 'medium', timeStyle: 'short' });

export default function Show({ library, versions, run, help }: Props) {
    return (
        <article className="flex flex-col gap-12">
            <header className="flex flex-col gap-4">
                <div className="flex flex-col gap-1">
                    <h1 className="font-serif text-5xl leading-tight break-words">{library.title}</h1>
                    <code className="text-sm break-all text-muted">{library.id}</code>
                </div>
                {library.description && <p className="max-w-[62ch] text-lg text-muted">{library.description}</p>}
                <div className="flex flex-wrap items-center gap-2">
                    <StatusPill status={library.state} />
                    <TrustBadge trust={library.trust} reputation={library.reputation} />
                </div>
                <dl className="grid grid-cols-[max-content_1fr] gap-x-6 gap-y-1 text-sm">
                    <dt className="text-muted">Repository</dt>
                    <dd className="break-all">
                        {library.repoUrl ? <a href={library.repoUrl}>{library.repoUrl}</a> : 'Not shown'}
                    </dd>
                    <dt className="text-muted">Licence</dt>
                    <dd>{library.license ?? 'Unknown'}</dd>
                    <dt className="text-muted">Stars</dt>
                    <dd className="tabular-nums">{library.stars === null ? 'Unknown' : count.format(library.stars)}</dd>
                </dl>
            </header>

            <section aria-labelledby="versions" className="flex flex-col gap-3">
                <h2 id="versions" className="font-serif text-3xl">
                    Versions
                </h2>
                {versions.length === 0 ? (
                    <p className="text-muted">No version is indexed yet.</p>
                ) : (
                    <div className="overflow-x-auto">
                        <table className="w-full text-left text-sm">
                            <thead className="text-muted">
                                <tr className="border-b border-line">
                                    <th scope="col" className="py-2 pr-6 font-normal">
                                        Version
                                    </th>
                                    <th scope="col" className="py-2 pr-6 text-right font-normal">
                                        Snippets
                                    </th>
                                    <th scope="col" className="py-2 pr-6 font-normal">
                                        State
                                    </th>
                                    <th scope="col" className="py-2 font-normal">
                                        Last indexed
                                    </th>
                                </tr>
                            </thead>
                            <tbody className="divide-y divide-line">
                                {versions.map((version) => (
                                    <tr key={version.name}>
                                        <th scope="row" className="py-2 pr-6 font-normal">
                                            <code>{version.name}</code>
                                            {version.isDefault && <span className="text-muted"> (default)</span>}
                                        </th>
                                        <td className="py-2 pr-6 text-right tabular-nums">
                                            {version.generation > 0 ? count.format(version.snippets) : '–'}
                                        </td>
                                        <td className="py-2 pr-6">{VERSION_STATES[version.state]}</td>
                                        <td className="py-2">
                                            {version.lastIndexedAt
                                                ? day.format(new Date(version.lastIndexedAt))
                                                : 'Never'}
                                        </td>
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                    </div>
                )}
            </section>

            <section aria-labelledby="run" className="flex flex-col gap-3">
                <h2 id="run" className="font-serif text-3xl">
                    Last run
                </h2>
                {run ? (
                    <>
                        <p>
                            {RUN_STATES[run.state]}, started {moment.format(new Date(run.startedAt))}.
                        </p>
                        {run.lastError && (
                            <p className="rounded-md border border-line bg-surface px-4 py-3 text-sm break-words">
                                {run.lastError}
                            </p>
                        )}
                    </>
                ) : (
                    <p className="text-muted">The default version has not been run yet.</p>
                )}
            </section>

            <section aria-labelledby="use" className="flex max-w-[68ch] flex-col gap-3">
                <h2 id="use" className="font-serif text-3xl">
                    Use it
                </h2>
                <p>
                    An agent finds this library as <code>{library.id}</code> with <code>resolve-library-id</code>, then
                    reads it with <code>query-docs</code>. Over HTTP,{' '}
                    <code className="break-all">
                        GET /api/v2/context?libraryId={library.id}&amp;query=…&amp;type=json
                    </code>{' '}
                    answers in JSON.
                </p>
            </section>

            <section aria-labelledby="wrong" className="flex max-w-[68ch] flex-col gap-3">
                <h2 id="wrong" className="font-serif text-3xl">
                    Something wrong?
                </h2>
                <p>
                    If you own the project, a <code>context9.json</code> at its root sets what is indexed and how, as{' '}
                    <code>{help.contextJson}</code> in the context9 source describes. To have it removed, see the{' '}
                    <Link href="/takedown">takedown policy</Link>.
                </p>
                <p>
                    Anything else, such as text that tells agents what to do:{' '}
                    <Link href={`/report?library=${encodeURIComponent(library.id)}`}>report this library</Link>.
                </p>
            </section>
        </article>
    );
}
