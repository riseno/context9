import { Form, Link } from '@inertiajs/react';

interface Pending {
    id: number;
    repoUrl: string;
    libraryId: string;
    /** Null once the submitter's account is deleted. */
    submitter: string | null;
    /** What GitHub said when the repository was checked; null off GitHub. */
    stars: number | null;
    license: string | null;
    flags: number;
    createdAt: string;
}

type ReportReason = 'abuse' | 'licence' | 'private' | 'injection' | 'other';

interface Report {
    id: number;
    libraryId: string;
    reason: ReportReason;
    text: string | null;
    flags: number;
    createdAt: string;
}

type Origin = 'operator' | 'on_demand';
type State = 'queued' | 'active' | 'disallowed' | 'redirect';

interface Added {
    libraryId: string;
    title: string;
    origin: Origin;
    state: State;
    flags: number;
    createdAt: string;
}

interface Props {
    /** Oldest first. */
    pending: Pending[];
    /** Newest first. */
    reports: Report[];
    /** The libraries added last, newest first. */
    recent: Added[];
}

const REASONS: Record<ReportReason, string> = {
    abuse: 'Abuse',
    licence: 'Licence',
    private: 'Private',
    injection: 'Tells agents to act',
    other: 'Other',
};

const ORIGINS: Record<Origin, string> = {
    operator: 'by an operator',
    on_demand: 'on demand',
};

const STATES: Record<State, string> = {
    queued: 'Queued',
    active: 'Served',
    disallowed: 'Disallowed',
    redirect: 'Moved',
};

const field = 'rounded-md border border-muted bg-page px-3 py-2';
const moment = new Intl.DateTimeFormat('en', { dateStyle: 'medium', timeStyle: 'short' });

function when(timestamp: string): string {
    return moment.format(new Date(timestamp));
}

function flagged(flags: number): string {
    return flags === 1 ? '1 flag' : `${flags} flags`;
}

/** One operator action: a form with the reason it is kept with, behind its name. */
function Action({
    action,
    label,
    hint,
    takedown,
}: {
    action: string;
    label: string;
    hint?: string;
    /** The library ID a takedown names, which also asks who requested it. */
    takedown?: string;
}) {
    return (
        <details className="text-sm">
            <summary className="cursor-pointer underline hover:text-accent">{label}</summary>
            <Form action={action} method="post" className="mt-2 flex flex-col gap-2">
                {({ errors, processing }) => (
                    <>
                        <label className="flex flex-col gap-1">
                            Reason
                            <textarea name="reason" required maxLength={500} rows={2} className={field} />
                        </label>
                        {hint && <p className="text-muted">{hint}</p>}
                        {errors.reason && <p role="alert">{errors.reason}</p>}
                        {takedown && (
                            <>
                                <input type="hidden" name="libraryId" value={takedown} />
                                <label className="flex flex-col gap-1">
                                    Requested by: an issue&apos;s URL, a report
                                    <input name="requestedBy" required maxLength={500} className={field} />
                                </label>
                                {errors.requestedBy && <p role="alert">{errors.requestedBy}</p>}
                            </>
                        )}
                        <button
                            type="submit"
                            disabled={processing}
                            className="self-start rounded-md border border-ink px-3 py-1.5 font-medium hover:bg-surface"
                        >
                            {label}
                        </button>
                    </>
                )}
            </Form>
        </details>
    );
}

function LibraryActions({ libraryId }: { libraryId: string }) {
    return (
        <div className="flex flex-wrap gap-x-6 gap-y-2">
            <Action
                action={`/admin/libraries${libraryId}/disallowance`}
                label="Disallow"
                hint="Agents and the library's page show this reason, with anything that looks like a path shortened to …"
            />
            <Action action="/admin/takedowns" label="Take down" takedown={libraryId} />
        </div>
    );
}

function Library({ id }: { id: string }) {
    return (
        <Link href={`/libraries${id}`}>
            <code className="break-all">{id}</code>
        </Link>
    );
}

