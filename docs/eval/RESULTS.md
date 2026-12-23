# Eval results

Every ranking change appends its rows here, in the commit that makes the change. A row compares with rows of the same corpus version only (`docs/eval/README.md`, Pinned tags). Splits are Decision 3 of the M4 plan: a question is in `holdout` when the first byte of `sha256(id)` mod 5 is 0, else in `tune`.

## Changes

| date | task | corpus | split | metric | before | after | command |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 2026-12-23 | 4 (R0) | resolve fixtures of 2026-12-23 | ranking, operator-vs-ondemand | resolve_top1 | — | 8/12; first is wrong for vue-router (/remix-run/react-router), tanstack router (/remix-run/react-router), widget (/evil/widget), flask (/flask-team/flask) | `cargo test --test eval_resolve_rank -- --nocapture` |
| 2026-12-23 | 4 (R0) | resolve fixtures of 2026-12-23 | source | correct / wrong / none | — | 36 / 3 / 0; wrong: regex → /oracle/graal, rspec → /rust-rspec/rspec, widgetry → /evil/widgetry-tools | `cargo test --test eval_resolve_source -- --nocapture` |
| 2026-12-23 | 10 (P5) | B0 index | the 12 corpus libraries | Source Reputation other than Unknown | 0/12 (no trust score stored) | 12/12, all High (operator-added, indexed today): requests 9.05, ripgrep 8.98, commander.js 8.94, click 8.87, ky 8.55, django 8.42, chalk 8.32, itsdangerous 7.94, serde 7.94, picocolors 7.55, tomli 7.40, markupsafe 7.38 | `library:trust` |
| 2026-12-23 | 11 (R1) | resolve fixtures of 2026-12-23 | ranking, operator-vs-ondemand | resolve_top1 | 8/12 | 12/12; fixed: vue-router, tanstack router (a matching name before more stars), widget, flask (the operator's library before a starred on-demand one) | `cargo test --test eval_resolve_rank -- --nocapture` |
| 2026-12-23 | 12 (R2) | resolve fixtures of 2026-12-23 | source | correct / wrong / none | 36 / 3 / 0 | 39 / 0 / 0; regex → /rust-lang/regex, rspec → none (182 vs 128 stars, no clear lead), widgetry → /acme/widgetry; the alias list is gone | `cargo test --test eval_resolve_source -- --nocapture` |
| 2026-12-23 | 12 (R2) | resolve fixtures of 2026-12-23 | source | GitHub API calls per lookup | 0 for the 18 listed names, 2–4 for the others | 2–4 for every name but markupsafe (0: one repository): attrs 4, black 3, click 4, django 2, express 3, fastapi 4, flask 4, httpx 3, numpy 3, pandas 2, picocolors 2, pydantic 2, requests 4, serde 2, sinatra 2, tokio 3, tomli 2, the rest unchanged | same |

## Runs

### B0: the unmodified retrieval (Task 3, 2026-12-23)

Corpus B0: `eval/libraries.json` at its tags, django without its `.txt` docs (21 snippets). `eval:run --out eval/baseline.json`, 127 questions, 115 scored. The 12 django questions answered only by `.txt` files are not scored on B0; counted as misses, django's hit@5 is 3/15 = 0.200.

| group | n | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | waste | dup | hist | p50 ms | p95 ms |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| all | 115 | 0.617 | 0.791 | 0.878 | 0.948 | 0.857 | 0.731 | 0.892 | 0.268 | 0.175 | 416 | 1185 |
| split holdout | 20 | 0.650 | 0.750 | 0.850 | 0.900 | 0.825 | 0.729 | 0.892 | 0.307 | 0.195 | 446 | 1010 |
| split tune | 95 | 0.611 | 0.800 | 0.884 | 0.958 | 0.863 | 0.731 | 0.892 | 0.259 | 0.171 | 414 | 1185 |
| kind api | 30 | 0.667 | 0.867 | 0.933 | 1.000 | 0.917 | 0.786 | 0.898 | 0.282 | 0.177 | 397 | 998 |
| kind concept | 19 | 0.684 | 0.789 | 0.947 | 0.947 | 0.921 | 0.776 | 0.896 | 0.243 | 0.096 | 433 | 1237 |
| kind howto | 43 | 0.605 | 0.767 | 0.860 | 0.930 | 0.826 | 0.709 | 0.874 | 0.301 | 0.186 | 422 | 1303 |
| kind troubleshoot | 13 | 0.462 | 0.615 | 0.692 | 0.923 | 0.692 | 0.589 | 0.901 | 0.245 | 0.215 | 425 | 685 |
| kind version | 10 | 0.600 | 0.900 | 0.900 | 0.900 | 0.900 | 0.756 | 0.941 | 0.133 | 0.000 | 312 | 687 |
| /alexeyraspopov/picocolors | 9 | 0.667 | 0.778 | 0.889 | 0.889 | 0.889 | 0.731 | 0.833 | 0.512 | 0.244 | 588 | 1237 |
| /burntsushi/ripgrep | 11 | 0.455 | 0.636 | 0.727 | 0.818 | 0.727 | 0.578 | 0.874 | 0.387 | 0.159 | 242 | 1010 |
| /chalk/chalk | 10 | 0.700 | 0.800 | 0.900 | 1.000 | 0.900 | 0.792 | 0.918 | 0.126 | 0.000 | 392 | 1973 |
| /django/django | 3 | 0.667 | 1.000 | 1.000 | 1.000 | 1.000 | 0.778 | 0.845 | 0.102 | 0.000 | 1039 | 1185 |
| /hukkin/tomli | 9 | 0.556 | 0.889 | 1.000 | 1.000 | 1.000 | 0.744 | 0.949 | 0.140 | 0.250 | 427 | 687 |
| /pallets/click | 12 | 0.417 | 0.583 | 0.750 | 0.833 | 0.750 | 0.541 | 0.921 | 0.186 | 0.287 | 512 | 1499 |
| /pallets/itsdangerous | 10 | 0.300 | 0.900 | 0.900 | 1.000 | 0.900 | 0.610 | 0.918 | 0.230 | 0.232 | 509 | 1044 |
| /pallets/markupsafe | 9 | 0.556 | 0.778 | 0.889 | 1.000 | 0.833 | 0.705 | 0.894 | 0.208 | 0.416 | 328 | 527 |
| /psf/requests | 11 | 0.727 | 0.818 | 0.909 | 1.000 | 0.864 | 0.811 | 0.864 | 0.280 | 0.220 | 320 | 537 |
| /serde-rs/serde | 9 | 0.889 | 0.889 | 0.889 | 1.000 | 0.778 | 0.903 | 0.856 | 0.115 | 0.000 | 431 | 1303 |
| /sindresorhus/ky | 11 | 0.727 | 0.818 | 0.909 | 1.000 | 0.909 | 0.806 | 0.864 | 0.370 | 0.000 | 486 | 1151 |
| /tj/commander.js | 11 | 0.818 | 0.818 | 0.909 | 0.909 | 0.864 | 0.846 | 0.910 | 0.300 | 0.288 | 548 | 1303 |

Not scored, nothing expected is indexed: django-relations-1, django-race-1, django-atomic-1, django-datamigration-1, django-customuser-1, django-signals-1, django-cache-1, django-selectrelated-1, django-csrf-1, django-appregistry-1, django-release-1, django-release-2
