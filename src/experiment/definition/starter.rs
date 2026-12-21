//! Install the same editable fixture shipped in the repository. No tool or
//! project code is needed to initialize or inspect this supplied example.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use super::{Error, invalid};

fn install(path: &Path, bytes: &[u8]) -> Result<usize, Error> {
    match File::create_new(path) {
        Ok(mut file) => {
            file.write_all(bytes)
                .map_err(|e| invalid(path, "cannot write starter", e))?;
            Ok(1)
        }
        Err(e)
            if e.kind() == io::ErrorKind::AlreadyExists && path.symlink_metadata()?.is_file() =>
        {
            Ok(0)
        }
        Err(e) => Err(invalid(path, "cannot create starter file", e)),
    }
}

pub(crate) fn init(root: &Path) -> Result<String, Error> {
    let source = root.join("source");

    match fs::create_dir(&source) {
        Ok(()) => {}
        Err(e)
            if e.kind() == io::ErrorKind::AlreadyExists && source.symlink_metadata()?.is_dir() => {}
        Err(e) => {
            return Err(invalid(
                &source,
                "choose a directory for the starter source",
                e,
            ));
        }
    }

    let mut added = 0;
    let inputs: [(&str, &[u8]); 6] = [
        (
            "contract.json",
            include_bytes!("../../../examples/dedup/contract.json"),
        ),
        (
            "evaluate.sh",
            include_bytes!("../../../examples/dedup/evaluate.sh"),
        ),
        (
            "baseline.go",
            include_bytes!("../../../examples/dedup/baseline.go"),
        ),
        (
            "evaluator.go",
            include_bytes!("../../../examples/dedup/evaluator.go"),
        ),
        (
            "ordered.go",
            include_bytes!("../../../examples/dedup/ordered.go"),
        ),
        (
            "sorted.go",
            include_bytes!("../../../examples/dedup/sorted.go"),
        ),
    ];

    for (name, contents) in inputs {
        added += install(&source.join(name), contents)?;
    }

    for (name, contents) in [
        (
            "operator.toml",
            include_str!("../../../examples/operator.toml"),
        ),
        (
            "ordered.toml",
            include_str!("../../../examples/research/ordered.toml"),
        ),
        (
            "sorted.toml",
            include_str!("../../../examples/research/sorted.toml"),
        ),
        (
            "dedup.toml",
            include_str!("../../../examples/research/dedup.toml"),
        ),
        (
            "tho.toml",
            include_str!("../../../examples/research/tho.toml"),
        ),
    ] {
        added += install(
            &root.join(name),
            contents.replace("../dedup", "source").as_bytes(),
        )?;
    }

    Ok(format!(
        "Created {added} starter files. Existing files were preserved. Review them, then use tho validate and tho plan ordered."
    ))
}
