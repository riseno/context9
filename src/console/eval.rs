use std::path::PathBuf;

use laravel::console::{Console, command};

use crate::config::retrieval::Retrieval;
use crate::eval::question::{self, Split};
use crate::eval::run::{self, Report};
use crate::retrieval;

/// Ask the eval questions and score the answers: hit@k, recall, MRR, token waste, latency.
#[command("eval:run")]
pub async fn eval_run(
    /// The directory of question files.
    #[arg(long, default_value = "eval/questions")]
    questions: PathBuf,
    /// Write the report as JSON here.
    #[arg(long)]
    out: Option<PathBuf>,
    /// An earlier report; exit 1 when hit@5, MRR or code@10 fell by more than --max-drop, or fewer
    /// questions were scored.
    #[arg(long)]
    baseline: Option<PathBuf>,
    #[arg(long, default_value_t = 0.02)] max_drop: f64,
    /// Against --baseline, print before and after rows and exit 1 when any metric but latency is
    /// worse at all over the questions both runs scored, when a question of the baseline (filtered
    /// by --library and --split) was not scored, when a query failed or when a question's expected
    /// sections changed; --max-drop does not apply.
    #[arg(long, requires = "baseline")]
    strict: bool,
    /// Only this library's questions.
    #[arg(long)]
    library: Option<String>,
    /// all, tune or holdout.
    #[arg(long, default_value = "all")]
    split: String,
    /// The token budget of each answer.
    #[arg(long, default_value_t = retrieval::DEFAULT_TOKEN_BUDGET)]
    budget: u32,
    /// A retrieval setting for this run, as `rrf_k=30`; repeatable.
    #[arg(long)]
    set: Vec<String>,
    /// Store each library's MRR (with 8 questions or more) out of 100 as its Benchmark Score; only
    /// for a run of every question at the server's settings.
    #[arg(long)]
    record_benchmark: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    if record_benchmark && (library.is_some() || split != "all" || !set.is_empty()) {
        return Err(laravel::Error::msg(
            "--record-benchmark records a run of every question at the server's settings: drop --library, --split and --set",
        ));
    }
    let mut tuning = Retrieval::current();
    for setting in &set {
        let (key, value) = setting
            .split_once('=')
            .ok_or_else(|| laravel::Error::msg(format!("--set takes key=value, got {setting}")))?;
        tuning.set(key, value).map_err(laravel::Error::msg)?;
    }
    let split = match split.as_str() {
        "all" => None,
        "tune" => Some(Split::Tune),
        "holdout" => Some(Split::Holdout),
        other => {
            return Err(laravel::Error::msg(format!(
                "--split must be all, tune or holdout, got {other}"
            )));
        }
    };
    let mut asked = question::load(&questions)?;
    asked.retain(|asked| {
        library.as_ref().is_none_or(|library| asked.library == *library)
            && split.is_none_or(|split| question::split(&asked.id) == split)
    });
    let report = run::run(&asked, budget, &tuning).await?;
    console.line(report.markdown());
    if record_benchmark {
        let recorded = run::record_benchmark(&report).await?;
        console.info(format!("Recorded the benchmark score of {recorded} libraries."));
    }
    if let Some(out) = out {
        std::fs::write(&out, serde_json::to_vec_pretty(&report)?)?;
        console.info(format!("Wrote {}.", out.display()));
    }
    let Some(baseline) = baseline else {
        return Ok(0);
    };
    let mut baseline: Report = serde_json::from_slice(&std::fs::read(&baseline)?)?;
    let fell = if strict {
        baseline.retain(|asked| {
            library.as_ref().is_none_or(|library| asked.library == *library)
                && split.is_none_or(|split| asked.split == split)
        });
        console.line(run::before_after(&baseline, &report));
        for note in run::strict_notes(&report, &baseline) {
            console.line(note);
        }
        run::strict_regressions(&report, &baseline)
    } else {
        run::regressions(&report, &baseline, max_drop)
    };
    for regression in &fell {
        console.error(regression);
    }
    Ok(u8::from(!fell.is_empty()))
}

/// Check that every eval question's library and expected sections are in the index, and that
/// every corpus library is stored with the licence the corpus file expects.
#[command("eval:check")]
pub async fn eval_check(
    /// The directory of question files.
    #[arg(long, default_value = "eval/questions")]
    questions: PathBuf,
    /// The corpus file.
    #[arg(long, default_value = "eval/libraries.json")]
    corpus: PathBuf,
    console: &mut Console,
) -> laravel::Result<u8> {
    let asked = question::load(&questions)?;
    let mut failures = run::check(&asked).await?;
    let licences = run::licences(&corpus).await?;
    let shown = |licence: &Option<String>| licence.clone().unwrap_or_else(|| "-".to_owned());
    console.table(
        ["library", "expected licence", "stored licence"],
        licences
            .iter()
            .map(|licence| [licence.slug.clone(), shown(&licence.expected), shown(&licence.stored)]),
    );
    failures.extend(licences.iter().filter(|licence| !licence.matches()).map(|licence| {
        format!(
            "{}: licence {} stored, {} expected",
            licence.slug,
            shown(&licence.stored),
            shown(&licence.expected)
        )
    }));
    for failure in &failures {
        console.error(failure);
    }
    match failures.len() {
        0 => {
            console.success(format!(
                "{} questions, every expected section indexed, every licence as expected.",
                asked.len()
            ));
            Ok(0)
        }
        failed => {
            console.error(format!("{failed} problems."));
            Ok(1)
        }
    }
}
