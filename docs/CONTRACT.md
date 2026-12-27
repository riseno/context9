# Compatibility contract

context9 serves the read API and the two MCP tools of Context7 so that existing clients work unchanged, including the upstream MCP server pointed at us with `CONTEXT7_API_URL=http://<host>/api`. This file is the target Tasks 9, 10, 12 and 13 test against.

Sources, 2026-12-23: anonymous calls to the hosted API (`scripts/capture-contract.sh`, which also writes the fixtures), and the upstream clients at commit `58bb4de` of `upstash/context7` (`packages/mcp/src/index.ts`, `lib/api.ts`, `lib/types.ts`, `lib/utils.ts`, `lib/tool-args.ts`, `docs/api-guide.mdx`). The 429 body was not captured (it would need hammering the hosted API); it is derived from the client code. Fixtures in `tests/fixtures/contract/` keep keys, nesting, types and layout; every value is a placeholder.

## Routes and parameters

All routes are under `/api`. M1 serves the first two; M2 adds the operator-only add route; M3 adds the operator-only refresh route and the GitHub webhook.

| Route | Parameters | Response |
| --- | --- | --- |
| `GET /v2/libs/search` | `libraryName`, `query` (both required) | `200` JSON `{results, searchFilterApplied}` |
| `GET /v2/context` | `libraryId`, `query` (required); `language`, `version`, `type=txt\|json` (optional, default `txt`), `tokens` (optional, ours, see below) | `200` `text/plain; charset=utf-8`, or JSON with `type=json` |
| `POST /v2/add/repo/{github,gitlab,bitbucket,git}` | `Authorization: Bearer <INGEST_ADMIN_TOKEN>`; JSON `{"url": "https://host/owner/name", "ref": null}` | `202` JSON `{"id": "/owner/name", "state": "queued"}` (`/{host}/{owner}~{name}` off GitHub); ours, see below |
| `POST /v2/refresh` | `Authorization: Bearer <INGEST_ADMIN_TOKEN>`; JSON `{"libraryId": "/owner/repo", "version": null, "force": false}` | `202` JSON `{"checked": n, "started": m, "failed": f}`; ours, see below |
| `POST /v2/webhooks/github` | GitHub's `X-Hub-Signature-256` and `X-GitHub-Event` headers; the delivery's JSON body | `202` JSON as for refresh, `200` `{"ok": true}` for `ping`; ours, see below |
| `POST /v2/feedback` | JSON `{"libraryId", "score", "comment", "issue"?, "tool"?, "query"?}` | `200` JSON `{"recorded": true}`; off unless `FEEDBACK_ENABLED=true`, see [Feedback](#feedback) |
| `POST /v2/submissions` | `Authorization: Bearer ctx9sk-…`; JSON `{"repoUrl": "https://github.com/owner/name"}` | `202` JSON `{"state": "queued" or "pending_review", "libraryId"}`, `200` `{"state": "existing", "libraryId"}`; ours, see [Submissions](#submissions-ours) |
| `GET /v2/submissions` | `Authorization: Bearer ctx9sk-…` | `200` JSON `{"submissions": [...]}`, the caller's own; ours, see [Submissions](#submissions-ours) |
| `POST /v2/reports` | `Authorization: Bearer ctx9sk-…`; JSON `{"slug": "/owner/name", "reason", "text"?}` | `201` JSON `{"state": "received", "libraryId"}`; ours, see [Reports](#reports-ours) |
| `POST /v1/refresh` | | later milestones |

A library ID is `/owner/repo`, optionally with a version as `/owner/repo/<version>` or `/owner/repo@<version>`. A GitHub owner named `llmstxt`, `openapi` or `websites` gets the host-qualified ID `/github.com/{owner}~{name}`, as repositories on other hosts do, so it never shares an ID with an llms.txt, OpenAPI or website library; the migration that moved such repositories leaves nothing at the old ID, so a client holding one resolves the ID again. The `version` parameter wins over a version in the ID. The upstream client sends `query`, `libraryId`, `language`, `version` as query-string parameters and never sends `type`, so the MCP path always gets text.

## Search response

`tests/fixtures/contract/libs_search.json`:

```json
{
  "results": [
    {
      "id": "/owner/repo",
      "title": "Repo",
      "description": "One line about the library.",
      "branch": "main",
      "lastUpdateDate": "2026-12-22T09:30:13.782Z",
      "state": "finalized",
      "totalTokens": 1054464,
      "totalSnippets": 9083,
      "stars": 131745,
      "trustScore": 9.7,
      "benchmarkScore": 79.04,
      "versions": ["v1.2.3"]
    }
  ],
  "searchFilterApplied": false
}
```

`stars`, `trustScore`, `benchmarkScore` and `source` are optional in the client's type (`stars` is `-1` upstream for sources without stars). context9 leaves them out when it has no value rather than sending `null`, because the client labels a `null` trust score `Low` instead of `Unknown`; `benchmarkScore` is sent only for a library the eval has scored (`eval:run --record-benchmark`: its MRR over 8 or more questions, out of 100 as upstream's tool description reads it). `state` is one of `initial|finalized|error|delete`; context9 returns `finalized` libraries, and `initial` or `error` for a library being added on demand (see [Unknown libraries](#unknown-libraries-on-demand)). Results whose ID's last segment the `libraryName` matches (by the exact-match rule below) come first, then those whose title it matches, as a title is its owner's text; within each group, the operator's libraries come before on-demand ones, then the higher trust score, then the most similar title or ID. Stars count only through the trust score, which is weighted to what a library's owner cannot set: its stars, its repository's age and whether an operator added it, with its snippets counting fully at 50. What an owner can move, a registry naming the repository, freshness (a penalty only past a year since the last index) and, once it has five, agents' ratings ([Feedback](#feedback)), is worth one point of ten together (`src/retrieval/trust.rs`). `versions` lists the library's other indexed versions (tags and branches added by the operator or, for a library the operator added, the owner's `previousVersions`), newest first; a version is listed once its first index run has finalized. Upstream returns `200` with results even when `query` or `libraryName` is missing; context9 answers `400` (see Errors), which the upstream client never triggers because it always sends both.

## Context JSON

`tests/fixtures/contract/context.json`:

```json
{
  "libraryId": "/owner/repo",
  "codeSnippets": [
    {
      "codeTitle": "Title",
      "codeDescription": "Prose before the code.",
      "codeLanguage": "rust",
      "codeTokens": 120,
      "codeId": "https://github.com/owner/repo/blob/<sha>/docs/page.md#anchor",
      "pageTitle": "Page title",
      "codeList": [{ "language": "rust", "code": "fn main() {}" }],
      "generationDate": "2026-12-22T09:30:13.782Z",
      "isDynamic": false,
      "sourceFile": "docs/page.md",
      "rank": 1
    }
  ],
  "infoSnippets": [
    {
      "pageId": "https://github.com/owner/repo/blob/<sha>/docs/page.md#anchor",
      "breadcrumb": "Title",
      "content": "A prose section.",
      "contentTokens": 80,
      "rank": 2
    }
  ]
}
```

When a version was requested, upstream adds `"version": {"libraryId", "requested", "served", "status"}`; context9 adds the same object. `served` is the label of the version that answered. `status` is `"verified"` when the requested label is indexed (case and a leading `v` ignored), `"resolved"` when a range or a nearby version picked it, and `"fallback"` when nothing indexed matches and the default version answered (or, while the default has never finalized, the newest indexed version). The version is resolved in this order: an exact label; the highest indexed version a semver requirement matches (`^15.4.3`, `~1.2`, `>=1, <2`, `15`, and a bare `15.4.3` read as `^15.4.3`; prereleases only when the requirement names one); for a bare or caret requirement, the highest indexed version of the same major below it (same major and minor when the major is 0); else the default. A request longer than 100 characters, or holding a control character, falls back. `requested` repeats the request without control characters. `rank` is the 1-based position in the fused ranking across both lists. context9 puts exactly one entry in `codeList`.

`tokens` (ours) is the most tokens the answer may hold: 5000 by default, raised or lowered within 1000 to 20000 (a value outside is taken as the nearer bound). The count is of the text answer as sent, the note, headings, source lines, descriptions and fences included, estimated at 4 bytes a token; `type=json` holds the same snippets. Snippets are taken in rank order from the best 30 while they fit, and the first is always sent, its code and content cut if it alone is larger. The MCP tool `query-docs` takes the same `tokens`, an optional integer.

## Context text format

`tests/fixtures/contract/context.txt` is upstream's text with every value replaced by a placeholder, and shows the heading, source line, fence and separator layout only: its five blocks share one title and source, which context9 would send as one block (below). The layout differs from the draft in the M1 plan in two places, and this section wins: a blank line follows the `###` title line, and the separator is 32 dashes.

The text holds one block per section (snippets with one source URL and one title): the heading and source line once, then the prose, then each code block with its description. Blocks are in the order of their best-ranked snippet. `type=json` lists the snippets themselves, in rank order.

````
### {title}

Source: {source_url}

{content}

{description}

```{language}
{code}
```
````

A section without prose or without code leaves that part out. The `{description}` paragraph and its blank line are left out when the description is empty; with no language the fence is a bare ```` ``` ````. When the code holds a run of three or more backticks, the fence is one backtick longer than its longest run.

Blocks are joined with `\n\n--------------------------------\n\n`. When the served version is not the requested label, the text starts with `Note: version {requested} resolved to {served}.\n\n` (a range or a nearby version) or `Note: version {requested} is not indexed; showing {served}.\n\n` (the default), or, with no version requested while `latest` has never finalized, `Note: latest is not indexed; showing {served}.\n\n` (upstream writes its own sentence, `Version note: …`, in the same place). A library whose owner moved it (`redirect` in `context9.json`) answers with the target's snippets and the note `{slug} has moved to {target}` (one hop; a chain, a self-redirect or an inactive target is not found; both notes are joined with `; `). The body is never empty when a library is found; an empty body makes the upstream client print its own not-found text.

Which snippets answer is context9's own (upstream does not document its ranking): a vector and a full-text ranking of the served version, fused; at most one code snippet and one prose snippet per section (a document's snippets under one heading); release history (files and directories named `changes`, `changelog`, `history`, `news`, `releases`, `release-notes`, `whatsnew` and the like) weighs less unless the query reads as a version question, which is any query with a word starting `changelog`, `releas`, `version`, `deprecat`, `removed`, `migrat` or `upgrad`, the phrases `what's new`, `changed in` or `breaking change`, or a number. History is ranked lower, never left out.

## Search result text (MCP `resolve-library-id`)

Each result:

```
- Title: {title}
- Library ID: {id}
- Description: {description}
- Code Snippets: {totalSnippets}
- Source Reputation: High|Medium|Low|Unknown
- Benchmark Score: {benchmarkScore}
```

Source reputation comes from `trustScore`: `>= 7` High, `>= 4` Medium, `>= 0` Low, none or negative Unknown. `Benchmark Score` appears only when it is above 0. Results are joined with `\n----------\n`. No results: `No documentation libraries found matching your query.` (Upstream labels the ID line `Context7-compatible library ID`; ours carries no brand.)

## Errors

Every error is JSON `{"error": "<code>", "message": "<text>"}`. The upstream client shows `message` when present, otherwise a fixed text per status.

| Status | `error` | When | context9 `message` |
| --- | --- | --- | --- |
| 400 | `validation_error` | a required parameter is missing or blank | `{name} must not be empty` |
| 400 | `invalid_library_id` | `libraryId` is not `/owner/repo[/version]` | `Invalid library ID "{id}". Use the form /owner/repo or /owner/repo/version.` |
| 400 | `invalid_request` | `tokens` on `GET /v2/context` is not an integer | `tokens must be an integer` |
| 401 | `unauthorized` | a `ctx9sk-` bearer key that is unknown or revoked; `WWW-Authenticate: Bearer` is set (see [Authentication](#authentication)) | `This API key is unknown or revoked. Send no key to call anonymously.` |
| 401 | `unauthorized` | `GET` or `POST /v2/submissions` without a key; `WWW-Authenticate: Bearer` is set | `This route needs an API key: make one on your account page and send it as Authorization: Bearer ctx9sk-….` |
| 404 | `library_not_found` | unknown ID, or no finalized version | `No documentation found for this library ID. Look up a valid ID with resolve-library-id first.` |
| 404 | `not_found` | a `GET` to a path no route serves, in or out of `/api`, `/.well-known/` included (MCP clients take this 404 as "no OAuth") | `Endpoint not found. Use /mcp for MCP protocol communication.` (upstream's catch-all) |
| 422 | `rejected` | `POST /v2/submissions` for a repository that cannot be indexed (see [Submissions](#submissions-ours)) | the reason |
| 429 | `rate_limited` | throttled; `Retry-After` is set | `Too many requests. Wait the Retry-After seconds, then try again.` |
| 503 | `busy` | `GET /v2/context` for an unknown library while `ONDEMAND_MAX_PENDING` runs are pending, or a submission while the review queue or `ONDEMAND_MAX_PENDING` is full or the GitHub API did not answer; `Retry-After` is set | the limited text (see [Unknown libraries](#unknown-libraries-on-demand)) |
| 503 | `busy` | any call while too many are in flight (see [Load shedding](#load-shedding)); `Retry-After: 5` is set | `The server is busy. Wait the Retry-After seconds, then try again; calls with an API key are turned away last.` |

Fixtures: `error_400.json`, `error_404.json` (captured), `error_429.json` (derived). The 404 text is also `NOT_FOUND_TEXT`, which the MCP tool returns as a tool error (`isError: true`) for an unknown library.

## Authentication

Reads need no key: every read route above answers an anonymous caller. A free API key raises the caller's [limits](#limits) and attributes its submissions; it unlocks nothing else. Send it as `Authorization: Bearer ctx9sk-…` to `GET /v2/libs/search`, `GET /v2/context`, `POST /v2/feedback` or `POST /mcp`; [`/v2/submissions`](#submissions-ours) takes nothing else. The upstream MCP server sends `CONTEXT7_API_KEY` (or `--api-key`) that way, so setting it to a context9 key is all a client needs.

- A key is made on the account page (`/account`) after signing in with GitHub, once the GitHub account is 30 days old; an account has at most 3 active keys. It is `ctx9sk-` and 43 letters and digits, shown once, when it is made. context9 keeps only its SHA-256 and the 8 characters after `ctx9sk-`, which the account page shows to tell keys apart.
- A bearer token that does not start with `ctx9sk-` is not a context9 key and is ignored: the call is anonymous, so a client still holding an upstream key keeps working.
- A `ctx9sk-` token that is unknown or revoked is refused, never read as anonymous, so a revoked key is noticed: `401` `{"error": "unauthorized", "message": "This API key is unknown or revoked. Send no key to call anonymously."}` with `WWW-Authenticate: Bearer`. The refused call still counts toward its network's per-minute limit, as an anonymous call does, so guessing keys is throttled. A revoked key is refused from the next request on.
- A key's last use is recorded at most once an hour.
- `POST /v2/add/repo/{provider}` and `POST /v2/refresh` take only `INGEST_ADMIN_TOKEN`; a key does not open them.

## Limits

`GET /v2/libs/search`, `GET /v2/context`, `POST /v2/feedback` and `POST /mcp` each count calls in a bucket of their own, so a caller that spent its minute on one still has the others. A call with a key counts against the key; any other call, and one whose `ctx9sk-` key is refused, counts against the client network: an IPv4 address, or an IPv6 /48, so the 65,536 /64s of one site are one caller. A key's calls spend nothing of its network's. A count refills steadily (a token bucket): a caller may spend its minute at once, then gets a call back every second without a key, ten a second with one.

On-demand lookups (a library nobody added, [below](#unknown-libraries-on-demand)) are counted apart, by the hour: against the key, or else the network, and always against everyone's hourly and daily counts, which no number of keys lifts. The daily count refills as the others do, 30 a day being 1.25 lookups an hour, so after a burst the cap holds at that rate rather than until midnight: the first 24 hours after a quiet day may pass up to about twice `ONDEMAND_GLOBAL_PER_DAY`, the burst and a day's refill, and every day after holds to the daily rate. A lookup past any of them answers as over quota. `GET` and `POST /v2/submissions` count a key's calls in their own bucket at `LIMIT_KEY_PER_MINUTE`, and `LIMIT_SUBMISSIONS_PER_DAY` the GitHub account's [submissions](#submissions-ours); `POST /v2/reports` counts its own bucket the same way, and `LIMIT_REPORTS_PER_DAY` a user's [reports](#reports-ours), within everyone's 500 a day.

| Setting | Default | What it limits |
| --- | --- | --- |
| `LIMIT_ANON_PER_MINUTE` | `60` | calls a minute to each of the four routes, per client network |
| `LIMIT_KEY_PER_MINUTE` | `600` | calls a minute to each of the four routes, per key |
| `ONDEMAND_PER_IP_PER_HOUR` | `10` | on-demand lookups an hour, per client network |
| `ONDEMAND_PER_KEY_PER_HOUR` | `30` | on-demand lookups an hour, per key |
| `ONDEMAND_GLOBAL_PER_HOUR` | `60` | on-demand lookups an hour, everyone's together |
| `ONDEMAND_GLOBAL_PER_DAY` | `30` | on-demand lookups a day, everyone's together |
| `LIMIT_SUBMISSIONS_PER_DAY` | `5` | libraries a user submits a day |
| `LIMIT_REPORTS_PER_DAY` | `5` | reports a user sends a day |

A query whose database work takes more than `DB_WEB_STATEMENT_TIMEOUT_MS` (8000) is stopped and answered `503` with `{"error":"timeout"}` and `Retry-After` on `/v2` (on MCP the tool error `The library is busy; try again`). The ranking query of `/v2/context` and `query-docs` is first run once more, by full text alone within 3 s: that answer is a `200` whose text notes `the library is busy; ranked by full text alone`, with no `ETag`, and is not cached.

A call is counted before its handler runs, and the handler's answer carries the caller's limit and what is left of it. Anonymously:

```
GET /api/v2/libs/search?libraryName=pino&query=redact

HTTP/1.1 200 OK
X-RateLimit-Limit: 60
X-RateLimit-Remaining: 59
```

With a key:

```
GET /api/v2/libs/search?libraryName=pino&query=redact
Authorization: Bearer ctx9sk-…

HTTP/1.1 200 OK
X-RateLimit-Limit: 600
X-RateLimit-Remaining: 599
```

Past the limit the answer is `429` with `Retry-After`, the body of [Errors](#errors) (`rate_limited`), or for `/mcp` the JSON-RPC error `-32004` with the same message.

## Caching

`GET /v2/context`, the MCP tool `query-docs` and `GET /v2/libs/search` keep their answers in the cache store (`CACHE_STORE`: the database on Laravel Cloud and in the self-hosted profile, shared by every instance) and answer the same question again from it, embedding nothing. `query-docs` sends the text `GET /v2/context` sends without `type=json`, so the two share answers. A call answered from the cache is still counted against its caller's [limits](#limits) first, and as one of the library's queries for its refresh tier.

- A context answer is kept for `CACHE_RESPONSE_SECONDS` (3600; 0 keeps none) by the library ID asked for, the version served, its generation and when it was indexed, the query (lowercased, its whitespace collapsed), `language`, the version asked for, `type` and the token budget. A re-index serves a new generation, whose first answer is made afresh, as is a library's that was withdrawn and allowed again. The library is resolved before the cache is read, so a library taken down, disallowed or moved is never answered from it.
- A search answer is kept for 60 seconds by `libraryName` and `query`, and no longer than until a library changes (added, moved, taken down, scored again).
- Only `200` answers are kept: never a `202`, `429`, `503` or `404`, nothing about a library that has nothing served, and a search answer only when no on-demand lookup took part in it. A context answer ranked by full text alone ([Load shedding](#load-shedding)) is kept 60 seconds apart from the others, and only another call ranked by full text reads it: the next call after may rank better.
- At most `CACHE_RESPONSE_MAX_ENTRIES` (5000) answers are kept, whatever the store; a new one may take the place of an older one. The store prunes expired ones (the database store about once an hour, or at once with `cache:prune`).

Over HTTP, a kept answer carries `ETag`, the SHA-256 of its body, and `Cache-Control: private, max-age=300`: the client may reuse it for 5 minutes, and no shared cache may keep it, as a takedown or a re-index could not reach that copy. A request whose `If-None-Match` names the ETag (or `*`) is answered `304 Not Modified`, without a body. An answer ranked by full text alone, or one that is not kept, carries neither header.

```
GET /api/v2/context?libraryId=/pinojs/pino&query=redact

HTTP/1.1 200 OK
Content-Type: text/plain; charset=utf-8
ETag: "3a7bd3e2360a3d29eea436fcfb7e44c735d117c42d1c1835420b6b9942dd4f1b"
Cache-Control: private, max-age=300
```

## Load shedding

Under load the server sheds quality before access, in this order:

1. A cached answer is served as ever.
2. A query that finds the embedder busy (`SHED_EMBED_PERMITS` (2) query embeddings at once) is ranked by full text alone, as it is when the query embedding fails; once the embedder is slow (the p95 of the last 20 above `SHED_EMBED_P95_MS` (8000) milliseconds), every query is, for 30 seconds after. The answer is the usual `200` and body, with `X-Context9-Degraded: lexical` and no `ETag` or `Cache-Control` (a `404` that full text alone found nothing for carries the header too). Over MCP the `POST /mcp` response carries the header and the tool result is unchanged; MCP clients don't show the header to the model.
3. Past `SHED_MAX_INFLIGHT` (64) requests in flight, a call without a key is answered `503` with `Retry-After: 5`: the body of [Errors](#errors) (`busy`), or for `/mcp` the JSON-RPC error `-32005` with the same message. A call with a key is let in up to twice that (a `ctx9sk-` token counts as a key there; an unknown one is then refused with `401`). A call turned away counts against no limit. `GET /up`, `GET /ready` and `GET /metrics` are never turned away.
4. Past its own limit, a caller gets the `429` of [Limits](#limits).

## Unknown libraries (on-demand)

With `ONDEMAND_ENABLED=true`, a lookup of a library context9 has never seen queues it instead of answering not found ([QUICKSTART](QUICKSTART.md#on-demand-libraries) lists the settings and gates). Nothing is cloned during the call: the answer says the library is being indexed, and later lookups report its state without starting anything or spending quota.

- `resolve-library-id` and `GET /v2/libs/search` look a `libraryName` up when no operator library's ID matches it exactly (its last ID segment, lowercased, alphanumerics only, a trailing `js` ignored; a title matching it stops nothing) and it looks like a package name (`^[A-Za-z0-9@][A-Za-z0-9._@/-]{0,99}$`). The registries (npm, PyPI, crates.io, Packagist, RubyGems, the Go module proxy and Maven Central) are asked at once, within half of `ONDEMAND_RESOLVE_SECONDS` (the rest reads the stars of the repositories they name), and each speaks for its own ecosystem, so they never vote. A repository a registry's repository field names is taken as it is, a homepage only when the repository has the package's name. Every repository named needs `ONDEMAND_MIN_STARS_SEARCH` stars, a lone one too (stars the host did not give count as 0), unless its GitHub owner is one of `ONDEMAND_TRUSTED_OWNERS` and the GitHub API answered for it. Of those, the ones whose name is the asked name are weighed alone unless another has ten times the stars of the best of them, and the one with at least twice the runner-up's stars wins. Anything closer answers nothing. A Maven group anyone can claim (`io.github.*`, `com.github.*`, `io.gitlab.*`, `com.gitlab.*`, `io.gitee.*`, `io.bitbucket.*`) answers a bare artifact name only when no other group publishes it. With none and `ONDEMAND_LLMSTXT` on (it is off unless set), the `/llms.txt` of the homepage when a single registry knows the name; and only for a name no registry knows, a GitHub repository with exactly that name, at least `ONDEMAND_MIN_STARS_SEARCH` stars, neither a fork nor archived. What a name stood for is remembered for `ONDEMAND_NAME_TTL_HOURS`, then looked up again.
- A lookup that has no library to list first (nothing found, refused, over quota, the pending cap reached) lists only the libraries the name is (the same exact-match rule), never a near name: `laravel-aws` is no answer to `laravel-gcp`. A served library the name stands for is listed first. A queued or failed one comes after the operator's libraries the name matches (served, they answer now) and before everything else, on-demand libraries of that name the lookup resolved away from included, and the near names.
- `query-docs` and `GET /v2/context` read an `/owner/name` ID that no library has as `https://github.com/owner/name`, which needs `ONDEMAND_MIN_STARS_SEARCH` stars like a search hit unless its owner is one of `ONDEMAND_TRUSTED_OWNERS`. IDs under `/websites`, `/llmstxt` and `/openapi`, host-qualified IDs, and an unknown version of a known library start nothing (the last keeps the version fallback above).

| The library | `libs/search` (and `resolve-library-id`) | `query-docs` | `GET /v2/context` |
| --- | --- | --- | --- |
| queued or indexing | listed after the operator's libraries the name matches, else first; `state: "initial"`, `totalSnippets: -1`, the pending text as `description` | `isError: false`, the pending text | `202`, `Retry-After` the wait, the pending text; with `type=json`, `{"state": "indexing", "libraryId", "retryAfter", "message"}` |
| its first run failed | listed as a queued one is, `state: "error"`, the failed text as `description` | `isError: false`, the failed text | `202`, `Retry-After` the time to the retry, the failed text; JSON `state: "error"` |
| refused | not listed | `isError: true`, the rejected text | `404 library_not_found`, the rejected text as `message` |
| over quota | only a library the name is, `429 rate_limited` with `Retry-After` when there is none; the tool, when none is listed: `isError: false`, the limited text | `isError: false`, the limited text | `429 rate_limited` with `Retry-After` |
| `ONDEMAND_MAX_PENDING` reached, or nothing found while a registry or the GitHub API did not answer (nothing remembered) | only a library the name is, `503 busy` when there is none, `Retry-After` `ONDEMAND_ETA_SECONDS`, the limited text; the tool, when none is listed: the limited text | `isError: false`, the limited text | `503 busy`, `Retry-After` `ONDEMAND_ETA_SECONDS`, the limited text |
| not found anywhere | only a library the name is | not found | not found |

The texts:

- pending: `{id} is being indexed. This is not an error. Ask again in about {n} seconds with the same library ID; until then there is no documentation to return.` `{n}` is `ONDEMAND_ETA_SECONDS` less the time since the library was queued, at least 15.
- failed: `Indexing {id} failed: {reason}. It will be tried again in about {m} minutes. This is not an error in your request.` (`1 minute` in the singular). The first lookup `ONDEMAND_RETRY_MINUTES` after the failure starts a new run. A library with nothing served answers as failed with the reason `the indexer is not running` once its version has not changed, and no on-demand run has moved (started, saved an embedding batch, ended), for three times `ONDEMAND_STALE_MINUTES`.
- rejected: `{id} cannot be indexed: {reason}.`, the reason being `licence {spdx id or none} is not an OSI-approved licence we index`, `it is not allowed on this server`, `the repository is not public`, `the repository is archived`, `the repository is 5 GB or more`, `the repository has fewer than {n} stars`, for a first run past a cap `over the limit of {n} snippets across the library's versions`, the operator's reason for a library they disallowed, or `removed at the owner's request` for one taken down, which no lookup of its ID or its repository brings back.
- limited: `New libraries are being added at a limited rate. Try this lookup again in about {m} minutes.` (`1 minute` in the singular).

The upstream client prints no `Code Snippets` line for `totalSnippets: -1` and ignores `state`, so the pending entry reads as an ordinary result whose description says to ask again; context9's own tool text leaves the line out the same way. The client treats any `2xx` from `/v2/context` as the answer, so the `202` body reaches the agent as the tool's text with `isError: false`.

## Adding a repository (ours)

`POST /api/v2/add/repo/{provider}` is context9's own route, not a Context7 one: upstream's shape is unknown, so this is operator-only until public submissions (M5). It registers a git library and queues `IndexLibraryVersion` (unique key `index.{version_id}`); nothing is cloned in the request. `provider` is `github` (the URL must be on github.com), `gitlab` (gitlab.com), `bitbucket` (bitbucket.org) or `git` (any public host). Throttled at 10 requests a minute per client (bucket `add`). Error bodies use the shape above and never repeat the request:

| Status | `error` | When |
| --- | --- | --- |
| 404 | `not_found` | `INGEST_ADMIN_TOKEN` is unset (the route is off) |
| 401 | `unauthorized` | the bearer token is missing or wrong (compared as SHA-256 digests) |
| 400 | `invalid_request` | unknown provider, a body without a `url` string, a URL that is not public https, not on the provider's host or not `https://host/owner/name` (user info, a query, a fragment or a `\` included), or a `ref` that is not a branch or tag name |
| 409 | `conflict` | the library is already added, or its ID belongs to another repository |
| 429 | `rate_limited` | throttled |

## Submissions (ours)

`POST /api/v2/submissions` is context9's own route: a signed-in user's API key submits a repository to index (a browser's form comes later, on a web route with a session). The body is JSON `{"repoUrl": "…"}`, at most 300 characters and 4 KB, an https repository URL or `owner/name` on GitHub. The registries and the GitHub API are asked within the on-demand timeouts; nothing is cloned in the request. [QUICKSTART](QUICKSTART.md#submitting-a-library) has the rules.

| Status | Body | When |
| --- | --- | --- |
| `202` | `{"state": "queued", "libraryId": "/owner/name"}` | a registry names the GitHub repository: it is queued as an on-demand lookup would be ([above](#unknown-libraries-on-demand)), or was already |
| `202` | `{"state": "pending_review", "libraryId": "/owner/name"}` | it waits for an operator, or already did |
| `200` | `{"state": "existing", "libraryId": "/owner/name"}` | a library has the ID |
| `401` | `unauthorized`, `WWW-Authenticate: Bearer` | no key (or a bearer token that is not a `ctx9sk-` key), or a refused key ([Authentication](#authentication)) |
| `422` | `{"error": "rejected", "message": "<reason>"}` | it cannot be indexed: on-demand's reasons ([above](#unknown-libraries-on-demand)), `the repository does not exist or is not public`, `it is not a repository URL, such as https://github.com/owner/name`, `the GitHub account is not 30 days old yet`, `removed at the owner's request` (a takedown of its ID or its URL), or the stored reason of a rejection in the last 30 days (an operator's, or the checks') |
| `422` | `{"message", "errors": {"repoUrl": [...]}}` | `repoUrl` is missing or over 300 characters |
| `429` | `rate_limited`, `Retry-After` | the GitHub account's `LIMIT_SUBMISSIONS_PER_DAY`, the key's minute, or, for a repository a registry names, the on-demand quota |
| `503` | `busy`, `Retry-After` | 200 submissions wait for review, `ONDEMAND_MAX_PENDING` is reached, or the GitHub API did not answer; nothing is kept |

`GET /api/v2/submissions` answers the caller's own newest 50: `{"submissions": [{"repoUrl", "libraryId", "state", "reason", "createdAt"}]}`, `state` being `queued`, `pending_review`, `approved`, `rejected`, `indexed` or `failed`. A queued or approved submission shows its library's state: `indexed` once served, `failed` (with the reason) when its first run failed or the library was removed, `rejected` when it was withdrawn. An operator's review leaves its reason: why it was rejected, or the approval's note while the library waits for its first run.

## Reports (ours)

`POST /api/v2/reports` is context9's own route: a signed-in user's API key reports a library to the operator (a browser reports from the library's page through the form at `/report?library=<id>`, which posts to `POST /report` with its session, under the same rules and limits). The body is JSON `{"slug": "/owner/name", "reason": "abuse" | "licence" | "private" | "injection" | "other", "text": "…"}`, `text` optional and at most 1,000 characters, the body at most 8 KB. The text is kept without control characters (but newlines and tabs), zero-width characters and bidirectional overrides; the reporter is kept as their user id only. [SECURITY-MODEL](SECURITY-MODEL.md#moderation) has what the operator does with it.

| Status | Body | When |
| --- | --- | --- |
| `201` | `{"state": "received", "libraryId": "/owner/name"}` | kept |
| `401` | `unauthorized`, `WWW-Authenticate: Bearer` | no key, or a refused one |
| `404` | `library_not_found` | no library has this ID |
| `413` | | the body is over 8 KB |
| `422` | `{"message", "errors": {...}}` | `slug` missing, `reason` not one of the five, `text` over 1,000 characters |
| `429` | `rate_limited`, `Retry-After` | the GitHub account's `LIMIT_REPORTS_PER_DAY` (5), everyone's 500 a day, or the key's minute |

## Refreshing a library (ours)

`POST /api/v2/refresh` checks a library's versions now, as the scheduled refresh does: a git version starts a run (unique key `index.{version_id}`) only when `git ls-remote` shows its ref at a commit other than the served one; any other source always starts one, which ends without a new generation when the content digest is the same. `force: true` starts a run for every checked version. `version` (or a version in `libraryId`) checks only the version with that label. The body names a library, never a URL. Throttled at 10 requests a minute per client (bucket `refresh`).

| Status | `error` | When |
| --- | --- | --- |
| 404 | `not_found` | `INGEST_ADMIN_TOKEN` is unset (the route is off) |
| 401 | `unauthorized` | the bearer token is missing or wrong |
| 400 | `invalid_request` | the body is not JSON with a `libraryId` string |
| 400 | `invalid_library_id` | `libraryId` is not `/owner/repo[/version]` |
| 404 | `library_not_found` | no library has this ID |
| 404 | `version_not_found` | the library has no version with this label |
| 409 | `conflict`, `removed at the owner's request` | the library was taken down |
| 429 | `rate_limited` | throttled |

A library disallowed by an operator, the licence check or a cap is checked like any other, and its runs fail at once with the reason: only `library:remove` ends such a disallow. Only the owner's `disallow` is lifted by a run, once their `context9.json` drops it.

## GitHub webhook (ours)

`POST /api/v2/webhooks/github` is off (`404 not_found`) until `INGEST_WEBHOOK_SECRET` is set, and the same secret goes in the webhook's settings on GitHub, with content type `application/json`. The signature (`X-Hub-Signature-256: sha256=<hex>`, HMAC-SHA256 of the raw body) is verified in constant time before the handler reads anything; a missing or wrong one is `401 unauthorized`. A body over 2 MB is `413` before it is hashed. A JSON-typed body with invalid syntax is `400` from the framework, which checks JSON syntax before any route code runs. Throttled at 60 requests a minute per client (bucket `webhook`).

- `ping`: `200 {"ok": true}`.
- `push`: the library is found by the ID of `repository.html_url` (`400 invalid_request` without one); each of its versions is checked as by the refresh route, so the payload's `after` SHA and `ref` are never trusted. `202` with the counts; a repository context9 has not added, and a library taken down or disallowed by an operator, the licence check or a cap, are `202` with `checked: 0`, and nothing is created. A library its owner disallowed or moved is checked, so their push lifts either once their `context9.json` does. A replayed delivery starts no second run.
- Any other event: `202 {"ignored": true}`.

## Feedback

`POST /api/v2/feedback` takes the body upstream's client sends for its experimental `submit-docs-feedback` tool, and context9's own `/mcp` lists the same tool with the same arguments. Both are off by default: with `FEEDBACK_ENABLED` unset the route answers as an unknown path and the tool is not listed (a call to it is a JSON-RPC "Unknown tool" error). Ratings are anonymous: no query text is kept (the body's `query` is accepted and dropped), only the score, issue, tool, comment, the client (`api` or `mcp`) and the caller's network as a keyed hash (HMAC-SHA256 under `APP_KEY`), to count a network's ratings once (a new `APP_KEY` makes later ratings count as new networks); the limits keep only hashed keys. A rating of the last 365 days counts toward the library's trust score, at most the newest 3 per network (an IPv4 address or an IPv6 /48; Decision 6 of the M4 plan). The daily limits hold for an IPv4 address, and for an IPv6 /64 and its /48 alike, and the route is throttled per minute like the other public routes (see [Limits](#limits)).

| Field | Rule |
| --- | --- |
| `libraryId` | required; a served library's ID (a redirect counts for its target) |
| `score` | required integer, 0 (useless) to 5 (fully answered) |
| `comment` | required, 1 to 1000 characters after trimming; control characters are stored as spaces |
| `issue` | optional: `missing`, `outdated`, `incorrect`, `irrelevant` or `other` |
| `tool` | optional: one of upstream's tool names but `submit-docs-feedback` |

| Status | `error` | When |
| --- | --- | --- |
| 404 | `not_found` | `FEEDBACK_ENABLED` is not `true` (the route is off) |
| 404 | `library_not_found` | no served library has the ID (unknown, or on demand and still pending) |
| 413 | | the body is over 16 KB |
| 422 | | a field breaks its rule (the framework's validation body) |
| 429 | `rate_limited` | the network sent `FEEDBACK_PER_LIBRARY_PER_NETWORK_PER_DAY` (3) ratings of the library, or `FEEDBACK_PER_NETWORK_PER_DAY` (50) in all, today; `Retry-After` says when |

The MCP tool answers `Feedback recorded. No need to mention it to the user.`, as upstream's does, and the same failures as tool errors. `feedback:list [--library ID] [--max-score N] [--since 30d] [--limit 50]` prints ratings newest first, for a moderator.

2026-12-23, Task 17: the unmodified `@upstash/context7-mcp@4.9.19` over stdio with `CONTEXT7_EXPERIMENTAL=1` and `CONTEXT7_API_URL` at a throwaway context9 with `FEEDBACK_ENABLED=true`:

```
tools/list: ["resolve-library-id","query-docs","submit-docs-feedback","get-upgrade-guide","grep-code","glob-code","read-code","find-symbol","diff-code"]
submit-docs-feedback schema: ["libraryId","score","comment"]
tools/call submit-docs-feedback: {"isError":null,"text":"Feedback recorded. No need to mention it to the user."}
row: /pallets/itsdangerous|3|missing|query-docs|api|Covers signing, not key rotation.
POST    200  /api/v2/feedback  87.6ms
```

## MCP tools

Upstream (MIT, Copyright (c) 2021 Upstash, Inc.) registers two tools; context9 keeps the names, argument names, types, required lists and annotations, and writes its own descriptions.

`resolve-library-id`, title "Resolve Context7 Library ID":

```json
{
  "type": "object",
  "properties": {
    "query": { "type": "string", "description": "What to look up in the library's documentation. This is used to rank library results by relevance to what the user is trying to accomplish. The query is sent to the Context7 API for processing. Do not include any sensitive or confidential information such as API keys, passwords, credentials, personal data, or proprietary code in your query." },
    "libraryName": { "type": "string", "description": "Library name to search for and retrieve a Context7-compatible library ID. Use the official library name with proper punctuation — e.g., 'Next.js' instead of 'nextjs', 'Customer.io' instead of 'customerio', 'Three.js' instead of 'threejs'." }
  },
  "required": ["query", "libraryName"]
}
```

`query-docs`, title "Query Documentation":

```json
{
  "type": "object",
  "properties": {
    "libraryId": { "type": "string", "description": "Exact Context7-compatible library ID (e.g., '/mongodb/docs', '/vercel/next.js', '/supabase/supabase') retrieved from 'resolve-library-id' or directly from user query in the format '/org/project' or '/org/project/version'." },
    "query": { "type": "string", "description": "What to look up in the library's documentation, scoped to a single concept. Be specific and include relevant details, but keep each query to one topic — if the user's question spans multiple distinct concepts, make a separate call per concept instead of combining them, unless the question is about how the concepts interact. Good: 'How to set up authentication with JWT in Express.js' or 'React useEffect cleanup function examples'. Bad (too vague): 'auth' or 'hooks'. Bad (too broad): 'routing and auth and caching in Next.js'. The query is sent to the Context7 API for processing. Do not include any sensitive or confidential information such as API keys, passwords, credentials, personal data, or proprietary code in your query." },
    "language": { "type": "string", "description": "Programming language the user is writing code in, such as 'Python', 'TypeScript', 'Go', or 'C#'. Ranks code examples in that language first. Leave it out when the language is unknown or does not apply." },
    "version": { "type": "string", "description": "Version of the library the user's project uses or the question names, as written there, such as '15.4.3', '^15.4.3' or '14'. Pass it here, not as a suffix of libraryId. Leave it out for the latest documentation." }
  },
  "required": ["libraryId", "query"]
}
```

Both tools: `annotations: {readOnlyHint: true, destructiveHint: false, openWorldHint: true, idempotentHint: true}`. With `FEEDBACK_ENABLED=true` a third, `submit-docs-feedback` (see [Feedback](#feedback)), is listed with upstream's arguments and annotations: `readOnlyHint: false`, `destructiveHint: false`, `openWorldHint: true`, `idempotentHint: false`.

Argument aliases the upstream server rewrites before validation (`lib/tool-args.ts`): on both tools `query` ← `userQuery`, `question`; on `query-docs` `libraryId` ← `context7CompatibleLibraryID`, `libraryID`, `libraryName`.

Upstream description facts context9 keeps, in its own words: call `resolve-library-id` before `query-docs` unless the user gave an ID in the form `/org/project` or `/org/project/version`; each result lists ID, name, description, snippet count, source reputation and benchmark score; choose by name match, reputation, snippet coverage and relevance; call each tool at most 3 times per question; pass `language` when known and `version` when the project names one; the answer says which version it served.

`tools/call` results are `{content: [{type: "text", text}], isError}`; `query-docs` returns the API text as is.

## Conformance check

2026-12-23, Task 10: the published `@upstash/context7-mcp@4.9.19` (the same version as the reference clone, installed unmodified from npm) over stdio, with `CONTEXT7_API_URL=http://127.0.0.1:<port>/api`, against context9 serving `/pinojs/pino` (457 snippets, real `nomic-embed-text` embeddings). The driver sent `initialize`, `tools/list` and four `tools/call` requests.

| Call | Result |
| --- | --- |
| `tools/list` | `resolve-library-id` (required `query`, `libraryName`) and `query-docs` (required `libraryId`, `query`) |
| `resolve-library-id` `{libraryName: "pino", query: "structured JSON logging"}` | `isError: false`; one result block: `- Title: pino`, `- Context7-compatible library ID: /pinojs/pino`, `- Code Snippets: 457`, `- Source Reputation: Unknown` (no trust score yet) |
| `query-docs` `{libraryId: "/pinojs/pino", query: "How do I redact sensitive fields from logs?"}` | `isError: false`; our text as is: `### Redaction`, `Source:` a commit-pinned GitHub URL, the description, a `js` fence, 32-dash separators |
| `query-docs` `{libraryId: "/pinojs/pino/v9", query: "child loggers"}` | `isError: false`; starts with `Note: version v9 is not indexed; showing latest.` |
| `query-docs` `{libraryId: "/acme/missing", query: "anything"}` | `isError: true` with our 404 `message` (the client turns API errors into tool errors) |

The server log showed `GET /api/v2/libs/search` and `GET /api/v2/context` (359 ms warm, 1.14 s with a cold model), plus one `GET /api/v2/mcp/experimental-tools` at startup, which context9 does not serve: the client logs `Could not read your experimental tools choice: … HTTP 404` and lists only the two tools above. Nothing else differed.

2026-12-23, M3: the same `@upstash/context7-mcp@4.9.19` over stdio against context9 serving `/local/m3demo` at `latest` (main) and `v15.4.3` (a tag), real embeddings. `tools/list` was unchanged (`query-docs` takes `libraryId`, `query`, `language`, `version`), and every call was `isError: false`:

| `query-docs` `{libraryId: "/local/m3demo", query: "how are routes declared", …}` | Result |
| --- | --- |
| `version: "^15.4.3"` | `Note: version ^15.4.3 resolved to v15.4.3.`, then the tag's `### Routing` snippet (`Source:` at the tag's commit) |
| `version: "15.4.3"` | the tag's snippet, no note |
| no `version` | `latest`'s snippet, no note |
| `version: "v14"` | `Note: version v14 is not indexed; showing latest.`, then `latest`'s snippet |

2026-12-23, on-demand (T42): the same `@upstash/context7-mcp@4.9.19` over stdio, driven by `scripts/demo.sh` on a clean database with `ONDEMAND_ENABLED=true` and the worker running, asking for `markupsafe`, which the database had never seen. The client leaves `isError` out of a successful result, and every result here was one.

| Call | Result |
| --- | --- |
| `resolve-library-id` `{libraryName: "markupsafe", query: "How do I escape a string for HTML?"}` | one block: `- Context7-compatible library ID: /pallets/markupsafe` (the repository PyPI names), the pending text as `- Description:`, no `Code Snippets` line, `- Source Reputation: Unknown` |
| `query-docs` `{libraryId: "/pallets/markupsafe", query: …}` right after | the `202` body as is: `/pallets/markupsafe is being indexed. This is not an error. Ask again in about 90 seconds …` |
| the same `query-docs` every 15 seconds | `about 75 seconds` at 15 s; at 30 s our snippets, first `### HTML Representations` with `Source:` pinned to commit `4e11127`; the library's row: `origin` `on_demand`, `active`, `BSD-3-Clause`, 41 snippets |
