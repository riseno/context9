pub mod client_network;
mod handle_inertia_requests;
mod security_headers;
pub mod throttle;

use laravel::http::{Next, middleware};
use laravel::prelude::*;

pub use client_network::record_client_network;
pub use handle_inertia_requests::HandleInertiaRequests;
pub use security_headers::add_security_headers;
pub use throttle::throttle_api;

#[middleware]
pub async fn example_middleware(request: Request, next: Next) -> Response {
    next.run(request).await
}
