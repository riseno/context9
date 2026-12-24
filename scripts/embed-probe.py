#!/usr/bin/env python3
"""Probes an OpenAI-compatible embeddings endpoint: output length, whether `dimensions` is honoured,
the usage and cost it reports, and with --burst how it rate-limits. The key comes from an env file
(OPENROUTER_API_KEY=...), never the command line.

  scripts/embed-probe.py KEYFILE MODEL                 one call, then one with dimensions=256
  scripts/embed-probe.py KEYFILE MODEL --burst 60 --workers 4   N calls, M at a time; counts statuses
"""
import argparse, json, sys, time, urllib.request, urllib.error
from concurrent.futures import ThreadPoolExecutor

URL = "https://openrouter.ai/api/v1/embeddings"


def key(path):
    for line in open(path):
        name, _, value = line.strip().partition("=")
        if name == "OPENROUTER_API_KEY":
            return value.strip().strip("\"'")
    sys.exit(f"no OPENROUTER_API_KEY in {path}")


def call(api_key, model, inputs, **extra):
    body = json.dumps({"model": model, "input": inputs, **extra}).encode()
    request = urllib.request.Request(
        URL, body, {"Authorization": f"Bearer {api_key}", "Content-Type": "application/json"}
    )
    started = time.time()
    try:
        with urllib.request.urlopen(request, timeout=120) as response:
            data, status, headers = json.load(response), response.status, response.headers
    except urllib.error.HTTPError as error:
        data, status, headers = error.read().decode()[:300], error.code, error.headers
    return status, data, headers, time.time() - started


def limit_headers(headers):
    return {k: v for k, v in headers.items() if "limit" in k.lower() or "retry" in k.lower()}


def main():
    args = argparse.ArgumentParser()
    args.add_argument("keyfile")
    args.add_argument("model")
    args.add_argument("--burst", type=int, default=0)
    args.add_argument("--workers", type=int, default=1)
    args.add_argument("--texts", type=int, default=8, help="inputs per burst call")
    args = args.parse_args()
    api_key = key(args.keyfile)
    text = "How do I add a custom header to every request with a session?"

    if not args.burst:
        for extra in ({}, {"dimensions": 256}):
            status, data, headers, seconds = call(api_key, args.model, [text, text + " two"], **extra)
            if status == 200:
                lengths = [len(item["embedding"]) for item in data["data"]]
                print(extra, status, "lengths", lengths, "usage", data.get("usage"), f"{seconds:.2f}s")
            else:
                print(extra, status, data)
            print("  limit headers:", limit_headers(headers))
        return

    inputs = [f"{text} variant {i}" for i in range(args.texts)]
    started = time.time()
    with ThreadPoolExecutor(args.workers) as pool:
        results = list(pool.map(lambda _: call(api_key, args.model, inputs), range(args.burst)))
    counts = {}
    for status, *_ in results:
        counts[status] = counts.get(status, 0) + 1
    first_429 = next((i for i, r in enumerate(results) if r[0] == 429), None)
    print("statuses", counts, f"wall {time.time() - started:.1f}s", "first 429 at call", first_429)
    for status, data, headers, seconds in results:
        if status != 200:
            print("  sample error:", status, str(data)[:200], limit_headers(headers))
            break
    seconds = sorted(r[3] for r in results if r[0] == 200)
    if seconds:
        print(f"  ok latency p50 {seconds[len(seconds) // 2]:.2f}s max {seconds[-1]:.2f}s")


main()
