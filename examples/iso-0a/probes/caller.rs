//! Compile-only caller. Each Linux build selects exactly one concrete backend.

use std::path::PathBuf;
use std::sync::Arc;

#[cfg(target_os = "linux")]
use tokimo_package_sandbox::SandboxBackendKind;
use tokimo_package_sandbox::{
    ActiveBackend, ConfigureParams, HostExecAction, Mount, NetworkPolicy, Sandbox,
};

#[cfg(target_os = "linux")]
fn select() -> tokimo_package_sandbox::Result<(Sandbox, ActiveBackend)> {
    #[cfg(feature = "ch")]
    let request = (SandboxBackendKind::Ch, ActiveBackend::Ch);
    #[cfg(feature = "bwrap")]
    let request = (SandboxBackendKind::Bwrap, ActiveBackend::Bwrap);

    Ok((Sandbox::connect_with_backend(request.0)?, request.1))
}

#[cfg(target_os = "macos")]
fn select() -> tokimo_package_sandbox::Result<(Sandbox, ActiveBackend)> {
    Ok((Sandbox::connect()?, ActiveBackend::Macos))
}

#[cfg(any(
    all(feature = "ch", feature = "bwrap"),
    all(target_os = "linux", not(any(feature = "ch", feature = "bwrap"))),
    all(target_os = "macos", any(feature = "ch", feature = "bwrap"))
))]
compile_error!("select ch or bwrap on Linux only");

pub fn configure(
    attempt: String,
    base_rootfs: PathBuf,
    vm_dir: PathBuf,
    baseline: PathBuf,
) -> Result<Sandbox, Box<dyn std::error::Error>> {
    let (sandbox, required) = select()?;

    if sandbox.active_backend() != required {
        return Err("unexpected backend".into());
    }

    sandbox.configure(ConfigureParams {
        user_data_name: attempt.clone(),
        session_id: attempt,
        base_rootfs,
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

    // The callback is a separate host capability, independent of network policy.
    sandbox.on_host_exec(Arc::new(|_| HostExecAction::Reject {
        exit_code: 126,
        message: None,
    }))?;

    Ok(sandbox)
}
