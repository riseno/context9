use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};

use crate::Server;

/// Answers newline-delimited JSON-RPC messages from `reader`, one JSON line per reply.
// ponytail: one message at a time, so a slow tool call delays the next request; spawn per line if clients pipeline.
pub async fn serve_lines<R, W>(server: &Server, reader: R, mut writer: W) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut lines = reader.lines();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(body) = server.dispatch(&line, None).await.body {
            let mut bytes = serde_json::to_vec(&body)?;
            bytes.push(b'\n');
            writer.write_all(&bytes).await?;
            writer.flush().await?;
        }
    }
    Ok(())
}

/// Serves MCP over stdin and stdout until stdin closes.
pub async fn serve_stdio(server: &Server) -> std::io::Result<()> {
    serve_lines(server, BufReader::new(tokio::io::stdin()), tokio::io::stdout()).await
}
