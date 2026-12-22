# Disposable Git storage fixture

The fixture generator uses only local Git commands with fixed synthetic files, authors and dates. It requires a new destination and never modifies an existing repository. Run it from the project, not from a repository you care about:

```sh
scratch=$(mktemp -d)
scratch=$(cd "$scratch" && pwd -P)
sh fixtures/build.sh "$scratch/case" loose
cargo run -- "$scratch/case/repo" --output json
```

| Layout | What it generates |
| --- | --- |
| `loose` | Existing `main`, an artificial `refs/codex/turn-diffs/synthetic` checkpoint, an ordinary ref with a deceptively similar prefix, and unreachable data from a synthetic ref just removed *by the fixture generator*. The branches share the base and its blob. |
| `packed` | The same graph, but Git packs valid reachable objects and stores refs in `packed-refs`. |
| `linked` | Adds a genuine Git linked worktree. Its `.git` file is an out-of-scope pointer; the scanner must reject an input that uses it rather than silently borrow another storage tree. |
| `symlinks` | Includes a symlink in pack metadata, pointing at a test-owned sentinel outside `.git`. The scanner must reject it and leave the sentinel alone. |
| `bare` | Places the object database directly at `repo`, without a checkout. |

The `oracle.txt` file sits at the fixture root, **outside** Git metadata. It lists the nine object IDs solely for reproducibility and independent testing; the CLI does not read it. Auxiliary metadata includes two temp-like object filenames, a temp-like file outside the object store, and synthetic LFS storage. These are recognizable filenames, not a claim that a real process created them or that removal would be safe. No real Codex state, user repository, hooks, network, secrets, or reports are involved. The fixture generator deliberately writes its new test repository; Git Disk Detective does not.

See the upstream [Git repository layout](https://git-scm.com/docs/gitrepository-layout) for pack, worktree and alternate-store conventions. Reference reachability is not proof of physical reclamation: the `git fsck` [reference roots](https://git-scm.com/docs/git-fsck) can include the index and reflogs, which are not “named-ref only” diagnostics.
