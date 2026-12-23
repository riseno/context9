use laravel_crawler::{Frontier, Refused, Robots, Scope, Url, normalize, parse_sitemap};

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

#[test]
fn a_specific_group_beats_the_star_group() {
    let robots = Robots::parse(
        "User-agent: *\nDisallow: /\n\nUser-agent: Context9Bot\nDisallow: /secret\n",
        "context9bot",
    );
    assert!(robots.allowed("/docs/a"));
    assert!(!robots.allowed("/secret/x"));

    let other = Robots::parse(
        "User-agent: *\nDisallow: /\n\nUser-agent: otherbot\nAllow: /\n",
        "context9bot",
    );
    assert!(!other.allowed("/docs/a"));
    assert!(other.allowed("/robots.txt"));

    let grouped = Robots::parse(
        "User-agent: a\nUser-agent: context9bot\nDisallow: /both\n",
        "context9bot",
    );
    assert!(!grouped.allowed("/both"));

    let empty = Robots::parse("User-agent: *\nDisallow: /\n\nUser-agent: context9bot\n", "context9bot");
    assert!(empty.allowed("/docs/a"), "a named group without rules allows all");
}

#[test]
fn longest_match_wins_and_allow_wins_ties() {
    let robots = Robots::parse(
        "User-agent: *\nDisallow: /private\nAllow: /private/ok\nDisallow: /tie\nAllow: /tie\n",
        "context9bot",
    );
    assert!(!robots.allowed("/private/x"));
    assert!(robots.allowed("/private/ok/page"));
    assert!(robots.allowed("/tie"));
    assert!(robots.allowed("/public"));
}

#[test]
fn wildcards_and_end_anchors() {
    let robots = Robots::parse(
        "User-agent: *\nDisallow: /*.pdf$\nDisallow: /tmp*/cache\nDisallow: /exact$\n",
        "context9bot",
    );
    assert!(!robots.allowed("/files/a.pdf"));
    assert!(robots.allowed("/files/a.pdf.html"));
    assert!(!robots.allowed("/tmp-1/x/cache/y"));
    assert!(robots.allowed("/tmp-1/x"));
    assert!(!robots.allowed("/exact"));
    assert!(robots.allowed("/exact/more"));
}

#[test]
fn empty_disallow_allows_and_extras_are_read() {
    let robots = Robots::parse(
        "\u{feff}# comment\r\nUser-agent: *\r\nDisallow:\r\nCrawl-delay: 2 # seconds\r\nSitemap: https://site.test/sitemap.xml\r\nsitemap: https://site.test/other.xml\r\n",
        "context9bot",
    );
    assert!(robots.allowed("/anything"));
    assert_eq!(robots.crawl_delay(), Some(2.0));
    assert_eq!(
        robots.sitemaps(),
        ["https://site.test/sitemap.xml", "https://site.test/other.xml"]
    );
    assert_eq!(
        Robots::parse("User-agent: *\nCrawl-delay: -1\n", "x").crawl_delay(),
        None
    );
    assert_eq!(
        Robots::parse("User-agent: *\nCrawl-delay: NaN\n", "x").crawl_delay(),
        None
    );
}

