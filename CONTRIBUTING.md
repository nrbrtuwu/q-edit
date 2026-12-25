# Contributing

## Reporting a problem

Open an [issue](https://github.com/nrbrtuwu/q-edit/issues) with the version (Help menu, About), what you
did, what you expected and what happened. A short sample file or the `.qedit` project helps; check first
that it holds nothing private.

## Changing code

1. [Build it](docs/BUILDING.md). Set `QEDIT_HOME` to a folder of its own, so that your settings stay as they are.
2. Make one branch per change.
3. Run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
   Add a test for behaviour that could break again.
4. Open a pull request that says what changes for the user and how you checked it.

Things to keep in mind:

- The app is meant to stay lightweight. Please ask in an issue before adding a dependency, and run
  `tools/third_party.ps1` afterwards.
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains how the parts fit together,
  [docs/UI.md](docs/UI.md) how panels and commands are made, [docs/ICONS.md](docs/ICONS.md) how icons are drawn.
- The viewer and the export draw with the same code. Don't add a second way to draw something.
- Every change to a project goes through the `Editor`, so that it can be undone.
- `QEDIT_SOFTWARE=1` runs the tests without a graphics card, as on GitHub.
- Text the user sees is plain, short English.

Version 2 was written in Python. Its code is under the tag [v2.0.1](https://github.com/nrbrtuwu/q-edit/tree/v2.0.1).
