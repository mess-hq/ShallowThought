//! The control author sees the exact field dictionary, including which
//! values may be absent. A response still goes through the suite parser.

use serde_json::{Value, json};

use super::design::Guide;
use crate::experiment::{Error, reviewed_controls::Public};

pub(in super::super) fn controls_schema(files: &Public<String>) -> Result<String, Error> {
    let guide: Guide = serde_json::from_str(&files.guide)?;
    let text = json!({"type":"string"});
    let version = json!({"type":"integer","enum":[1]});
    let mut fields = json!({"id":text});
    let mut required = vec!["id"];

    for field in &guide.interface.fields {
        fields[&field.0.name] = field.0.kind.schema();

        if field.0.required {
            required.push(&field.0.name);
        }
    }

    let row = json!({
        "type":"object","additionalProperties":false,
        "required":required,"properties":fields,
    });
    let input = object(json!({"version":version, "observations":list(row)}));
    let quantity = object(json!({"name":text,"value":{"type":"integer"},"unit":text}));
    let expected = object(json!({
        "name":text, "state":{"type":"string","enum":["holds","fails","blocked"]},
        "observations":list(text.clone()),"quantities":list(quantity),
    }));
    let case = object(json!({
        "id":text,"reason":text,"target":text,
        "exercises":list(object(json!({"plan":text,"quote":text}))),
        "input":input,"expected":list(expected),
    }));
    let proposed = object(json!({
        "kind":{"type":"string","enum":["controls"]},
        "suite":object(json!({"version":version,"cases":list(case)})),
    }));
    let inability = object(json!({
        "kind":{"type":"string","enum":["inability"]},"reason":text,"missing":text,
    }));
    Ok(object(json!({
        "version":version,"answer":{"anyOf":[proposed,inability]},
    }))
    .to_string())
}

fn object(fields: Value) -> Value {
    let names: Vec<_> = fields
        .as_object()
        .into_iter()
        .flat_map(|o| o.keys())
        .collect();
    json!({"type":"object","additionalProperties":false,"required":names,"properties":fields})
}

fn list(items: Value) -> Value {
    json!({"type":"array","items":items})
}
