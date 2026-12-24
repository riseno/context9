import '../css/app.css';
import { createInertiaApp, router } from '@inertiajs/react';

import Site from './layouts/Site';

void createInertiaApp({
    serverHead: true,
    layout: () => Site,
    progress: {
        color: 'var(--accent)',
    },
});

if (import.meta.env.DEV && typeof document !== 'undefined') {
    document.addEventListener('laravel:restarted', (event) => {
        event.preventDefault();
        router.reload();
    });
}
