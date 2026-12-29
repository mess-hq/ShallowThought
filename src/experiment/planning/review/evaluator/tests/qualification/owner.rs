//! Only test code can connect an owner to a simulated dispatch.

use std::time::{Duration, Instant};

pub(super) use super::super::super::qualification::owner::{Owner, Ticket};
use super::*;
use controls::Ledger;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Point {
    BeforeIntent(usize),
    Intent(usize),
    Delivery(usize),
    Publication,
}

impl<'a> Owner<'a> {
    pub(super) fn new(home: &'a Home) -> Result<Self> {
        // An unrelated fork in a parallel test can hold the previous
        // descriptor until exec. Only acquiring the lock permits recovery.
        let limit = Instant::now() + Duration::from_secs(15);

        loop {
            if let Some(owner) = Self::try_new(home)? {
                return Ok(owner);
            }

            assert!(Instant::now() < limit, "home is still owned");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub(super) fn try_new(home: &'a Home) -> Result<Option<Self>> {
        HomeLock::try_hold(&home.lab.home)
            .map(|lock| Self::acquire(lock, &home.trust, &home.signals))
            .transpose()
    }

    pub(super) fn drive(
        &self,
        ticket: &Ticket,
        double: &mut Double,
        mut pause: impl FnMut(Point) -> Result<()>,
    ) -> Result<()> {
        let evidence = self.assignment(ticket)?;
        let pins = evidence.assignment().1.pins.clone();
        let mut position = 0;
        let (bundle, _) = evidence.submit(&mut Ledger::default(), |request, input| {
            pause(Point::BeforeIntent(position))?;
            // A committed intent is the first point where an effect is
            // possible. Even an immediate owner loss cannot free that ID.
            self.intent(ticket, request)?;
            pause(Point::Intent(position))?;
            let (bytes, elapsed) = double.dispatch(&pins, request, input);
            self.elapse(elapsed);
            pause(Point::Delivery(position))?;
            self.receive(ticket, request.attempt, &bytes)?;
            position += 1;
            Ok::<_, Failure>(bytes)
        })?;
        pause(Point::Publication)?;
        self.publish(ticket, &bundle)
    }
}
