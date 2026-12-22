# Questions, drafts and reusable copies

Running `tho` in a terminal records what you want to know. Start with the
[one-minute walkthrough](../README.md#start-with-a-question). This guide has
the details. Nothing here contacts a provider, uses the network, starts the
service or runs your code.

## At the first prompt

| You type | What happens |
| --- | --- |
| A question | It is saved as a new private draft. |
| A complete `draft-…` ID | That draft reopens as it was last saved. |
| A complete `run-…` ID | You [attach](../README.md#start-in-one-terminal-and-return-in-another) to that run. |
| `/open`, `/open NAME` or `/open FILE` | A new draft starts from a [reusable copy](#open-a-copy). |
| Enter alone | The lists refresh. They do not change while you type. |
| `/help` | The commands are listed. |
| `q`, Ctrl-C or Ctrl-D | The session ends. |

A malformed ID or an unknown command is an error and is never saved as a
question. To ask about text that looks like one, start the line with a space.
`q` leaves from every later prompt too, so it cannot be a whole answer.

The five most recently changed drafts are listed. Older drafts still open by
ID. If the runs cannot be listed, the session says so and you can still write.

## Refine a draft

| Key | Effect |
| --- | --- |
| **E** | Replace the question. |
| **C** | Add a line of context. |
| **W** | Replace the context. `/clear` removes it. Shown once there is some. |
| **R** | Request a review of the plan and evaluator before anything runs, or withdraw the request. |
| **Enter** | Finish and choose whether to make a reusable copy. |

A review request is a preference for later planning. Withdrawing it, or
never making it, approves nothing.

`tho` confirms a change only after it is on disk. If the terminal
closes or the machine stops, the last confirmed version reopens. In normal
terminal editing mode, one Ctrl-D ends the session and discards any text
you had not finished with Enter.

**Text limits.** The question and the context can each hold 4,096 bytes. A
terminal keeps less in one typed line, about 1,000 bytes on macOS and 4,000
on Linux. A line that reaches the limit is refused whole, never shortened.
Add context in several steps, or put long text in a TOML file and open that.
Line breaks and tabs are kept. Other control characters are refused, such as
those an arrow key can type.

**Pasting.** Wait for `›` before answering. After showing each question,
menu or file preview, `tho` clears queued input and then prints `›`. This
also applies after a menu choice, a blank reply or a rejected line. It
reports any complete lines it dropped. Text that arrives later can count as
a new reply.

## Two terminals on one draft

If another terminal has saved a newer version, your change is not saved and
the newer version stays. Type **L** to load it, then make your change again.
Copy your text from the screen first if you want to keep it.

Both kinds of copy require the saved revision you see. `tho` checks it at
Finish and again after you confirm, before writing the copy. If the revision
has changed, press **L** to load it, then finish and confirm a fresh preview.
This also applies if only the review request changed. Enter keeps the draft
private. If the draft cannot be checked, no copy is made.

## Save a reusable copy

Choose **P** or **M** at the end and give the copy a name. Check the
contents and destination in the preview. Press Enter alone to cancel.

For a **project** copy, type the code shown below the preview and press
Enter. A delayed `y` cannot share the file. A wrong code or rejected line
cancels that attempt. Each new preview has a fresh code, even if you only
changed the name.

For a **personal** copy, answer `y` or `yes` at `[y/N]`. A pasted answer
that arrives after the input queue is cleared can confirm a personal copy.

- **Project** copies go in `research/` beside the nearest `tho.toml` in this
  directory or its parents. Without a usable one, `research/` is created in
  the current directory. `tho.toml` itself is not changed.
- **Personal** copies go in `investigations/` in your private home.

Names use 1–64 lowercase letters, digits, `_` or `-` and start with a letter.
If a name is taken, choose another. Both files stay as they were. `tho` will
not write through a `research` or `investigations` symlink.

**Read the preview before you share it.** `tho` adds no path, ID, account
or setting to the file, but your own words can still be private. The draft
stays private whether or not you make a copy, and later edits to one do not
change the other.

## File format

```toml
version = 1
kind = "question"
question = "How can I improve memory consumption in Ferret scripts?"
context = """
Keep the public API.
Focus on large result sets."""
review_required = true
```

| Field | Rule |
| --- | --- |
| `version` | Required. Use `1`. |
| `kind` | Required. Use `"question"`. |
| `question` | Required. At most 4,096 bytes after trimming spaces at each end. |
| `context` | Optional. The same limit. Blank means none. |
| `review_required` | Optional. The default is `false`. |

Unknown or repeated fields are errors. The file can be at most 64 KiB. It is
not a campaign, so `tho plan` and `tho run` do not accept it yet.

## Open a copy

`/open` alone lists the questions in `research/` for this project and in your
private `investigations/`. Choose a number, a name or a file path. It looks
in those two directories only and lists up to 100 files from each.

- `/open linux-summary` looks up that exact name outside the browsing limit.
  If both directories have a copy, choose **1** for the project copy or
  **2** for the personal copy. If the chosen file cannot be read, `tho`
  reports the problem and leaves the other file alone.
- `/open notes/idea.toml` reads that file, relative to where you started
  `tho`. Write `./NAME` for a file without a directory. `~` is not expanded.

Each time, you get a **new draft**. Editing it never changes the file. The
draft shows the file as its **Source** with a SHA-256, which you can compare
with `shasum -a 256 FILE`.

## Where drafts live

Drafts are in `drafts.sqlite3` in your [private home](../README.md#set-your-operator-defaults-once),
apart from the run history. The home is created with mode 0700 when you save
your first question. Looking around and quitting creates nothing. Set
`THO_HOME` to keep a separate set of drafts, for example for a disposable try.

Each draft stores its text, review request, times and the directory where you
asked. That directory is shown if you reopen the draft from somewhere else.
A draft started with `/open` also stores the path of that file and the
SHA-256 of what was read. Both are shown as its **Source** however much you
edit it afterwards, because the first words may not have been yours. None of
this is written to a reusable copy.
The last opening line is stored too, so that the next session can differ.

Only the latest version of a draft is kept. There is no command to delete one
yet. To remove all of them, close every `tho` session and delete
`drafts.sqlite3`. Runs and reusable copies are unaffected.

## If something goes wrong

| Message | What to do |
| --- | --- |
| `Not saved` | The reason follows. Nothing changed on disk. Fix it and enter the text again. |
| `Recent drafts unavailable` | Check the private home. It must be your own directory with mode 0700, not a symlink. If the database is damaged, move `drafts.sqlite3` aside and keep it. |
| `a newer tho wrote these drafts` | Use that version. An older one leaves the file alone. |
| `Recent experiments unavailable` | Questions still work. Follow [run troubleshooting](../README.md#troubleshooting-managed-experiments). |
| `no draft … in this private home` | Compare `THO_HOME` with the terminal where you saved it. |
| `No copy was made` | The draft is intact. Check that the directory is writable, or choose the other place. |

`tho` needs a terminal for both input and output to start a session. In a
script it prints an error or usage on stderr, exits 2 and saves nothing.
