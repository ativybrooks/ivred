# Manual test set

Seven PDFs with made-up data (no real person or account), used for the
manual tests and checked by `tests/manual_set.rs` on every CI run.

Each `<name>.truth.txt` lists, one per line:

- `myinfo <value>`: a My info entry to scan with (04 only).
- `find <rule> <ticked|unticked> <value>`: a value that must be found by
  that rule, starting ticked or unticked. A value listed twice must be
  found twice. Every mark found must be one of these lines.
- `not <rule|any> <value>`: a value that must not be found (by that rule,
  or by any rule).
- `band <blacked out> <left visible> <to check> <not read>`: the counts
  the band above the page must show. A value listed under two rules is one
  box, so it counts once.

Values are compared ignoring case, spaces and the characters OCR confuses
(0/O, 1/I/l, 5/S), so an OCR reading of a scan matches too. `#` starts a
comment. `\xHH` in a value is the character with that hex code: fake
tokens are written that way so secret scanners don't flag the file.
