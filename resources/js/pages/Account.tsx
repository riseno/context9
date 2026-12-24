import { Form, Head, Link, usePage } from '@inertiajs/react';

interface Key {
    id: number;
    prefix: string;
    name: string | null;
    createdAt: string;
    lastUsedAt: string | null;
    revoked: boolean;
}

interface Props {
    login: string;
    keys: Key[];
    canMakeKeys: boolean;
    /** When the GitHub account is 30 days old; null when GitHub did not say. */
    mayMakeKeysAt: string | null;
}

function date(timestamp: string): string {
    return new Date(timestamp).toLocaleString();
}

export default function Account({ login, keys, canMakeKeys, mayMakeKeysAt }: Props) {
    const { newKey } = usePage().flash;

    return (
        <>
            <Head title="Account" />

            <main className="mx-auto flex max-w-2xl flex-col gap-8 p-6 text-sm text-[#1b1b18]">
                <header className="flex items-center justify-between gap-4">
                    <h1 className="text-lg font-medium">{login}</h1>
                    <Form action="/logout" method="post">
                        <button type="submit" className="underline underline-offset-4">
                            Log out
                        </button>
                    </Form>
                </header>

                {typeof newKey === 'string' && (
                    <section role="status" className="flex flex-col gap-2 rounded-sm border border-[#1b1b18] p-4">
                        <p className="font-medium">Your new key. Copy it now: it is not shown again.</p>
                        <code className="break-all select-all">{newKey}</code>
                    </section>
                )}

                <section className="flex flex-col gap-3">
                    <h2 className="font-medium">API keys</h2>
                    <p className="text-[#706f6c]">
                        Reading without a key stays free. A key raises your limits: send it as{' '}
                        <code>Authorization: Bearer ctx9sk-…</code>.
                    </p>

                    {keys.length === 0 ? (
                        <p className="text-[#706f6c]">No keys yet.</p>
                    ) : (
                        <ul className="flex flex-col divide-y divide-[#1b1b18]/10">
                            {keys.map((key) => (
                                <li key={key.id} className="flex items-center justify-between gap-4 py-2">
                                    <div className="flex flex-col">
                                        <span>
                                            <code>ctx9sk-{key.prefix}…</code> {key.name}
                                        </span>
                                        <span className="text-[#706f6c]">
                                            Made {date(key.createdAt)},{' '}
                                            {key.lastUsedAt ? `last used ${date(key.lastUsedAt)}` : 'never used'}
                                        </span>
                                    </div>
                                    {key.revoked ? (
                                        <span className="text-[#706f6c]">Revoked</span>
                                    ) : (
                                        <Link
                                            href={`/account/keys/${key.id}`}
                                            method="delete"
                                            as="button"
                                            className="underline underline-offset-4"
                                        >
                                            Revoke
                                        </Link>
                                    )}
                                </li>
                            ))}
                        </ul>
                    )}
                </section>

                {canMakeKeys ? (
                    <Form action="/account/keys" method="post" className="flex flex-col gap-2">
                        {({ errors, processing }) => (
                            <>
                                <label className="flex flex-col gap-1">
                                    Name (optional)
                                    <input
                                        name="name"
                                        maxLength={100}
                                        className="rounded-sm border border-[#1b1b18]/20 px-2 py-1"
                                    />
                                </label>
                                {errors.name && <p role="alert">{errors.name}</p>}
                                {errors.key && <p role="alert">{errors.key}</p>}
                                <button
                                    type="submit"
                                    disabled={processing}
                                    className="self-start rounded-sm border border-black bg-[#1b1b18] px-4 py-1.5 text-white"
                                >
                                    Make a key
                                </button>
                            </>
                        )}
                    </Form>
                ) : (
                    <p className="text-[#706f6c]">
                        {mayMakeKeysAt
                            ? `A GitHub account must be 30 days old to make a key. Yours can from ${date(mayMakeKeysAt)}.`
                            : 'A GitHub account must be 30 days old to make a key, and GitHub did not say how old yours is.'}
                    </p>
                )}
            </main>
        </>
    );
}
