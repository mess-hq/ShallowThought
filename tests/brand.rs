//! The desktop shares the original artwork. Check the source files
//! against their manifest without linking them into the CLI.

use std::fs;
use std::path::Path;

use sha2::{Digest, Sha256};

#[test]
fn shared_artwork_matches_the_product_manifest() {
    let root = Path::new("assets/brand");
    let manifest = fs::read_to_string(root.join("manifest.tsv")).unwrap();

    for path in [
        "poses.json",
        "exports/MESS-sunburst.png",
        "exports/idle.png",
        "exports/investigating.png",
        "exports/reviewing.png",
        "exports/concluded.png",
        "exports/inconclusive.png",
    ] {
        let entry = manifest
            .lines()
            .find(|line| line.split('\t').next() == Some(path))
            .unwrap_or_else(|| panic!("missing {path} in the brand manifest"));
        let fields: Vec<_> = entry.split('\t').collect();
        let bytes = fs::read(root.join(path)).unwrap();
        let digest: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(fields[2], bytes.len().to_string(), "{path}");
        assert_eq!(fields[3], digest, "{path}");
    }
}
