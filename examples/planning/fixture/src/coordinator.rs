/// How long one poll for the next listing may last (see [`ListingPoll`]).
const POLL_LIMIT: Duration = Duration::from_micros(50);

/// Most waits in a row that go without a poll after failed ones.
const MAX_SKIPPED_POLLS: u32 = 512;

/// Brief polling before the coordinator blocks for the next listing, for
/// providers that ask for it ([`crate::platform::Provider::POLL_LISTINGS`]).
///
/// Reading a small cached directory takes about 10 µs, and blocking and
/// waking a thread can cost several times that. A poll that sees the listing
/// arrive saves both.
///
/// A poll only wastes time when the listing cannot arrive soon: the worker
/// shares this thread's CPU, or the directory is large or slow. Each failed
/// poll therefore doubles the number of waits that skip polling, up to
/// [`MAX_SKIPPED_POLLS`], and the next success resets it. It spins instead
/// of yielding because on a busy machine one yield can give up a time slice
/// of several milliseconds. Measurements are in docs/performance.md.
#[derive(Debug, Default)]
struct ListingPoll {
    /// Waits left that go without a poll.
    skip: u32,
    /// Waits to skip after the latest failed poll; 0 after a success.
    penalty: u32,
}

impl ListingPoll {
    /// Returns once `ready` holds, [`POLL_LIMIT`] has passed or this wait is
    /// one to skip.
    fn wait(&mut self, ready: impl Fn() -> bool) {
        if ready() {
            return;
        }

        if self.skip > 0 {
            self.skip -= 1;
            return;
        }

        let start = Instant::now();

        loop {
            std::hint::spin_loop();

            if ready() {
                self.penalty = 0;
                return;
            }

            if start.elapsed() >= POLL_LIMIT {
                break;
            }
        }

        self.penalty = (self.penalty * 2).clamp(1, MAX_SKIPPED_POLLS);
        self.skip = self.penalty;
    }
}
