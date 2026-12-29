//! A scripted writer. Each split and the last pump are explicit, so neither
//! pipe capacity nor scheduler order decides which side of wait saw a byte.

use std::time::Duration;

use super::*;
use crate::experiment::process::nonblocking;

const GRACE: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Feed {
    Together,
    Split,
    ExitRace,
    Drain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Reply {
    Short,
    Exact,
    Extra,
    Wrong,
    Stderr,
}

pub(in super::super) fn check_output() -> Result<String> {
    let original = tempfile::tempdir()?;
    let dir = original.path();
    let report = capture_for(dir, Fixture::Output, Double::Correct)?;
    let bytes = serde_json::to_vec(&report)?;
    let trusted = digest(&bytes);
    let expected = report.summary()?;
    ensure(expected.starts_with("SIMULATION ONLY"))?;
    save(dir, FINAL, &bytes)?;
    save(dir, "plan.json", &serde_json::to_vec(&report.guard.plan)?)?;
    let backup = tempfile::tempdir()?;

    for name in [FINAL, PROGRESS, "plan.json", journal::NAME] {
        fs::copy(dir.join(name), backup.path().join(name))?;
    }

    original.close()?;
    ensure(report::verify_copy(backup.path(), &trusted)? == expected)?;
    ensure(replay_file(&read(&backup.path().join(FINAL))?, &trusted)? == expected)?;
    Ok(expected)
}

fn attach(streams: &mut Streams) -> Result<(io::PipeWriter, io::PipeWriter)> {
    let (stdout, out) = io::pipe()?;
    let (stderr, err) = io::pipe()?;
    streams.stdout.attach(Some(stdout))?;
    streams.stderr.attach(Some(stderr))?;
    Ok((nonblocking(Some(out))?, nonblocking(Some(err))?))
}

pub(super) fn closed(
    row: &mut Row,
    streams: &mut Streams,
    stdout: &[u8],
    stderr: &[u8],
) -> Result<()> {
    let (mut out, mut err) = attach(streams)?;
    let capture = CaptureStart::new(streams);
    write(streams, &mut out, stdout)?;
    write(streams, &mut err, stderr)?;
    drop((out, err));
    Ok(capture.drain(row, Fixture::Output, streams, GRACE)?)
}

pub(super) fn run(
    host: &mut Host<'_>,
    dir: &Path,
    input: &str,
    double: Double,
    reading: &mut Reading,
    streams: &mut Streams,
) -> Result<()> {
    let (mut out, mut err) = attach(streams)?;
    let capture = CaptureStart::new(streams);
    let scratch = dir.join("scratch");
    let mut file = fs::File::create_new(&scratch)?;
    let initial = file.metadata()?.len();
    let mut message = format!("scratch held {initial} bytes").into_bytes();
    let (feed, reply, bytes) = scripted(input, double)?;

    if reply == Reply::Stderr {
        message.resize(257, b'!');
    }

    write(streams, &mut err, &message)?;
    file.write_all(input.as_bytes())?;
    drop(file);
    let product = Product::of(&scratch)?;
    reading.logical += product.bytes;
    reading.usage.scratch_used += PAGE;
    let row = host.row()?;
    row.step()?.product = Some(product);
    send(streams, &mut out, &bytes, feed)?;
    drop(out);

    if double == Double::MissingEof && input == Fixture::Output.controls()[1].1 {
        row.step()?.reaped = Some(Exit::Code(0));
        // The stderr writer is still held. No amount of perfect stdout
        // makes this an accounted attempt.
        let result = capture.drain(row, Fixture::Output, streams, Duration::ZERO);
        drop(err);
        host.persist()?;
        return result.map_err(Into::into);
    }

    drop(err);

    let exit = if streams.truncated() {
        let mut at = row.step()?.released.clone().ok_or(Error::Damaged)?;
        at.logical = reading.logical;
        at.usage.scratch_used = reading.usage.scratch_used;
        row.output_request = Some(OutputRequest { at, sent: true });
        if feed == Feed::ExitRace {
            Exit::Code(0)
        } else {
            Exit::Signal(libc::SIGKILL)
        }
    } else {
        Exit::Code(0)
    };

    row.step()?.reaped = Some(exit);
    capture.drain(row, Fixture::Output, streams, GRACE)?;
    row.step()?.after = Some(reading.clone());
    Ok(())
}

pub(in super::super) fn scripted(input: &str, double: Double) -> Result<(Feed, Reply, Vec<u8>)> {
    let n = serde_json::from_str::<Value>(input)?["n"]
        .as_i64()
        .ok_or(Error::Damaged)?;
    let (feed, reply) = script(n, double)?;
    Ok((feed, reply, answer(n, reply)))
}

fn script(n: i64, double: Double) -> Result<(Feed, Reply)> {
    match (n, double) {
        (1, Double::WrongFirst) => Ok((Feed::Split, Reply::Wrong)),
        (1, Double::FirstOverflow) => Ok((Feed::Drain, Reply::Extra)),
        (1, _) => Ok((Feed::Split, Reply::Exact)),
        (2, Double::Output(feed, reply)) => Ok((feed, reply)),
        (2, _) => Ok((Feed::Drain, Reply::Extra)),
        _ => Err(Error::Damaged),
    }
}

fn answer(n: i64, reply: Reply) -> Vec<u8> {
    let status = if n > 0 && reply != Reply::Wrong {
        "holds"
    } else {
        "fails"
    };

    let mut bytes =
        format!(r#"{{"checks":[{{"name":"positive","status":"{status}","observations":["n"]}}]}}"#)
            .into_bytes();

    let spaces = match reply {
        Reply::Short => 4025,
        Reply::Extra => 4027,
        Reply::Exact | Reply::Wrong | Reply::Stderr => 4026,
    };

    bytes.extend(std::iter::repeat_n(b' ', spaces));
    bytes
}

fn send(streams: &mut Streams, out: &mut io::PipeWriter, bytes: &[u8], feed: Feed) -> Result<()> {
    if feed == Feed::Together {
        return write(streams, out, bytes);
    }

    let (last, prefix) = bytes.split_last().ok_or(Error::Damaged)?;

    for chunk in prefix.chunks(337) {
        write(streams, out, chunk)?;
    }

    // The empty pipe can accept the last byte. Terminal wait, not a
    // guessed writer exit or a full buffer, separates these two cases.
    out.write_all(&[*last])?;

    if feed != Feed::Drain {
        streams.pump()?;
    }

    Ok(())
}

fn write(streams: &mut Streams, writer: &mut io::PipeWriter, mut bytes: &[u8]) -> Result<()> {
    while !bytes.is_empty() {
        match writer.write(bytes) {
            Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero).into()),
            Ok(n) => bytes = &bytes[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e.into()),
        }

        streams.pump()?;
    }

    Ok(())
}
