//! What a person asked, independent of how they entered it. Planning takes
//! this value. Identity, history and presentation stay with the session.

use crate::experiment::{
    definition::agents::{Pool, Roles, Selection},
    questions::Attachment,
    worker::Profile,
};
use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::super::{
    Error,
    definition::{self, DEFINITION_LIMIT},
};
use super::invalid;

/// Bytes allowed in the question and, separately, in the context.
pub(in crate::experiment) const TEXT_LIMIT: usize = 4096;
const KIND: &str = "question";

/// A validated question with the context and review preference around it.
/// Asking for review is a preference. Its absence grants no authority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::experiment) struct Brief {
    question: String,
    context: Option<String>,
    review_required: bool,
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Keep draft editing and reusable definitions independent of the CLI"
    )
)]
impl Brief {
    /// Every entry path ends here, so equal answers give equal briefs.
    /// Only surrounding whitespace changes. Blank context means none.
    pub fn new(
        question: &str,
        context: Option<&str>,
        review_required: bool,
    ) -> Result<Self, Error> {
        let question = question.trim();
        let context = context.map(str::trim).filter(|text| !text.is_empty());

        if question.is_empty() {
            return Err(invalid("the question is empty"));
        }

        limit("question", question)?;

        if let Some(text) = context {
            limit("context", text)?;
        }

        Self::stored(
            question.to_owned(),
            context.map(str::to_owned),
            review_required,
        )
    }

    /// Stored text must already be canonical. A tighter size limit for new
    /// questions must not prevent review of an earlier submission.
    pub(super) fn stored(
        question: String,
        context: Option<String>,
        review_required: bool,
    ) -> Result<Self, Error> {
        check("question", &question)?;

        if let Some(text) = &context {
            check("context", text)?;
        }

        Ok(Self {
            question,
            context,
            review_required,
        })
    }

    pub fn question(&self) -> &str {
        &self.question
    }

    pub fn context(&self) -> Option<&str> {
        self.context.as_deref()
    }

    pub fn review_required(&self) -> bool {
        self.review_required
    }

    pub fn asking(&self, question: &str) -> Result<Self, Error> {
        Self::new(question, self.context(), self.review_required)
    }

    pub fn within(&self, context: Option<&str>) -> Result<Self, Error> {
        Self::new(&self.question, context, self.review_required)
    }

    /// Keeps the existing context and puts the addition on its own line.
    pub fn adding(&self, context: &str) -> Result<Self, Error> {
        match self.context() {
            Some(existing) => self.within(Some(&format!("{existing}\n{}", context.trim()))),
            None => self.within(Some(context)),
        }
    }

    pub fn reviewed(&self, review_required: bool) -> Self {
        Self {
            review_required,
            ..self.clone()
        }
    }

    /// Reads a reusable definition without changing it. The SHA-256 is of
    /// the bytes this brief was read from.
    pub fn read(path: &Path) -> Result<(Self, String), Error> {
        let (brief, hash, _) = Self::open(path)?;
        Ok((brief, hash))
    }

    pub fn open(path: &Path) -> Result<(Self, String, Option<Selection>), Error> {
        let (file, sha256) = definition::definition::<Definition>(path)?;
        definition::version(path, file.version)?;

        if file.attachments.is_some() {
            return Err(invalid("attachments require question version 2"));
        }

        if file.planning_seconds.is_some() {
            return Err(invalid("planning_seconds requires question version 2"));
        }

        let (brief, selected) = Self::validate(path, file)?;
        Ok((brief, sha256, selected))
    }

    fn validate(path: &Path, file: Definition) -> Result<(Self, Option<Selection>), Error> {
        if file.kind != KIND {
            return Err(definition::invalid(path, "kind", "use kind = \"question\""));
        }

        let brief = Self::new(
            &file.question,
            file.context.as_deref(),
            file.review_required,
        )
        .map_err(|e| definition::invalid(path, "question", e))?;
        let selected = Selection {
            agents: file.agents,
            roles: file.roles.unwrap_or_default(),
            pools: file.pools,
        };
        selected.validate()?;
        Ok((brief, (!selected.agents.is_empty()).then_some(selected)))
    }

    /// A frozen v1 brief must round-trip byte for byte, including defaults.
    pub(in crate::experiment) fn frozen(bytes: &str) -> Result<Self, Error> {
        let brief = Self::recorded(bytes)?;
        Self::new(brief.question(), brief.context(), brief.review_required)
    }

