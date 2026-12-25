import { Form, Link, usePage } from '@inertiajs/react';

interface Key {
    id: number;
    prefix: string;
    name: string | null;
    createdAt: string;
    lastUsedAt: string | null;
    revoked: boolean;
}

type SubmissionState = 'queued' | 'pending_review' | 'approved' | 'rejected' | 'indexed' | 'failed' | 'refused';

interface Submission {
    repoUrl: string;
    libraryId: string;
    state: SubmissionState;
    reason: string | null;
    createdAt: string;
}

interface Props {
    login: string;
    keys: Key[];
    /** The newest first, as their libraries stand now. */
    submissions: Submission[];
    canMakeKeys: boolean;
    /** When the GitHub account is 30 days old; null when GitHub did not say. */
    mayMakeKeysAt: string | null;
}

const SUBMISSION_STATES: Record<SubmissionState, string> = {
    queued: 'Queued',
    pending_review: 'Waiting for review',
    approved: 'Approved',
    rejected: 'Rejected',
    indexed: 'Indexed',
    failed: 'Failed',
    refused: 'Refused',
};

const input = 'rounded-md border border-muted bg-page px-3 py-2';

function date(timestamp: string): string {
    return new Date(timestamp).toLocaleString();
}

export default function Account({ login, keys, submissions, canMakeKeys, mayMakeKeysAt }: Props) {
    const { newKey } = usePage().flash;

    return (
        <div className="flex flex-col gap-12 text-sm">
            <h1 className="font-serif text-5xl leading-tight break-words">{login}</h1>

            {typeof newKey === 'string' && (
                <section role="status" className="flex flex-col gap-2 rounded-md border border-ink p-4">
                    <p className="font-medium">Your new key. Copy it now: it is not shown again.</p>
                    <code className="break-all select-all">{newKey}</code>
                </section>
            )}

            <section aria-labelledby="keys" className="flex flex-col gap-3">
                <h2 id="keys" className="font-serif text-3xl">
                    API keys
                </h2>
                <p className="text-muted">
                    Reading without a key stays free. A key raises your limits: send it as{' '}
                    <code>Authorization: Bearer ctx9sk-…</code>.
                </p>

                {keys.length === 0 ? (
                    <p className="text-muted">No keys yet.</p>
                ) : (
                    <ul className="flex flex-col divide-y divide-line">
                        {keys.map((key) => (
                            <li key={key.id} className="flex items-center justify-between gap-4 py-2">
                                <div className="flex flex-col">
                                    <span>
                                        <code>ctx9sk-{key.prefix}…</code> {key.name}
                                    </span>
                                    <span className="text-muted">
                                        Made {date(key.createdAt)},{' '}
                                        {key.lastUsedAt ? `last used ${date(key.lastUsedAt)}` : 'never used'}
                                    </span>
                                </div>
                                {key.revoked ? (
                                    <span className="text-muted">Revoked</span>
                                ) : (
                                    <Link
                                        href={`/account/keys/${key.id}`}
                                        method="delete"
                                        as="button"
                                        className="underline hover:text-accent"
                                    >
                                        Revoke
                                    </Link>
                                )}
                            </li>
                        ))}
                    </ul>
                )}

                {canMakeKeys ? (
                    <Form action="/account/keys" method="post" className="flex flex-col gap-2">
                        {({ errors, processing }) => (
                            <>
                                <label className="flex flex-col gap-1">
                                    Name (optional)
                                    <input name="name" maxLength={100} className={input} />
                                </label>
                                {errors.name && <p role="alert">{errors.name}</p>}
                                {errors.key && <p role="alert">{errors.key}</p>}
                                <button
                                    type="submit"
                                    disabled={processing}
                                    className="self-start rounded-md bg-accent px-4 py-2 font-medium text-on-accent hover:bg-accent/90"
                                >
                                    Make a key
                                </button>
                            </>
                        )}
                    </Form>
                ) : (
                    <p className="text-muted">
                        {mayMakeKeysAt
                            ? `A GitHub account must be 30 days old to make a key. Yours can from ${date(mayMakeKeysAt)}.`
                            : 'A GitHub account must be 30 days old to make a key, and GitHub did not say how old yours is.'}
                    </p>
                )}
            </section>

            <section aria-labelledby="submissions" className="flex flex-col gap-3">
                <h2 id="submissions" className="font-serif text-3xl">
                    Submissions
                </h2>
                {submissions.length === 0 ? (
                    <p className="text-muted">No submissions yet.</p>
                ) : (
                    <ul className="flex flex-col divide-y divide-line">
                        {submissions.map((submission) => (
                            <li key={`${submission.libraryId} ${submission.createdAt}`} className="flex flex-col py-2">
                                <span className="break-all">
                                    {submission.state === 'indexed' ? (
                                        <Link href={`/libraries${submission.libraryId}`}>
                                            <code>{submission.libraryId}</code>
                                        </Link>
                                    ) : (
                                        <code>{submission.libraryId}</code>
                                    )}{' '}
                                    <span className="text-muted">{submission.repoUrl}</span>
                                </span>
                                <span className="text-muted">
                                    {SUBMISSION_STATES[submission.state]}
                                    {submission.reason && `: ${submission.reason}`}. Submitted{' '}
                                    {date(submission.createdAt)}.
                                </span>
                            </li>
                        ))}
                    </ul>
                )}
            </section>

            <section aria-labelledby="delete" className="flex flex-col gap-3">
                <h2 id="delete" className="font-serif text-3xl">
                    Delete your account
                </h2>
                <p className="max-w-[62ch] text-muted">
                    This deletes your GitHub id, your login and your keys at once, and cannot be undone: a key stops
                    working on its next call. Your submissions and reports stay, without your account. To also remove
                    context9 from your GitHub account, revoke it in GitHub&apos;s settings, under Applications.
                </p>
                <Form action="/account/delete" method="post" className="flex flex-col gap-2">
                    {({ errors, processing }) => (
                        <>
                            <label className="flex flex-col gap-1">
                                <span>
                                    Type <code>{login}</code> to confirm
                                </span>
                                <input
                                    name="login"
                                    required
                                    maxLength={100}
                                    autoComplete="off"
                                    autoCapitalize="none"
                                    spellCheck={false}
                                    className={input}
                                />
                            </label>
                            {errors.login && <p role="alert">{errors.login}</p>}
                            <button
                                type="submit"
                                disabled={processing}
                                className="self-start rounded-md border border-ink px-4 py-2 font-medium hover:bg-surface"
                            >
                                Delete my account
                            </button>
                        </>
                    )}
                </Form>
            </section>
        </div>
    );
}
