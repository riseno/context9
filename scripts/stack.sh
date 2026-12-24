#!/usr/bin/env bash
# The host stack: the server, the queue workers (the operator's runs, and on-demand libraries'
# one at a time) and the scheduler, each detached with a pid file and a log under storage/logs.
# Without the workers a queued index run never runs; without the scheduler the refresh never fires.
#
#   scripts/stack.sh up       build the server binary, then start whatever is not running
#   scripts/stack.sh down     stop them all
#   scripts/stack.sh status   say which are running
#
# The processes read .env; variables set here win, as `SERVER_PORT=8091 scripts/stack.sh up`.
set -euo pipefail
cd "$(dirname "$0")/.."

names=(server worker worker-ondemand scheduler)
logs=storage/logs

command_for() {
    case "$1" in
        server) echo "" ;;
        worker) echo "queue:work --queue=indexing,default --concurrency=2" ;;
        worker-ondemand) echo "queue:work --queue=ondemand --concurrency=1" ;;
        scheduler) echo "schedule:work" ;;
    esac
}

pid_of() { cat "$logs/$1.pid" 2>/dev/null || true; }
running() {
    local pid
    pid=$(pid_of "$1")
    [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null
}

up() {
    local target bin name
    target=$(cargo metadata --format-version 1 --no-deps | jq -r .target_directory)
    bin="$target/debug/context9-server"
    cargo build --quiet --bin context9-server
    mkdir -p "$logs"
    for name in "${names[@]}"; do
        if running "$name"; then
            echo "$name: already running (pid $(pid_of "$name"))"
            continue
        fi
        # A session of its own (perl's setsid, as macOS has no setsid command), so the process
        # outlives the shell and terminal that started it; exec keeps $! the process's pid.
        # shellcheck disable=SC2046 # the command's words are split on purpose
        perl -MPOSIX=setsid -e 'setsid; exec @ARGV' -- "$bin" $(command_for "$name") \
            >"$logs/$name.log" 2>&1 </dev/null &
        echo $! >"$logs/$name.pid"
        echo "$name: started (pid $!, log $logs/$name.log)"
    done
}

down() {
    local name
    for name in "${names[@]}"; do
        if running "$name"; then
            kill "$(pid_of "$name")"
            echo "$name: stopped"
        fi
        rm -f "$logs/$name.pid"
    done
}

status() {
    local name
    for name in "${names[@]}"; do
        if running "$name"; then
            echo "$name: running (pid $(pid_of "$name"))"
        else
            echo "$name: stopped"
        fi
    done
}

case "${1:-}" in
    up | down | status) "$1" ;;
    *)
        echo "usage: $0 {up|down|status}" >&2
        exit 2
        ;;
esac