    pub(in crate::experiment) fn recorded(bytes: &str) -> Result<Self, Error> {
        let damaged = || invalid("invalid frozen question");
        let file: Definition = toml::from_str(bytes).map_err(|_| damaged())?;
        let brief = Self::stored(file.question, file.context, file.review_required)?;

        if brief.definition()? != bytes {
            return Err(damaged());
        }

        Ok(brief)
    }

    /// The provider-facing question never includes profile preferences.
    pub fn definition(&self) -> Result<String, Error> {
        self.export(None)
    }

    /// One reusable copy. Refuse a file the question reader could not reopen.
    pub fn portable(&self, selected: Option<&Selection>) -> Result<String, Error> {
        let text = self.export(selected)?;

        if text.len() > DEFINITION_LIMIT {
            return Err(invalid(format!(
                "this copy would be {} bytes and a saved question can hold {DEFINITION_LIMIT}. Shorten the question or context, or choose a smaller research pool with agents",
                text.len()
            )));
        }

        Ok(text)
    }

    pub fn export(&self, selected: Option<&Selection>) -> Result<String, Error> {
        if let Some(agents) = selected {
            agents.validate()?;
        }

        toml::to_string(&Definition {
            version: 1,
            kind: KIND.into(),
            question: self.question.clone(),
            context: self.context.clone(),
            review_required: self.review_required,
            agents: selected.map(|s| s.agents.clone()).unwrap_or_default(),
            roles: selected.map(|s| s.roles.clone()),
            pools: selected.map(|s| s.pools.clone()).unwrap_or_default(),
            attachments: None,
            planning_seconds: None,
        })
        .map_err(|_| invalid("cannot write this question as TOML"))
    }
}

/// Keep file declarations out of the canonical brief and v1 exports.
pub(in crate::experiment) struct QuestionFile {
    pub brief: Brief,
    pub selected: Option<Selection>,
    pub attachments: Vec<Attachment>,
    pub planning_seconds: Option<u64>,
}

impl QuestionFile {
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let bad =
            || invalid("invalid question TOML. Check the version, fields and attachment purposes");
        let text = std::str::from_utf8(bytes).map_err(|_| bad())?;
        let mut file: Definition = toml::from_str(text).map_err(|_| bad())?;

        let attachments = match (file.version, file.attachments.take()) {
            (1 | 2, None) => Vec::new(),
            (2, Some(files)) => files,
            _ => return Err(bad()),
        };

        let planning_seconds = file.planning_seconds;

        let maximum = crate::experiment::process::BUDGET.as_secs();

        if planning_seconds.is_some_and(|n| file.version != 2 || !(1..=maximum).contains(&n)) {
            return Err(invalid(format!(
                "planning_seconds requires question version 2 and an integer from 1 to {maximum} within the operator ceiling"
            )));
        }

