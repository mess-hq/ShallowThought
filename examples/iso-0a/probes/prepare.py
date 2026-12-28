"""Materialize independent Cargo consumers in a new scratch directory. No Cargo calls."""

from pathlib import Path


HOST = """
rusqlite = { version = "=0.44.0", default-features = false, features = ["bundled"] }

[dev-dependencies]
rusqlite = { version = "=0.44.0", default-features = false, features = ["hooks"] }
"""

SDK = """
microsandbox = { path = "../ms/sdk/rust", version = "=0.8.7", default-features = false, features = ["local"] }
"""

TOKIMO = """
tokimo-package-sandbox = { path = "../tk", version = "=0.1.0", default-features = false }
"""

SELECTORS = """
[features]
ch = []
bwrap = []
"""

# Cargo only honors patches in the consumer root. Match the release workspace.
OVERRIDE = """
[patch.crates-io]
oci-client = { git = "https://github.com/superradcompany/rust-oci-client", rev = "da5739bc3520efcca8b7f0a1d9cc0bdb87a0a93f" }
"""


def prepare(name, dependencies, code=""):
    root = Path(name)
    root.mkdir()
    manifest = f"""[package]
name = "probe-{name}"
version = "0.0.0"
edition = "2024"
publish = false

[lib]
path = "probe.rs"

[dependencies]
{dependencies.strip()}
"""
    (root / "Cargo.toml").write_text(manifest, encoding="utf-8")
    (root / "probe.rs").write_text(code, encoding="utf-8")


if __name__ == "__main__":
    caller = Path(__file__).with_name("caller.rs").read_text(encoding="utf-8")
    prepare("host", HOST, "pub use rusqlite::Connection;\n")
    for suffix, features in [("", '"local"'), ("-net", '"local", "net"')]:
        sdk = SDK.replace('"local"', features)
        prepare("sdk" + suffix, sdk + OVERRIDE, "pub use microsandbox::Sandbox;\n")
        prepare("both" + suffix, sdk + HOST + OVERRIDE)
    prepare("tokimo", TOKIMO + SELECTORS, caller)
    prepare("tokimo-host", TOKIMO + HOST + SELECTORS, caller)
