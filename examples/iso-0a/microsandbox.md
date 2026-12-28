# microsandbox local CLI

**Inspected source and release metadata, zero boots.** The [v0.8.7 release][release]
on 2026-12-19 was the latest stable release checked. The tag peels to
`0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0`. The [Cargo controls](probes/README.md)
test separate dependency graphs. The SDK conflict has no bearing on importing
the CLI as an external executable.

## What would have to be present

Use the corresponding [asset sizes, SHA-256 and source revisions](evidence/pins.json).
Require a locally authenticated release, matching architecture, final executable
and firmware hashes, and the matching embedded Linux `agentd`. Separate agent
asset hashes identify upstream builds. They do not verify the embedded copy.
Do not set an agent override. The [launcher][spawn] uses `msb machine`.
The [VM builder][vm] uses msb_krun 0.1.48 and libkrunfw 5.6.1
([kernel source][kernel] 6.12.118).

| Row | Required ordinary-user environment | Target |
| --- | --- | --- |
| msb-mac | [Apple silicon][mac], [macOS 14.0 deployment target][floor], Hypervisor.framework, darwin-aarch64 CLI + dylib. [Release signing][sign] is ad hoc. Verify the actual signature and [hypervisor and library-validation entitlements][entitlements] under local policy. | Linux arm64 |
| msb-linux | [glibc 2.28+][linux], read/write access to working `/dev/kvm`, [linux-x86_64 CLI + shared library][linux-build]. No device setup in this study. | Linux x86_64 |

Pin [Alpine 3.23.8][oci] by platform manifest, config and compressed layer.
Supply a **private, pre-populated** cache matching that exact image reference,
including the catalog metadata and derived layer data (EROFS, fsmeta, VMDK
as applicable). Verify the derivation and filesystem contents before admission.
[Pull never][never] returns `NotCached` on a cache miss. An OCI tar or a
matching tag alone is insufficient. The [release CLI features][features]
embed the guest agent without enabling the SDK host archive installer.
[Preparation][prepare] and [ordinary launch][resolve] therefore resolve the
local pair. When `MSB_PATH` is unset, [the CLI][self-path] normally sets it
to its own executable before the SDK [reads the environment][env] and
[applies managed settings][layers]. Supplying just `MSB_LIBKRUNFW_PATH`
to the CLI can therefore yield a complete pair. [Resolution][pair] rejects
a configured library without an effective executable or a missing file in
the selected pair. An executable alone may select an adjacent library.
For this study require [both paths][paths] explicitly, verify the effective
pair and disallow setup, repair and downloads.

## Prospective invocation for a separately approved guard check

