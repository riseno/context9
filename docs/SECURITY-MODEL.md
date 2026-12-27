# Security model

What a hosted context9 protects, who it protects it from, and the control that holds each path, with the test that shows it (`file::test`, under `tests/`). The takedown policy users read is [TAKEDOWN.md](TAKEDOWN.md); the routes are in [CONTRACT.md](CONTRACT.md).

## Assets

- **What agents read.** Every snippet, title and library description reaches a coding agent as context it may act on; text that steers an agent is the main harm a docs server can do.
- **The box's capacity.** Worker time (clones, parsing, embedding), disk, the embedding server, the GitHub API's hourly allowance, and the operator's review queue.
- **Accounts.** API keys (a key is a credential until revoked), operator sessions, and the personal data kept: a GitHub numeric id and login per user, and the date the GitHub account was created (`github_created_at`, which the 30-day key rule needs), nothing else (no email, name, avatar, OAuth token or client address). Deleting the account (`POST /account/delete`) removes them and the keys; the account's submissions and reports stay without them, and the hashed per-account daily limit counters expire on their own within a day (`web_pages::deleting_my_account_removes_keys_and_login`).
- **The operator's secrets.** `APP_KEY`, `INGEST_ADMIN_TOKEN`, `INGEST_WEBHOOK_SECRET`, `GITHUB_TOKEN`, the GitHub OAuth secret, `METRICS_TOKEN`, `ALERT_WEBHOOK_URL` (whose path is often its secret), `SENTRY_DSN`, the database password.
- **What leaves for the operator's own services.** An alert post holds a rule's name and a fixed sentence: no library ID, host or secret (`observability::a_failed_run_raises_it_once_per_six_hours`). A build with `--features sentry` and a `SENTRY_DSN` sends error lines, with no request (body, headers, cookies, query string) and no personal data; the release image has neither.

## Attackers, their paths, and what holds

### An anonymous caller

| Path | What holds | Tests |
| --- | --- | --- |
| Flooding the read routes | `throttle_api`: 60 calls a minute per route and client network (an IPv4 address, an IPv6 /48) | `limits::anonymous_and_keyed_limits_differ`, `limits::a_v6_48_is_one_caller`, `limits::one_route_spent_leaves_the_others` |
| Hammering `/ready`, which is not throttled, for database work or billed embeddings | each process keeps the database outcomes 1 second and the embedder's 15, one check at a time, and embeds nothing while queries are shed or every permit is taken; the body holds check names and outcomes only | `observability::ready_is_cheap`, `observability::ready_body_has_no_secret_or_host` |
| Choosing its own network with `X-Forwarded-For` | the network is the trusted proxy's last hop only; `TRUSTED_PROXIES=*` refuses to start | `client_network::forwarded_for_is_ignored_when_no_proxy_is_trusted`, `client_network::a_spoofed_chain_through_the_proxy_cannot_choose_its_network`, `production_checks::a_wildcard_or_malformed_trusted_proxy_is_a_problem` |
| Making the box clone and embed (on-demand lookups) | per-network hourly quota, global hourly and daily caps, the pending cap, the name's shape, per-run caps on their own queue | `ondemand_request::per_ip_limit`, `ondemand_request::global_limit`, `ondemand_request::pending_cap`, `ondemand_request::concurrent_misses_never_pass_the_cap`, `ondemand_request::hostile_names_never_reach_the_network`, `ondemand_caps::an_on_demand_run_stops_at_its_snippet_cap`, `ondemand_caps::on_demand_runs_use_their_own_queue` |
| Running up the hosted embedding bill with unique queries, or filling `LIBRARY_CAP` with lookups | `QUERY_EMBED_TOKENS_PER_DAY`, past which queries answer from full text while index runs still embed; `ONDEMAND_GLOBAL_PER_DAY` (30); `ONDEMAND_LIBRARY_CAP` (100), which approvals do not count | `shed::past_the_days_token_budget_queries_go_lexical_and_indexing_still_embeds`, `limits::on_demand_is_narrow_by_default`, `moderation::on_demand_libraries_never_refuse_an_approval` |
| One broad query holding the database | the web server's statements are cancelled after `DB_WEB_STATEMENT_TIMEOUT_MS` (8 s), answered `503 timeout` | `statement_timeout::a_slow_query_is_cancelled_and_answered_as_a_clean_error` |
| Recovering caller addresses from a database copy | rate limits are keyed by the HMAC of the network under `APP_KEY`, as the access log and feedback are | `limits::rate_limit_buckets_are_keyed_with_a_secret`, `feedback::stored_client_networks_are_hashed_by_the_upgrade` |
| Guessing keys | a `ctx9sk-` key that is unknown is a `401` counted against the network | `api_keys::an_unknown_ctx9sk_key_answers_401`, `api_keys::a_refused_key_spends_the_callers_quota` |
| Writing anything | no anonymous writes: submissions and reports need a key, operator actions a listed GitHub id | `submissions::an_anonymous_submit_is_401`, `moderation::a_report_is_stored_and_listed_for_the_operator`, `moderation::a_non_operator_gets_403_on_every_action` |
| The operator's machine routes and the webhook | `INGEST_ADMIN_TOKEN` (compared as digests), the webhook's HMAC verified before anything is read | `api_refresh::wrong_or_missing_token_is_401`, `webhooks::bad_signature_is_401_and_parses_nothing` |
| Reading `/metrics`, which is not throttled or gated | `404` while `METRICS_TOKEN` is unset (the hosted profile; production refuses one under 32 characters), else `401` without it, compared in constant time, before any work; for the token, the database's figures within 2 seconds. Labels are route templates and fixed words: no library ID, query, key or address | `observability::metrics_are_off_without_a_token`, `observability::metrics_need_the_token`, `observability::metric_labels_never_contain_request_data` |
| Large bodies | `LimitBody` per route, a `413` before the body is read | `webhooks::oversized_body_is_413_before_hashing`, `moderation::report_text_is_capped_and_controls_are_stripped` |

