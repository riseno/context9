use laravel::http::{Next, middleware};
use laravel::prelude::*;

const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; \
                                       script-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'";

/// Pages load scripts, styles, fonts and images from this origin only, and no other site frames them.
#[middleware]
pub async fn add_security_headers(request: Request, next: Next) -> Response {
    let response = next
        .run(request)
        .await
        .with_header("x-content-type-options", "nosniff")
        .with_header("referrer-policy", "same-origin")
        .with_header("x-frame-options", "DENY");

    // While `npm run dev` runs (it writes `public/hot`), Vite serves the scripts from its own origin
    // and inlines React's refresh preamble.
    if laravel::config().app.public_path("hot").exists() {
        return response;
    }
    response.with_header("content-security-policy", CONTENT_SECURITY_POLICY)
}
