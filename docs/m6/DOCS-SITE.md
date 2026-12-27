# A docs site beside thin repository docs: serde

M6 Task 14, rehearsed on 2026-12-26 on the M6 eval stack (`context9-m6-eval-pg`, nomic-embed-text) with the SSRF guard on (`INGEST_ALLOW_LOCAL=false`):

```shell
context9-server library:add serde-rs/serde --ref v1.0.230 --docs-url https://serde.rs/ --sync
```

`https://serde.rs/` was crawled once, as its robots.txt allows. No warnings; the 120-page budget was not reached.

| | documents | snippets |
| --- | --- | --- |
| repository only | 4 | 15 |
| with the site | 42 (4 and 38 `site/` pages) | 166 (40,993 tokens) |

## Three questions through `/api/v2/context`

Each answer as its sections and sources, with what answers the question summed up (the text is serde.rs's, so it is not copied here).

### How do I rename a field when deserializing?

From `field-attrs.html` (second section): `#[serde(rename = "name")]` "Serialize and deserialize this field with the given name instead of its Rust name"; `#[serde(rename(deserialize = "de_name"))]` for deserializing only; `#[serde(alias = "name")]` to accept further names. The first section is the container-level `rename` and `rename_all` list from `container-attrs.html`.

| | sections, in order |
| --- | --- |
| repository only | Serde in action (repo README.md#serde-in-action); Conduct (repo CONTRIBUTING.md#conduct); (untitled) (repo serde_core/README.md); Serde Build Status Latest Version msrv (repo README.md#serde--build-status-latest-version-msrv); Running the test suite (repo CONTRIBUTING.md#running-the-test-suite); Getting help (repo README.md#getting-help); Getting help (repo crates-io.md#getting-help); Submitting bug reports and feature requests (repo CONTRIBUTING.md#submitting-bug-reports-and-feature-requests); 3 more |
| with the site | #[serde(field_identifier)] (container-attrs.html); #[serde(flatten)] (field-attrs.html); Manually implementing Deserialize for a struct (deserialize-struct.html); Process an array of values without buffering into a Vec (stream-array.html); #[serde(untagged)] (variant-attrs.html); Attributes (attributes.html); Skip serializing field (attr-skip-serializing.html); Driving a Visitor (impl-deserialize.html) |

### How do I write a custom Serialize implementation?

`derive.html` first, then `custom-serialization.html` and `impl-serialize.html`: implement `Serialize::serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error>`, with sections for primitives, sequences and maps, tuples and structs.

| | sections, in order |
| --- | --- |
| repository only | Serde in action (repo README.md#serde-in-action); Serde Build Status Latest Version msrv (repo README.md#serde--build-status-latest-version-msrv); (untitled) (repo serde_core/README.md); Conduct (repo CONTRIBUTING.md#conduct); Submitting bug reports and feature requests (repo CONTRIBUTING.md#submitting-bug-reports-and-feature-requests); In the serde_core directory (repo CONTRIBUTING.md#in-the-serde_core-directory); Running the test suite (repo CONTRIBUTING.md#running-the-test-suite); Getting help (repo README.md#getting-help); 3 more |
| with the site | Using derive (derive.html); Custom serialization (custom-serialization.html); Implementing Serialize (impl-serialize.html); Serializing a sequence or map (impl-serialize.html); Serializing a primitive (impl-serialize.html); Serializing a struct (impl-serialize.html); Implementing a Serializer (impl-serializer.html); Design (serde.rs/); 9 more |

### How do I use a default value for a field that is missing from the input?

`attr-default.html` (second section): `#[serde(default)]` uses `Default::default()` for a missing field, `#[serde(default = "path")]` calls a function, and on a struct it fills missing fields from the struct's `Default`.

| | sections, in order |
| --- | --- |
| repository only | Serde in action (repo README.md#serde-in-action); (untitled) (repo serde_core/README.md); Running the test suite (repo CONTRIBUTING.md#running-the-test-suite); Submitting bug reports and feature requests (repo CONTRIBUTING.md#submitting-bug-reports-and-feature-requests); Serde in action (repo crates-io.md#serde-in-action); Conduct (repo CONTRIBUTING.md#conduct); Getting help (repo README.md#getting-help); Getting help (repo crates-io.md#getting-help); 4 more |
| with the site | #[serde(field_identifier)] (container-attrs.html); Default value for a field (attr-default.html); #[serde(getter = "...")] (field-attrs.html); Skip serializing field (attr-skip-serializing.html); Capture additional fields (attr-flatten.html); Borrowing data in a derived impl (lifetimes.html); Serialize fields as camelCase (attr-rename.html); #[serde(flatten)] (field-attrs.html); 4 more |

Without the site none of the three is answered: the repository's docs are the README, `crates-io.md`, `CONTRIBUTING.md` and `serde_core/README.md`, none of which explains an attribute or a hand-written impl.

## One library at a time (M7)

With `DOCS_SITE_MAX_PAGES=0`, as production has it, no site is crawled. After checking a site's licence, switch on that one library:

```shell
context9-server library:docs-site /owner/name --enable --licence "<what you checked, where, when>"
context9-server library:reindex /owner/name
```

It needs a library the operator added that has a `docs_url` (`library:add --docs-url`), and crawls that URL only, whatever `context9.json` names, up to `DOCS_SITE_LIBRARY_PAGES` (default 120), and only while the repository's own docs are thin. `--disable` stops it at the next re-index. `library:list` shows the notes.

## Seen on the way

- A page whose headings sit inside list items (`container-attrs.html`, `field-attrs.html`) makes one long snippet titled after its last such heading (`#[serde(field_identifier)]`), and empty anchor links (`[](#rename)`) stay in the text. That is the HTML parser's, so website libraries have it too.

The eval's numbers for serde with and without the site are in [`../eval/RESULTS.md`](../eval/RESULTS.md), "M6 Task 14".
