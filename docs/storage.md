# Files and storage

Read, create and change files inside folders that you allow when you run the program. `kscript/io` does the work, and `kscript/storage` turns a folder name and a key into a safe relative path.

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
| `--read DIR` | Reading text files, listing folders and asking what is there |
| `--write DIR` | Creating files and folders. Nothing that is there changes |
| `--edit DIR` | Creating, replacing, extending, moving and deleting |

Paths in your code are relative to these folders. A built program takes the same flags.

| Failure | Reason |
| --- | --- |
| `KS_GRANT` | No flag for this, a name outside the folder, or a link |
| `KS_EXISTS` | `writeText` never writes over a file |
| `KS_EDIT` | The call changes something and there is only `--write` |
| `KS_FILE_MISSING` | Nothing has the name. Use `readTextOrNull` or `exists` first |

## Change files

⚠️ Needs a KScript newer than 0.16.0.

```kscript fragment
import "kscript/io" as io

let runs = (io.readTextOrNull("runs.txt") ?? "0")->trim()->toInt()
io.replaceText("runs.txt", "{runs + 1}")
io.appendText("log.txt", "run {runs + 1}\n")

for file in io.list(pattern: "*.tmp", deep).items {
    io.delete(file.name)
}
```

```sh
kscript tidy.kscript --read data --edit data
```

| Call | What it does |
| --- | --- |
| `replaceText`, `appendText` | Replaces a file in one step, or adds to its end. Both create a missing file |
| `readTextOrNull`, `exists`, `info` | For a file that may be missing. `info` has `folder`, `size` and `changed` |
| `list(folder, pattern, deep)` | Files and folders in order, with `*` and `?`. `more` is true when it holds only the first ones |
| `createFolder`, `copy`, `move` | Never over something that is there |
| `delete(name, all)` | A folder with something in it needs `all` |

All calls are in the [reference](https://kscript.orimovo.co.uk/docs/lib/io/).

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

- Text is UTF-8 of at most 1 MiB for each file. `copy` takes any file up to 64 MiB.
- A list holds about 6,000 files and folders, fewer when their names are long. `more` says that there are others.
- The folder you allowed can never be moved or deleted.
- With `--edit` a script can change any file in the folder. Do not allow the folder that your scripts are in.
- There is no binary transfer and no cloud bucket support.
- Links are refused.
- Use folders that only your program and its operator can change. The checks [cannot stop](security.md#changing-files) another process swapping a folder during a call.

For records you need to change or query, use a [database](database.md).

Reference: [kscript/storage](https://kscript.orimovo.co.uk/docs/lib/storage/) and [kscript/io](https://kscript.orimovo.co.uk/docs/lib/io/).
