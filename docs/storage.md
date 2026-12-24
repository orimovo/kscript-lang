# Files and storage

Read and create text files inside folders that you allow when you run the program. `kscript/io` does the reading and writing, and `kscript/storage` turns a folder name and a key into a safe relative path.

## Start

```sh
kscript lib add kscript/io
kscript lib add kscript/storage@rc
```

```kscript
import "kscript/storage" as storage
import "kscript/io" as io

let notes = storage.disk("notes")
let text = io.readText(notes->path("first.txt"))
let write = notes->create("reply.txt", "Copied " + text)
if not io.writeText(write.path, write.text) => throw ExampleError "Unable to create reply"
```

Make the folders, then run it.

```sh
mkdir -p input/notes output/notes
printf 'tea' > input/notes/first.txt
kscript lock main.kscript
kscript run main.kscript --read input --write output --locked
cat output/notes/reply.txt
```

The file holds `Copied tea`.

## Permissions

| Flag | Allows |
| --- | --- |
| `--read DIR` | Reading UTF-8 text files below `DIR` |
| `--write DIR` | Creating new files below `DIR` |

Paths in your code are relative to these folders. Without the flag the call fails with `KS_GRANT`. Writing over an existing file fails with `KS_EXISTS`.

A built program takes the same flags.

## Names from users

A disk is one folder name. `path` and `create` only build values. They never touch the file system. Check a name from outside with `validKey` before you use it.

```kscript
import "kscript/storage" as storage

let uploads = storage.disk("uploads")

echo storage.validKey("2026/report.txt") // true
echo storage.validKey("../secrets.txt")  // false
echo uploads->path("2026/report.txt")    // "uploads/2026/report.txt"
```

| Name | Rule |
| --- | --- |
| Disk folder | One segment |
| Key | 1 to 8 segments split by `/`, 192 characters in total |
| Segment | 1 to 64 ASCII letters, digits, `-`, `.` or `_`. No leading or trailing dot |
| Refused | `..`, empty segments and reserved device names such as `CON` |

An invalid name throws `StorageError`. A safe name does not mean the person may see the file. Check that yourself.

## Serve files over HTTP

For files that everyone may download, use `kscript serve --public DIR` with `http.serveFile` from `kscript/http`. Every file below that folder can then be published. Do not put private files there, and keep it apart from your `--write` folder.

## Limits

- Files are UTF-8 text of at most 1 MiB.
- Writing creates new files only. The package cannot change, append, delete, list or move files, and it does not make folders.
- There is no binary transfer and no cloud bucket support.
- Links are refused.
- Use folders that only your program and its operator can change. The checks cannot stop another process swapping a folder during a call.

For records you need to change or query, use a [database](database.md).

Reference: [kscript/storage](https://kscript.orimovo.co.uk/docs/lib/storage/) and [kscript/io](https://kscript.orimovo.co.uk/docs/lib/io/).
