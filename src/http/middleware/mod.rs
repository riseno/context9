mod client_network;
mod handle_inertia_requests;

use laravel::http::{Next, middleware};
use laravel::prelude::*;

pub use client_network::record_client_network;
pub use handle_inertia_requests::HandleInertiaRequests;

#[middleware]
pub async fn example_middleware(request: Request, next: Next) -> Response {
    next.run(request).await
}
