import { Link } from '@inertiajs/react';

interface Snapshot {
    /** Jobs waiting, by queue. */
    queueDepth: { indexing: number; ondemand: number; default: number };
    /** Library versions by where their run stands. */
    runs: { queued: number; indexing: number; error: number };
    /** How long the oldest job ready to run has waited. */
    oldestQueuedSeconds: number;
    /** Workflow runs whose wake-up or lease is over 15 minutes past, or running without a lease. */
    overdueRuns: number;
    /**
     * 50, those not `retried` first, then the newest, each with its reason shortened to one line
     * without paths; `retried` for an on-demand library's first run, which its next lookup tries
     * again.
     */
    failedLast24h: { slug: string; version: string; reason: string; retried: boolean }[];
    /** GitHub API calls left this hour; null when GitHub has not answered this hour. */
    githubRemaining: number | null;
    /** `lexical` while queries are answered from full text alone, for `shedSeconds`. */
    shed: 'normal' | 'lexical';
    shedSeconds: number;
    pendingReviews: number;
    /** Libraries the last daily trust recompute could not score. */
    trustFailures: number;
    /** `/ready`'s checks degraded or failing, the embedder's aside. */
    degradedChecks: string[];
}

const count = new Intl.NumberFormat('en');

function age(seconds: number): string {
    if (seconds < 60) {
        return `${seconds} s`;
    }
    const minutes = Math.floor(seconds / 60);
    return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

function Figures({ label, figures }: { label: string; figures: [string, string][] }) {
    return (
        <section aria-label={label} className="flex flex-col gap-3">
            <h2 className="font-serif text-3xl">{label}</h2>
            <dl className="grid grid-cols-[max-content_1fr] gap-x-6 gap-y-1 text-sm">
                {figures.map(([name, value]) => (
                    <div key={name} className="contents">
                        <dt className="text-muted">{name}</dt>
                        <dd className="tabular-nums">{value}</dd>
                    </div>
                ))}
            </dl>
        </section>
    );
}

export default function Status({ snapshot }: { snapshot: Snapshot }) {
    const { queueDepth, runs } = snapshot;

    return (
        <div className="flex flex-col gap-12">
            <header className="flex flex-wrap items-baseline justify-between gap-x-6 gap-y-2">
                <h1 className="font-serif text-5xl leading-tight">Status</h1>
                <Link href="/admin/queue" className="text-sm">
                    Moderation queue
                </Link>
            </header>

            <Figures
                label="Queues"
                figures={[
                    ['Indexing', count.format(queueDepth.indexing)],
                    ['On demand', count.format(queueDepth.ondemand)],
                    ['Default', count.format(queueDepth.default)],
                    ['Oldest queued', age(snapshot.oldestQueuedSeconds)],
                    ['Waiting for review', count.format(snapshot.pendingReviews)],
                ]}
            />
            <Figures
                label="Runs"
                figures={[
                    ['Queued', count.format(runs.queued)],
                    ['Indexing', count.format(runs.indexing)],
                    ['Failed', count.format(runs.error)],
                    ['Overdue by 15 min', count.format(snapshot.overdueRuns)],
                    ['Trust scores not recomputed', count.format(snapshot.trustFailures)],
                ]}
            />
            <Figures
                label="Load"
                figures={[
                    [
                        'GitHub calls left',
                        snapshot.githubRemaining === null ? 'Unknown' : count.format(snapshot.githubRemaining),
                    ],
                    [
                        'Search',
                        snapshot.shed === 'lexical' ? `Keywords only, for ${age(snapshot.shedSeconds)}` : 'Normal',
                    ],
                    [
                        'Readiness',
                        snapshot.degradedChecks.length === 0
                            ? 'Ready'
                            : `Degraded or failing: ${snapshot.degradedChecks.join(', ')}`,
                    ],
                ]}
            />

            <section aria-labelledby="failed" className="flex flex-col gap-3">
                <h2 id="failed" className="font-serif text-3xl">
                    Failed in the last 24 hours
                </h2>
                {snapshot.failedLast24h.length === 0 ? (
                    <p className="text-muted">No run failed.</p>
                ) : (
                    <ul className="flex flex-col divide-y divide-line text-sm">
                        {snapshot.failedLast24h.map((failed) => (
                            <li key={`${failed.slug} ${failed.version}`} className="flex flex-col py-2">
                                <Link href={`/libraries${failed.slug}`}>
                                    <code className="break-all">{failed.slug}</code> {failed.version}
                                </Link>
                                <span className="break-words text-muted">
                                    {failed.reason}
                                    {failed.retried && '. Its next lookup tries it again.'}
                                </span>
                            </li>
                        ))}
                    </ul>
                )}
            </section>
        </div>
    );
}
