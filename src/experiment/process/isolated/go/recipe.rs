//! Preserve the observed trusted tool preparation and fixed environment.

#[cfg(any(test, target_os = "linux"))]
use std::collections::BTreeMap;

#[cfg(any(test, target_os = "linux"))]
pub(in crate::experiment) const LIST: [&str; 7] = [
    "list",
    "-p=1",
    "-export",
    "-trimpath",
    "-f",
    "{{if .Export}}{{.ImportPath}}={{.Export}}{{end}}",
    "std",
];
pub(in crate::experiment) const ENV: [(&str, &str); 10] = [
    ("GOOS", "linux"),
    ("GOARCH", "arm64"),
    ("CGO_ENABLED", "0"),
    ("GOENV", "off"),
    ("GOFLAGS", ""),
    ("GOPROXY", "off"),
    ("GOTOOLCHAIN", "local"),
    ("GOMAXPROCS", "1"),
    ("GOTELEMETRY", "off"),
    ("TMPDIR", "."),
];

#[cfg(any(test, target_os = "linux"))]
pub(in crate::experiment) fn setup_environment(setup: &str) -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = ENV.map(|(k, v)| (k.into(), v.into())).into();
    env.insert("GOROOT".into(), format!("{setup}/go"));
    env.insert("GOCACHE".into(), format!("{setup}/cache"));
    env.insert("GOPATH".into(), format!("{setup}/path"));
    env.insert("HOME".into(), setup.into());
    env.insert("TMPDIR".into(), setup.into());
    env
}

pub(in crate::experiment) fn package(path: &str) -> bool {
    path.split('/').all(|part| {
        !part.is_empty()
            && !matches!(part, "." | "..")
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    })
}