#[test]
fn huge_robots_files_are_bounded() {
    let started = std::time::Instant::now();
    let rules: String = (0..100_000).map(|index| format!("Disallow: /x{index}$\n")).collect();
    let big = format!("User-agent: *\n{rules}");
    assert!(big.len() > 1_500_000);
    let robots = Robots::parse(&big, "context9bot");
    assert!(!robots.allowed("/x9999"));
    assert!(robots.allowed("/x10000"), "rules past the 10,000th are not kept");

    let late = format!("{}User-agent: *\nDisallow: /late\n", "# padding\n".repeat(150_000));
    assert!(
        Robots::parse(&late, "context9bot").allowed("/late"),
        "past 1 MB is not read"
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
}

#[test]
fn allow_all_and_disallow_all() {
    assert!(Robots::allow_all().allowed("/"));
    assert!(!Robots::disallow_all().allowed("/"));
    assert!(!Robots::disallow_all().allowed("/docs/a"));
}

#[test]
fn sitemaps_and_indexes() {
    let urlset = r#"<?xml version="1.0"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
        <url><loc> https://site.test/docs/a </loc></url>
        <url><loc>https://site.test/docs/b?x=1&amp;y=2</loc><lastmod>2024-01-01</lastmod></url>
    </urlset>"#;
    let sitemap = parse_sitemap(urlset);
    assert_eq!(
        sitemap.urls,
        ["https://site.test/docs/a", "https://site.test/docs/b?x=1&y=2"]
    );
    assert!(sitemap.sitemaps.is_empty());

    let index = "<sitemapindex><sitemap><loc>https://site.test/s1.xml</loc></sitemap></sitemapindex>";
    let sitemap = parse_sitemap(index);
    assert_eq!(sitemap.sitemaps, ["https://site.test/s1.xml"]);
    assert!(sitemap.urls.is_empty());

    let many = format!(
        "<urlset>{}</urlset>",
        "<url><loc>https://s.test/p</loc></url>".repeat(100_000)
    );
    assert_eq!(parse_sitemap(&many).urls.len(), 50_000);

    for garbage in [
        "",
        "<loc>",
        "<loc></loc>",
        "</loc><loc",
        "\u{0}\u{1}<<>>",
        "<urlset><url><loc>unterminated",
    ] {
        let sitemap = parse_sitemap(garbage);
        assert!(sitemap.urls.iter().all(|url| !url.is_empty()), "{garbage}");
    }
}

#[test]
fn normalize_joins_and_filters() {
    let base = url("https://Site.Test/docs/guide/intro");
    assert_eq!(
        normalize(&base, "../x#top").map(String::from).as_deref(),
        Some("https://site.test/docs/x")
    );
    assert_eq!(
        normalize(&base, " /a ").map(String::from).as_deref(),
        Some("https://site.test/a")
    );
    assert_eq!(
        normalize(&base, "HTTPS://OTHER.example/Y").map(String::from).as_deref(),
        Some("https://other.example/Y")
    );
    for href in [
        "mailto:a@b.c",
        "javascript:alert(1)",
        "tel:+100",
        "data:text/html,x",
        "",
        "#only",
    ] {
        assert!(
            normalize(&base, href).is_none_or(|url| url == url_without_fragment(&base)),
            "{href}"
        );
    }
}

fn url_without_fragment(url: &Url) -> Url {
    let mut url = url.clone();
    url.set_fragment(None);
    url
}

#[test]
fn scope_admits_pages_under_the_start_directory() {
    let scope = Scope::new(&url("https://site.test/docs/"));
    for (candidate, admitted) in [
        ("https://site.test/docs/", true),
        ("https://site.test/docs", true),
        ("https://site.test/docs/a", true),
        ("https://site.test/docs/deep/b.html", true),
        ("https://site.test/docs/c.md", true),
        ("https://site.test/docs/cal?month=3", false),
        ("https://other.example/docs/a", false),
        ("http://site.test/docs/a", false),
        ("https://site.test:8443/docs/a", false),
        ("https://site.test/blog/post", false),
        ("https://site.test/docsx/a", false),
        ("https://site.test/docs/logo.png", false),
        ("https://site.test/docs/guide.PDF", false),
        ("https://site.test/docs/a.zip", false),
        ("https://site.test/docs/app.js", false),
        ("https://site.test/docs/site.css", false),
    ] {
        assert_eq!(scope.admits(&url(candidate)), admitted, "{candidate}");
    }
    let page = Scope::new(&url("https://site.test/docs/intro"));
    assert!(page.admits(&url("https://site.test/docs/other")));
    assert!(Scope::new(&url("https://site.test")).admits(&url("https://site.test/anything")));
}

#[test]
fn frontier_dedupes_and_caps() {
    let mut frontier = Frontier::new(3, 1);
    assert_eq!(frontier.push(url("https://s.test/"), 0), Ok(()));
    assert_eq!(frontier.push(url("https://s.test/"), 0), Err(Refused::Seen));
    assert_eq!(frontier.push(url("https://s.test/deep"), 2), Err(Refused::TooDeep));
    assert_eq!(frontier.push(url("https://s.test/a"), 1), Ok(()));
    assert_eq!(frontier.push(url("https://s.test/b"), 1), Ok(()));
    assert_eq!(frontier.push(url("https://s.test/c"), 1), Err(Refused::Full));
    let order: Vec<String> = std::iter::from_fn(|| frontier.pop())
        .map(|(url, _)| url.path().to_owned())
        .collect();
    assert_eq!(order, ["/", "/a", "/b"]);
}

#[test]
fn wildcards_are_capped() {
    // Each `*` makes a rule scan the rest of the path; plain rules stay cheap.
    let wildcards: String = (0..1000).map(|index| format!("Disallow: /*x{index}$\n")).collect();
    let robots = Robots::parse(&format!("User-agent: *\n{wildcards}Disallow: /plain\n"), "context9bot");
    assert!(!robots.allowed("/a/x0"));
    assert!(!robots.allowed("/a/x199"));
    assert!(robots.allowed("/a/x200"), "wildcards past the 200th are not kept");
    assert!(!robots.allowed("/plain/page"), "plain rules still are");

    let hostile = format!(
        "User-agent: *\n{}",
        format!("Disallow: {}b\n", "/*a".repeat(30)).repeat(9_000)
    );
    let robots = Robots::parse(&hostile, "context9bot");
    let path = format!("/{}", "a".repeat(2000));
    let started = std::time::Instant::now();
    for _ in 0..1000 {
        assert!(robots.allowed(&path));
    }
    assert!(
        started.elapsed() < std::time::Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
}
