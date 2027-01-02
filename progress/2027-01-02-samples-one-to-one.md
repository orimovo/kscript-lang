# The C# samples: how far to one to one

Counted on 2 January 2027 from [the gap files](../tests/samples/gaps/a.json), to be counted again with `python3 -B tools/samples.py inventory`.

| Files | Count |
| --- | ---: |
| Sample files | 579 |
| Converted | 487 |
| Same | 206 |
| Different on purpose | 176 |
| With a gap | 105 |
| Not yet converted | 92 |

Of the files with a gap, 14 wait on B-15 alone, and 16 wait on a row that is for after the move.

A file counts as different on purpose also where a test of it still stops at the difference, so not everything in it runs yet. A file that is written around a row counts as the row says.

## Rows that are not on purpose

| Who | Rows | Ids |
| --- | ---: | --- |
| Priya, libraries (to confirm) | 12 | A-6, A-12, A-37, A-39, A-47, A-58, B-40, B-55, B-64, B-68, C-6, C-22 |
| Tamsin (to confirm) | 8 | A-10, A-31, A-69, A-70, A-141, A-156, A-158, C-38 |
| Wren | 10 | A-50, A-117, A-134, A-144, B-4, B-14, C-31, L-1, R-6, S-3 |
| Priya (to confirm) | 9 | A-74, A-77, A-112, A-113, A-154, C-2, C-32, R-3, R-10 |
| Ilse | 21 | A-83, A-140, B-1, B-2, B-3, B-6, B-8, B-9, B-16, B-17, B-20, B-30, B-51, B-63, B-65, B-69, C-3, C-4, C-30, R-8, R-9 |
| Nadia | 1 | B-15 |
| After the move | 40 | A-7, A-13, A-32, A-33, A-34, A-35, A-36, A-38, A-40, A-42, A-56, A-57, A-59, A-84, A-88, A-89, A-94, A-96, A-97, A-98, A-99, A-107, A-109, A-110, A-120, A-126, A-127, A-128, A-135, A-136, A-152, A-153, B-36, B-67, C-15, C-24, C-40, C-42, C-43, C-44 |