### A malicious package owner

| Path | What holds | Tests |
| --- | --- | --- |
| Squatting a package name, or buying stars, to have a repository served for a popular name | the star floor on every repository found on demand, a registry speaks only for its ecosystem, the trust score weighs what an owner cannot set, and the takedown (accepted risk R1) | `ondemand_request::an_id_needs_as_many_stars_as_a_search_hit`, `ondemand_request::a_trusted_owner_skips_only_the_star_floor`, `moderation::takedown_survives_a_reindex_request` |
| A huge repository or crawl | the GitHub size before the clone, the clone's byte cap, file and snippet caps, all within the on-demand ones | `submissions::a_5gb_repo_is_rejected_before_any_clone`, `ingest_git::clone_over_the_transfer_cap_errors_and_cleans_up`, `ondemand_caps::a_repository_past_the_operator_cap_is_withdrawn_at_once`, `ondemand_caps::an_on_demand_crawl_stops_at_its_byte_cap` |
| A licence context9 may not index | an on-demand library needs an OSI-approved licence, from its file else the host | `ondemand_license::on_demand_repo_without_a_licence_is_disallowed`, `ondemand_license::on_demand_proprietary_text_is_rejected` |
| `context9.json` tricks: another library's title, many versions, a redirect onto another library | an on-demand library keeps its repository's name and indexes one version; a tag's config cannot disallow or redirect; a bad redirect is a warning | `ondemand_caps::a_lookup_never_queues_more_than_one_version`, `versions_index::a_tag_config_cannot_disallow_or_redirect_the_library`, `index_library_version::invalid_or_self_redirect_is_a_warning_and_indexes` |
| Undoing an operator's disallow: a push, a run queued before it, a `context9.json` that allows the library | no run of a library disallowed by anyone but its owner indexes it: each fails before it fetches and again before it serves, and a push checks none; only `library:remove` ends the disallow | `moderation::disallow_ends_serving_at_once`, `moderation::a_run_after_a_disallow_ends_at_once`, `moderation::a_run_staging_at_a_withdrawal_serves_nothing` |
| Coming back after a takedown, under the same ID or URL | the takedown is kept by both and checked by every run, lookup, submission, approval, refresh and push, the scheduled refresh included, and an operator's `library:add` of it fails its run | `moderation::takedown_survives_a_reindex_request`, `moderation::a_run_staging_at_a_withdrawal_serves_nothing`, `moderation::a_taken_down_operator_library_is_neither_looked_up_nor_checked` |
| A withdrawn library's other versions | a run of any version answers the default version's reason | `ondemand_license::another_version_of_a_withdrawn_library_fails_with_its_reason` |

