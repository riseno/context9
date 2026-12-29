import type { ReactNode } from 'react';

interface Props {
    /** The takedown policy. */
    policy: string;
}

type Block = { kind: 'h1' | 'h2' | 'p'; text: string } | { kind: 'ul'; items: string[] };

/** The Markdown the policy uses: `#` and `##` headings, paragraphs, `-` lists and `code`. */
function blocks(markdown: string): Block[] {
    return markdown
        .trim()
        .split(/\n{2,}/)
        .map((chunk): Block => {
            if (chunk.startsWith('# ')) return { kind: 'h1', text: chunk.slice(2) };
            if (chunk.startsWith('## ')) return { kind: 'h2', text: chunk.slice(3) };
            if (chunk.startsWith('- ')) {
                return { kind: 'ul', items: chunk.split(/^- /m).filter(Boolean).map(unwrap) };
            }
            return { kind: 'p', text: unwrap(chunk) };
        });
}

function unwrap(text: string): string {
    return text.trim().replace(/\s*\n\s*/g, ' ');
}

/** Text with its `code` spans; React escapes all of it. */
function inline(text: string): ReactNode[] {
    return text.split('`').map((part, index) => (index % 2 === 1 ? <code key={index}>{part}</code> : part));
}

export default function Takedown({ policy }: Props) {
    return (
        <article className="flex max-w-[68ch] flex-col gap-4">
            {blocks(policy).map((block, index) => {
                switch (block.kind) {
                    case 'h1':
                        return (
                            <h1 key={index} className="mb-4 font-serif text-5xl leading-tight">
                                {inline(block.text)}
                            </h1>
                        );
                    case 'h2':
                        return (
                            <h2 key={index} className="mt-6 font-serif text-2xl">
                                {inline(block.text)}
                            </h2>
                        );
                    case 'ul':
                        return (
                            <ul key={index} className="flex list-disc flex-col gap-2 pl-5">
                                {block.items.map((item) => (
                                    <li key={item}>{inline(item)}</li>
                                ))}
                            </ul>
                        );
                    case 'p':
                        return <p key={index}>{inline(block.text)}</p>;
                }
            })}
        </article>
    );
}
