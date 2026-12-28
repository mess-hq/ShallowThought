# Disposable Cargo comparison

[Sanitized output](../evidence/cargo.txt) comes from macOS arm64, Rust/Cargo
1.100.1, on 2026-12-28 UTC. The product [manifest][host] and [lock][lock]
match the planning base. These are SQLite consumers, not product builds.
`prepare.py` writes seven standalone library projects in the current
directory. [caller.rs](caller.rs) has no main, VM start or workload.
The two Cargo features belong to the caller and choose explicit Tokimo API
arguments. The caller requires a fresh process, attempt and private paths.

| Consumer | Resolution | Native result |
| --- | --- | --- |
| `host` | rusqlite 0.44.0, libsqlite3-sys 0.41.0 | Tests type-check with default features off, bundled plus dev hooks |
| `sdk` | microsandbox 0.8.7 local, libsqlite3-sys 0.40.0 | E0425 on [the non-net path][constant] |
| `sdk-net` | Same SQLite, [documented local + net][features] | Library type-checks without runtime installation |
| `both`, `both-net` | Both fail with Cargo 101 online and after staging the controls offline | No compilation |
| `tokimo` | 0.1.0 from cd088a1, arcbox-vz 0.1.6, smoltcp 0.13.1 | Library built, arm64 executable linked, no invocation |
| `tokimo-host` | Same caller plus host SQLite | Tests type-check |
| Separate CLI workspace | Tagged lock resolves for both targets | Source check stops at missing guest agent. No prebuilt CLI test |

The [local SDK][sdk] pulls in microsandbox-db, SQLx and SeaORM. The
[workspace][workspace] enables SQLite and patches oci-client at
`da5739bc3520efcca8b7f0a1d9cc0bdb87a0a93f`. Each SDK consumer repeats
that patch because dependency workspaces do not control the consumer root.
The [release lock][mslock] and fresh resolution agree on sqlx-sqlite 0.9.1
and libsqlite3-sys 0.40.0. SQLx requires `>=0.30.1, <0.41.0`, rusqlite
requires `^0.41.0` and both require [one links = "sqlite3"][links].
The native dependency conflict alone rules out this combination. A cache miss
would not. An external `msb` has its own graph and catalog.

The SDK defaults also enable cloud, keyring, net and [download-binaries][build].
Disabling defaults avoids the host pair installer. The explicit skip variable
is additional protection. Neither SDK graph enabled download or embedding.
`net` compiles the policy surface. It grants no network permission here.
The [CLI features][cli] instead embed the Linux agent in the host binary.
[Checkout builds][agent] require matching artifacts or a fresh local agent.
The [source build][dev] needs Rust 2024, native build tools, musl target
and linker for the guest, firmware sources and a Linux build environment
on Mac. No Docker, setup script, global install or SDK setup call was used.

## Optional reproduction with source and registry access

These commands are **outside** offline replay. Use a disposable build host
with the two Rust targets already installed, a C toolchain, CMake, Python
3.11+, curl and tar. Start from a clean environment with no runtime paths,
asset overrides, credentials or custom Cargo settings. From the study directory
in a POSIX shell, acquire only public sources. Verify the compressed bytes
before extracting. Stop on a changed archive and verify the revision again.

```sh
set -eu
study=$PWD
work=$(mktemp -d)
cd "$work"
export CARGO_HOME="$work/cache" CARGO_TARGET_DIR="$work/target"
export MSB_HOME="$work/no-runtime" MSB_SKIP_BUILD_TIME_RUNTIME_INSTALL=1
export CARGO_BUILD_JOBS=4 CARGO_PROFILE_DEV_DEBUG=0
python3 -B - "$study/evidence/pins.json" <<'PY'
import hashlib, json, pathlib, subprocess, sys
pins = json.loads(pathlib.Path(sys.argv[1]).read_bytes())
for project, directory in [("microsandbox", "ms"), ("tokimo", "tk")]:
    pin = pins[project]
    repo = pin["repository"].removeprefix("https://github.com/")
    url = f"https://codeload.github.com/{repo}/tar.gz/{pin['revision']}"
    archive = pathlib.Path(directory + ".tar.gz")
    subprocess.run(["curl", "-fsSL", url, "-o", archive], check=True)
    if hashlib.sha256(archive.read_bytes()).hexdigest() != pin["source_tar_gz_sha256"]:
        raise SystemExit("changed source archive")
    pathlib.Path(directory).mkdir()
    subprocess.run(["tar", "-xzf", archive, "--strip-components=1", "-C", directory], check=True)
PY
python3 -B "$study/probes/prepare.py"
mac=aarch64-apple-darwin
linux=x86_64-unknown-linux-gnu
for p in host sdk sdk-net tokimo tokimo-host
do
  cargo +1.100.1 generate-lockfile --manifest-path "$p/Cargo.toml"
  cargo +1.100.1 fetch --locked --manifest-path "$p/Cargo.toml" --target "$mac" --target "$linux"
  cargo +1.100.1 tree --locked --offline --manifest-path "$p/Cargo.toml" -e features
done
for arch in "$mac" "$linux"
do
  cargo +1.100.1 tree --locked --manifest-path ms/Cargo.toml -p microsandbox-cli \
    --no-default-features --features embed-binaries,net,ssh,keyring --target "$arch" -e features
done
for p in host tokimo-host
do
  cargo +1.100.1 check --locked --offline --manifest-path "$p/Cargo.toml" --tests
done
for p in tokimo sdk-net
do
  cargo +1.100.1 check --locked --offline --manifest-path "$p/Cargo.toml" --lib
done
cargo +1.100.1 build --locked --offline --manifest-path tokimo/Cargo.toml --lib
mkdir -p tokimo/src/bin
printf '%s\n' 'fn main() { let _ = std::hint::black_box(probe_tokimo::configure as fn(_, _, _, _) -> _); }' > tokimo/src/bin/link.rs
cargo +1.100.1 build --locked --offline --manifest-path tokimo/Cargo.toml --bin link
file "$CARGO_TARGET_DIR/debug/link"
nm "$CARGO_TARGET_DIR/debug/link" | grep 'probe_tokimo9configure'
otool -L "$CARGO_TARGET_DIR/debug/link"
```

