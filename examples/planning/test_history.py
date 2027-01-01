"""Read unbookmarked drafts with the release binary and no owner or checkout."""

import re
import subprocess
import sys
import unittest
from pathlib import Path

from fixture import CONTEXT, QUESTION, Lab, sha

BINARY = Path("target/debug/tho")
ABSENT = "draft-" + "0" * 32
MISSING = "proposal-" + "0" * 32


class History(unittest.TestCase):
    def setUp(self):
        self.lab = Lab(BINARY)
        self.addCleanup(self.lab.close)

    def tearDown(self):
        self.assertFalse((self.lab.home / "daemon.sock").exists())
        self.assertEqual(self.lab.calls(), [])

    def snapshot(self):
        return {p.relative_to(self.lab.home): sha(p.read_bytes())
                for p in self.lab.home.rglob("*") if p.is_file()}

    def test_empty_and_invalid_requests_never_create_private_state(self):
        lab = self.lab
        lab.clean()
        self.assertEqual(lab.history(), "")
        for args in [(ABSENT,), ("--before", ABSENT), (MISSING,)]:
            self.assertIn("no saved questions", lab.history(*args, error=True))
        for args in [
            ("draft-x",), ("draft-" + "A" * 32,), ("proposal-",), (ABSENT, "method"),
            (MISSING, "perspectives"), (MISSING, "request", "1"), (ABSENT, "request", "0"),
            (MISSING, "qualification", "1"), (MISSING, "raw", "1"), (MISSING, "plan", "--sha256", "0" * 64),
            (MISSING, "evidence", "--sha256", "old"), ("--before", MISSING),
            (MISSING, "--before", ABSENT), ("--before", ABSENT, ABSENT),
        ]:
            with self.subTest(args=args):
                result = subprocess.run(
                    [lab.binary, "history", *args], cwd=lab.empty, env=lab.env,
                    capture_output=True, timeout=10,
                )
                self.assertEqual(result.returncode, 2, result)
                self.assertFalse(result.stdout)
                self.assertTrue(result.stderr)
        self.assertFalse(lab.home.exists())

    def test_exclusive_pagination_and_exact_lookup_from_another_directory(self):
        lab = self.lab
        writer = lab.open()
        ids = [writer.create(f"Question {i}\nwith another line") for i in range(52)]
        writer.close()
        before = self.snapshot()
        page = lab.history()
        seen = []
        for size in [25, 25, 2]:
            rows = re.findall(r"^(draft-[a-f0-9]{32})  ", page, re.M)
            self.assertEqual(len(rows), size)
            seen.extend(rows)
            self.assertIn(r"\nwith another line", page)
            if size == 25:
                self.assertIn("tho history --before " + rows[-1], page)
                page = lab.history("--before", rows[-1])
            else:
                self.assertNotIn("--before", page)
        self.assertEqual(seen, ids[::-1])
        self.assertEqual(lab.history("--before", ids[0]), "")
        self.assertIn("Question 0", lab.history(ids[0]))
        self.assertIn(str(lab.project), lab.history(ids[0]))
        self.assertIn("no such draft", lab.history("--before", ABSENT, error=True))
        self.assertIn("no such request", lab.history(ids[0], "request", 1, error=True))
        self.assertEqual(self.snapshot(), before)

    def test_import_and_stale_edit_survive_an_abandoned_client(self):
        lab = self.lab
        # A path itself can contain terminal controls. Its digest is stable
        # after the original disappears and its display must stay inert.
        file = lab.project / "why\x1b[2J.toml"
        raw = f'version=1\nkind="question"\nquestion="{QUESTION}"\n'.encode()
        file.write_bytes(raw)
        writer = lab.open(review=True)
        writer.import_file(file)
        draft = writer.draft_id
        file.unlink()
        writer.save_edit({"context": CONTEXT})
        loser = lab.open(lab.empty, saved=draft)
        stale = loser.edit({"question": "Overwritten?"})
        writer.save_edit({"add": "Keep both lines."})
        loser.commit(stale, "revision changed", error=True)
        writer.edit({"question": "Never accepted"})
        writer.disconnect()
        loser.close()
        before = self.snapshot()
        saved = lab.history(draft)
        for text in [QUESTION, CONTEXT, "Keep both lines.", "revision 3", sha(raw),
                     r"why\u{1b}[2J.toml", "Evaluator review requested"]:
            self.assertIn(text, saved)
        for text in ["Overwritten?", "Never accepted", "\x1b"]:
            self.assertNotIn(text, saved)
        self.assertEqual(self.snapshot(), before)

    def test_a_changed_review_preference_requires_a_new_copy_preview_on_both_shelves(self):
        lab = self.lab
        project = lab.base / "tho.toml"
        definition = "version = 1\nname = 'dedup'\nsource = '.'\n[campaigns]\n[evaluators]\n"
        project.write_text(definition)
        for shared, folder in [(True, lab.base / "research"), (False, lab.home / "investigations")]:
            first = lab.open(question=QUESTION)
            other = lab.open(saved=first.draft_id)
            stale = first.call("copy", project=shared, name="old")
            other.save_edit("toggle_review")
            first.commit(stale, "revision changed", error=True)
            self.assertFalse(folder.exists())
            first.reload()
            fresh = first.call("copy", project=shared, name="new")
            self.assertIn("review_required = true", fresh)
            self.assertEqual(Path(first.commit(fresh)), folder / "new.toml")
            self.assertFalse((folder / "old.toml").exists())
            self.assertEqual((folder / "new.toml").read_text(), fresh)
            self.assertIn("Evaluator review requested", lab.history(first.draft_id))
        self.assertEqual(project.read_text(), definition)
        project.write_text("damaged")
        fallback = first.call("copy", project=True, name="local")
        self.assertEqual(Path(first.commit(fallback)), lab.project / "research" / "local.toml")
        self.assertFalse((lab.base / "research" / "local.toml").exists())

    def test_first_draft_format_is_read_without_migration_or_repair(self):
        lab = self.lab
        client = lab.open(question=QUESTION)
        client.close()
        draft = client.draft_id
        # Same downgrade as the Rust ST.2g compatibility fixture.
        with lab.connection() as db:
            db.executescript("""
                DROP TABLE proposal_heads;
                DROP TABLE proposals;
                ALTER TABLE drafts DROP COLUMN directory_id;
                PRAGMA user_version=1;
            """)
        lab.database.chmod(0o400)
        before = self.snapshot()
        self.assertIn(draft, lab.history())
        self.assertIn(QUESTION, lab.history(draft))
        self.assertIn("no such request", lab.history(draft, "request", error=True))
        self.assertEqual(self.snapshot(), before)

    def test_unreadable_history_cannot_be_treated_as_an_empty_home(self):
        lab = self.lab
        lab.database.write_bytes(b"damaged record")
        before = self.snapshot()
        for args in [(), (ABSENT,), (MISSING,)]:
            self.assertTrue(lab.history(*args, error=True))
        self.assertEqual(self.snapshot(), before)
        lab.database.unlink()
        lab.database.symlink_to(lab.config)
        self.assertIn("not a regular file", lab.history(error=True))


if __name__ == "__main__":
    if len(sys.argv) > 1 and not sys.argv[1].startswith("-"):
        BINARY = Path(sys.argv.pop(1))
    unittest.main(verbosity=2)
