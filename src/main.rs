//! `tho` binary: real dependencies and exit status. All logic
//! lives in the library (`shallowthought::cli`).

use std::process::ExitCode;
use std::sync::{Arc, atomic::AtomicBool};

use shallowthought::cli::{self, Version};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

fn main() -> ExitCode {
    let version = Version {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        commit: env!("THO_BUILD_COMMIT").to_owned(),
        date: env!("THO_BUILD_DATE").to_owned(),
        rustc: env!("THO_BUILD_RUSTC").to_owned(),
    };
    // The evaluator has its own process group. Let its owner stop and reap
    // that group before returning on a terminal hangup or interruption.
    let cancel = Arc::new(AtomicBool::new(false));
    // Only a passive observer can leave inside a blocked write. No owner
    // operation, child or result publication depends on that write.
    let observing = Arc::new(AtomicBool::new(false));

    for signal in [SIGINT, SIGTERM, SIGHUP] {
        let installed = signal_hook::flag::register(signal, Arc::clone(&cancel)).and_then(|_| {
            signal_hook::flag::register_conditional_shutdown(
                signal,
                cli::EXIT_OK,
                Arc::clone(&observing),
            )
        });

        if let Err(err) = installed {
            eprintln!("tho: cannot listen for cancellation: {err}");
            return ExitCode::FAILURE;
        }
    }

    let code = cli::run_with_signals(
        std::env::args_os(),
        &version,
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
        &cancel,
        &observing,
    );
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
