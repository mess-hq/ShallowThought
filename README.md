# Shallow Thought

The second greatest computer of all time.

Shallow Thought will let one engineer ask a bounded engineering question,
leave the investigation running locally and come back to evidence they can
check independently. For example, if a proposed change makes a program faster,
the engineer should be able to repeat the measurement and inspect any failures.

## What works today

The `shallowthought` Rust library and its command-line
tool, `tho`, provide help and build information. Investigations and agent
execution are planned. Running `tho` without arguments currently prints usage
to stderr and exits with status 2.

## Build and run from source

Install [rustup](https://rustup.rs/) and run these commands from the root of
[mess-hq/ShallowThought](https://github.com/mess-hq/ShallowThought).
Rustup selects the toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml).

```sh
cargo build --locked --release
cargo test --locked --all-targets
./target/release/tho --help
./target/release/tho version
```

`tho version` prints the package version and, when available, the Git commit,
commit date and compiler version. To supply the commit and date when building
without Git, set `THO_GIT_COMMIT` and `THO_GIT_DATE` at build time.

See the [contributor guide](AGENTS.md) for engineering rules and checks, the
[roadmap](ROADMAP.md) for the evidence each milestone requires, and the
[Apache-2.0 license](LICENSE) for terms of use.
