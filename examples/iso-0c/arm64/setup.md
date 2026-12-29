# Reproducing the setup and deciding whether to run

The [record](record.json) is for one 2026-12-29 guest and one setup
double. The [result](README.md) closes admission before candidate staging.
Only the offline commands there are routine checks. Provisioning needs
its own dedicated guest. Execution additionally needs a cleared guard and
a separate, single-use decision. This revision has **no dispatch path**.

## Native inputs

1. Check the dedicated Lima instance and boot privately. Use Debian 13
   genericcloud ARM64, Lima `vz`, `aarch64`, plain mode, 4 vCPUs, 8 GiB RAM
   and 48 GiB disk on Apple silicon. Stop on a name collision. For this
   capture the instance already existed with that configuration and a
   fresh boot. We checked the cached image against its template SHA-512,
   the Apple Virtualization platform, kernel, Debian version, block devices
   and live mount table. No Mac directory mounts. The cached download alone
   does not attest the running disk. V1 and B1 alias the instance and boot.
   The private boot ID matched before export and again before shutdown.
2. Use the [ISO.0a pins](../../iso-0a/evidence/pins.json) and the exact
   sizes and hashes under `assets.archives`. Obtain the host and helper
   sources via [codeload](../../iso-0a/probes/README.md#optional-reproduction-with-source-and-registry-access)
   at `assets.tokimo` and `assets.kernel_and_helpers`. Fetch Bubblewrap
   0.13.1 from its release and only ARM64 assets from `vm-kernel-0.2.1`
   and `vm-rootfs-0.2.1`. The additional [helper asset][asset] is
   `tokimo-sandbox-host-linux-arm64-musl.tar.zst`, 878,524 bytes,
   SHA-256 `20847f4fd5e8cf23cc6fda336c069c03b117a12b682cf874867340f5afa22f0f`.
   Check compressed bytes **before** extracting into fresh directories.
3. Build as a separate unprivileged user. In a standalone workspace place
   the host source at `tk/`, Bubblewrap at `bubblewrap-0.13.1/` and a copy
   of [build/](build/) at `caller/`. Use the compiler and library versions
   in `build` in the record. The setup installed build-essential, pkg-config,
   libcap and FUSE 3 development files, Meson, Ninja, rustup, compression
   tools and ACL support inside the guest. The standalone manifest uses
   Tokimo for the pinned API and serde_json to decode the exact argv. The
   [lock](build/Cargo.lock) covers all targets. [native.txt](build/native.txt)
   lists the 85 distinct native package/version entries, including the caller
   and Tokimo, with path suffixes removed.

```sh
cp caller/Cargo.toml.in caller/Cargo.toml
meson setup bw-out bubblewrap-0.13.1 -Dtests=false -Dman=disabled --buildtype=release
meson compile -C bw-out bwrap
readelf -d bw-out/bwrap
cd caller
cargo +1.100.1 fetch --locked --target aarch64-unknown-linux-gnu
cargo +1.100.1 build --locked --offline --release --bin iso-0c-3
file target/release/iso-0c-3
nm -C target/release/iso-0c-3 | grep -E ' [tT] iso_0c_3::(prepare|submit)$'
sha256sum target/release/iso-0c-3 ../bw-out/bwrap
```

4. Stage the ordinary libcap-linked executable in the sole binary search
   directory. Check both system fallback locations are absent. Extract
   `vmlinuz`, `initrd.img` and the Debian 13.5 based TokimoOS `rootfs/`
   under `base_rootfs/` for [input validation][validate]. Tokimo and
   Bubblewrap would share the Lima guest's 6.12.122 kernel. Extract the
   [three helpers][helpers] into `base_rootfs/host-bin/`. Check each file's
   hash, executable permissions and static AArch64 ELF type. The init and
   VFS protocol sources matched across revisions. That comparison cannot
   prove a live handshake or successful FUSE mount.
5. Preserve numeric owners in an isolated, nodev, nosuid, noexec staging
   mount. The ordinary worker initially lacked traversal on nine directories
   and read access to fifteen visible files. Grant the worker directory
   read/traverse and file read ACLs on this packaged tree only. Remount
   read-only and recheck access throughout as the worker. No inaccessible
   entries or writable non-links remained. For the regular-file manifest,
   run the following from the staged rootfs with GNU tools. The digest
   covers contents and names, excluding symlinks, ownership and ACLs.

```sh
find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum -z | sha256sum
```

The [caller](build/caller.rs) links both functions by address. It requests
`SandboxBackendKind::Bwrap`, checks `ActiveBackend::Bwrap`, rejects an
empty session or existing VM directory, requests blocked networking and
read-only `/input`, rejects host execution and subscribes. Its job function
decodes [the exact array](build/argv.json) without a host shell, PTY,
environment overlay or cwd override. Neither function ran. The requested
CPU and memory fields supply no Linux enforcement. Leave both binaries
uninvoked during setup, review, tests and CI.

## What was checked in the guest

A transient systemd service received delegated cpu, memory, pids and io
controllers on cgroup v2. The system slice enabled them for the service.
The service cgroup had no direct members and two leaves. The bootstrap
ran on the observer side. Setup provided separate ext4 loop volumes of
5 GiB for the worker and 256 MiB for the observer journal. The guest root
was read-only in the service, home protected, IP policy deny-any and the
private network showed only loopback. No service or egress request was made.

| Effective setting | Service | Worker | Observer |
| --- | ---: | ---: | ---: |
| CPU µs per 100,000 µs, zero configured burst | 35,000 | 25,000 | 10,000 |
| Memory MiB | 1,792 | 1,536 | 256 |
| Swap bytes | 0 | 0 | 0 |
| Tasks including threads | 240 | 208 | 32 |

- **Placement and authority.** Record an empty worker leaf with zero
  counters. Arm a subreaper and two pipes, then use
  `clone3(CLONE_INTO_CGROUP | CLONE_PIDFD)` into that leaf. Drop groups
  and switch to separate ordinary identities with no effective capabilities
  in the original user namespace and no new privileges. The observer O1
  held stop authority for the worker leaf in D1. The worker W1 had no
  inherited controller handles, writable migration, limit or kill controls
  in this delegation, or journal access. The observer checked W1 was the
  sole member before signaling the double. Each leaf disallowed new child
  cgroups. This check assumes trusted guest administration.
- **Namespace and device check.** The worker created fresh user, mount,
  PID, IPC, UTS and network namespaces, with a single UID mapped to root.
  In that view it mounted and unmounted empty FUSE and created and closed
  a private offline TAP. This establishes device policy only. The double
  used service and observer timeouts of 30 and 16 s. It did not exercise a
  candidate watchdog, helper protocol or read-only seed.
- **Output and reaping.** W1 wrote A and B to the separate drains. Its
  child H1 redirected stdout to null, wrote C and D, closed both descriptors
  and reported its write counts on a private socket. O1 waited for W1 by
  pidfd, read both pipes to EOF, challenged H1 and verified membership.
  The guard used a pinned kill descriptor and waited for H1, then checked
  for further children and empty membership before reading the counters.
  `control.boottime_offset_ns` uses a relative origin before signaling W1.
  Only the setup double had this cooperative side channel. It cannot supply
  a missing writer count for a candidate. The [local route test](test_replay.py)
  isolates the descriptor behavior without any guest access.
- **Storage gap.** The volumes constrain their own allocated blocks,
  including open unlinked files. The [base tmpfs][basefs] and [four more
  tmpfs mounts][mounts] have no explicit size here. [Init][shm] can also
  mount over `/dev/shm`. One default tmpfs in the setup namespace reported
  4,162,732,032 bytes. This is a capacity, never measured usage. Shared
  memory charging, remount authority, the writable root copy and binds,
  temporary configs, FUSE backing, logs and final evidence still need a
  joint bound. No candidate storage high-water mark or write total exists.
- **CPU gap.** The fresh usage and retained peaks, swap, task hits and
  memory events were readable through reap. No pressure was applied.
  The quota is bandwidth. One observed stop interval supplies no worst-case
  bound on detection, scheduling, stop and cleanup CPU through both steps.

## Single opt-in procedure · currently blocked

1. On a freshly verified dedicated guest with no overlapping timed study,
   repeat setup and close every gap above. Require the [Linux controls](../linux.md#membership)
   and [whole-phase limits](../lifecycle.md#budget-rules) for the actual
   pinned build. Include observer, guard, drains, journal and janitor in
   all limits while keeping them outside worker stop and OOM boundaries.
   Prove independent per-writer capture before any discard or relay,
   separate bounded queues and continuous enforcement across `&&`.
   **Stop here for this record.**
2. Only after clearance freeze one trial commit, guest and boot, observer,
   generation, group, build and fixture digests, deadlines, cleanup and
   export plan. Obtain separate approval for that exact run. Sync the
   reservation and intent outside disposable scratch and durably consume
   the grant before launch. No replacement, including after failed start.
3. Arm independent drains and watchdog before the first helper. Place one
   worker before any private staging. Use a clean environment, fresh
   session, private home and writable tree, no services, credentials,
   providers, evaluator or egress. Take the baseline before work and stage
   only `78 0a` as the seed. Subscribe before `start_vm()` and verify
   the actual backend, namespace, helpers, protocol and read-only
   `/input/seed` independently. Submit once with `spawn_shell` and bind
   events to its returned ID, separately from the automatic boot shell.
4. Allow 60 s through cleanup, one 5 s job deadline, cleanup by 50 s,
   30 s cumulative CPU with preventive headroom, 2 GiB peak memory, 256
   tasks, 8 GiB private allocation and 4,096 raw bytes per stream. Charge
   original writes once. Preserve live, step, stop and post-reap evidence.
   A sample cannot identify a shell boundary. On mismatch, lost evidence
   or threatened limit close admission and stop only the bound attempt.
5. Require every wait, writer closure, both EOFs, empty membership,
   released namespace, mount and file references, disposal and final usage
   before a single synced release. Judge job output separately. Uncertain
   effects remain `Unknown`. Retain outstanding charges and any previous
   settlement. Reconcile without retry. Verify the private export before
   stopping only the dedicated guest. Preserve unresolved state and disk.

[asset]: https://api.github.com/repos/tokimo-lab/tokimo-package-sandbox/releases/assets/423842491
[validate]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/util/vm_dir.rs#L19-L52
[helpers]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/9296b42c2fa830a5c3252c4287c9509c70714015/.github/workflows/vm.yml#L126-L139
[basefs]: https://github.com/containers/bubblewrap/blob/362936aea0d5c6e70f7af75d2d44b5a914cb4ba2/bubblewrap.c#L3284-L3286
[mounts]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L355-L495
[shm]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/9296b42c2fa830a5c3252c4287c9509c70714015/src/bin/tokimo-sandbox-init/main.rs#L280-L288
