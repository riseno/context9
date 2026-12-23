//! Alone in its own binary: it sets a proxy in the process environment.

use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use app::ingest::net;
use laravel::testing::prelude::*;

#[laravel::test]
async fn fetches_ignore_proxy_settings(_app: Application) {
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy_port = proxy.local_addr().unwrap().port();
    let used = Arc::new(AtomicBool::new(false));
    let flag = used.clone();
    std::thread::spawn(move || {
        for stream in proxy.incoming().flatten() {
            flag.store(true, Ordering::SeqCst);
            drop(stream);
        }
    });
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    // SAFETY: this binary's only test sets it, before any request reads it.
    unsafe {
        std::env::set_var("HTTPS_PROXY", format!("http://127.0.0.1:{proxy_port}"));
    }

    assert!(net::fetch(&format!("https://127.0.0.1:{closed}/"), 1000).await.is_err());
    assert!(!used.load(Ordering::SeqCst), "the request went through the proxy");
}
