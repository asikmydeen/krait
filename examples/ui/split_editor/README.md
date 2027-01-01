# Split editor

Run `saanru run` from this folder to edit the same text in two panes. Committed changes appear in both. The Undo and Redo buttons act on the shared document. The context menu offers the same actions. Command+Option+Z on macOS or Control+Alt+Z on Linux undoes a document change. Add Shift to redo. The usual text-field shortcuts still work on the focused editor.

The textareas handle typing, selection, scrolling and IME through the platform. The document package also exposes byte-based selections and preedit for custom controls. Both panes keep their own selection. The example keeps edits in memory for the current run.

```sh
saanru test
saanru bundle -o dist
saanru build --target web -o site
```