**Do not run from this study.** Start in a clean directory with no project
configuration, a clean environment, private `HOME`, `TMPDIR` and `MSB_HOME`,
a verified absolute `MSB_PATH` and `MSB_LIBKRUNFW_PATH`, and no remote profile,
credentials, secrets or forwarding. Use an exclusive new catalog with no workers,
a reserved unique `fresh` name, a sealed absolute `baseline` directory, and
`image` equal to the row's full digest reference. Require independent network
denial and the [outer bounds](README.md#before-any-start) first.

```sh
"$MSB_PATH" --local context --format json
```

Demand [kind local][info] and no remote endpoint. Repeat `--local` on **each**
operation. The [selector][local] enforces managed restrictions and fails
if local support is absent. The [context report][context] describes policy,
not a boot. Record the running machine process, actual loaded pair and
HVF or KVM use independently. Abort on mismatch or uncertainty.

Pass this JSON argument array directly to the host process launcher without
a host shell. Replace the angle-bracket placeholders in the decoded strings.
Use a baseline path without colons. Only the guest shell parses the final
argument. Preserve it as a single string, including when changing fixtures.

```json
["<MSB_PATH>", "--local", "run", "--name", "<fresh>", "--pull", "never",
 "--no-net", "--cpus", "1", "--memory", "512M", "--root-disk", "256M",
 "--no-stdin", "--no-tty", "--stream", "--quiet", "--timeout", "5s",
 "--entrypoint", "/bin/sh", "-v", "<baseline>:/input:ro", "<image>", "--",
 "-c", "printf \"iso-a\\n\" && printf \"trace\\n\" >&2 && exit 7"]
```

The [default policy][default] uses [Public][public], which permits DNS and
public egress and allows ingress by default. In the array above,
[`--no-net`][network] sets both directions to deny. [Additional rules][rules]
can still allow traffic. Exclude them along with ports, proxies, vsock
mappings and config files. Require a read-only host source as well as the
[read-only bind][bind]. [Root disk size][root] bounds one upper. Separately
bound host cache, logs, tmpfs and other writes.

## What the replies mean

1. [Named run][reuse] can attach to an existing sandbox, ignore new inputs
   and start a stopped instance. A name check without exclusion races reuse.
   Forbid replacement and reuse. [Create][create] instead boots idle with
   [collision checks][collision]. Foreground [exec][restart] can restart
   and repair an OCI cache, so it is unsafe as a liveness query.
2. Use only a new [foreground run][foreground] with explicit entrypoint and
   pipes. Expect exactly `iso-a\n`, `trace\n` and exit 7. Reject warnings,
   truncation and missing exit. [Streaming][stream] propagates a guest exit,
   attempts a kill on timeout and can **return zero after a host write
   failure**. [Run][exit] can warn on stop failure. Init-owned workloads have
   different semantics and reject streaming. Detached run prints a name.
   Detached [exec][job] on a running guest returns a job identifier.
   [`wait --job`][jobs] propagates that command's status. Plain [wait][wait]
   observes Stopped or Crashed with null exit code and signal. A missing
   sandbox is an error. Neither wait stops work on timeout.
3. [Inspect][inspect] and [metrics JSON][metrics] can corroborate a name,
   settings, timestamps or state. The [SDK report][sample] carries catalog
   sandbox and run IDs omitted by that CLI projection. Its `vcpu_time_ns`,
   guest memory, optional host resident memory and upper allocation are
   sampled signals when enabled. Preserve missing, stale and final samples
   separately. None proves a whole-phase budget or identifies the target of
   a subsequent CLI call.
4. A [captured receiver][receiver] and [runtime exit tracking][signals] have
   identity checks inside the SDK. Each new [stop][stop] looks up the name
   again. Graceful timeout can fail. Force requests a kill. [Remove][remove]
   is separate and its force path can ignore a kill error. Require a surviving
   exclusive owner with an original process receipt, positive termination
   and a still-matching catalog before disposal. Never issue blind cleanup
   after a lost reply.
5. Unnamed runs request ephemeral cleanup. Named runs can be inspected
   after stop. [Owned volumes][volumes] survive stop and disappear with the
   sandbox. Independently named volumes can persist and be reused. Bind data
   remains on the host. Keep the approved checkpoint outside all of these
   writable trees.

## Distribution and Windows

[CLI][apache] and [krun][krun] declare Apache-2.0. Preserve licenses, applicable
notices and change markings. [Firmware terms][firmware] separate LGPL-2.1-only
library code from GPL-2.0-only Linux and patches and call for the corresponding
sources with binary distribution. Inventory Alpine packages separately.

[Windows docs][windows] mark WHP support as preview on Windows 10+ x64 or
ARM64. [Build prerequisites][dev] specify Windows 11 and nested virtualization
on Server. Use the stricter client baseline for any future assessment.
The Windows CLI and DLL still host Linux. No Windows execution was checked.

[release]: https://github.com/superradcompany/microsandbox/releases/tag/v0.8.7
[spawn]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/runtime/spawn.rs#L282-L325
[vm]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/runtime/lib/runner/vm.rs#L2168-L2208
[kernel]: https://github.com/superradcompany/libkrunfw/blob/f0493b6f1873ed6031bc0bb87568db0095a6d3b6/Makefile
[mac]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/docs/troubleshooting/macos.mdx#L7-L41
[floor]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/.github/workflows/release-macos.yml#L58-L61
[sign]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/.github/workflows/release-macos.yml#L90-L125
[entitlements]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/msb-entitlements.plist
[linux]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/docs/troubleshooting/linux.mdx#L7-L54
[linux-build]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/.github/workflows/release-linux.yml#L114-L143
[oci]: https://github.com/docker-library/repo-info/blob/c8aa7723896b28d496f182cd51a8a6c2617bc8bf/repos/alpine/remote/3.23.md
[never]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/image/lib/registry/client.rs#L626-L671
[features]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/Cargo.toml#L19-L59
[prepare]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/runtime/spawn.rs#L224-L237
[resolve]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/runtime/spawn.rs#L337-L350
[self-path]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/bin/main.rs#L375-L382
[env]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/config/mod.rs#L721-L750
[layers]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/config/layers.rs#L199-L243
[pair]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/setup/runtime.rs#L225-L282
[paths]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/docs/sdk/setup.mdx#L390-L397
[info]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/context/metadata.rs#L11-L67
[local]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/context/profile.rs#L198-L239
[context]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/context.rs#L82-L92
[default]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/network/lib/model/policy/types.rs#L1024-L1028
[public]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/network/lib/model/policy/types.rs#L330-L365
[network]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/common.rs#L1189-L1213
[rules]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/common.rs#L6274-L6297
[bind]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/docs/sandboxes/volumes.mdx#L84-L110
[root]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/common.rs#L1798-L1835
[reuse]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/run.rs#L118-L175
[create]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/create.rs#L34-L86
[collision]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/context/local/sandbox/create.rs#L2231-L2262
[restart]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/mod.rs#L82-L140
[foreground]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/run.rs#L231-L349
[stream]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/exec.rs#L438-L509
[exit]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/run.rs#L333-L349
[job]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/exec.rs#L127-L190
[jobs]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/jobs.rs#L149-L168
[wait]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/docs/cli/sandbox-commands.mdx#L567-L600
[inspect]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/inspect.rs#L118-L142
[metrics]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/metrics.rs#L424-L449
[sample]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/sandbox/metrics.rs#L39-L122
[receiver]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/context/local/sandbox/stop.rs#L154-L174
[signals]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/context/local/sandbox/signals.rs#L114-L127
[stop]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/stop.rs#L72-L91
[remove]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/remove.rs#L39-L68
[volumes]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/docs/sandboxes/volumes.mdx#L160-L221
[apache]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/LICENSE
[krun]: https://github.com/superradcompany/libkrun/blob/6ef82d24963646c5f25d7d29b89dc546a7bfdec3/src/krun/Cargo.toml
[firmware]: https://github.com/superradcompany/libkrunfw/blob/f0493b6f1873ed6031bc0bb87568db0095a6d3b6/README.md#L153-L163
[windows]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/docs/troubleshooting/windows.mdx#L7-L49
[dev]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/DEVELOPMENT.md#L17-L25
