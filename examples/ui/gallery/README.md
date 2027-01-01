# Fieldnotes

Fieldnotes browses 10,000 generated field recordings. Search by parts of a name, select a recording to see its habitat, and add it to the Saved collection. Open Commands with Ctrl+K or Command+K. Type to filter the commands, use the arrow keys to choose one, and press Enter to run it. Escape closes the palette.

Run these commands from this folder with a Saanru compiler built from this checkout.

```sh
saanru test
saanru run
saanru bundle -o dist
saanru build --target web -o site
python3 -m http.server --directory site 8080
```

Open `http://localhost:8080` for the browser build. It needs the WASI SDK at build time. The desktop and browser use the same Saanru model, messages, view and stylesheet. Saved recordings live in the model for the current session. The local package references in `saanru.toml` let the checkout build offline.

The headless tests cover filtering, changing the saved collection, keyboard and pointer commands, empty results, and scrolling to the final record. To compare the native selected row and result count with Blood 0.0.29, use the [gallery replay](../../../benchmarks/ui/gallery_trace).
