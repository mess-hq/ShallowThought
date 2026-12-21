//! The thin `rust-spacing` binary. Behaviour lives in the library.

use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    let Ok(dir) = std::env::current_dir() else {
        eprintln!("rust-spacing: error: cannot read the current directory");
        return ExitCode::from(2);
    };

    let status = rust_spacing::cli::run(&args, &dir, &mut io::stdout().lock(), &mut io::stderr());
    ExitCode::from(status)
}
