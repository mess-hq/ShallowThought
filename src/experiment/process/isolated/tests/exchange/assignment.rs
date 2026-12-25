//! What the host fixes before anything is built: one question, its controls
//! with their answers, and the programs that stand in for a compiled one.

use serde_json::Value;

use crate::experiment::controls::{Error, Evidence, Format, Pins, Suite};
use crate::experiment::execution::Phase;

/// A control's name, the exact bytes on stdin and the required answer. The
/// space in the second input belongs to it.
pub(super) type Control<'a> = (&'a str, &'a str, &'a str);

pub(super) const ZERO: &str = "n-is-0";
pub(super) const ONE: &str = "n-is-1";
pub(super) const TWO: &str = "n-is-2";
pub(super) const CONTROLS: [Control; 2] =
    [(ZERO, r#"{"n":0}"#, "fails"), (ONE, r#"{"n": 1}"#, "holds")];
/// One more than an interrupted exchange gets to.
pub(super) const THREE: [Control; 3] = [CONTROLS[0], CONTROLS[1], (TWO, r#"{"n":2}"#, "holds")];

const PLAN: &str = r#"{"question":"Is n greater than zero?"}"#;
const CONTRACT: &str = r#"{"version":1,"checks":[{"name":"positive"}]}"#;
const GUIDE: &str = "Report whether n is positive and cite the field you read.";

/// Read the number, answer and leave a trace in scratch. `answer` prints one
/// complete response and `$number` is the input.
const DOUBLE: &str = r#"read -r input || :
number=${input##*:}
number=$((${number%\}}))
if [ -s scratch ]; then found=some; else found=0; fi
printf 'scratch held %s bytes' "$found" >&2
printf used > scratch
if [ "$number" RULE 0 ]; then status=holds; else status=fails; fi
answer() {
    printf '{"checks":[{"name":"positive","status":"%s","observations":["n"]}]}' "$status"
}
"#;

pub(super) fn correct() -> String {
    acting("answer")
}

/// A plausible mistake. The answer is well formed and cites the right field.
pub(super) fn zero_is_positive() -> String {
    double("-ge", "answer")
}

/// The correct rule with another ending.
pub(super) fn acting(ending: &str) -> String {
    double("-gt", ending)
}

fn double(rule: &str, ending: &str) -> String {
    format!("{}{ending}\n", DOUBLE.replace("RULE", rule))
}

/// Name every attempt here, because the host and not the runner assigns them.
pub(super) fn freeze(
    controls: &[Control<'_>],
    pins: Pins,
    program: (&str, &str),
    prefix: &str,
) -> Result<Evidence, Error> {
    freeze_as(controls, pins, program, &format!("{prefix}-build"), prefix)
}

pub(super) fn freeze_as(
    controls: &[Control<'_>],
    pins: Pins,
    program: (&str, &str),
    build: &str,
    prefix: &str,
) -> Result<Evidence, Error> {
    let mut runs = 0;
    freeze_with(controls, pins, program, |phase| match phase {
        Phase::Build => build.into(),
        Phase::Run => {
            runs += 1;
            format!("{prefix}-trial-{runs}")
        }
    })
}

pub(super) fn freeze_with(
    controls: &[Control<'_>],
    pins: Pins,
    program: (&str, &str),
    fresh: impl FnMut(Phase) -> String,
) -> Result<Evidence, Error> {
    Evidence::freeze(
        suite(controls)?,
        1,
        Format::SharedV1 {
            fields: vec!["n".into()],
        },
        pins,
        [program],
        fresh,
    )
}

// Write the inputs as text. A JSON value would lose their exact spelling.
fn suite(controls: &[Control<'_>]) -> Result<Suite, Error> {
    let cases: Vec<_> = controls
        .iter()
        .map(|(id, input, status)| {
            let id = Value::from(*id);
            format!(
                r#"{{"id":{id},"reason":"Only a number above zero is positive.","exercises":[{{"plan":"plan.question","quote":"greater than zero"}}],"target":"positive","input":{input},"expected":[{{"name":"positive","status":"{status}","observations":["n"]}}]}}"#
            )
        })
        .collect();
    let cases = format!(r#"{{"version":1,"cases":[{}]}}"#, cases.join(","));
    Suite::new(PLAN, CONTRACT, GUIDE, &cases)
}