        let (brief, selected) = Brief::validate(Path::new("question"), file)?;
        Ok(Self {
            brief,
            selected,
            attachments,
            planning_seconds,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    version: u32,
    kind: String,
    question: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    context: Option<String>,
    #[serde(default)]
    review_required: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    agents: BTreeMap<String, Profile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    roles: Option<Roles>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pools: BTreeMap<String, Pool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachments: Option<Vec<Attachment>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    planning_seconds: Option<u64>,
}

// Name the field and never quote it. A question can be sensitive.
fn limit(field: &str, text: &str) -> Result<(), Error> {
    if text.len() > TEXT_LIMIT {
        return Err(invalid(format!(
            "the {field} would be {} bytes. Use at most 4,096",
            text.len()
        )));
    }

    Ok(())
}

fn check(field: &str, text: &str) -> Result<(), Error> {
    if text.is_empty() || text != text.trim() {
        return Err(invalid(format!("noncanonical {field}")));
    }

    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        let line_ending = ch == '\r' && chars.peek() == Some(&'\n');

        if ch.is_control() && !matches!(ch, '\n' | '\t') && !line_ending {
            return Err(invalid(format!("the {field} contains a control character")));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reopened(brief: &Brief) -> Brief {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("question.toml");
        std::fs::write(&file, brief.definition().unwrap()).unwrap();
        Brief::read(&file).unwrap().0
    }

    #[test]
    fn a_definition_is_readable_and_gives_back_the_same_brief() {
        let brief = Brief::new(
            "Investigate https://github.com/ziflex/sweep/issues/92",
            Some("Preserve filesystem checks. Focus on Linux summary scans."),
            true,
        )
        .unwrap();
        assert_eq!(
            brief.definition().unwrap(),
            r#"version = 1
kind = "question"
question = "Investigate https://github.com/ziflex/sweep/issues/92"
context = "Preserve filesystem checks. Focus on Linux summary scans."
review_required = true
"#
        );
        assert_eq!(reopened(&brief), brief);

        for text in [
            "Why is \"x\" slower than 'y'?",
            "'''mixed''' \"\"\"quotes\"\"\" and a \\ backslash \\u0041",
            "first\nsecond\n\n  indented\tcell",
            "carriage\r\nreturn",
            "naïve 界 🦀 e\u{301} \u{202e}reversed\u{202c}",
            "https://example.test/?a=1&b=%20#frag = [not.a.table]",
            "ends with a quote \"",
            "ends with a backslash \\",
        ] {
            let brief = Brief::new(text, Some(text), false).unwrap();
            assert_eq!(reopened(&brief), brief, "{text:?}");
            assert_eq!(brief.question(), text);
        }
    }

    #[test]
    fn limits_are_exact_and_messages_never_quote_the_text() {
        let full = "é".repeat(TEXT_LIMIT / 2);
        let brief = Brief::new(&format!("  {full}\n"), Some(&full), false).unwrap();
        assert_eq!(brief.question(), full);
        assert_eq!(reopened(&brief), brief);

        for (question, context, field) in [
            (" \n\t", None, "question"),
            (&*format!("{full}x"), None, "question"),
            ("fine", Some(&*format!("{full}x")), "context"),
            ("secret \u{1b}[D", None, "control"),
            ("secret \rhidden", None, "control"),
            ("fine", Some("secret \0"), "context"),
        ] {
            let error = Brief::new(question, context, false)
                .unwrap_err()
                .to_string();
            assert!(error.contains(field), "{error}");
            assert!(!error.contains("secret") && !error.contains("éé"));
        }

        assert!(brief.adding("more").is_err());
    }

    #[test]
    fn an_older_brief_can_be_read_independently_of_new_admission_limits() {
        let brief = Brief::stored("x".repeat(TEXT_LIMIT + 1), None, true).unwrap();
        let bytes = brief.definition().unwrap();
        assert_eq!(Brief::recorded(&bytes).unwrap(), brief);
        assert!(Brief::frozen(&bytes).is_err());
        assert!(Brief::recorded(&bytes.replace("version = 1", "version = 2")).is_err());
        assert!(Brief::stored(" x".into(), None, false).is_err());
    }

    #[test]
    fn context_can_grow_change_and_go_away() {
        let brief = Brief::new("Why?", Some("  "), false).unwrap();
        assert_eq!(brief.context(), None);
        let brief = brief.adding(" first ").unwrap().adding("second").unwrap();
        assert_eq!(brief.context(), Some("first\nsecond"));
        assert_eq!(brief.within(None).unwrap().context(), None);
        assert!(brief.reviewed(true).review_required());
        assert_eq!(brief.asking("How?").unwrap().context(), brief.context());
    }

    #[test]
    fn a_damaged_or_unrelated_definition_is_refused_without_its_values() {
        let dir = tempfile::tempdir().unwrap();
        // Both a rejected value and an expected field can occur in the
        // path. Check the diagnostic independently of that known prefix.
        let file = dir.path().join("private-question.toml");
        let location = format!("{}: ", file.display());

        for (text, expected) in [
            ("not toml", "line 1"),
            ("version = 2\nkind = 'question'\nquestion = 'x'", "version"),
            ("version = 1\nkind = 'campaign'\nquestion = 'x'", "kind"),
            ("version = 1\nkind = 'question'", "question"),
            ("version = 1\nkind = 'question'\nquestion = ''", "empty"),
            (
                "version = 1\nkind = 'question'\nquestion = 'x'\nclaim = 'private'",
                "claim",
            ),
            (
                "version = 1\nkind = 'question'\nquestion = 'x'\nreview_required = 'private'",
                "boolean",
            ),
            (
                "version = 1\nkind = 'question'\nquestion = 'x'\nquestion = 'private'",
                "duplicate",
            ),
        ] {
            std::fs::write(&file, text).unwrap();
            let error = Brief::read(&file).unwrap_err().to_string();
            let message = error.strip_prefix(&location).unwrap_or(&error);
            assert!(message.contains(expected), "{expected}: {error}");
            assert!(!message.contains("private"), "{error}");
        }
    }
}
