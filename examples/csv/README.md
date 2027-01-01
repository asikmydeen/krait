# CSV filter

A library in Saanru that keeps the rows of a CSV file whose column matches a
value. It reads the file in pieces, so a file of any size takes a few
megabytes, and it is called from Python and C:

```sh
saanru build csvfilter.snru --lib -o build/csvfilter
python3 filter.py build/csvfilter.py people.csv --column city --equals Oslo
```

`csvfilter_host.c` does the same from C.

## Interface

`start(state, delimiter, header, column, max_row)` prepares a state of 16
integers. `feed(state, input, last, name, test, value, output)` filters the
complete rows of `input`:

- `state[0]` bytes of the input are used. Give the rest again, followed by more.
- `state[1]` bytes of the output are filled. An output as long as the input is
  always enough.
- `state[2]` and `state[3]` count the rows read and kept, without the header.
- `last` says that the file ends with this input.
- `column` counts from 0, or is -1 to find the column called `name`.
- `test` is 0 for equal, 1 for not equal, 2 for contains, 3 for starts with.

The caller owns all memory; the library allocates none and does no input or
output (`saanru check csvfilter.snru --lib --allow-effects none`). Input and output
must not overlap.

## Format

RFC 4180, strictly. Fields may be quoted and then hold delimiters, line ends and
doubled quotes. Lines end in LF or CRLF, the last one optionally. Every row has
as many fields as the first. Text is UTF-8, optionally after a byte order mark.
An empty line is a row with one empty field. Kept rows are copied unchanged.

`feed` returns 0, or 1 when the next row does not fit in the output, or what is
wrong, with the offset in the file in `state[4]`:

| Status | Problem | Offset of |
|---:|---|---|
| 2 | a quote inside an unquoted field | the quote |
| 3 | text after a closing quote | the text |
| 4 | the file ends inside quotes | the opening quote |
| 5 | invalid UTF-8 | the character |
| 6 | not as many fields as the first row | the row |
| 7 | a row, with its line end, longer than `max_row` bytes | the row |
| 8 | no such column | the header |
| 9 | a carriage return without a line feed | the carriage return |
| 10 | arguments out of range, or `start` was not called | |

Rows before the problem are filtered. An error is final until the next `start`.
The input buffer must be longer than `max_row`, or a longer row never completes.

## Tests

`python3 check.py build/csvfilter.py` compares random files, most of them broken,
with an oracle written separately in Python, cuts each file into random pieces,
which must not matter, and tries every pair of leading UTF-8 bytes.
