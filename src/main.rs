use std::process::ExitCode;

use app::config::production;

// mimalloc handles a server's many small, short-lived allocations across threads faster than the system allocator...
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let mut builder = app::configure();
    if production::serves_web(&arguments) {
        builder = app::bound_statements(builder);
    }
    let application = match builder.try_create() {
        Ok(application) => application,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };

    let problems = production::refusal(application.config(), &arguments);
    if !problems.is_empty() {
        eprintln!("context9 refuses to start in production; `config:check` lists the same:");
        for problem in problems {
            eprintln!("  - {problem}");
        }
        return ExitCode::FAILURE;
    }

    application.run()
}
