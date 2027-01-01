# Fuzzy matching

Use `fuzzy::rank(query, &lines)` to obtain matching candidate indices in score order. `fuzzy::filter(query, &lines, exact, sorted)` also supports substring matching and preserving input order. The package uses pure Saanru and can run in a browser, in the interpreter or in native code.

Separate words by ASCII whitespace. All words must match. A leading `!` excludes lines containing the rest of the word. A positive word matches a Unicode scalar subsequence. ASCII case folds when the word has no uppercase ASCII letter. Outside ASCII, characters match literally. Boundaries, adjacency and case agreement improve the score. Equal scores favor shorter byte strings, then the earlier input record. Empty queries preserve input order. Invalid UTF-8 bytes match their original byte values.

The scoring pass keeps scratch space proportional to the query length. For an ASCII candidate character it visits only the matching query positions. A repeated-letter query can still require work proportional to candidate length times query length. The picker comparison documents the supported overlap with Blood and fzf. [Picker](../../../examples/picker)
