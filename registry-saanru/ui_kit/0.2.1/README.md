# ui_kit

Navigation, search commands and a two-column virtual table built with `std::ui`. The compiler loads the package stylesheet on desktop and web. Add the package and declare `mod ui_kit;` in the application entry.

```sh
saanru install ui_kit
```

- `shell(navigation, content)` places two `Ui<Msg>` fragments in a navigation rail and a content pane. On a narrow window the navigation moves above the content, and so it does with large letters. What does not fit in a low one scrolls.
- `navigation(label, &names, current, choose)` renders accessible tabs. The callback receives the original index.
- `table(label, first, second, &rows, &shown, selected, choose)` draws two columns of `Row { name: String, detail: String }`. Supply original row indices in display order. Only the visible window and its overscan rows are mounted. A click returns the original row index.
- `palette(title, query, &names, &shown, cursor, send)` takes command names and their ranked original indices. `cursor` is a position in the ranked list. `Command::Search` carries edited text, `Move` carries a signed offset, and `Activate` requests the current result. A click emits `Choose(original_index)` and Escape emits `Close`. Keep this state in the application model so scrolling and redraws can reuse the ranking.
- `table_with(row_height, ...)` and `palette_with(row_height, ...)` take the height of a row first, which is 38 px in the two above. A finger needs 44 px: where the compiler has `std::ui::has_mouse()`, a view can choose by it.

The [Fieldnotes example](https://github.com/asikmydeen/saanru/tree/main/examples/ui/gallery) shows the complete model and uses the `fuzzy` package for both search fields.
