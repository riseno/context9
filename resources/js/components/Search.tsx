import { Form } from '@inertiajs/react';

/** `defaultValue`: the search a results page shows. */
export default function Search({ defaultValue }: { defaultValue?: string }) {
    return (
        <Form action="/libraries" method="get" role="search" className="flex flex-col gap-2">
            <label htmlFor="search" className="text-sm font-medium">
                Search the libraries
            </label>
            <div className="flex gap-2">
                <input
                    id="search"
                    name="q"
                    type="search"
                    required
                    maxLength={200}
                    defaultValue={defaultValue}
                    enterKeyHint="search"
                    placeholder="react, tokio, django…"
                    className="min-w-0 flex-1 rounded-md border border-muted bg-page px-3 py-2 text-base placeholder:text-muted"
                />
                <button
                    type="submit"
                    className="rounded-md bg-accent px-4 py-2 font-medium text-on-accent hover:bg-accent/90"
                >
                    Search
                </button>
            </div>
        </Form>
    );
}
