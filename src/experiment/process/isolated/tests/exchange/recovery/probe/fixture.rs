//! The entire pressure workload. No shell, supplied program, source or
//! input file. One process, one new file, finite even if the guard fails.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

#[test]
#[ignore = "only the gated Linux observer runs this fixture"]
fn pressure() -> io::Result<()> {
    let Ok(load) = std::env::var("LOSS_PRESSURE") else {
        return Ok(());
    };
    let mut input = io::stdin().lock();
    let mut byte = [0];
    input.read_exact(&mut byte)?;

    if byte != *b"+" || !matches!(load.as_str(), "Busy" | "Idle") {
        return Err(io::Error::other("gate closed"));
    }

    let mut file = std::fs::File::create_new("blocks")?;
    let pages = vec![0x55; 8 << 20];
    file.write_all(&pages[..512 << 10])?;
    io::stderr().write_all(b"R")?;

    // Only the owner holds the write end. Grow after its death and test
    // the next byte at capacity. The guard measures the mount itself.
    if input.read(&mut byte)? != 0 {
        return Err(io::Error::other("expected owner loss"));
    }

    let more = vec![0x66; 8 << 20];
    file.write_all(&more[..512 << 10])?;

    if file.write(b"!").err().and_then(|e| e.raw_os_error()) != Some(libc::ENOSPC) {
        return Err(io::Error::other("missing scratch limit"));
    }

    io::stderr().write_all(b"S")?;
    let start = Instant::now();

    if load == "Busy" {
        while start.elapsed() < Duration::from_secs(4) {
            std::hint::spin_loop();
        }
    } else {
        std::thread::sleep(Duration::from_secs(4));
    }

    std::hint::black_box((pages, more));
    Err(io::Error::other("independent stop did not arrive"))
}
