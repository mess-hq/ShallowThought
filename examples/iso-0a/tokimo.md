# Tokimo Rust caller

**Source and release metadata, a macOS link check and two blocked cross-checks.
Zero boots.** [Host revision][manifest] `cd088a117a5c62e66fefcceb5915bd81280a250d`
declares 0.1.0 without a lockfile. Keep that commit separate from the older
guest releases. No matching host release was identified. The [README][req]
uses example 1.0.0 asset tags. The actual [pins](evidence/pins.json) use the
available `vm-kernel-0.2.1` and `vm-rootfs-0.2.1` releases.

## Common admission and evidence

1. Prepare a read-only `base_rootfs` containing [vmlinuz, initrd.img and
   rootfs/][base] from the matching architecture's kernel and Debian 13
   archives. The [kernel workflow][bundle] includes init, TUN pump, FUSE
   and host-exec. Record source trust, verify archive and expanded hashes,
   permissions, IDs and helper versions. The [Linux fetch script][fetch]
   needs privileged extraction for ownership and omits the separate host
   bundle. The [Mac build script][bake] uses Docker. Neither was run.
   [Initial copy][copy] may lose ownership as a normal user and reuses
   an existing rootfs. Require verified ordinary-user operation and a fresh
   quota-limited `vm_dir`. Stop leaves host state to be reconciled.
2. [Protocol check][hello] rejects a mismatched version. Acquire the
   [guest source][guest] using the same codeload URL pattern and hash
   check as the [host](probes/README.md) with the kernel tag's revision
   and source hash. Against the host, `diff -qr` found no differences
   under `src/init` or `src/vfs/protocol`. Both `src/init/protocol/types.rs`
   files report v5 and SHA-256
   `9074e86f8d41899e106acc5fc13cde582d0b12e5cbb2ca257bf90e62239abea7`.
   The init server, FUSE dispatcher, host-exec and pump sources **differ**.
   Require actual handshake, feature and read-only mount evidence before
   accepting this pairing. Even a [pending mount][pending] can receive an ACK.
3. Use [one native build per row](probes/README.md). The compile-only
   [caller](probes/caller.rs) checks [active_backend][api] before configure.
   Linux [dispatch][platform] with explicit `Ch` or `Bwrap` cannot fall back.
   `Disabled` errors. `Auto` can fall back to Bubblewrap and [unknown
   environment values][detect] can select Auto. Forbid both. macOS ignores
   a requested Linux kind, so use platform connect and demand `Macos`.
   The selected wrapper is evidence of dispatch only. Require the actual
   VM or namespace, helpers and guest identity too.
4. Start with a fresh ordinary-user process, handle, private home, short
   private `TMPDIR` and random nonempty session per attempt. No inherited
   credentials or host services. In [SharedBackend][shared] the registry
   is process-local. A running session with the same ID bypasses configuration,
   reusing authority to stop it. An empty ID is untracked. [Stop][unbind]
   drops the binding even on error. A new process cannot recover the original
   handle from a session label.
5. `configure(attempt, base_rootfs, vm_dir, baseline)` requests 1 vCPU,
   512 MiB, a read-only `/input` and `NetworkPolicy::Blocked`. Override the
   [permissive defaults][params]. [Gateway policy][route] drops upstream
   traffic but has a local service exception. Prohibit local services,
   forwarding, probes and host commands. [Mac][mac-bridge], [CH][ch-bridge]
   and [Bubblewrap][bw-bridge] keep a separate host-exec channel with a
   passthrough default. Register the rejecting callback **before** start.
   Independently deny egress, seal host input and verify the mount.
   User mounts use FUSE over vsock in VMs and socket pairs in Bubblewrap.

