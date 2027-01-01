# The Saanru registry

`saanru search` lists available packages. `saanru install NAME` adds a dependency
from this catalog unless the project specifies another registry. Each package
version has its own directory and is immutable once published.
[Package documentation](../docs/PACKAGES.md)

| Package | Use |
|---|---|
| [args](args/0.2.0) | Parse arguments and generate help text. |
| [audio](audio/0.2.1) | Play sound, read tags and sample what is heard. |
| [csv](csv/0.2.0) | Stream, read and write CSV. |
| [dates](dates/0.2.0) | Use calendar dates, times and UTC formats. |
| [dsp](dsp/0.2.0) | Compute FFTs and spectra. |
| [editor](editor/0.2.0) | Share a document across independent editing sessions. |
| [fuzzy](fuzzy/0.2.0) | Rank matching candidates by letters and word boundaries. |
| [git](git/0.2.0) | Read a working tree and generate unified patches through libgit2. |
| [highlight](highlight/0.2.0) | Find byte spans for Saanru syntax highlighting. |
| [json](json/0.3.0) | Stream or parse JSON and write values. |
| [media](media/0.2.0) | Report what is playing and receive media-key events. |
| [pty](pty/0.2.0) | Run a child process with a pseudoterminal. |
| [sqlite](sqlite/0.2.0) | Use SQLite with typed queries and transactions. |
| [terminal](terminal/0.2.0) | Read terminal events and paint an interactive screen. |
| [ui_kit](ui_kit/0.2.0) | Compose a navigation shell, command palette and virtualized table. |
| [vt](vt/0.2.0) | Translate terminal output into graphical cells and scrollback. |

Existing Krait projects can continue to install locked versions from the Krait
registry. Its versioned directories also hold the original benchmark results.
[Krait registry](../registry)
