# ShallowThought
The second greatest computer of all time.

## Build and test

The Rust toolchain is pinned in `rust-toolchain.toml` and installed by
`rustup` on first use.

```bash
cargo build --release
cargo test --all-targets
target/release/shallowthought version
```

See [AGENTS.md](AGENTS.md) for the project's principles, the full command
list and what must pass before a change is done.
