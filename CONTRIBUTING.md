# Contributing

## Reporting a problem

Open an [issue](https://github.com/nrbrtuwu/q-edit/issues) with the version (Help menu, About), what you
did, what you expected and what happened. A short sample file or the `.qedit` project helps; check first
that it holds nothing private.

## Changing code

1. [Run it from source](README.md#run-from-source).
2. Make one branch per change.
3. Run `python tests/test_editor.py`. Add a test for behaviour that could break again.
4. Open a pull request that says what changes for the user and how you checked it.

Things to keep in mind:

- The app is meant to stay lightweight. Please ask in an issue before adding a dependency.
- The preview and the export must look the same. Anything drawn in `video_chain()`, `graph()` or
  `write_ass()` needs its counterpart in `live_preview()`.
- Bind the mouse wheel with `on_wheel()`, so touchpads work with Tk 9 as well.
- Changes that can be undone go through `snapshot()` and `commit()`.
- Text the user sees is plain, short English.
