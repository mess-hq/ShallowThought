//! `shallowthought` binary: real dependencies and exit status. All logic
//! lives in the library (`shallowthought::cli`).

use std::process::ExitCode;

use shallowthought::cli::{self, Version};

fn main() -> ExitCode {
    let version = Version {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        commit: env!("SHALLOWTHOUGHT_BUILD_COMMIT").to_owned(),
        date: env!("SHALLOWTHOUGHT_BUILD_DATE").to_owned(),
        rustc: env!("SHALLOWTHOUGHT_BUILD_RUSTC").to_owned(),
    };
    let code = cli::run(
        std::env::args_os(),
        &version,
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    );
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
