# Saanru source highlighting

`highlight::saanru(source)` returns ordered `Span { start, end, kind }` values. The half-open
byte ranges partition the original input, including whitespace. Use the offsets to style a
read-only pane or to draw highlighted text behind an editor. Categories cover ordinary text,
keywords, numbers, quoted literals and line comments. It accepts an unfinished line.
Format strings are coloured as one literal. Embedded foreign-language expressions and type
information require a language-aware editor.
