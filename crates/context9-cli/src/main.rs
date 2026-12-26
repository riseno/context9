//! `context9`: the MCP tools on stdio for any client, plus `search` and `docs` for the terminal,
//! all answered by a context9 API.

mod api;
mod tools;

use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use context9_core::format_search_results;
use context9_core::tools::SERVER_INSTRUCTIONS;
use laravel_mcp::{Server, serve_stdio};

use crate::api::Api;
use crate::tools::{QueryDocs, ResolveLibraryId};

#[derive(Parser)]
#[command(
    name = "context9",
    version,
    about = "Up-to-date library documentation for coding agents"
)]
struct Cli {
    /// The context9 API to ask.
    #[arg(
        long,
        env = "CONTEXT9_API_URL",
        default_value = "http://127.0.0.1:8000/api",
        global = true
    )]
    api_url: String,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the resolve-library-id and query-docs MCP tools on stdin and stdout.
    Mcp,
    /// Find libraries by name and print their IDs.
    Search {
        name: String,
        /// What you want to do with the library; defaults to its name.
        #[arg(long)]
        query: Option<String>,
    },
    /// Print documentation snippets from a library for a question.
    Docs {
        /// A library ID such as /vercel/next.js.
        library_id: String,
        query: String,
        #[arg(long)]
        language: Option<String>,
        #[arg(long)]
        version: Option<String>,
    },
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let api = Arc::new(Api::new(&cli.api_url));
    let printed = match cli.command {
        Command::Mcp => {
            let server = Server::new("context9", env!("CARGO_PKG_VERSION"))
                .instructions(SERVER_INSTRUCTIONS)
                .tool(ResolveLibraryId(Arc::clone(&api)))
                .tool(QueryDocs(api));
            return match serve_stdio(&server).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("context9: {error}");
                    ExitCode::FAILURE
                }
            };
        }
        Command::Search { name, query } => api
            .search(query.as_deref().unwrap_or(&name), &name)
            .await
            .map(|response| format_search_results(&response.results)),
        Command::Docs {
            library_id,
            query,
            language,
            version,
        } => {
            api.context(&library_id, &query, language.as_deref(), version.as_deref(), None)
                .await
        }
    };
    match printed {
        Ok(text) => {
            println!("{}", text.trim_end());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("context9: {error}");
            ExitCode::FAILURE
        }
    }
}
