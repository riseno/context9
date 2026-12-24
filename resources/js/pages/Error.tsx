import { Link } from '@inertiajs/react';

interface Props {
    error: {
        status: number;
        message: string;
    };
    /** Seconds until a throttled visitor may try again (429 only). */
    retryAfter?: number;
}

function wait(seconds: number): string {
    if (seconds < 60) {
        return seconds === 1 ? '1 second' : `${seconds} seconds`;
    }
    const minutes = Math.ceil(seconds / 60);
    return minutes === 1 ? '1 minute' : `${minutes} minutes`;
}

function explain({ error, retryAfter }: Props): string {
    switch (error.status) {
        case 404:
            return 'There is no page at this address.';
        case 403:
            return 'You are not allowed to see this page.';
        case 429:
            return retryAfter
                ? `Too many requests. Try again in ${wait(retryAfter)}.`
                : 'Too many requests. Try again later.';
        case 500:
            return 'Something went wrong on our side. Try again in a moment.';
        case 503:
            return 'The server is busy or down for maintenance. Try again in a moment.';
        default:
            return error.message;
    }
}

export default function Error(props: Props) {
    return (
        <div className="flex min-h-screen items-center justify-center bg-white px-6 text-[#1b1b18]">
            <main className="flex flex-col items-center gap-4 text-[#706f6c]">
                <div className="flex items-center gap-4">
                    <span className="border-r border-[#1b1b18]/10 pr-4 text-lg font-medium text-[#1b1b18]">
                        {props.error.status}
                    </span>
                    <p className="text-sm">{explain(props)}</p>
                </div>
                <Link href="/" className="text-sm font-medium text-[#1b1b18] underline underline-offset-4">
                    Go to the home page
                </Link>
            </main>
        </div>
    );
}
