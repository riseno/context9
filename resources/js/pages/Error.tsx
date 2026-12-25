import { Link } from '@inertiajs/react';

interface Props {
    error: {
        status: number;
        message: string;
    };
    /** Seconds until a throttled visitor may try again (429 only). */
    retryAfter?: number;
    /** Why a library is not served, on its page's 404. */
    reason?: string;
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
        <div className="flex flex-col items-start gap-4">
            <h1 className="font-serif text-5xl tabular-nums">{props.error.status}</h1>
            <p className="text-lg text-muted">
                {props.reason ? `This library is not served: ${props.reason}.` : explain(props)}
            </p>
            {props.reason && <Link href="/takedown">How a library is removed</Link>}
            <Link href="/">Go to the home page</Link>
        </div>
    );
}
