# M5 review ledger

Every open item from the two reviews before M5 (the on-demand review, `od`, and the M4 review, `m4`), and where it ends up. "Closed at base" means fixed by a commit on `ranking-quality`; the named test or commit is the evidence, and the task listed adds only what is new. "Fixed in" names the commits as tasks land; an empty cell is still open, with its task in "Where".

| Item | State at `016868b` | Where | Fixed in |
| --- | --- | --- | --- |
| od H1 wrong repository, N1 star-buying, N2 hand list | Closed at base (`7a4fda0`, `6ce533f`, `dae282b`; alias list gone). Residual: a squatter with 100+ stars and the package's name. | Accepted risk R1; rehearsal probe in Task 23 | base. The rehearsal could not probe a real registry or GitHub (no account is used: P12), so the residual stays Accepted risk R1 |
| od H2, H3, H4, M2–M5, L1–L3, L5, L7, L11, N3, N4, N5 | Closed at base (od re-review table; `0b455e0`, `016868b`, M4 Task 5) | — | base |
| **od M1 left**: a lookup's run is bounded only by operator caps; shares the `indexing` queue | **Open** | Task 4 | Task 4 `467da24`..`90ef31c` |
| **od N6** unknown-stars names stop resolving when GitHub rate-limits; token not required | Partly closed (`dae282b`: tried again, never taken unchecked) | Task 3 (`GITHUB_TOKEN` required, behaviour documented), Task 19 (metric) | Task 3 `28d486c`; the metric, Task 19: `context9_github_rate_remaining` (`a849e7f`), which lapses at GitHub's reset (`4545972`) |
| **od N7** Postgres and Ollama published on every interface | **Open** (`compose.yaml`) | Task 20 | Task 20 `a7d1a63`: Postgres and Ollama bind to 127.0.0.1 in the self-host compose; rehearsal check 3 (`69f00cc`): only the edge publishes a port |
| **od L4 left** a rejection is kept 168 h and outlives a config change | **Open** | Task 4 | Task 4 `467da24`..`90ef31c` |
| **od L6** proxy and IPv6 flood: no `trust_proxies`; a /48 holds 65,536 /64 quotas | **Open** | Task 2 (proxy, network unit), Task 8 (global and daily caps) | Task 2 `84e7431`..`0588cbd` (the proxy, the /48 network); Task 8 `00941ea` and `f1d387c` (global hourly and daily ceilings); Task 20 `a7d1a63` (Cloud's proxy, C1); rehearsal checks 1 and 5 (`69f00cc`) |
| **od L8** a run over 45 minutes reads as "indexer is not running" | **Open** | Task 4 | Task 4 `467da24`..`90ef31c` |
| **od L9** GitHub body read in full before its cap | **Open** | Task 4 | Task 4 `467da24`..`90ef31c` |
| **od L10** llms.txt fallback has no licence gate or host list | **Open**, decided: not auto-queued in production | Task 4, Task 10 | Task 4 (`ONDEMAND_LLMSTXT` off by default, so no lookup queues an llms.txt: `ondemand_caps::llmstxt_fallback_is_off_by_default`); Task 10: such a source comes in only as an operator's library (`library:add --kind llmstxt`), and like any library it can be reported (`POST /api/v2/reports`), disallowed and taken down (`review::disallow`, `review::takedown`; `docs/SECURITY-MODEL.md`, Fetch and crawl safety) |
| **od L12** release image ships no frontend build | **Open** | Task 1 | Task 1 `f949092` |
| **od L13** `served_result` repeats `resolve_libraries`' SELECT | **Open** (nit) | Task 4 | Task 4 `467da24`..`90ef31c` |
| od "Re-review: no-go for anything reachable from outside" | Stands until the exposure gate passes | Task 23 (hostile-traffic rehearsal), Task 25 | Task 23 `69f00cc`: 14 of 14 hostile-traffic checks pass on the Cloud-like rehearsal. The exposure itself is the owner's step: `docs/ops/GO-LIVE.md` step 8 runs the safe subset against the real host |
| **m4 L3** `trust::recompute_all` stops at the first failing library | **Open** | Task 5 | Task 5 `1787632` |
| **m4 L8** `workflow:recover` runs only when the indexing queue is idle | **Open** | Task 5 | Accepted, R6 (Task 5 `dddf0d4`): the gate stays, as `tests/m4_deferred.rs` shows recover giving a run whose wake-up is queued a second advance; the overdue-runs alert is Task 19's (`context9_runs_overdue`, `a849e7f`, `4545972`) |
| **m4 L9** the language boost (0.02) outweighs any rank | **Open** | Task 5 | Task 5 `dd1ebce`, `cc9b6b1` (a boost of 0 or less, or not a number, is off) |
| **m4 L10** a root `conf.py` naming `.txt` makes every `.txt` reST | **Open** | Task 5 | Task 5 `47bedca` |
| m4 H2 remnant: a repeated heading merges two snippets (needs a parser section ordinal) | Deferred in `DECISIONS.md` | Accepted risk R2 | accepted |
| M5 deferred: self-host `TRUSTED_PROXIES` covered the whole `c9` subnet | Deferred (`SUMMARY.md`) | M6 Task 5 | M6 Task 5: Caddy is pinned at `172.28.0.2`, the only trusted `/32`, outside the dynamic `ip_range`; `self_host_trusts_only_the_edge` holds it |

Accepted risks (each is in `docs/SECURITY-MODEL.md`, Task 10, with the signal that would end the acceptance):

- **R1** stars can be bought past the 100-star floor; a registry name can be squatted by a repository with 100+ stars. Bounded by: the docs served are the repository's, quotas, the moderation takedown, and the trust score weighting what an owner cannot set.
- **R2** one section can still lose a second snippet of the same title (ranking, not safety).
- **R3** GitHub accounts older than 30 days can be bought; the global caps bound the damage.
- **R4** the prompt-injection screen is heuristic: it flags and strips controls, it does not prove text benign.
- **R5** one deployment in one region: an outage lasts until Laravel Cloud recovers or the owner restores. Cloud's point-in-time restore bounds the loss to seconds, the optional off-platform dump to a day (`docs/ops/RESTORE-DRILL.md`).
- **R6** (m4 L8, Task 5) `workflow:recover` runs only while nothing waits on the `indexing` and `ondemand` queues, so under a backlog that never drains a run whose wake-up was lost waits. The framework's recover wakes every overdue run on every queue, with no per-queue or per-run option, and gives a run whose wake-up is still queued a second advance (574 in three hours on the M4 demo). Bounded by: the overdue-runs alert (Task 19, `context9_runs_overdue`). Ends when the framework's recover stops doubling a queued wake-up, which the Task 5 test detects.

## Retarget to Laravel Cloud

On 2026-12-24 the owner moved the hosted target from a free-tier VM to Laravel Cloud. Rulings C1 to C8 changed these things; the last column is what no document settles until a real deploy (`docs/ops/GO-LIVE.md` checks each).

| Ruling | What changed | Commit | Unverified until a real deploy |
| --- | --- | --- | --- |
| C1 client IPs | `TRUSTED_PROXIES` stays unset on Cloud: laravel-rust 0.5 then trusts the proxy that calls the app and takes the rightmost forwarded address that is not its own. `config:check` accepts the empty list on Cloud only, with a fallback list documented | `a7d1a63` | The `X-Forwarded-For` shape at the app (does Cloudflare's hop append too?): the two-network check in GO-LIVE step 8 |
| C2 layout | Starter: one Flex 2 GiB App cluster runs the server, both workers and the scheduler, scale to zero off. Growth: web, `indexing` and `ondemand` clusters. Workers are custom processes with `--concurrency` | `a7d1a63`, sizes `c9244d5` | Whether Cloud's disk figure includes the application; the per-CU connection limit |
| C3 backups | Point-in-time restore (7 days) is the primary; an encrypted dump to an S3 bucket outside Cloud is the second; a restore drill | `ecf2bfa` | A real restore's duration; the history storage rate |
| C4 build | Measured against the 15-minute limit (2.2 minutes cold at 4 CPUs, 3.9 at 2); toolchain pinned; migrations as the deploy command | `8ad73f2` | Cloud's builder CPUs and whether its cache survives a failed build |
| C5 rehearsal | Cloud-like containers behind an nginx edge; 14 hostile checks; load test | `69f00cc`, `05c63e9` | The WAF's behaviour, Cloud's real proxy hop, whether the edge keeps a caller's `Cloud-Request-ID` |
| C6 cost | Starter against Growth, priced from Cloud's published rates; `LIBRARY_CAP` | `c9244d5` | The history storage rate; other regions' rates |
| C7 go-live | The owner's ordered checklist | the commit that adds this section | Everything in it |
| C8 caching | Answers carry `Cache-Control: private, max-age=300`, so Cloud's edge keeps none (a takedown must act at once) | `f1ff661` (the header), `a7d1a63` (the edge notes), rehearsal check 14 | Whether the edge treats a library page ending in `.js` as an asset despite the header |