### Malicious repository content

| Path | What holds | Tests |
| --- | --- | --- |
| Text that steers an agent ("ignore previous instructions", a chat template, tool-call XML, `curl … \| sh`) | `safety::screen` at snippet write flags it per library (`library_flags`), for the operator; the text is kept, as documentation about these is legitimate (accepted risk R4) | `safety_screen::an_injection_phrase_is_flagged_not_removed`, `safety_screen::an_ordinary_security_tutorial_is_flagged_but_still_served` |
| Text hidden from a reader: bidirectional overrides, zero-width, invisible and control characters (the set is under R4) | stripped from every snippet's title, description, content, code and fence language, the document title, the library description and an operator library's `projectTitle` before they are stored, so nothing served has them | `safety_screen::bidi_and_zero_width_characters_are_removed`, `safety_screen::the_pipeline_stores_the_screened_text` |
| Input that is slow to process | the screen is linear in its input (the `regex` crate's automata); a code block is cut to fit | `safety_screen::a_10k_character_line_is_not_quadratic`, `index_library_version::oversized_code_block_is_cut_to_fit` |
| NUL and broken fields in the owner's metadata | replaced or dropped field by field; the run indexes | `index_library_version::one_bad_field_does_not_fail_the_library` |
| `rules` written to agents | screened for control characters, capped, and stored only, not served | `index_library_version::rules_are_screened_and_stored` |
| Symlinks and submodules pointing outside the checkout | not checked out, not followed | `ingest_git::symlinks_are_not_checked_out`, `index_library_version::config_symlink_is_not_followed`, `net::read_bounded_refuses_symlinks_fifos_and_big_files` |
| Content that got through | anyone with a key reports it; the operator disallows or takes it down, which ends serving at once | `moderation::a_report_is_stored_and_listed_for_the_operator`, `moderation::disallow_ends_serving_at_once` |

### A submitter

| Path | What holds | Tests |
| --- | --- | --- |
| Many submissions or reports | 5 a day per GitHub account each (signing in anew lifts nothing), at most 200 waiting for review, 500 reports a day in all, a GitHub account 30 days old | `submissions::five_a_day_per_user`, `submissions::the_daily_quota_follows_the_github_account`, `submissions::the_global_pending_review_queue_is_capped_at_200`, `moderation::five_reports_a_day_per_github_account`, `submissions::a_github_account_younger_than_30_days_cannot_submit` |
| Using a submission to spend on-demand's capacity | a submission a registry names spends the on-demand quota; any other waits for an operator | `submissions::a_named_repo_spends_the_on_demand_quota`, `submissions::an_unnamed_repo_waits_for_the_operator` |
| Submitting a rejected or taken-down repository again | a rejection answers for 30 days, a takedown for ever | `moderation::reject_records_a_reason_and_blocks_the_slug_for_30_days`, `moderation::takedown_survives_a_reindex_request` |
| Getting a repository past review | approval waives only the star floor: the policy, a takedown and GitHub's view are checked again, and the licence gate runs on the first index | `moderation::approve_queues_the_library_and_waives_only_the_star_floor` |
| A report's text | at most 1,000 characters, screened before it is stored; the reporter is kept as a user id only | `moderation::report_text_is_capped_and_controls_are_stripped`, `moderation::a_report_is_stored_and_listed_for_the_operator` |
| Buying old GitHub accounts | accepted risk R3: the global caps bound what any number of accounts can do | `limits::many_keys_do_not_lift_the_global_ondemand_cap`, `limits::many_keys_do_not_lift_the_daily_ondemand_cap` |

### A leaked key or operator session

| Path | What holds | Tests |
| --- | --- | --- |
| Using a leaked key | it raises limits and attributes submissions and reports, and unlocks nothing; revoked, it is refused from the next request | `api_keys::a_revoked_key_answers_401_with_a_bearer_challenge`, `limits::a_key_spends_its_own_ondemand_quota_not_its_networks` |
| Finding a key in a log, an error or the database | stored as its SHA-256 only, never logged or shown again; a request's access line says only whether a key came | `api_keys::a_key_is_stored_only_as_a_hash`, `api_keys::no_key_text_in_logs_or_errors`, `observability::the_authorization_header_never_appears`, `web_pages::the_new_key_is_shown_once_in_flash_only` |
| A stolen operator session | operator routes need the session, a CSRF-checked request and a GitHub id in `OPERATOR_GITHUB_IDS`, read on every request: taking the id off the list and restarting ends it; 60 actions a minute | `moderation::removing_an_operator_from_the_env_takes_effect_on_the_next_request`, `moderation::a_non_operator_gets_403_on_every_action` |

### Another website

| Path | What holds | Tests |
| --- | --- | --- |
| Making a signed-in user's browser post to context9 (CSRF) | every web route that changes state is in the `web` group, whose `PreventRequestForgery` refuses a request that is not same-origin and lacks the session's token (`403`, `X-CSRF-Error: token-mismatch`); the session and `XSRF-TOKEN` cookies are `SameSite=Lax` and `Secure`, the session cookie `HttpOnly` (production refuses an `APP_URL` that is not `https://`, `SESSION_SECURE_COOKIE=false`, `SESSION_HTTP_ONLY=false` and `SESSION_SAME_SITE=none`) | `web_pages::a_post_without_a_csrf_token_is_refused`, `auth_github::the_session_cookie_is_httponly_secure_and_lax`, `production_checks::an_insecure_session_cookie_is_a_problem`, `production_checks::a_session_cookie_scripts_can_read_is_a_problem`, `production_checks::a_session_cookie_sent_cross_site_is_a_problem` |

### A compromised box

Everything on it is exposed, and nothing in the application holds against that: its secrets, the database, the checkouts. What limits the damage is what was never kept: no email addresses, OAuth tokens or client addresses (`auth_github::login_creates_a_user_with_only_id_and_login`, `auth_github::no_token_is_stored`, `session_privacy::a_session_row_holds_no_address_or_user_agent`, `client_network::a_lookup_leaves_the_callers_address_out_of_jobs_and_runs`; a log line names a network by its keyed hash, `observability::the_full_ip_never_appears`), and keys only as hashes. A production boot refuses an unsafe environment (`production_checks::an_unsafe_production_environment_stops_the_server_the_worker_and_the_scheduler`). Recovery: rebuild the box from the image and last night's backup, rotate every secret above and the GitHub OAuth secret, and revoke every API key (`UPDATE api_keys SET revoked_at = now() WHERE revoked_at IS NULL`), as one in memory may have been read. Accepted risk R5.

## Fetch and crawl safety

Repository content is data, never run (PLAN §5).

- **Git** runs with hooks off (`core.hooksPath=/dev/null`, `--template=`), no submodules (`--no-recurse-submodules`), `GIT_TERMINAL_PROMPT=0`, no credential helper, https only (`protocol.allow=never` but https; `file` only with `INGEST_ALLOW_LOCAL`), no redirects, no symlinks, a depth-1 filtered clone, and connects to the address that was checked (`http.curloptResolve`): `ingest_git::https_only_unless_local_allowed`, `ingest_git::private_hosts_are_rejected`, `ingest_git::git_connects_to_the_pinned_address_not_a_fresh_lookup`, `ingest_git::symlinks_are_not_checked_out`.
- **SSRF guard.** Every HTTP fetch and clone goes to public addresses only, checked again on every redirect, and ignores proxy settings: `net::private_and_special_addresses_are_rejected`, `net::redirects_are_followed_and_rechecked`, `net_proxy::fetches_ignore_proxy_settings`, `ingest_website::private_start_url_is_refused`, `ingest_website::a_robots_txt_redirected_to_a_private_address_is_refused`.
- **Caps.** The clone's transfer and checkout bytes, files, total bytes and snippets per library (smaller on demand), crawl pages, depth and time, a timeout on every request and command, and bodies cut at their cap: `ingest_git::clone_over_the_transfer_cap_errors_and_cleans_up`, `ingest_git::checkout_over_the_clone_cap_errors_before_writing`, `ingest_git::clone_times_out_and_errors_cleanly`, `net::body_over_the_cap_is_aborted`, `ingest_website::page_cap_warns_and_keeps_what_was_fetched`, `ingest_website::time_cap_warns_and_keeps_what_was_fetched`, `ondemand_caps::github_api_body_over_1mb_is_refused_without_reading_it_all`.
- **llms.txt and websites** are never queued by a lookup (`ONDEMAND_LLMSTXT` is off, `ondemand_caps::llmstxt_fallback_is_off_by_default`): such a source has no licence to check and may be on any host, so it comes in only as an operator's library (`library:add --kind llmstxt`), and like any library it can be reported, disallowed and taken down.

## Why a library is refused

Each reason a repository or library is refused, as the caller reads it, and the test that shows it.

| Reason | Where | Test |
| --- | --- | --- |
| `it is not allowed on this server` | `ONDEMAND_HOSTS`, `ONDEMAND_DENY`, `ONDEMAND_ALLOW` | `submissions::an_unallowed_host_is_rejected`, `ondemand_request::a_denied_library_is_rejected_without_a_licence_request`, `ondemand_request::a_repository_off_the_allowed_hosts_is_rejected` |
| `the repository is not public` | GitHub's API record | `submissions::a_private_repo_is_rejected_with_the_same_text_as_on_demand`, `ondemand_request::archived_private_huge_and_proprietary_repositories_are_rejected` |
| `the repository does not exist or is not public` | GitHub answers 404 (a submission or an approval) | `submissions::a_private_repo_is_rejected_with_the_same_text_as_on_demand` |
| `the repository is archived` | GitHub's API record | `ondemand_request::archived_private_huge_and_proprietary_repositories_are_rejected` |
| `the repository is 5 GB or more` | GitHub's API record, before any clone | `submissions::a_5gb_repo_is_rejected_before_any_clone` |
| `the repository has fewer than {n} stars` | on-demand's star floor; a submission waits for review instead, and approval waives it | `ondemand_request::an_id_needs_as_many_stars_as_a_search_hit`, `submissions::a_named_repo_below_the_star_floor_waits_for_the_operator` |
| `licence {id or none} is not an OSI-approved licence we index` | GitHub's licence, before the clone and again at approval; the licence file at the first run | `submissions::a_non_osi_licence_is_rejected`, `ondemand_license::on_demand_repo_without_a_licence_is_disallowed`, `moderation::approve_queues_the_library_and_waives_only_the_star_floor` |
| `over the limit of {n} snippets across the library's versions` | a first on-demand run past its snippet cap (past the files or bytes cap the best files are indexed) | `ondemand_caps::an_on_demand_run_stops_at_its_snippet_cap`, `ondemand_caps::a_repository_past_the_files_cap_keeps_the_best_files` |
| `no documentation files found`, `no documentation snippets found` | the run | `index_library_version::repo_without_docs_errors`, `index_library_version::repo_without_snippets_errors` |
| `library disallowed by its owner`, `library moved to {id}` | the owner's `context9.json` | `index_library_version::disallow_removes_content_and_survives_reindex`, `index_library_version::redirect_sets_state_and_target` |
| `it is not a repository URL, such as https://github.com/owner/name` | a submission | `submissions::an_unreadable_or_overlong_url_is_refused` |
| `the GitHub account is not 30 days old yet` | a submission or a report | `submissions::a_github_account_younger_than_30_days_cannot_submit`, `api_keys::a_young_github_account_cannot_make_a_key` |
| the operator's reason, for 30 days | a rejected submission | `moderation::reject_records_a_reason_and_blocks_the_slug_for_30_days`, `submissions::a_rejected_repo_is_not_retried_for_30_days` |
| the operator's reason, until the library is removed | a disallowed library | `moderation::disallow_ends_serving_at_once`, `moderation::a_run_after_a_disallow_ends_at_once` |
| `removed at the owner's request`, for ever | a takedown | `moderation::takedown_survives_a_reindex_request`, `moderation::a_run_staging_at_a_withdrawal_serves_nothing` |

## Moderation

An operator is a signed-in user whose GitHub id is in `OPERATOR_GITHUB_IDS`. The actions are web routes, not API ones: each needs the session and passes CSRF protection, takes a required `reason` of at most 500 characters, and answers `{"state", "libraryId"}` to a client that wants JSON, or redirects a browser back with the outcome as the `status` flash; 60 a minute. Each action writes one log line with the target `audit`: the operator's login, the action (`approve`, `approve_refused`, `reject`, `disallow`, `takedown`), the submission or library, and the reason's length, never its text nor who asked for a takedown (`moderation::every_operator_action_is_audited_without_its_text`). A withdrawal and a run's finalize lock the library's row, so one lands wholly before the other.

- **Approve** (`POST /admin/submissions/{id}/approval`): the checks run again without the star floor, then the repository becomes an on-demand library found by a search and its first run is queued on `ondemand`. A repository off GitHub has no API to ask, so it is approved on the policy and takedown checks alone; its licence and caps are checked by its first run. A refusal rejects the submission with its reason.
- **Reject** (`POST /admin/submissions/{id}/rejection`): the reason is the submitter's to read, and answers the repository's submissions for 30 days. It does not keep the repository from an on-demand lookup that passes the star floor; `ONDEMAND_DENY`, a disallow or a takedown does.
- **Disallow** (`POST /admin/libraries/{org}/{project}/disallowance`): the documents go at once and the library answers the reason, which is public, until `library:remove` (then `library:add` indexes it as the operator's). No lookup, submission, scheduled refresh or push starts a run of it, and a run started anyway (one queued before, `library:reindex`, `POST /api/v2/refresh`) fails at once with the reason, whatever the repository's `context9.json` says. The licence check and the caps withdraw a library the same way: one whose licence is fixed later comes back through `library:remove` then `library:add`.
- **Take down** (`POST /admin/takedowns`, with `libraryId` and `requestedBy`): a disallow that answers `removed at the owner's request`, kept by the library ID and the repository URL for ever. Nothing else is cleared: submissions, reports and feedback about the library stay. There is no route to lift one: delete its `takedowns` rows, then `library:remove` and `library:add`.
- **Reports** (`GET /admin/reports`): the newest 100, as JSON, each with its library's flag count.
- **The queue** (`GET /admin/queue`): the submissions waiting for review, oldest first, with the stars and licence GitHub gave when each was checked and the submitter's login; the newest 100 reports; the 50 libraries added last; each with its library's flag count, and each action above as a form whose reason (at most 500 characters) is required. What submitters, reporters and repositories wrote is shown as text, never markup. `GET /admin/status` shows the server's work, the failed runs by library ID and version with their shortened reasons.

A run already going when a library is disallowed or taken down fails before it serves anything, with the reason (`moderation::a_run_staging_at_a_withdrawal_serves_nothing`).

### When a takedown arrives

1. **Check who asks.** The owner of the repository, or someone who may act for them: an issue opened by an account with admin rights on it, or by a member of the organization that owns it, or a report whose sender you can tie to the owner. Ask for proof when you can't.
2. **Acknowledge it within 3 days**, on the issue. Urgent security or legal requests come first.
3. **Find the library**: its ID is on its page and in `GET /api/v2/libs/search`; `/{owner}/{name}` for a GitHub repository.
4. **Take it down** as an operator, with the request's URL as `requestedBy`: `POST /admin/takedowns`, with `libraryId` `/{owner}/{name}`. The documents, snippets and every version's served generation go in the same transaction.
5. **Check it is gone**: `GET /api/v2/context?libraryId=…` answers not found, and the library's lookups `removed at the owner's request`. If a run of it was going, it fails when it reaches its end; look at its `index_runs` row.
6. **Answer within 7 days**, on the issue: removed, and neither the ID nor the repository URL will be indexed again. A repository that moves gets a new URL, which the owner asks about anew. A counter-notice is reviewed the same way, and restoring a library means deleting its `takedowns` rows, then `library:remove` and `library:add`.

To keep a repository out before it was ever indexed, add its ID to `ONDEMAND_DENY`: a takedown needs a library to withdraw.

## Accepted risks

Each is accepted with what bounds it now and the signal that would end the acceptance.

- **R1** Stars can be bought past the 100-star floor, and a registry name squatted by a repository with 100+ stars. Bounded by: the docs served are that repository's own, the quotas, the takedown, and the trust score weighing what an owner cannot set. Ends when a report or the rehearsal probe (Task 23) finds a squatted name served for a popular package: then a registry's repository field becomes required and search hits stop.
- **R2** One section can still lose a second snippet of the same title (a page with two `Example` headings): ranking, not safety. Ends when the eval's misses show it costing answers: then the parser gives each section an ordinal.
- **R3** GitHub accounts older than 30 days can be bought, each with its own daily submissions and reports. Bounded by: the global on-demand caps, the 200 pending reviews and the 500 reports a day. Ends when one owner's accounts fill the review queue or the daily caps: then submissions need an operator's invitation.
- **R4** The prompt-injection screen is heuristic: it strips what hides text (control characters but `\n` and `\t`, so C0, DEL and C1; U+061C; U+200B to U+200F; U+202A to U+202E; U+2060 to U+2064; U+2066 to U+2069; U+FEFF; the tag characters U+E0000 to U+E007F) and flags known phrasings; it does not prove a text benign, and a rephrased instruction passes unflagged. Bounded by: reports, disallow and takedown. Ends when a report shows an agent acting on served text the screen did not flag: then flagged and reported libraries wait for review before they are served.
- **R5** One box: an outage while the VM is reclaimed lasts until a restore, and backups bound the loss to a day. Ends when the outage budget is missed: then a standby box restores from the same backups.
- **R6** `workflow:recover` runs only while nothing waits on the `indexing` and `ondemand` queues, so under a backlog that never drains, a run whose wake-up was lost waits (m4 L8). The framework's recover wakes every overdue run on every queue and gives a run whose wake-up is still queued a second advance. Bounded by: the overdue-runs alert (`alerts:check`'s `runs_overdue`, `context9_runs_overdue` in `/metrics`). Ends when the framework's recover stops doubling a queued wake-up, which `m4_deferred::recover_waits_for_idle_queues_as_it_doubles_a_queued_wake_up` detects.
- **R7** A docs site's content licence is not checked: a library the operator added whose own docs are thin has its declared site crawled and served. The site is declared by the repository's `context9.json` (`docsUrl`), by `library:add --docs-url`, or by the seed list, whose entries carry the homepage their repository or package registry names, where one is named (`seed/libraries.json`), so seeding crawls the sites of thin repositories without the site owner having agreed. Bounded by: robots.txt, same host, never an on-demand library, `DOCS_SITE_MAX_PAGES` (with it `0`, only a library the operator switched on with `library:docs-site --enable --licence "<note>"` is crawled, at its `docs_url` only; the note records the check and nothing verifies it: `ingest_website::only_the_switched_on_library_crawls_its_site`, `ingest_website::a_switched_on_library_crawls_only_the_checked_site`), a site owner's takedown request ([TAKEDOWN.md](TAKEDOWN.md)), and `disallow` and the takedown, which act on the whole library (`ingest_website::an_on_demand_library_never_crawls_a_site`, `ingest_website::robots_txt_disallow_means_no_pages_and_a_warning`). Ends when a site's owner objects: then run with `DOCS_SITE_MAX_PAGES=0`, so a site needs its licence checked and recorded before it is crawled.
