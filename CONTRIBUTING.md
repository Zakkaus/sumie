# Contributing

## Set up

Use Rust 1.96 or later and Zig 0.17. Install the build tools listed in
[Build and checks](README.md#build-and-checks), then build from the repository root:

```sh
cargo build --locked
```

## Run the gate

From the repository root, run `scripts/check-all.sh --fast` before every commit.
Run `scripts/check-all.sh` before submitting a pull request. Both need Git,
Python 3.11 or newer, rustfmt, and Clippy. The full gate temporarily edits and
restores source files for its negative controls. Do not edit the worktree while
it runs.

- Linux: Install `kwin_wayland` to run the pane and clipboard gates. The scripts
  start a private nested KWin. Without `kwin_wayland`, the full gate skips these checks.
- macOS: Run the window gates in a logged-in GUI session. The native Quit route
  check also needs Accessibility permission.

Report which gates and platforms you ran and which you could not verify.

## Architecture

Keep `src/main.rs` as the composition root and logic and adapters in `crates/`.
Follow `AGENTS.md`. Before changing a crate boundary or module, read
[ARCHITECTURE.md](ARCHITECTURE.md). Check its dependency limits before adding a
dependency. Do not add `unsafe` outside the exceptions documented there.

For a new feature, add the relevant gate in the first change and show that a
deliberate violation fails it.

## Commit and pull request flow

Branch from the current `main`. Keep pull requests small and limited to one
theme, and keep each commit to one coherent change. Keep CI green.

Write the commit subject as an imperative English sentence. Explain why in the
body.

Use the [pull request template](.github/PULL_REQUEST_TEMPLATE.md). In short
paragraphs under Problem, How I fixed it, and Verified, state what fails or is
missing, how the change addresses it, and the commands, platforms, and results
you observed. Link long evidence. If behavior changed, update the documentation.

## Review and AI assistance

Human review is the merge gate. Review your own diff before submitting it and
answer review questions with your own reasoning. Do not submit changes that
bypass a gate or that you cannot explain and defend.

AI may help you write this; unverified content may not be submitted.
Disclose AI assistance with one `Assisted-by: AGENT:MODEL` commit trailer.
Do not submit content without human review, make false checklist claims, or
leave required confirmations unchecked. The template check closes outside
submissions that fail its field or checklist checks and reopens them after
the author corrects the body.
