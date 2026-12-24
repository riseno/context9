/** Where a library stands, as `ondemand::status::Status` names it (a due retry is `failed`). */
export type Status = 'ready' | 'pending' | 'failed' | 'rejected';

const LABELS: Record<Status, string> = {
    ready: 'Served',
    pending: 'Indexing',
    failed: 'Failed',
    rejected: 'Not served',
};

/** The dot only repeats the label: served is solid, indexing is the accent, the rest are hollow. */
const DOTS: Record<Status, string> = {
    ready: 'bg-ink',
    pending: 'bg-accent',
    failed: 'border border-muted',
    rejected: 'border border-muted',
};

export default function StatusPill({ status }: { status: Status }) {
    return (
        <span className="inline-flex items-center gap-1.5 rounded-full border border-line px-2.5 py-0.5 text-xs">
            <span aria-hidden="true" className={`size-1.5 rounded-full ${DOTS[status]}`} />
            {LABELS[status]}
        </span>
    );
}
