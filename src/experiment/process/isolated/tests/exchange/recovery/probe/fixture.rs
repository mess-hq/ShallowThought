//! The only pressure workload. The owner alone holds the pipe writer.
//! Only the independent guard can release the fixture or its final step.

use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

const HALF: usize = 512 << 10;
const PAGES: usize = 8 << 20;
pub(super) const EXTRA: usize = 32 << 20;

#[test]
#[ignore = "only the gated Linux observer runs this fixture"]
fn pressure() -> io::Result<()> {
    let Ok(load) = std::env::var("LOSS_PRESSURE") else {
        return Ok(());
    };

    let mut guard = gate()?;
    let mut file = std::fs::File::create_new("blocks")?;
    let pages = vec![0x55; PAGES];
    file.write_all(&pages[..HALF])?;
    guard.write_all(b"R")?;

    // Closing the owner's pipe doesn't authorize the memory step.
    if io::stdin().read(&mut [0])? != 0 {
        return Err(io::Error::other("expected EOF"));
    }

    let more = vec![0x66; PAGES];
    file.write_all(&more[..HALF])?;

    if file.write(b"!").err().and_then(|e| e.raw_os_error()) != Some(libc::ENOSPC) {
        return Err(io::Error::other("missing scratch limit"));
    }

    guard.write_all(b"S")?;

    match load.as_str() {
        "Healthy" => return expect(&mut guard, b'D'),
        "Memory" => {
            // The guard witnessed us alive after SIGKILL and took the
            // local event baseline. Touch a finite additional 32 MiB.
            expect(&mut guard, b'M')?;
            std::hint::black_box(vec![0x77; EXTRA]);
        }
        "Busy" => {
            let start = Instant::now();

            while start.elapsed() < Duration::from_secs(4) {
                std::hint::spin_loop();
            }
        }
        "Idle" => std::thread::sleep(Duration::from_secs(4)),
        _ => return Err(io::Error::other("unknown load")),
    }

    std::hint::black_box((pages, more));
    Err(io::Error::other("expected intervention did not arrive"))
}

pub(super) fn gate() -> io::Result<UnixStream> {
    let id = std::env::var("LOSS_ATTEMPT").map_err(io::Error::other)?;
    let mut guard = UnixStream::from(io::stderr().as_fd().try_clone_to_owned()?);
    guard.set_read_timeout(Some(Duration::from_secs(4)))?;
    guard.write_all(id.as_bytes())?;
    expect(&mut guard, b'+')?;
    Ok(guard)
}

fn expect(guard: &mut UnixStream, command: u8) -> io::Result<()> {
    let mut byte = [0];
    guard.read_exact(&mut byte)?;

    if byte != [command] {
        return Err(io::Error::other("gate closed"));
    }

    Ok(())
}
