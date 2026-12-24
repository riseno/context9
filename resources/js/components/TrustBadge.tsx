export type Reputation = 'High' | 'Medium' | 'Low' | 'Unknown';

interface Props {
    /** Out of 10; null until the library has been scored. */
    trust: number | null;
    reputation: Reputation;
}

/** A library's trust score and its source's reputation, said in words rather than colour. */
export default function TrustBadge({ trust, reputation }: Props) {
    return (
        <span className="inline-flex items-baseline gap-1.5 rounded-full border border-line px-2.5 py-0.5 text-xs">
            <span className="tabular-nums">Trust {trust === null ? 'unscored' : trust.toFixed(1)}</span>
            <span className="text-muted">· {reputation} reputation</span>
        </span>
    );
}
