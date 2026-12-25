import { Link } from '@inertiajs/react';

import Search from '../../components/Search';
import StatusPill, { type Status } from '../../components/StatusPill';
import TrustBadge, { type Reputation } from '../../components/TrustBadge';

interface Result {
    id: string;
    title: string;
    description: string;
    snippets: number;
    trust: number | null;
    reputation: Reputation;
    lastIndexedAt: string;
    status: Status;
}

interface Props {
    /** The search, trimmed; empty before one is made. */
    q: string;
    /** In the order `resolve-library-id` lists them, at most 50. */
    results: Result[];
}

const count = new Intl.NumberFormat('en');
const day = new Intl.DateTimeFormat('en', { dateStyle: 'medium' });

export default function Index({ q, results }: Props) {
    return (
        <div className="flex flex-col gap-10">
            <h1 className="font-serif text-5xl leading-tight">Libraries</h1>
            <Search defaultValue={q} />

            {q !== '' && results.length === 0 && (
                <p className="text-muted">
                    No library matches “{q}” yet. If it is an open-source project, <Link href="/submit">submit it</Link>
                    .
                </p>
            )}

            {results.length > 0 && (
                <ol aria-label={`Libraries matching “${q}”`} className="flex flex-col divide-y divide-line">
                    {results.map((result) => (
                        <li key={result.id} className="flex flex-col gap-2 py-5">
                            <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
                                <h2 className="text-lg font-medium">
                                    <Link href={`/libraries${result.id}`}>{result.title}</Link>
                                </h2>
                                <code className="text-sm break-all text-muted">{result.id}</code>
                            </div>
                            {result.description && <p className="text-muted">{result.description}</p>}
                            <div className="flex flex-wrap items-center gap-x-3 gap-y-2 text-sm text-muted">
                                <StatusPill status={result.status} />
                                <TrustBadge trust={result.trust} reputation={result.reputation} />
                                <span className="tabular-nums">{count.format(result.snippets)} snippets</span>
                                <span>Indexed {day.format(new Date(result.lastIndexedAt))}</span>
                            </div>
                        </li>
                    ))}
                </ol>
            )}
        </div>
    );
}
