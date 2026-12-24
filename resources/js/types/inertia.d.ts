import '@inertiajs/core';

declare module '@inertiajs/core' {
    export interface InertiaConfig {
        flashDataType: {
            /** A notice for the page after a redirect. */
            status?: string;
            /** A key just made, shown once on the account page. */
            newKey?: string;
        };
        sharedPageProps: {
            /** Null for a guest; missing from an error page whose shared props failed. */
            auth?: { login: string; operator: boolean } | null;
        };
    }
}
