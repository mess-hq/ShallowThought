# Questions, drafts and investigation proposals

Running `tho` in a terminal records what you want to know. Start with the
[one-minute walkthrough](../README.md#start-with-a-question). This guide has
the details. Capturing, editing, copying, reopening or inspecting a question
works locally without a provider or a running service. Only the separate
[planning grant](#ask-for-a-proposal) can start provider work from a draft.
A link stays text. Nothing in this workflow runs the project.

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
| **G** | Preview an optional request for a proposal. |
| **V** or **V N** | Read the latest request or request number N and its sources. |
| **L** | Reload the saved draft and planning status. |
| **X** | Ask the owner to cancel the active request shown on this draft. |
| **A** | Record that you accounted for a call whose result was lost. Shown only for such a call. |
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

## Ask for a proposal

Try the [offline walkthrough](../examples/planning/README.md) without a
login first. For a real request, **G** uses only the private
[`environment.toml` Codex selection](../README.md#set-your-operator-defaults-once)
with the read-only sandbox. You are responsible for the executable, CLI
version, approved login and model. With no usable selection you can still
edit and save the draft. There is no automatic login check, alternate model
or fallback provider.

1. Press **G** and check the original directory. Choose **D** to build a
   local inventory there, **B** to use only the brief or Enter to cancel.
   Reopening elsewhere never substitutes the new directory. A moved,
   inaccessible or replaced checkout can leave only the brief available.
2. Read the recipient, model, time, maximum calls and brief. **I** shows
   every eligible relative name, range, SHA-256 and excerpt before you
   share anything. Control characters are escaped for display. The preview
   reports omissions, shortened excerpts and limits. Check the text for
   secrets and untrusted instructions. You can always cancel and choose **B**.
3. Type the fresh code to allow `codex-planning-v1` for this request.
   Inspecting the files generates a new code. Enter alone, a delayed `y`,
   a wrong code, a rejected line or an interruption at this prompt cancels
   the request. The code is separate from every export confirmation.
   The owner checks the displayed draft, frozen material, operator settings,
   budget and request number again. If another terminal edited the draft,
   press **L** and preview again. No call was spent on that stale request.
4. After `Planning started`, close the terminal if you like. The private
   service owns the work. Reopen by draft ID, or use **L** to refresh. **X**
   requests cancellation of the displayed job. Check its final status.
   Closing the terminal after granting permission does not cancel a job.

**Disclosure and cost.** Both calls may be billed. One deadline runs from
acceptance for at most 300 seconds, or the operator's lower
`max_elapsed_seconds`. This limits elapsed time, with cleanup still required.
It sets no dollar or token cap. When there are eligible files, the first
call sees the brief and a list of IDs, names and line ranges. It can choose
up to eight unique IDs. A fresh second call sees the same brief and exactly
those frozen excerpts. It receives no other bodies and cannot request a new
path. With no inventory, only the proposal call runs. Both calls receive
their own instructions and versioned response schema. The private owner
receives the frozen inventory and text on the local socket. It discards
unselected bodies after selection. The journal keeps the manifest with
names, lengths and digests. Neither editing files nor replacing them with
links after preview changes what is sent.

**Scope.** The reader opens directories by handle and refuses symlinks. It
visits at most 1,200 entries down to six subdirectories, reads up to 2 MiB,
and admits at most 48 UTF-8 text files of at most 64 KiB each. Relative
names are limited to 240 bytes. It keeps whole initial lines, up to 160
lines and 6 KiB per file, 96 KiB in total. It looks for common source,
test, documentation, table and configuration formats. It skips hidden
entries, known credential and generated locations, private state, links
including hard links, special files and binary data. See the
[filters](../src/experiment/planning/inventory.rs) for the exact rules.
A missing item in the preview says nothing about its presence elsewhere.

These filters cannot find all secrets, including secrets in a brief,
ordinary source, filenames or measurements. Only inspect a trusted local
tree you may disclose. The worker starts in a fresh temporary directory
with the schema and a private input stream. The [Codex controls](providers.md#planning-from-a-draft)
disable tools, project instructions, web search and hooks. Text from
imports, the project and replies is treated as data. CLI controls rely on
the selected executable and the local account. They cannot guarantee
host or network isolation or prevent a model from misreading the input.
Provider login and data handling policies still apply.

## Inspect a saved proposal

The summary names the decision, first test, rationale, remaining uncertainty
and permissions, or asks a focused question and explains why. **V** shows
the original brief, competing hypotheses, comparisons, predicted outcomes,
correctness checks, stopping rules, resource estimates and sources. A
checked citation links an exact quote to lines in the supplied excerpt.
You still need to assess the claim. Suggested thresholds have no authority.
For a clarification, edit the draft and explicitly request a new proposal.

**V 1** opens the first request even after a later failure. A proposal
belongs to the exact draft revision the owner accepted. Any subsequent
edit, including only changing **R**, makes that proposal historical. You can
keep editing while planning runs. The latest draft and the original reply
remain available side by side. No selection or proposal is retried on
reopen. A `proposal-` ID has no execution or approval authority.

The saved brief is the canonical version 1 TOML below, with trimmed
question and context, absent empty context and explicit review preference.
Its SHA-256 is separate from the imported file hash, directory, draft ID,
revision and inventory digest. Reopening checks the record digest, frozen
inputs, schema and request hashes, call order, deadline, reply validation
and citations locally. This detects damage, without authenticating who
created the record. Model and token observations can be missing. A billed
cost remains unknown even when the CLI reports usage.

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

Only the latest editable text is kept. The same private database stores
separate planning records, including the frozen briefs, selected source
bytes, exact requests, bounded replies or failure classifications and
accounting. Keep that database private. A write upgrades older draft
storage to version 2 in a transaction. New drafts record the directory's
device and inode when available. Older drafts have only a path, so check
the checkout and preview carefully. Prefer **B** if unsure.

There is no individual delete command. Deleting `drafts.sqlite3` loses all
drafts and proposals. It is never needed to release the slot. A lost call
travels with the database and is [closed from its draft](#account-for-a-lost-call)
in any home. Before retiring a private home, account for every attempt,
stop the owner, close all clients and preserve the evidence. Follow the
[cleanup guidance](../README.md#troubleshooting-managed-experiments).

## Account for a lost call

If the owner dies while a call is running, or cannot save its result, the
request reads `Do not retry`. The call may have reached Codex and may have
been billed, and its worker may still be running. Until someone accounts
for it, the execution slot refuses every new planning request and run, and
each refusal names the draft.

1. Reopen that draft and read **V**. The lost call shows no settlement,
   usage or observed model.
2. Check for a surviving worker yourself. Neither a PID, lock release nor
   an elapsed deadline proves it stopped. Never signal a remembered PID.
   Review what the request could disclose and check the provider's usage
   for that period.
3. Press **A**, read the statement and type the fresh code. Enter alone
   records nothing.

The record says only that you accounted for the call. The call keeps no
result, its usage and cost stay unknown, and nothing is retried. The slot
is released. A new proposal needs its own preview and grant. This applies
to planning calls alone. A run with an [unconfirmed launch](../README.md#troubleshooting-managed-experiments)
still has no release.

## If something goes wrong

| Message | What to do |
| --- | --- |
| `Planning unavailable` | Check the private Codex settings, absolute PATH entries and original directory. Try **B** when project access is unavailable. |
| `receipt unconfirmed` | Reopen the draft and check the saved request before considering any further action. |
| `interrupted before dispatch` | Inspect the settled calls with **V**. A successor records the interruption and never launches the next call. A new request needs a fresh grant. |
| `Do not retry` | A call lacks confirmed settlement. Preserve the private home and account for any process, disclosure and cost independently. Never signal a remembered PID. The slot stays blocked until you [record that with **A**](#account-for-a-lost-call). |
| `holds the execution slot` | Reopen the draft the message names. Wait or cancel with **X** if planning is active, or account for a lost call with **A**. |
| `cannot check planning history` | The reason follows. Preserve `drafts.sqlite3`, fix the storage problem or use the build that wrote it, then restart the owner. Nothing runs while the history is unreadable. |
| `deadline expired`, `cancelled` or an invalid reply | Check **V** for accounting. Use **V N** for a previous proposal. A later attempt needs a new preview and grant. |
| `damaged planning record` | Preserve the database and try an intact request by number. |
| `unsupported planning record version` | A different `tho` wrote that request. Read it with that build. Other requests still open here. |
| `Not saved` | The reason follows. Nothing changed on disk. Fix it and enter the text again. |
| `Recent drafts unavailable` | Check the private home. It must be your own directory with mode 0700, not a symlink. If the database is damaged, preserve it and account for active work before moving anything. |
| `a newer tho wrote these drafts` | Use that version. An older one leaves the file alone. |
| `Recent experiments unavailable` | Questions still work. Follow [run troubleshooting](../README.md#troubleshooting-managed-experiments). |
| `no draft … in this private home` | Compare `THO_HOME` with the terminal where you saved it. |
| `No copy was made` | The draft is intact. Check that the directory is writable, or choose the other place. |

`tho` needs a terminal for both input and output to start a session. In a
script it prints an error or usage on stderr, exits 2 and saves nothing.
