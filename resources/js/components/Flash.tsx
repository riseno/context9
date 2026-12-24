import { usePage } from '@inertiajs/react';

/** The notice a redirect left for this page. The region stays mounted so a new notice is announced. */
export default function Flash() {
    const { status } = usePage().flash;

    return (
        <div role="status">
            {status && <p className="rounded-md border border-line bg-surface px-4 py-3 text-sm text-ink">{status}</p>}
        </div>
    );
}
