//! Patches insert line breaks only, verify themselves and are empty when
//! nothing is missing.

mod common;

use common::{code, diff, fixed};
use rust_spacing::{check, patch};

#[test]
fn nearby_gaps_share_a_hunk_and_distant_ones_do_not() {
    let text = code(
        r#"
fn a() {}
fn b() {}
fn c() {}



fn d() {}
fn e() {}
"#,
    );

    assert_eq!(
        diff(text),
        code(
            r#"
diff --git a/case.rs b/case.rs
--- a/case.rs
+++ b/case.rs
@@ -1,3 +1,5 @@
 fn a() {}
+
 fn b() {}
+
 fn c() {}
@@ -7,2 +9,3 @@
 fn d() {}
+
 fn e() {}
"#
        )
    );
}

#[test]
fn a_second_fix_is_empty() {
    let text = "fn a() {\n    let x = 1;\n    while x > 0 {}\n    x\n}\nfn b() {}\n";
    let once = fixed(text);
    assert_eq!(diff(&once), "");
    assert_eq!(fixed(&once), once);
}

#[test]
fn only_reported_gaps_can_be_fixed() {
    let text = "fn a() {}\nfn b() {\n    let x = 1;\n    drop(x);\n}\n";
    assert_eq!(check(text).unwrap().gaps(), [2]);

    let error = patch::fix(text, &[4]).unwrap_err();
    assert!(error.to_string().contains("not a reported gap"), "{error}");
    assert!(patch::unified_diff("case.rs", text, &[2, 4]).is_err());
}

#[test]
fn nothing_to_fix_is_an_empty_patch_and_bad_input_is_an_error() {
    assert_eq!(
        patch::unified_diff("case.rs", "fn a() {}\n", &[]).unwrap(),
        ""
    );
    assert!(patch::unified_diff("case.rs", "fn a( {\n", &[2]).is_err());
}

#[test]
fn fixes_preserve_every_other_byte() {
    let text = code(
        "
// Ünïcode → stays.\tTabs too.
macro_rules! m { () => { fn x() {} fn y() {} }; }
fn a() -> &'static str { r\"fn b() {}\nfn c() {}\" }
fn d() {}",
    );

    let fixed = fixed(text);
    assert_eq!(fixed, text.replace("}\" }\nfn d", "}\" }\n\nfn d"));
    assert!(!fixed.ends_with('\n'));
}
