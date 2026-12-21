//! Only the decision leaves this module. Account, organization and location
//! fields in Claude's JSON are private and never belong in run evidence.

use serde::{Deserialize, de::IgnoredAny};

use crate::experiment::{evaluate::Object, store::now_ms};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoginStatus {
    logged_in: bool,
    auth_method: String,
    api_provider: String,
    subscription_type: String,
    api_key_source: Option<IgnoredAny>,
    forced_login_method: Option<String>,
    stored_claude_ai_login: Option<bool>,
    login_expires_at: Option<String>,
    error: Option<IgnoredAny>,
}

// Claude Code on macOS uses USER for Keychain lookup. Use the account of
// the effective uid even when the owner was launched with a scrubbed or
// misleading environment. getpwuid's shared buffer is unsafe across threads.
#[cfg(target_os = "macos")]
pub(super) fn account_name() -> std::io::Result<std::ffi::OsString> {
    use std::ffi::{CStr, OsString};
    use std::os::unix::ffi::OsStringExt;
    use std::{io, mem, ptr};

    let uid = rustix::process::geteuid().as_raw();
    let mut record = mem::MaybeUninit::<libc::passwd>::uninit();
    let mut result = ptr::null_mut();
    let mut buffer = vec![0_u8; 16 * 1024];
    // SAFETY: both out-pointers and the disjoint buffer of the given size
    // are writable for the entire call. No pointers escape this function.
    let rc = unsafe {
        libc::getpwuid_r(
            uid,
            record.as_mut_ptr(),
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            &mut result,
        )
    };
    let unavailable = || io::Error::other("cannot verify the macOS user for Claude Code");

    if rc != 0 || result != record.as_mut_ptr() {
        return Err(unavailable());
    }

    // SAFETY: a successful lookup returning our record initialized it.
    let record = unsafe { record.assume_init() };

    if record.pw_uid != uid || record.pw_name.is_null() {
        return Err(unavailable());
    }

    // SAFETY: getpwuid_r supplies a terminated name in the still-live buffer.
    let name = unsafe { CStr::from_ptr(record.pw_name) };

    if name.is_empty() {
        return Err(unavailable());
    }

    Ok(OsString::from_vec(name.to_bytes().to_vec()))
}

pub(super) fn subscription(bytes: &[u8]) -> bool {
    // A saved Claude login can coexist with a different active credential.
    // Check the selected method, provider and plan together, even on exit 0.
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let Ok(Object(s)) = serde_json::from_str::<Object<LoginStatus>>(text) else {
        return false;
    };

    s.logged_in
        && s.auth_method == "claude.ai"
        && s.api_provider == "firstParty"
        && matches!(
            s.subscription_type.as_str(),
            "pro" | "max" | "ultra" | "team" | "enterprise"
        )
        && s.api_key_source.is_none()
        && s.forced_login_method
            .as_deref()
            .is_none_or(|m| m == "claudeai")
        && s.stored_claude_ai_login != Some(false)
        && s.error.is_none()
        && s.login_expires_at.as_deref().is_none_or(|end| {
            now_ms().is_ok_and(|now| expiry_ms(end).is_some_and(|expiry| expiry > now))
        })
}

// The CLI can report a UTC end date or null. Reuse the existing RFC 3339
// parser for calendar validation and reject ambiguous local times.
fn expiry_ms(value: &str) -> Option<u64> {
    let dt = value.parse::<toml::value::Datetime>().ok()?;
    let (d, t) = (dt.date?, dt.time?);

    if dt.offset != Some(toml::value::Offset::Z) || d.year < 1970 || t.second? > 59 {
        return None;
    }

    let leap = |year: u16| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    let years = u64::from(d.year - 1970);
    let leap_days = (1970..d.year).filter(|&y| leap(y)).count() as u64;
    let month_days = [
        31,
        28 + u64::from(leap(d.year)),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let days = 365 * years
        + leap_days
        + month_days[..usize::from(d.month - 1)].iter().sum::<u64>()
        + u64::from(d.day - 1);
    let seconds =
        days * 86400 + u64::from(t.hour) * 3600 + u64::from(t.minute) * 60 + u64::from(t.second?);

    Some(seconds * 1000 + u64::from(t.nanosecond.unwrap_or_default()) / 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const AUTH: &str = r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"max"}"#;

    #[test]
    fn subscription_needs_one_unambiguous_positive_status() {
        let base: Value = serde_json::from_str(AUTH).unwrap();

        for plan in ["pro", "max", "ultra", "team", "enterprise"] {
            let mut status = base.clone();
            status["subscriptionType"] = json!(plan);
            status["forcedLoginMethod"] = json!("claudeai");
            status["loginExpiresAt"] = json!("9999-01-01T00:00:00.000Z");
            status["storedClaudeAiLogin"] = json!(true);
            status["orgName"] = json!("private-marker");
            assert!(subscription(status.to_string().as_bytes()));
        }

        for key in ["loggedIn", "authMethod", "apiProvider", "subscriptionType"] {
            let mut missing = base.clone();
            missing.as_object_mut().unwrap().remove(key);
            assert!(!subscription(missing.to_string().as_bytes()));
            missing[key] = Value::Null;
            assert!(!subscription(missing.to_string().as_bytes()));
            let repeated = format!(r#"{{"{key}":{},{}"#, base[key], &AUTH[1..]);
            assert!(!subscription(repeated.as_bytes()));
        }

        for (key, value) in [
            ("loggedIn", json!("true")),
            ("authMethod", json!("third_party")),
            ("authMethod", json!("api_key_helper")),
            ("authMethod", json!("none")),
            ("apiProvider", json!("bedrock")),
            ("apiKeySource", json!("ANTHROPIC_API_KEY")),
            ("forcedLoginMethod", json!("console")),
            ("subscriptionType", json!("free")),
            ("subscriptionType", json!("unknown")),
            ("subscriptionType", json!("")),
            ("error", json!("private-marker")),
            ("loginExpiresAt", json!("invalid")),
            ("loginExpiresAt", json!(true)),
        ] {
            let mut wrong = base.clone();
            wrong[key] = value;
            assert!(!subscription(wrong.to_string().as_bytes()), "{key}");
        }

        assert!(subscription(AUTH.as_bytes()));
        assert!(!subscription(format!("[{AUTH}]").as_bytes()));
        assert!(!subscription(br#"[true,"claude.ai","firstParty","max"]"#));
        assert!(!subscription(format!("{AUTH} trailing").as_bytes()));
    }

    #[test]
    fn status_dates_require_utc_and_valid_calendar_fields() {
        assert_eq!(expiry_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(expiry_ms("2000-02-29T12:34:56.789Z"), Some(951_827_696_789));
        assert_eq!(expiry_ms("2100-03-01T00:00:00Z"), Some(4_107_542_400_000));
        for invalid in [
            "2100-02-29T00:00:00Z",
            "2027-03-00T01:02:03Z",
            "2999-01-01T01:00:00",
            "2999-12-12",
        ] {
            assert_eq!(expiry_ms(invalid), None);
        }
    }
}
