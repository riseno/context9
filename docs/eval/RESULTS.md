# Eval results

Every ranking change appends its rows here, in the commit that makes the change. A row compares with rows of the same corpus version only (`docs/eval/README.md`, Pinned tags). Splits are Decision 3 of the M4 plan: a question is in `holdout` when the first byte of `sha256(id)` mod 5 is 0, else in `tune`.

| date | task | corpus | split | metric | before | after | command |
| --- | --- | --- | --- | --- | --- | --- | --- |
