//! Peak memory while a ranking page is read, measured by a counting allocator, which is why this
//! test has a binary of its own.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use app::seed::rankings::PageCursor;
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

fn gzip(body: &[u8]) -> Vec<u8> {
    let mut gzip = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    gzip.extend(miniz_oxide::deflate::compress_to_vec(body, 6));
    gzip.extend([0; 8]);
    gzip
}

/// A page is mostly fields the ranking does not read, tens of MB of them decompressed: none of it
/// is held.
#[laravel::test]
async fn a_page_is_never_held_decompressed(_app: Application) -> laravel::Result<()> {
    let row = format!(
        r#"{{"name": "widget", "repository_url": "https://github.com/a/b", "repo_metadata": {{"x": "{}"}}}}"#,
        "y".repeat(200_000)
    );
    let page = format!("[{}]", vec![row; 100].join(","));
    let body = gzip(page.as_bytes());
    drop(page);
    let _http = client::fake().with("packages.ecosyste.ms/*", client::response().body(body));

    let mut cursor = PageCursor::default();
    let before = LIVE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);

    assert!(cursor.read_page("npm", 1).await?);

    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(before);
    assert!(peak < 2_000_000, "a 20 MB page cost {peak} bytes");
    assert_eq!(cursor.ranked("npm"), [("a/b".to_owned(), "widget".to_owned(), 1)]);
    Ok(())
}
