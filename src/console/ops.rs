use laravel::console::{Console, command};

use crate::config::production;

/// List what makes the environment unsafe to host; exits 1 while anything is listed.
#[command("config:check")]
pub async fn check(console: &mut Console) -> u8 {
    let problems = production::problems(&laravel::config());
    for problem in &problems {
        console.line(problem);
    }
    if problems.is_empty() {
        console.success("Nothing found that makes this environment unsafe to host.");
        return 0;
    }
    1
}
