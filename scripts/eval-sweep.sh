#!/usr/bin/env bash
# One eval run per value of a retrieval setting, the others at their defaults:
#
#   scripts/eval-sweep.sh rrf_k 10 30 60 100
#
# prints a Markdown table, a row per value: hit@5, MRR, token waste, history share and p95 on the
# tune split, then the same on holdout, then hit@5 of the version questions. Run it in the eval
# stack's environment (eval "$(scripts/eval-stack.sh env)"). EVAL_SET adds settings to every run
# ("fts_weight=1.5 title_boost=0.01"); EVAL_SERVER runs that binary instead of building one. Each
# report is kept as eval/runs/sweep-<key>-<value>.json.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ $# -lt 2 ]; then
    echo "usage: $0 KEY VALUE..." >&2
    exit 2
fi
key=$1
shift

server=${EVAL_SERVER:-}
if [ -z "$server" ]; then
    cargo build --quiet --bin context9-server
    server="$(cargo metadata --format-version 1 --no-deps | jq -r .target_directory)/debug/context9-server"
fi
fixed=()
for setting in ${EVAL_SET:-}; do
    fixed+=(--set "$setting")
done

mkdir -p eval/runs
cells='def cells: [.hit_at_5, .mrr, .token_waste, .history_token_share | . * 1000 | round / 1000 | tostring]
                + [.p95_ms | round | tostring];'
echo "| $key | tune hit@5 | MRR | waste | hist | p95 ms | holdout hit@5 | MRR | waste | hist | p95 ms | version hit@5 |"
echo "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"
for value in "$@"; do
    out=eval/runs/sweep-$key-$value.json
    "$server" eval:run ${fixed[@]+"${fixed[@]}"} --set "$key=$value" --out "$out" </dev/null >/dev/null
    jq -r --arg value "$value" "$cells"'
        [$value] + (.by_split.tune | cells) + (.by_split.holdout | cells)
            + [.by_kind.version.hit_at_5 * 1000 | round / 1000 | tostring]
        | "| " + join(" | ") + " |"' "$out"
done
