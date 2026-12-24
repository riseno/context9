import { useState } from 'react';

interface Props {
    name: string;
    /** Where the configuration goes. */
    hint: string;
    config: string;
}

export default function InstallSnippet({ name, hint, config }: Props) {
    const [label, setLabel] = useState('Copy');

    function copy() {
        const show = (text: string) => {
            setLabel(text);
            setTimeout(() => setLabel('Copy'), 2000);
        };
        // Browsers offer the clipboard only to secure pages (HTTPS or localhost).
        if (!('clipboard' in navigator)) {
            show('Copy failed');
            return;
        }
        navigator.clipboard.writeText(config).then(
            () => show('Copied'),
            () => show('Copy failed'),
        );
    }

    return (
        <div className="flex flex-col gap-2">
            <div className="flex items-baseline justify-between gap-4">
                <h3 className="font-medium">{name}</h3>
                <button type="button" onClick={copy} className="text-sm text-muted hover:text-ink">
                    <span aria-live="polite">{label}</span>
                    <span className="sr-only"> the {name} configuration</span>
                </button>
            </div>
            <p className="text-sm text-muted">{hint}</p>
            {/* Focusable, so a keyboard can scroll a long line into view. */}
            <pre
                tabIndex={0}
                className="overflow-x-auto rounded-md border border-line bg-surface px-4 py-3 text-[0.8125rem] leading-relaxed"
            >
                <code>{config}</code>
            </pre>
        </div>
    );
}
