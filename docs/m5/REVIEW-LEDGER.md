# M5 review ledger

Every open item from the two reviews before M5 (the on-demand review, `od`, and the M4 review, `m4`), and where it ends up. "Closed at base" means fixed by a commit on `ranking-quality`; the named test or commit is the evidence, and the task listed adds only what is new. "Fixed in" names the commits as tasks land; an empty cell is still open, with its task in "Where".

| Item | State at `497df5f` | Where | Fixed in |
| --- | --- | --- | --- |
| od H1 wrong repository, N1 star-buying, N2 hand list | Closed at base (`bc213d3`, `d118b44`, `15c2f0f`; alias list gone). Residual: a squatter with 100+ stars and the package's name. | Accepted risk R1; rehearsal probe in Task 23 | base; the probe is Task 23's, open |
| od H2, H3, H4, M2–M5, L1–L3, L5, L7, L11, N3, N4, N5 | Closed at base (od re-review table; `762d14e`, `497df5f`, M4 Task 5) | — | base |
| **od M1 left**: a lookup's run is bounded only by operator caps; shares the `indexing` queue | **Open** | Task 4 | Task 4 `2a4a699`..`a109088` |
| **od N6** unknown-stars names stop resolving when GitHub rate-limits; token not required | Partly closed (`15c2f0f`: tried again, never taken unchecked) | Task 3 (`GITHUB_TOKEN` required, behaviour documented), Task 19 (metric) | Task 3 `34cfa58`; the metric is Task 19's, open |
| **od N7** Postgres and Ollama published on every interface | **Open** (`compose.yaml`) | Task 20 | |
| **od L4 left** a rejection is kept 168 h and outlives a config change | **Open** | Task 4 | Task 4 `2a4a699`..`a109088` |
| **od L6** proxy and IPv6 flood: no `trust_proxies`; a /48 holds 65,536 /64 quotas | **Open** | Task 2 (proxy, network unit), Task 8 (global and daily caps) | the proxy and network unit: Task 2 `2b95e7d`..`d66b4fa`; the IPv6-flood caps are Task 8's, open |
| **od L8** a run over 45 minutes reads as "indexer is not running" | **Open** | Task 4 | Task 4 `2a4a699`..`a109088` |
| **od L9** GitHub body read in full before its cap | **Open** | Task 4 | Task 4 `2a4a699`..`a109088` |
| **od L10** llms.txt fallback has no licence gate or host list | **Open**, decided: not auto-queued in production | Task 4, Task 10 | Task 4 (`ONDEMAND_LLMSTXT` off by default, so no lookup queues an llms.txt: `ondemand_caps::llmstxt_fallback_is_off_by_default`); Task 10: such a source comes in only as an operator's library (`library:add --kind llmstxt`), and like any library it can be reported (`POST /api/v2/reports`), disallowed and taken down (`review::disallow`, `review::takedown`; `docs/SECURITY-MODEL.md`, Fetch and crawl safety) |
| **od L12** release image ships no frontend build | **Open** | Task 1 | Task 1 `ffcd3b8` |
| **od L13** `served_result` repeats `resolve_libraries`' SELECT | **Open** (nit) | Task 4 | Task 4 `2a4a699`..`a109088` |
| od "Re-review: no-go for anything reachable from outside" | Stands until the exposure gate passes | Task 23 (hostile-traffic rehearsal), Task 25 | |
| **m4 L3** `trust::recompute_all` stops at the first failing library | **Open** | Task 5 | Task 5 `d735b5e` |
| **m4 L8** `workflow:recover` runs only when the indexing queue is idle | **Open** | Task 5 | Accepted, R6 (Task 5 `76d9cc5`): the gate stays, as `tests/m4_deferred.rs` shows recover giving a run whose wake-up is queued a second advance; the overdue-runs alert is Task 19's (`context9_runs_overdue`), open |
| **m4 L9** the language boost (0.02) outweighs any rank | **Open** | Task 5 | Task 5 `75e39bf` |
| **m4 L10** a root `conf.py` naming `.txt` makes every `.txt` reST | **Open** | Task 5 | Task 5 `6bf3454` |
| m4 H2 remnant: a repeated heading merges two snippets (needs a parser section ordinal) | Deferred in `DECISIONS.md` | Accepted risk R2 | accepted |

Accepted risks (each is in `docs/SECURITY-MODEL.md`, Task 10, with the signal that would end the acceptance):

- **R1** stars can be bought past the 100-star floor; a registry name can be squatted by a repository with 100+ stars. Bounded by: the docs served are the repository's, quotas, the moderation takedown, and the trust score weighting what an owner cannot set.
- **R2** one section can still lose a second snippet of the same title (ranking, not safety).
- **R3** GitHub accounts older than 30 days can be bought; the global caps bound the damage.
- **R4** the prompt-injection screen is heuristic: it flags and strips controls, it does not prove text benign.
- **R5** one box: an outage while the VM is reclaimed lasts until a restore; backups bound the loss to a day.
- **R6** (m4 L8, Task 5) `workflow:recover` runs only while nothing waits on the `indexing` and `ondemand` queues, so under a backlog that never drains a run whose wake-up was lost waits. The framework's recover wakes every overdue run on every queue, with no per-queue or per-run option, and gives a run whose wake-up is still queued a second advance (574 in three hours on the M4 demo). Bounded by: the overdue-runs alert (Task 19, `context9_runs_overdue`). Ends when the framework's recover stops doubling a queued wake-up, which the Task 5 test detects.