For a separately approved [guard check](README.md#before-any-start), subscribe
after configure and before `start_vm()`. `create_vm()` is a no-op here.
Include the automatic boot shell in charges. Call [spawn_shell][shell] once
with `ShellOpts`, `pty = None`, empty environment overlay, default cwd and
the following argv as JSON.

```json
["/bin/sh", "-c", "printf \"iso-a\\n\" && printf \"trace\\n\" >&2 && exit 7"]
```

Bind the returned `JobId` to the attempt. Match [Stdout, Stderr and Exit][events]
with code 7 and no signal, separate from boot events. Drain and count both
streams continuously. The [receiver][sub] supplies no hard byte bound.
Avoid concurrent `is_process_running` polls. [Mac][mac-poll], [CH][ch-poll]
and [Bubblewrap][bw-poll] all consume [exit state][take] also needed by
event subscribers. The [Mac][mac-pump] and [CH][ch-pump] pumps take separate
locks for the two streams and exit. An exit can precede the last output.
Keep draining within the deadline until both captures are independently
complete. Test that order offline and require a missing exit to remain
unknown even with a liveness reply. A disconnect or owner loss before
complete evidence also leaves the result unknown.

`signal_shell` targets one job. `stop_vm` requests teardown. Verify all
descendants, helper exits and mounts externally before removing any private copy.

## Differences between backends

| Row | Selection and installation | What stop can establish |
| --- | --- | --- |
| tokimo-mac | [macOS 13+, Apple silicon][req]. Verify the final signed executable's [virtualization entitlement][ent]. The [example runner][sign] ignores signing failure. [arcbox-vz][vz] checks support at boot, sets CPU and memory, shares the private root via virtiofs and uses vsock with gateway filtering and DNS off. | [Shutdown][mac-stop] requests stop, waits 300 ms and drops the VM. The result does not establish VM exit. |
| tokimo-ch | x86_64 Linux KVM. [Probe][probe] checks device metadata for `/dev/kvm` and `/dev/vhost-vsock` plus a CH path. Group and virtiofsd diagnostics do not gate readiness. Verify usable devices and namespace permissions. [Boot][ch] sets CPU and memory, hybrid vsock and DNS policy. | [Drop][ch-stop] attempts TERM then KILL and wait for CH and virtiofsd. Early launch failure after spawning a helper and owner loss require outside tracking. |
| tokimo-bwrap | x86_64 Linux **same kernel**. [Start][bw-find] needs `bwrap` plus the extracted amd64 musl host bundle in `base_rootfs/host-bin/`. Validation still expects kernel and initrd. No KVM. CPU and memory fields supply no namespace limits here. | A [keeper thread][keeper] and die-with-parent tie lifetime to the caller. [Stop][bw-stop] tries shutdown, a five-second wait, kill and reap. Errors can be ignored. Require independent emptiness and mount checks. |

CH [helper pins][deps] are Cloud Hypervisor v51.1 static x86_64 and
Tokimo's virtiofsd-v1.13.3 archive. The fetch script also downloads
`ch-remote-static`. It is listed separately in the pins and excluded from
the launch set because this path never invokes it. [Probe search][search] can see PATH.
[Actual launch][launch] looks under cwd and executable ancestors for
`bin/cloud-hypervisor/current/bin/cloud-hypervisor` and
`bin/virtiofsd/current/virtiofsd`. Enforce one verified layout for both,
including executable permissions and resolved symlinks. [virtiofsd][daemon]
uses namespace isolation. The short socket directory under `TMPDIR` is
separate from the rootfs. Include it in quotas and cleanup.

Bubblewrap has no version in the caller. This study pins [0.13.1 source][bw]
for future reproduction. Require a hashed ordinary-user executable built
with [libcap][meson]. Restrict PATH and reject a different system fallback.
[Namespace setup][namespaces] needs permitted user, PID, IPC, UTS and
network namespaces, FUSE and the approved TUN policy. It maps the caller to
namespace root, requests namespace capabilities including SYS_ADMIN, NET_ADMIN,
NET_RAW and MKNOD, bind-mounts parts of the private copy writable and exposes
the helper directory read-only. Verify device and host policy without elevation.

## Distribution and Windows

Retain [MIT][mit] copyright and permission notices, [Cloud Hypervisor][ch-license]
Apache-2.0 and BSD-3-Clause terms and [virtiofsd][vf-license] notices.
[Bubblewrap source][bw-license] says LGPL-2.0-or-later. Retain notices and
account for corresponding source when distributing binaries. Inventory the
guest kernel, Debian packages and transitive components before distribution.

[Windows HCS][win] uses a SYSTEM service with a privileged one-time
[installation][svc], named pipe and per-session Linux VHDX. Upstream specifies
Windows 10 1903+ with Virtual Machine Platform. The selected rootfs release
lists a Windows x86_64 disk. This would require separate review and assets.
No service or Windows runtime was tested.

[manifest]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/Cargo.toml#L1-L17
[req]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/README.md#L258-L285
[base]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/util/vm_dir.rs#L19-L52
[bundle]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/9296b42c2fa830a5c3252c4287c9509c70714015/.github/workflows/vm.yml#L87-L140
[fetch]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/scripts/linux/fetch-vm.sh#L95-L156
[bake]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/scripts/macos/build-vm-local.sh
[copy]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/util/rootfs_init.rs#L10-L65
[hello]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/init/client/mod.rs#L139-L162
[guest]: https://github.com/tokimo-lab/tokimo-package-sandbox/tree/9296b42c2fa830a5c3252c4287c9509c70714015/src
[pending]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/9296b42c2fa830a5c3252c4287c9509c70714015/src/bin/tokimo-sandbox-init/server.rs#L995-L1016
[api]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/api/mod.rs#L386-L435
[platform]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/api/platform.rs#L8-L129
[detect]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/api/backend_kind.rs#L70-L90
[shared]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/shared.rs#L89-L125
[unbind]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/shared.rs#L184-L220
[params]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/api/mod.rs#L69-L215
[route]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/net/netstack/mod.rs#L173-L202
[mac-bridge]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/macos/sandbox.rs#L194-L274
[ch-bridge]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/backend.rs#L196-L263
[bw-bridge]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L619-L697
[shell]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/api/mod.rs#L450-L503
[events]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/api/mod.rs#L319-L348
[sub]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/api/mod.rs#L508-L515
[mac-poll]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/macos/sandbox.rs#L383-L392
[ch-poll]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/backend.rs#L366-L375
[bw-poll]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L943-L955
[take]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/init/client/mod.rs#L467-L482
[mac-pump]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/macos/sandbox.rs#L813-L863
[ch-pump]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/backend.rs#L826-L875
[ent]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/packaging/macos/vz.entitlements
[sign]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/scripts/macos/codesign-and-run.sh#L11-L17
[vz]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/macos/vm.rs#L85-L219
[mac-stop]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/macos/sandbox.rs#L321-L366
[probe]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/probe.rs#L25-L48
[ch]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/vmm.rs#L210-L335
[ch-stop]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/vmm.rs#L99-L151
[bw-find]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L1559-L1590
[keeper]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L519-L559
[bw-stop]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L836-L882
[deps]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/scripts/linux/fetch-ch-deps.sh#L1-L85
[search]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/probe.rs#L94-L143
[launch]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/vmm.rs#L160-L207
[daemon]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/vmm.rs#L350-L380
[bw]: https://github.com/containers/bubblewrap/releases/tag/v0.13.1
[meson]: https://github.com/containers/bubblewrap/blob/362936aea0d5c6e70f7af75d2d44b5a914cb4ba2/meson.build
[namespaces]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L355-L495
[mit]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/LICENSE
[ch-license]: https://github.com/cloud-hypervisor/cloud-hypervisor/blob/9503e1ade908083ff0162d4cb40875894bd65943/cloud-hypervisor/Cargo.toml
[vf-license]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/.github/workflows/virtiofsd.yml#L69-L75
[bw-license]: https://github.com/containers/bubblewrap/blob/362936aea0d5c6e70f7af75d2d44b5a914cb4ba2/bubblewrap.c#L1-L16
[win]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/README.md#L167-L190
[svc]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/README.md#L324-L335