The explicit function pointer keeps the configure symbol live through linking.
Passing the function item directly in an initial control built a smaller
executable without that definition. Check for a global text symbol, not
just a name in another symbol. [arcbox-vz][load] loads Virtualization.framework
at runtime. Linking says nothing about entitlement or framework availability.
Leave the executable unrun.

Run each adverse control separately in that scratch directory. Capture exit
and diagnostic even when the previous control failed. Neither exit 101 alone
nor an empty registry establishes incompatibility.

```sh
cargo +1.100.1 generate-lockfile --manifest-path both/Cargo.toml
cargo +1.100.1 generate-lockfile --manifest-path both-net/Cargo.toml
cargo +1.100.1 generate-lockfile --offline --manifest-path both/Cargo.toml
cargo +1.100.1 generate-lockfile --offline --manifest-path both-net/Cargo.toml
cargo +1.100.1 check --locked --offline --manifest-path sdk/Cargo.toml --lib
cargo +1.100.1 check --locked --offline --manifest-path ms/Cargo.toml -p microsandbox-cli \
  --no-default-features --features embed-binaries,net,ssh,keyring
cargo +1.100.1 check --locked --offline --manifest-path tokimo/Cargo.toml --lib --features ch
cargo +1.100.1 check --locked --offline --manifest-path tokimo/Cargo.toml --lib --features bwrap
cargo +1.100.1 check --locked --offline --manifest-path tokimo/Cargo.toml --lib --target "$linux" --features ch
cargo +1.100.1 check --locked --offline --manifest-path tokimo/Cargo.toml --lib --target "$linux" --features bwrap
```

Use separate shell invocations or turn off exit-on-error for this last list.
Both Linux selectors are rejected by the caller on the native Mac target.
The [Linux dependency][tk] disables libfuse. [fuser 0.15.1 build.rs][fuser]
checks the OS of the build script itself. Both cross-checks stopped before
the Linux caller compiled. Repeat the last two commands **on native Linux**
without changing dependencies. A native pass would still leave selection,
boot and teardown unobserved.

Fresh consumers resolve against the registry available that day. The lock
hashes in the record detect drift. Keep new results separate if they change.
The release CLI uses its own lock. An initial registry DNS refusal and a
missing offline hickory-proto entry were cleared by fetching Rust sources
before the recorded checks. No candidate artifacts were acquired.

[host]: https://github.com/mess-hq/ShallowThought/blob/d184ea12086e57b2bd5c103bceb36e718b002603/Cargo.toml
[lock]: https://github.com/mess-hq/ShallowThought/blob/d184ea12086e57b2bd5c103bceb36e718b002603/Cargo.lock
[sdk]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/Cargo.toml#L19-L63
[features]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/README.md#L39-L62
[constant]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/sandbox/modify/local.rs#L2097-L2104
[workspace]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/Cargo.toml#L210-L248
[mslock]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/Cargo.lock
[links]: https://doc.rust-lang.org/cargo/reference/resolver.html#links
[build]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/build.rs#L13-L36
[cli]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/Cargo.toml#L19-L67
[agent]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/filesystem/build.rs#L42-L113
[dev]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/DEVELOPMENT.md#L12-L46
[tk]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/Cargo.toml#L43-L65
[fuser]: https://docs.rs/crate/fuser/0.15.1/source/build.rs
[load]: https://docs.rs/crate/arcbox-vz/0.1.6/source/src/ffi/mod.rs
