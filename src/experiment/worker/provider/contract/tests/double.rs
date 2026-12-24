use std::cell::Cell;
use std::fs;

use super::*;

/// An adapter whose recorded runtime and faults are chosen by the test. Its
/// turn stages a schema in the model's directory, as Codex does.
pub(super) struct Double {
    runtime: Runtime,
    pub fault: &'static str,
    pub program: String,
    pub turns: Cell<usize>,
}

impl Double {
    pub fn new(runtime: Runtime, fault: &'static str) -> Self {
        Self {
            runtime,
            fault,
            program: "/offline/double".into(),
            turns: Cell::new(0),
        }
    }

    fn part(&self, name: &str) -> io::Result<()> {
        if self.fault == name {
            return Err(io::Error::other("injected"));
        }

        Ok(())
    }
}

impl Adapter for Double {
    fn runtime(&self) -> Result<Runtime, &'static str> {
        Ok(self.runtime.clone())
    }

    fn login(&self) -> Result<Login, Error> {
        unreachable!()
    }

    fn private_dirs(&self, _: &Login) -> Vec<PathBuf> {
        unreachable!()
    }

    fn program(&self) -> &str {
        &self.program
    }

    fn environment(&self, _: &Login) -> io::Result<Vec<(String, OsString)>> {
        self.part("environment")?;
        Ok(vec![("ACCOUNT".into(), "approved".into())])
    }

    fn workspace(&self) -> &'static [&'static str] {
        &["TMPDIR"]
    }

    fn turn(&self, _: &mut Command, dir: &Path, task: Task<'_>) -> io::Result<()> {
        self.turns.set(self.turns.get() + 1);
        fs::write(dir.join("response.schema.json"), task.schema())?;
        self.part("turn")
    }

    fn proposal(
        &self,
        _: &[u8],
        _: &[u8],
        _: bool,
        _: &mut Observation,
    ) -> Result<Proposal, ProtocolError> {
        unreachable!()
    }

    fn message(
        &self,
        _: &[u8],
        _: &[u8],
        _: bool,
        _: &mut Observation,
    ) -> Result<String, ProtocolError> {
        unreachable!()
    }
}
