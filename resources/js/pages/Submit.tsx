import { Form, Link } from '@inertiajs/react';

interface Props {
    /** Submissions the GitHub account has left today. */
    remainingToday: number;
}

export default function Submit({ remainingToday }: Props) {
    return (
        <section className="flex max-w-[62ch] flex-col gap-6">
            <h1 className="font-serif text-5xl leading-tight">Submit a library</h1>
            <p className="text-lg text-muted">
                Name a public repository and context9 checks it at once: it must be public, under 5 GB, and under an
                OSI-approved licence. One that a package registry names is queued for indexing; any other waits for an
                operator to review it.
            </p>
            <p>
                Your GitHub account must be 30 days old to submit. You have{' '}
                <strong className="tabular-nums">{remainingToday}</strong>{' '}
                {remainingToday === 1 ? 'submission' : 'submissions'} left today. Your{' '}
                <Link href="/account">account page</Link> shows what became of each.
            </p>

            <Form action="/submit" method="post" resetOnSuccess className="flex flex-col gap-2">
                {({ errors, processing }) => (
                    <>
                        <label className="flex flex-col gap-1 text-sm">
                            Repository URL
                            <input
                                name="repoUrl"
                                required
                                maxLength={300}
                                placeholder="https://github.com/owner/name"
                                autoComplete="off"
                                autoCapitalize="none"
                                spellCheck={false}
                                className="rounded-md border border-muted bg-page px-3 py-2"
                            />
                        </label>
                        {errors.repoUrl && <p role="alert">{errors.repoUrl}</p>}
                        <button
                            type="submit"
                            disabled={processing}
                            className="self-start rounded-md bg-accent px-4 py-2 font-medium text-on-accent hover:bg-accent/90"
                        >
                            Submit
                        </button>
                    </>
                )}
            </Form>
        </section>
    );
}
