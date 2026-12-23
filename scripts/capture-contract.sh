#!/bin/sh
# Records the response shapes of the hosted Context7 API into tests/fixtures/contract/.
# Content is replaced with placeholders; only keys, nesting, types and layout are kept.
set -eu
cd "$(dirname "$0")/.."
base="${CONTEXT7_CAPTURE_URL:-https://context7.com/api}"
out=tests/fixtures/contract
mkdir -p "$out"

scrub='walk(if type == "array" then .[:1]
  elif type == "string" then "example"
  elif type == "number" then (if . == floor then 1 else 1.5 end)
  else . end)'

get() { curl -sS -m 30 "$base$1"; }

get '/v2/libs/search?query=routing&libraryName=next.js' | jq "$scrub" > "$out/libs_search.json"
get '/v2/context?libraryId=/vercel/next.js&query=server%20components&type=json' | jq "$scrub" > "$out/context.json"
get '/v2/context?libraryId=/nonexistent-zz/nothing-zz&query=routing' | jq '.message = "Example message."' > "$out/error_404.json"
get '/v2/context?libraryId=not-an-id&query=routing' | jq '.message = "Example message."' > "$out/error_400.json"

# Text layout: titles, sources, prose and code become placeholders; fences and separators stay.
get '/v2/context?libraryId=/vercel/next.js&query=server%20components' | awk '
  /^```/ { fence = !fence; print (fence ? $0 : "```"); if (fence) print "example code"; prose = 0; next }
  fence { next }
  /^### / { print "### Example title"; prose = 0; next }
  /^Source: / { print "Source: https://example.com/docs/page"; prose = 0; next }
  /^-+$/ || /^$/ { print; prose = 0; next }
  !prose { print "Example description."; prose = 1 }
' > "$out/context.txt"
