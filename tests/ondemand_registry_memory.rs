//! Peak memory while a hostile registry answer is read, measured by a counting allocator, which is
//! why this test has a binary of its own.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use app::ondemand::registry::{self, Registry};
use laravel::http::client;
use laravel::testing::prelude::*;

struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(live, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// A JSON array of zeros about `bytes` long: one small value per two bytes.
fn zeros(bytes: usize) -> String {
    format!("[{}0]", "0,".repeat(bytes / 2))
}

/// The reviewer's M4 probe: parsed into `serde_json::Value`, an answer of small values took about
/// 36 times its size (8 MiB became 300 MB). Only the fields read are kept now.
#[laravel::test]
async fn a_hostile_answer_costs_about_its_own_size(_app: Application) -> laravel::Result<()> {
    let urls: String = (0..700_000).map(|n| format!("\"u{n}\":0,")).collect();
    for (registry, pattern, body) in [
        (
            Registry::PyPi,
            "pypi.org/*",
            format!(
                r#"{{"info": {{"project_urls": {{"Source": "https://github.com/a/b"}}}}, "releases": {}}}"#,
                zeros(7_000_000)
            ),
        ),
        (
            Registry::PyPi,
            "pypi.org/*",
            format!(r#"{{"info": {{"project_urls": {{{urls}"Source": "https://github.com/a/b"}}}}}}"#),
        ),
        (
            Registry::Packagist,
            "repo.packagist.org/*",
            format!(
                r#"{{"packages": {{"a/b": [{{"source": {{"url": "https://github.com/a/b"}}}}, {}]}}}}"#,
                zeros(3_000_000)
            ),
        ),
    ] {
        let name = if registry == Registry::Packagist {
            "a/b"
        } else {
            "widget"
        };
        let _http = client::fake().with(pattern, body.clone());
        let before = LIVE.load(Ordering::Relaxed);
        PEAK.store(before, Ordering::Relaxed);

        let found = registry::lookup(registry, name).await?;

        let peak = PEAK.load(Ordering::Relaxed).saturating_sub(before);
        assert_eq!(
            found.and_then(|found| found.repo_url).as_deref(),
            Some("https://github.com/a/b")
        );
        assert!(
            peak < 6 * body.len(),
            "{registry:?}: {} bytes read with a peak of {peak} bytes",
            body.len()
        );
    }
    Ok(())
}
