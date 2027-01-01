//! Draft and export invariants independent of any graphical client.

use std::fs;

use super::*;
use crate::experiment::definition::{
    DEFINITION_LIMIT,
    agents::{Selection, Stored},
};

const WHY: &str = "Why is the first scan slower?";

struct Lab(tempfile::TempDir);

impl Lab {
    fn new() -> Self {
        let lab = Self(tempfile::tempdir().unwrap());
        fs::create_dir(lab.path("sweep")).unwrap();
        lab
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn client(&self) -> Client {
        Client::at(self.path("home"), self.path("sweep"))
    }
}

impl Client {
    fn commit(&mut self) -> Result<String, Error> {
        self.apply(Operation::Commit {
            handle: self.handle,
        })
    }
}

/// A compact file with room for a context in its reusable copy.
fn crowded(lab: &Lab) -> (Brief, Selection, usize) {
    let path = lab.path("sweep/crowded.toml");

    for count in (400..).step_by(8) {
        let names: Vec<_> = (0..count).rev().map(|n| format!("a{n:04}")).collect();
        let mut text = format!(
            "version=1\nkind='question'\nquestion='{WHY}'\n[roles]\nplanner='a0000'\n\
             methodology_reviewer='a0001'\nresearch_pool='many'\n\
             [pools]\nmany={{agents={names:?},max_parallel=3}}\n[agents]\n"
        );

        for name in &names {
            text.push_str(&format!(
                "{name}={{provider='codex',model='m{name}',options={{reasoning_effort='high'}}}}\n"
            ));
        }

        fs::write(&path, &text).unwrap();
        let (brief, _, selected) = Brief::open(&path).unwrap();
        let selected = selected.unwrap();
        let size = brief.export(Some(&selected)).unwrap().len();
        assert!(
            size <= DEFINITION_LIMIT,
            "no pool leaves room for a context"
        );

        if size > DEFINITION_LIMIT - 1000 {
            return (brief, selected, size);
        }
    }

    unreachable!()
}

/// Context in two-byte letters that brings the copy to exactly `size`.
fn padding(brief: &Brief, selected: &Selection, size: usize) -> String {
    let least = brief.within(Some("x")).unwrap();
    let used = least.portable(Some(selected)).unwrap().len();
    let context = format!(
        "x{}{}",
        "é".repeat((size - used) / 2),
        "y".repeat((size - used) % 2)
    );
    let text = brief.within(Some(&context)).unwrap().export(Some(selected));
    assert_eq!(text.unwrap().len(), size);
    context
}

#[test]
fn both_shelves_reopen_the_exact_limit_and_refuse_one_more_byte() {
    let lab = Lab::new();
    let (brief, selected, _) = crowded(&lab);
    let mut client = lab.client();
    client
        .import(&lab.path("sweep/crowded.toml"), false)
        .unwrap();

    for size in [DEFINITION_LIMIT, DEFINITION_LIMIT + 1] {
        let context = padding(&brief, &selected, size);
        client.edit(Edit::Context(Some(context.clone()))).unwrap();
        client.commit().unwrap();

        for (project, folder) in [(true, "sweep/research"), (false, "home/investigations")] {
            if size == DEFINITION_LIMIT {
                let preview = client.copy("full".into(), project).unwrap();
                assert_eq!(preview.len(), size);
                let file = lab.path(&format!("{folder}/full.toml"));
                assert!(!file.exists());
                client.commit().unwrap();
                assert_eq!(fs::read_to_string(&file).unwrap(), preview);
                let (copy, _, agents) = Brief::open(&file).unwrap();
                assert_eq!(&copy, &client.draft().brief);
                assert_eq!(agents.as_ref(), Some(&selected));
            } else {
                let error = client.copy("over".into(), project).unwrap_err();
                assert!(error.to_string().contains("65537 bytes"));
                assert!(client.offer.is_none());
                assert!(!lab.path(&format!("{folder}/over.toml")).exists());
            }
        }

        let draft = client.drafts.load(&client.draft().id).unwrap();
        assert_eq!(draft.brief.context(), Some(context.as_str()));
        let db = client.drafts.inspection().unwrap().unwrap();
        assert_eq!(
            Stored::read(&db, &draft.id).unwrap().selection.as_ref(),
            Some(&selected)
        );
    }
}

#[test]
fn cancelled_lost_or_superseded_previews_save_nothing() {
    let lab = Lab::new();
    let mut client = lab.client();
    client.create(WHY, false).unwrap();
    let first = client.draft().clone();
    client.copy("why".into(), true).unwrap();
    let handle = client.handle;
    client.apply(Operation::Discard).unwrap();
    client.copy("why".into(), true).unwrap();
    assert!(client.apply(Operation::Commit { handle }).is_err());
    assert!(client.commit().is_err());
    client.copy("why".into(), true).unwrap();
    drop(client);

    let mut client = lab.client();
    client.load(&first.id).unwrap();
    assert_eq!(&first, client.draft());
    client.copy("why".into(), true).unwrap();
    let mut other = lab.client();
    other.load(&first.id).unwrap();

    for text in ["Another question?", WHY] {
        other.edit(Edit::Question(text.to_owned())).unwrap();
        other.commit().unwrap();
    }

    assert_eq!(first.brief, other.draft().brief);
    assert_eq!(first.revision + 2, other.draft().revision);
    assert!(
        client
            .commit()
            .unwrap_err()
            .to_string()
            .contains("revision changed")
    );
    assert!(!lab.path("sweep/research").exists());
    assert!(client.edit(Edit::ToggleReview).is_ok());
    assert!(client.commit().is_err());
    assert_eq!(&client.drafts.load(&first.id).unwrap(), other.draft());
}

#[test]
fn neither_a_late_name_collision_nor_a_damaged_record_can_be_confirmed() {
    let lab = Lab::new();
    let mut client = lab.client();
    client.create(WHY, true).unwrap();
    client.copy("why".into(), true).unwrap();
    fs::create_dir(lab.path("sweep/research")).unwrap();
    let file = lab.path("sweep/research/why.toml");
    fs::write(&file, "a different file").unwrap();
    assert!(client.commit().is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "a different file");
    fs::remove_file(&file).unwrap();
    assert!(client.commit().is_err());
    client.copy("why".into(), true).unwrap();
    fs::write(lab.path("home/drafts.sqlite3"), "damaged").unwrap();
    assert!(client.commit().is_err());
    assert!(!file.exists());
}
