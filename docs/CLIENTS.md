# Client guides

context9 is one MCP server with two tools, `resolve-library-id` and `query-docs`. Connect over HTTP (`https://context9.example.com/mcp` below, a placeholder for your server, or `http://127.0.0.1:8000/mcp` on your own machine) or over stdio with the `context9` binary.

For stdio, build the binary from a clone with `cargo install --path crates/context9-cli --locked`. It asks the API named by `CONTEXT9_API_URL` (default `http://127.0.0.1:8000/api`), so set that to your server's `/api` URL if it runs elsewhere. context9 is self-hosted: see [Self-host in five minutes](../README.md#self-host-in-five-minutes). The binary sends no API key.

An API key is optional. Over HTTP, send it as an `Authorization: Bearer ctx9sk-…` header; never commit it to a shared configuration file.

## Claude Code

HTTP, then stdio (add `--scope user` for every project):

```shell
claude mcp add --transport http context9 https://context9.example.com/mcp
claude mcp add --env CONTEXT9_API_URL=https://context9.example.com/api --transport stdio context9 -- context9 mcp
```

Tested: `claude mcp add` for both, then `claude mcp list` (both connected), with Claude Code 2.1.352 against a self-hosted server, and a `query-docs` call to the stdio binary, 2026-12-26.

## Cursor

`.cursor/mcp.json` in a project, or `~/.cursor/mcp.json` for all. HTTP:

```json
{
  "mcpServers": {
    "context9": { "url": "https://context9.example.com/mcp" }
  }
}
```

stdio:

```json
{
  "mcpServers": {
    "context9": {
      "command": "context9",
      "args": ["mcp"],
      "env": { "CONTEXT9_API_URL": "https://context9.example.com/api" }
    }
  }
}
```

Not run here: configuration per the vendor's documentation of 2026-12-26.

## VS Code

`.mcp.json` at the workspace root, or `~/.copilot/mcp-config.json`. VS Code's documentation marks the older `.vscode/mcp.json` with its `servers` key as deprecated. HTTP:

```json
{
  "mcpServers": {
    "context9": { "type": "http", "url": "https://context9.example.com/mcp", "tools": ["*"] }
  }
}
```

stdio:

```json
{
  "mcpServers": {
    "context9": {
      "type": "stdio",
      "command": "context9",
      "args": ["mcp"],
      "env": { "CONTEXT9_API_URL": "https://context9.example.com/api" },
      "tools": ["*"]
    }
  }
}
```

Not run here: configuration per the vendor's documentation of 2026-12-26.

## Codex

`~/.codex/config.toml`. HTTP:

```toml
[mcp_servers.context9]
url = "https://context9.example.com/mcp"
```

stdio:

```toml
[mcp_servers.context9]
command = "context9"
args = ["mcp"]

[mcp_servers.context9.env]
CONTEXT9_API_URL = "https://context9.example.com/api"
```

Not run here: configuration per the vendor's documentation of 2026-12-26.

## Gemini CLI

`~/.gemini/settings.json`, or `.gemini/settings.json` in a project. HTTP (`httpUrl`; `url` means SSE):

```json
{
  "mcpServers": {
    "context9": { "httpUrl": "https://context9.example.com/mcp" }
  }
}
```

stdio:

```json
{
  "mcpServers": {
    "context9": {
      "command": "context9",
      "args": ["mcp"],
      "env": { "CONTEXT9_API_URL": "https://context9.example.com/api" }
    }
  }
}
```

Not run here: configuration per the vendor's documentation of 2026-12-26.

## Any MCP client

HTTP: point the client at the URL `https://context9.example.com/mcp` (Streamable HTTP, no authentication needed). stdio: run the command `context9` with the argument `mcp` and `CONTEXT9_API_URL` in its environment.

A client written for Context7 works too, with its API base URL set to context9's: `CONTEXT7_API_URL=https://context9.example.com/api`.

Tested: the upstream Context7 MCP client 4.9.19 over stdio against a deployed server (both tools listed and answering), 2026-12-25.
