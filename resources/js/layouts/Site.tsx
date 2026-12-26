import { Link, usePage } from '@inertiajs/react';
import type { ReactNode } from 'react';

import Flash from '../components/Flash';

const navLink = 'no-underline hover:text-accent';

export default function Site({ children }: { children: ReactNode }) {
    const { auth } = usePage().props;

    return (
        <div className="mx-auto flex min-h-screen max-w-3xl flex-col px-6">
            <a
                href="#content"
                className="sr-only rounded-md bg-accent px-3 py-2 text-on-accent focus:not-sr-only focus:absolute focus:top-3 focus:left-3"
            >
                Skip to content
            </a>

            <header className="flex flex-wrap items-baseline justify-between gap-x-8 gap-y-3 py-6">
                <Link href="/" className="font-serif text-2xl no-underline">
                    context9
                </Link>
                <nav aria-label="Site" className="flex items-baseline gap-5 text-sm">
                    <Link href="/about" className={navLink}>
                        About
                    </Link>
                    {auth ? (
                        <>
                            <Link href="/submit" className={navLink}>
                                Submit
                            </Link>
                            {auth.operator && (
                                <Link href="/admin/queue" className={navLink}>
                                    Queue
                                </Link>
                            )}
                            <Link href="/account" className={navLink}>
                                {auth.login}
                            </Link>
                            <Link href="/logout" method="post" as="button" className="hover:text-accent">
                                Log out
                            </Link>
                        </>
                    ) : (
                        <Link href="/login" className={navLink}>
                            Log in
                        </Link>
                    )}
                </nav>
            </header>

            <Flash />

            <main id="content" className="flex-1 py-10">
                {children}
            </main>

            <footer className="flex flex-wrap justify-between gap-x-8 gap-y-2 border-t border-line py-6 text-sm text-muted">
                <p>Free to use. Open source under the MIT licence.</p>
                <nav aria-label="Policies" className="flex gap-5">
                    <Link href="/about" className={navLink}>
                        About
                    </Link>
                    <Link href="/funding" className={navLink}>
                        Funding
                    </Link>
                    <Link href="/sponsors" className={navLink}>
                        Sponsors
                    </Link>
                    <Link href="/takedown" className={navLink}>
                        Takedown policy
                    </Link>
                </nav>
            </footer>
        </div>
    );
}
