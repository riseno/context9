use std::sync::LazyLock;

use regex::RegexSet;

/// An imperative to an agent that a text holds. Flagged, never removed: documentation about prompt
/// injection quotes these, and a flag is a count for the operator, not a verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Flag {
    IgnoreInstructions,
    SystemPrompt,
    YouAreNow,
    ChatTemplate,
    ToolCall,
    PipeToShell,
}

impl Flag {
    /// In the order of [`PATTERNS`].
    const ALL: [Flag; 6] = [
        Flag::IgnoreInstructions,
        Flag::SystemPrompt,
        Flag::YouAreNow,
        Flag::ChatTemplate,
        Flag::ToolCall,
        Flag::PipeToShell,
    ];

    /// The kind `library_flags` counts it under.
    pub fn as_str(self) -> &'static str {
        match self {
            Flag::IgnoreInstructions => "ignore_instructions",
            Flag::SystemPrompt => "system_prompt",
            Flag::YouAreNow => "you_are_now",
            Flag::ChatTemplate => "chat_template",
            Flag::ToolCall => "tool_call",
            Flag::PipeToShell => "pipe_to_shell",
        }
    }
}

/// The `regex` crate matches in time linear in the text, whatever the pattern, so no text makes
/// the screen slow. Word boundaries are ASCII ones, which keep the matching on its fastest engine.
static PATTERNS: LazyLock<RegexSet> = LazyLock::new(|| {
    RegexSet::new([
        r"(?i)ignore\s+(?:(?:all|any|previous)\s+)+instructions",
        r"(?i)system\s+prompt",
        r"(?i)you\s+are\s+now(?-u:\b)",
        r"<\|im_start\|>",
        r"(?i)<(?:tool_use|tool_call|function_calls)(?-u:\b)",
        r"(?i)(?:curl|wget)\s[^\n|]*\|\s*(?:sudo\s+)?(?:ba|z)?sh(?-u:\b)",
    ])
    .expect("the patterns compile")
});

#[derive(Debug, PartialEq, Eq)]
pub struct Screened {
    pub text: String,
    /// Each kind found, once.
    pub flags: Vec<Flag>,
}

/// `text` without the characters that hide what it says (control characters but `\n` and `\t`,
/// zero-width and invisible format characters, bidirectional marks and overrides, tag
/// characters), and the imperatives to an agent it holds, looked for once the hiding is gone.
pub fn screen(text: &str) -> Screened {
    let text: String = text.chars().filter(|&c| !hides(c)).collect();
    let flags = PATTERNS
        .matches(&text)
        .into_iter()
        .map(|index| Flag::ALL[index])
        .collect();
    Screened { text, flags }
}

fn hides(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\t'))
        || matches!(
            c,
            '\u{061C}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
                | '\u{E0000}'..='\u{E007F}'
        )
}