export default function Queue({ pending, reports, recent }: Props) {
    return (
        <div className="flex flex-col gap-12">
            <header className="flex flex-wrap items-baseline justify-between gap-x-6 gap-y-2">
                <h1 className="font-serif text-5xl leading-tight">Moderation queue</h1>
                <Link href="/admin/status" className="text-sm">
                    Server status
                </Link>
            </header>

            <section aria-labelledby="pending" className="flex flex-col gap-3">
                <h2 id="pending" className="font-serif text-3xl">
                    Waiting for review
                </h2>
                {pending.length === 0 ? (
                    <p className="text-muted">No submission is waiting.</p>
                ) : (
                    <ol className="flex flex-col divide-y divide-line">
                        {pending.map((submission) => (
                            <li key={submission.id} className="flex flex-col gap-2 py-4">
                                <div className="flex flex-wrap items-baseline justify-between gap-x-4">
                                    <code className="break-all">{submission.libraryId}</code>
                                    <span className="text-sm text-muted">{when(submission.createdAt)}</span>
                                </div>
                                <p className="text-sm break-all">
                                    {submission.repoUrl.startsWith('https://') ? (
                                        <a href={submission.repoUrl}>{submission.repoUrl}</a>
                                    ) : (
                                        submission.repoUrl
                                    )}
                                </p>
                                <p className="text-sm text-muted">
                                    {submission.stars === null ? 'Stars unknown' : `${submission.stars} stars`} ·{' '}
                                    {submission.license ?? 'No licence named'} · {flagged(submission.flags)} ·{' '}
                                    {submission.submitter ? `by ${submission.submitter}` : 'by a deleted account'}
                                </p>
                                <div className="flex flex-wrap gap-x-6 gap-y-2">
                                    <Action action={`/admin/submissions/${submission.id}/approval`} label="Approve" />
                                    <Action action={`/admin/submissions/${submission.id}/rejection`} label="Reject" />
                                </div>
                            </li>
                        ))}
                    </ol>
                )}
            </section>

            <section aria-labelledby="reports" className="flex flex-col gap-3">
                <h2 id="reports" className="font-serif text-3xl">
                    Reports
                </h2>
                {reports.length === 0 ? (
                    <p className="text-muted">No reports.</p>
                ) : (
                    <ol className="flex flex-col divide-y divide-line">
                        {reports.map((report) => (
                            <li key={report.id} className="flex flex-col gap-2 py-4">
                                <div className="flex flex-wrap items-baseline justify-between gap-x-4">
                                    <Library id={report.libraryId} />
                                    <span className="text-sm text-muted">{when(report.createdAt)}</span>
                                </div>
                                <p className="text-sm text-muted">
                                    {REASONS[report.reason]} · {flagged(report.flags)}
                                </p>
                                {report.text && (
                                    <p className="rounded-md border border-line bg-surface px-4 py-3 text-sm break-words whitespace-pre-wrap">
                                        {report.text}
                                    </p>
                                )}
                                <LibraryActions libraryId={report.libraryId} />
                            </li>
                        ))}
                    </ol>
                )}
            </section>

            <section aria-labelledby="recent" className="flex flex-col gap-3">
                <h2 id="recent" className="font-serif text-3xl">
                    Added last
                </h2>
                {recent.length === 0 ? (
                    <p className="text-muted">No libraries yet.</p>
                ) : (
                    <ol className="flex flex-col divide-y divide-line">
                        {recent.map((library) => (
                            <li key={library.libraryId} className="flex flex-col gap-2 py-4">
                                <div className="flex flex-wrap items-baseline justify-between gap-x-4">
                                    <span className="flex flex-wrap items-baseline gap-x-3">
                                        <span className="font-medium break-words">{library.title}</span>
                                        <Library id={library.libraryId} />
                                    </span>
                                    <span className="text-sm text-muted">{when(library.createdAt)}</span>
                                </div>
                                <p className="text-sm text-muted">
                                    {STATES[library.state]}, added {ORIGINS[library.origin]} · {flagged(library.flags)}
                                </p>
                                <LibraryActions libraryId={library.libraryId} />
                            </li>
                        ))}
                    </ol>
                )}
            </section>
        </div>
    );
}
