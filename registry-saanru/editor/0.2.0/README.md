# editor

One UTF-8 document, a shared undo history and a caret, anchor and in-progress composition for each pane. Install with `saanru install editor`. Store the document in your application model. Application updates serialize edits.

```saanru
let mut doc = editor::open("Sea glass", 2);
doc.select(0, 4, 9);
doc.preedit(0, "グ");
doc.commit(0, doc.revision, "グラス");
doc.undo(1);
```

`open(text, panes)` creates a session for each pane, numbered from zero. `attach()` creates another. `select(pane, anchor, caret)` takes byte offsets on UTF-8 boundaries and allows backward selections. `replace(pane, revision, from, to, text)` checks a range, applies the change once and remaps every pane's selection. A caret at the insertion point stays before a peer's insertion. A caret inside replaced text moves to the end of the replacement.

Pass the revision the host edited. A stale revision or invalid byte range returns `false` without changing the document. `edited(pane, revision, full_value)` converts a textarea's value into one replacement. `preedit` only updates the composing pane. `commit` replaces that pane's selected range. Peer edits that intersect a composition cancel its preedit.

`undo(pane)` and `redo(pane)` apply to the document in chronological order. The last 500 operations or 4 MB of changed text are retained. A new edit discards redo. Text is stored as one string, so a replacement copies the resulting text. The [split editor](https://github.com/asikmydeen/saanru/tree/main/examples/ui/split_editor) binds two native or browser textareas to one document.
