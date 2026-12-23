#!/bin/sh
# Downloads the default embedding model (nomic-embed-text v1.5, 768 dimensions) into the compose Ollama.
set -eu
cd "$(dirname "$0")/.."
docker compose exec embeddings ollama pull "${EMBEDDINGS_MODEL:-nomic-embed-text}"
