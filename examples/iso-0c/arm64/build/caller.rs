//! Native link check only. There is no start path while the writer gate is closed.

#[cfg(not(all(target_os = "linux", target_arch = "aarch64")))]
compile_error!("this probe requires native Linux ARM64");

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use tokimo_package_sandbox::{
    ActiveBackend, ConfigureParams, Error, Event, HostExecAction, JobId, Mount, NetworkPolicy,
    Result, Sandbox, SandboxBackendKind, ShellOpts,
};

fn main() {
    // Retain the actual functions at link time without invoking either of them.
    let _ = std::hint::black_box(prepare as fn(_, _, _, _) -> _);
    let _ = std::hint::black_box(submit as fn(_) -> _);
}

// A separate guard would own the fresh session, sealed assets, empty private directory,
// clean environment and baseline. These checks alone cannot establish their provenance.
fn prepare(
    session: String,
    assets: &Path,
    private: &Path,
    baseline: PathBuf,
) -> Result<(Sandbox, Receiver<Event>)> {
    let vm_dir = private.join("vm");
    let bin = assets.join("bin");

    if session.trim().is_empty() || vm_dir.try_exists()? {
        return Err(Error::validation("need a fresh session and tree"));
    }

    if std::env::var_os("HOME") != Some(private.join("home").into_os_string())
        || std::env::var_os("TMPDIR") != Some(private.join("tmp").into_os_string())
        || std::env::var_os("PATH").as_deref() != Some(bin.as_os_str())
        || !bin.join("bwrap").is_file()
        || Path::new("/usr/bin/bwrap").try_exists()?
        || Path::new("/bin/bwrap").try_exists()?
    {
        return Err(Error::validation("unexpected worker layout"));
    }

    let sandbox = Sandbox::connect_with_backend(SandboxBackendKind::Bwrap)?;

    if sandbox.active_backend() != ActiveBackend::Bwrap {
        return Err(Error::validation("unexpected backend"));
    }

    sandbox.configure(ConfigureParams {
        user_data_name: session.clone(),
        session_id: session,
        base_rootfs: assets.join("base_rootfs"),
        vm_dir,
        cpu_count: 1,
        memory_mb: 512,
        network: NetworkPolicy::Blocked,
        mounts: vec![Mount {
            name: "baseline".into(),
            host_path: baseline,
            guest_path: "/input".into(),
            read_only: true,
            create_host_dir: false,
        }],
        ..Default::default()
    })?;

    sandbox.on_host_exec(Arc::new(|_| HostExecAction::Reject {
        exit_code: 126,
        message: None,
    }))?;
    let events = sandbox.subscribe()?;
    Ok((sandbox, events))
}

// Only after independent boot, handshake, namespace and read-only mount evidence.
// The returned ID separates this job from the automatic boot shell on the subscription.
fn submit(sandbox: &Sandbox) -> Result<JobId> {
    let argv: [String; 3] = serde_json::from_str(include_str!("argv.json"))?;
    sandbox.spawn_shell(ShellOpts {
        argv: Some(argv.into()),
        pty: None,
        cwd: None,
        env: Vec::new(),
    })
}
