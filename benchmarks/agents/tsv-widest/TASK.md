# Repair the widest TSV row command

The program reads a UTF-8 file from stdin and prints one line containing the
one-based row number of the widest row, a space, and its field count. For an
empty file it prints `0 0`. When rows have equal field counts, choose the first.

A tab separates fields, including empty fields at either end. Spaces, quotes
and commas are ordinary field content. A line feed ends a row. Count a final
unterminated row. A terminal line feed adds no extra row. An empty row has one
empty field. Input is valid UTF-8 and fits in memory. The command takes no
arguments and exits successfully after writing its result.

For example, the input bytes spelled `a\tb\nc\td\n` should print `1 2`
followed by a newline. Repair the two-file starter in your assigned language.
