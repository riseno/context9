import { Form, Link } from '@inertiajs/react';

interface Props {
    /** The library's ID. */
    library: string;
}

const REASONS = [
    ['abuse', 'Abusive or harmful content'],
    ['licence', 'Its licence does not allow this'],
    ['private', 'It is private or should not be public'],
    ['injection', 'It tells coding agents to do something'],
    ['other', 'Something else'],
] as const;

const field = 'rounded-md border border-muted bg-page px-3 py-2';

export default function Report({ library }: Props) {
    return (
        <section className="flex max-w-[62ch] flex-col gap-6">
            <h1 className="font-serif text-5xl leading-tight">Report a library</h1>
            <p className="text-lg text-muted">
                Tell the operator what is wrong with{' '}
                <Link href={`/libraries${library}`}>
                    <code className="break-all">{library}</code>
                </Link>
                . The owner of a project can also have it removed: see the <Link href="/takedown">takedown policy</Link>
                .
            </p>

            <Form action="/report" method="post" className="flex flex-col gap-4 text-sm">
                {({ errors, processing }) => (
                    <>
                        <input type="hidden" name="slug" value={library} />
                        <label className="flex flex-col gap-1">
                            Reason
                            <select name="reason" required defaultValue="" className={field}>
                                <option value="" disabled>
                                    Choose one
                                </option>
                                {REASONS.map(([value, label]) => (
                                    <option key={value} value={value}>
                                        {label}
                                    </option>
                                ))}
                            </select>
                        </label>
                        {errors.reason && <p role="alert">{errors.reason}</p>}
                        <label className="flex flex-col gap-1">
                            What is wrong (optional)
                            <textarea name="text" maxLength={1000} rows={5} className={field} />
                        </label>
                        {errors.text && <p role="alert">{errors.text}</p>}
                        <button
                            type="submit"
                            disabled={processing}
                            className="self-start rounded-md bg-accent px-4 py-2 font-medium text-on-accent hover:bg-accent/90"
                        >
                            Send the report
                        </button>
                    </>
                )}
            </Form>
        </section>
    );
}
