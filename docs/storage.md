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
| `--read DIR` | Reading files, listing folders and asking what is there |
| `--write DIR` | Creating files and folders. Nothing that is there changes |
| `--edit DIR` | Creating, replacing, extending, moving and deleting |
| `--app-data` | All of that, in the [folders of your own program](#folders-of-your-own-program) only |

Paths in your code are relative to these folders. A built program takes the same flags.

| Failure | Reason |
| --- | --- |
| `KS_GRANT` | No flag for this, a name outside the folder, or a link |
| `KS_EXISTS` | `writeText` never writes over a file |
| `KS_EDIT` | The call changes something and there is only `--write` |
| `KS_FILE_MISSING` | Nothing has the name. Use `readTextOrNull` when that can happen |

## Change files

⚠️ Needs a KScript newer than 0.16.0.

```kscript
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
| `appendRotating` | As `appendText`, and first renames a file that is full (`maxBytes:`) or of an earlier day (`daily`), keeping `keep:` old ones. It needs `--read` as well, of the same folder. From `kscript/io` 0.5.6 |
| `readTextOrNull`, `exists`, `info` | For a file that may be missing. `info` has `folder`, `size` and `changed` |
| `lines(name)` | The lines of a file that is longer than one text (1 MiB), for a `for` loop |
| `list(folder, pattern, deep)` | Files and folders in order, with `*` and `?`. `more` is true when it holds only the first ones |
| `createFolder`, `copy`, `move` | Never over something that is there |
| `delete(name, all)` | A folder with something in it needs `all` |

All calls are in the [reference](https://kscript.orimovo.co.uk/docs/lib/io/).

### Several programs, one file

| At the same time | What you can rely on |
| --- | --- |
| One replaces, others read | Each reads all of the old text or all of the new |
| Several append | Every text is kept, in one piece. Which comes first is open. A reader can see the start of a long one |
| Several create, copy or move a file to one name | One gets the name, the others `KS_EXISTS` |
| Two read a number, add one and replace it | ⚠️ One of the two is lost: these are two steps. Append a line for each, or use a [database](database.md) |

This holds on Linux and macOS, on a disk of the computer itself. On Windows it holds between KScript programs. ⚠️ Another program there, such as an editor, can hold a file so that nobody replaces, moves or deletes it: the call tries for a second and then stops with `KS_IO`.

## Folders of your own program

⚠️ Needs a KScript newer than 0.16.0.

`io.app` gives the folder that the system keeps for your program: `config`, `data`, `cache`, `state` or `logs`.

```sh
kscript notes.kscript --app-data
```

| In the script | What it does |
| --- | --- |
| `let settings = io.app("config")` | The folder. The first call makes it |
| `settings->readOrNull("theme.txt")` | The text of a file, or null at the first start |
| `settings->replace("theme.txt", "dark")` | Replaces the file in one step, or creates it |
| `io.app("logs")->append("notes.log", line)` | Adds to a log |

| Question | Answer |
| --- | --- |
| Where is it? | `~/.config/acme/notes` on Linux, `~/Library/Application Support/acme/notes` on macOS, `%APPDATA%\acme\notes` on Windows. `.path` has it |
| Which name? | `name` in `kscript.json`. Without one there it is `kscript/` and the file name of the script |
| Another kind, such as `io.app("temp")`? | An error when you build |
| What does the flag allow? | These five folders and [nothing else](security.md#folders-of-an-application) |
| In a test? | `kscript test --app-data` gives each test file empty ones |

⚠️ On macOS `config`, `data` and `state` are one folder. Use other file names in each.

A whole script and all calls: [kscript/io](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-io/README.md#folders-of-your-program).

## Pictures and other bytes

⚠️ Needs a KScript newer than 0.16.0.

```kscript
import "kscript/io" as io

let picture = io.readBytes("cat.png")
if not io.writeBytes("copy.png", picture) => throw Copy "Could not write copy.png"

let size = io.info("film.mp4")?.size ?? 0
var at = 0
while at < size {
    io.appendBytes("backup.mp4", io.readBytes("film.mp4", from: at, length: 1048576))
    at += 1048576
}
```

| Call | What it does |
| --- | --- |
| `readBytes(name, from, length)` | The file, up to 64 MiB without a length, or a part of it, up to 1 MiB |
| `readBytesOrNull` | For a file that may be missing |
| `writeBytes`, `replaceBytes`, `appendBytes` | As for text, with the same flags |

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

To choose who may have a file, answer from a handler with [`routes.file`](http.md#files). It sends a file of any size below `--read`.

## Limits

- A whole file of up to 64 MiB is read, written or replaced, if the [memory budget](security.md#memory-budget) has its room. Text is UTF-8. A part of a file, what is added to one and `readTextOrNull` take up to 1 MiB. `copy` takes any file up to 64 MiB.
- A list holds about 6,000 files and folders, fewer when their names are long. `more` says that there are others.
- The folder you allowed can never be moved or deleted.
- With `--edit` a script can change any file in the folder. Do not allow the folder that your scripts are in.
- Cloud buckets are in [`kscript/bucket`](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-bucket/README.md). [`client.download`](http.md#files-of-other-servers) fetches a file into the `--write` folder.
- Links are refused.
- Use folders that only your program and its operator can change. The checks [cannot stop](security.md#changing-files) everything that another process can do during a call.

For records you need to change or query, use a [database](database.md).

Reference: [kscript/storage](https://kscript.orimovo.co.uk/docs/lib/storage/) and [kscript/io](https://kscript.orimovo.co.uk/docs/lib/io/).
