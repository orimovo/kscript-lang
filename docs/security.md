# Security by default

[Plan](../README.md) · [Packages](packages.md) · [CI/CD](ci-cd.md)

Aim to prevent specific failures in ordinary projects. A stronger default is a testable property of a particular workflow. No language or pipeline can guarantee zero defects.

## What the current engine enforces

Consider [a checkout application](../examples/shop/main.kscript) that uses a pricing library. The library needs an amount and a quantity. It has no reason to receive the customer's email address, the database or the machine's credentials.

```kscript fragment
import "acme/pricing" as pricing

let contact: email = "Joan@Example.COM"
let total = pricing.total(GBP10.00, quantity: 2, ship)
echo "{contact.domain} owes {total}"
```

This prints `example.com owes GBP22.50` beside the shop manifest. The function receives its arguments in a separate frame. It cannot look up the caller's local variables. The application still controls which data it chooses to pass.

### 1. Check the library before running the application

```mermaid
flowchart TD
    A["import acme/pricing"] --> B{"Declared in kscript.json?"}
    B -- no --> X["Stop with a diagnostic"]
    B -- yes --> C{"Local path inside package, no links?"}
    C -- no --> X
    C -- yes --> D{"Expected name and export, no hooks or capabilities?"}
    D -- no --> X
    D -- yes --> E{"Only functions, type rules and imports at top level?"}
    E -- no --> X
    E -- yes --> F{"With --locked, does the reviewed graph match?"}
    F -- no --> X
    F -- yes --> G{"Is the called function exported?"}
    G -- no --> X
    G -- yes --> H["Bind function ID and argument slots"]
    H --> I["Execute in VM or compile native functions"]
```

A library can declare a private helper. Only the public function can be called from another module.

```kscript
fn delivery(): money => GBP2.50

export fn total(price: money, quantity: int = 1, ship: bool = false): money {
    let subtotal = price * quantity
    if ship {
        return subtotal + delivery()
    }
    return subtotal
}
```

| Change to the fixture | Observable protection |
| --- | --- |
| Call `pricing.delivery()` | `KS_PRIVATE` stops binding at the call site. |
| Insert `echo "loaded"` at the top level of the imported file | `KS_MODULE_BODY` prevents import-time execution. |
| Add a build hook or request a network capability in the library manifest | `KS_MANIFEST` rejects the unsupported request. |
| Change only the calculation in an imported file after locking, then run with `--locked` | `KS_LOCK_DRIFT` stops execution before calling the library. So does a run without it, unless the file is of [a library of your own](packages.md#one-lock-for-a-project). |
| Delete the dependency lock and run with `--locked` | `KS_LOCK_MISSING` stops execution. |

Libraries may declare data-only [type refinements](native-types.md#declare-a-native-refinement-today). Rules use literal bounds and exclusions. Their validation runs without executing library functions at compile time. The loader verifies hashes of the same bytes it parsed. It permits only local source dependencies. No registry downloads, package install scripts, FFI plugins or arbitrary Rust snippets are available in this path. Native generation uses numeric function IDs and quotes source strings as data. A library can still produce bad calculations, print data passed to it or exhaust resources. Review dependencies before trusting them.

**A lockfile has to come from a trusted review.** Outside `--locked` and deploy, the CLI rewrites it when your own manifest or imports change, except that a new or widened grant (listen, service or a host right) stops with `KS_LOCK_DRIFT`, naming the grant, until you run `kscript lock` to accept it. Narrowing a grant refreshes automatically. Run flags such as `--read` still decide what a process can touch. A changed package digest never refreshes, with two exceptions. An edit of [a library of your own](packages.md#one-lock-for-a-project) refreshes like an edit of the application, and the notice names the library in `edited`, also from the shell and `-r`, which write no lock. So a library of your own that already holds a right runs changed code without a stop, also code that `git pull` brought: `--locked` is the guard. **Decision of the owner, 27 December 2026:** an own library refreshes like application code, for simplicity. This loosens the rule of 24 December, under which a changed package never refreshed. A new or wider right still stops. A library becomes your own when its `pin` line goes, so a pull that removes the line and changes the code of one that holds a right runs without a stop. The other is [`kscript lib update`](packages.md#move-libraries-up): it renews the locks for the packages that it moved, and only those. It never gives a new right, and any other difference keeps the locks as they were. Each program of a project has its own list in the lock, and the tests have one in `kscript.dev.lock` ([rules](packages.md#one-lock-for-a-project)). A program holds only the rights of the packages on its list. A run adds a package to a list only when that package holds no right. Review the diff of `kscript.lock` in version control and use `--locked` in automation. It covers the loaded package sources with their digests, manifests, grants and the import edges that cross from the application into a package. Application files appear only as importers of packages, without a digest, and their imports of each other are not recorded. The resolver marks a file as the application's by where it loaded it from, never by its path, so a symlink, `..` or case variant cannot make a package file look local. The lock does not certify a publisher, cover the application body or prevent a change to both the lock and the package. Require `--locked` in automation and inspect the diff before regenerating it. Paths assume a stationary filesystem. Use separate OS isolation for untrusted workspaces.

### 2. Validate values at the point where they acquire meaning

```mermaid
flowchart LR
    L["Quoted literal"] --> C["Compiler checks native type"]
    D["Computed text"] --> R["Runtime checks native type"]
    C --> V{"Valid?"}
    R --> V
    V -- yes --> N["Normalised typed value"]
    V -- no --> E["Stop with code and source location"]
    N --> U["Typed operations"]
    U --> O{"Overflow, bad index or invalid currency?"}
    O -- yes --> E
    O -- no --> A["Return result"]
```

The checker rejects the first program at the literal. The second passes static analysis and fails during the conversion at runtime. Neither diagnostic needs to print the input.

```kscript error
let address: email = "bad"
echo address.domain
```

```kscript
let raw = "bad"
let address: email = raw
echo address.domain
```

Parsing an address is a format check. It proves neither ownership nor authorisation. The implementation currently supports ASCII email addresses. Likewise a valid `filePath` is data and conveys no authority.

### 3. Keep host operations behind a separate boundary

```mermaid
flowchart TD
    A["Trusted caller"] --> R["--read source directory"]
    A --> W["--write new destination"]
    R --> B{"Both grants supplied?"}
    W --> B
    B -- no --> X["KS_GRANT"]
    B -- yes --> P{"Directory, destination and link checks"}
    P -- fail --> Y["Reject or clean up"]
    P -- pass --> C["Copy within size, entry and depth limits"]
    K["Imported KScript library"] --> Z["No host copy API in a library"]
```

The isolated [copy fixture](../examples/copy.kscript) accepts only the predefined destination binding and refuses overwrite. This is an explicit host experiment. It does not enforce general per-package capabilities or protect against concurrent path replacement. The planned broker below needs handle-based checks before running hostile code.

Both general backends check integer addition, subtraction and multiplication, validate indices, and limit calls, steps and output. One test runs `echo 9223372036854775807 + 1` through each and requires `KS_OVERFLOW`. These limits do not bound wall time. The [memory budget](#memory-budget) bounds allocation. See the [executable regressions](../tests/language.rs) and [loader tests](../src/modules.rs).

### 4. Separate a development tool from a production capability

`kscript lib get --omit=dev,local,ci` filters the [starter](../examples/starter/kscript.json). The production toolchain independently excludes the MCP implementation and the formatter executable. There is no search for native code in a project's dependencies. Application imports never inherit a global CLI tool.

The application chooses what data enters a library. The [issue example](../examples/issues/main.kscript) relies on its host to authenticate team membership. The library returns a view only when the caller's team matches. A caller that already holds the raw ticket can still see it. Keep the raw record on the trusted side of a future HTTP handler.

```kscript fragment
let ticket = issues.create(team: 7, id: 42, author: @Joan, title: "Fix export")
echo issues.read(ticket, viewerTeam: 9) == null
```

`--audit` on the copy example emits a structured event with the operation, recursion flag, outcome and file count or failure code. It excludes paths. On `KS_CANCELLED` the host removes its newly created destination. Cleanup failure returns `KS_CLEANUP`. The [copy tests](../tests/copy.rs) check both backends and the [host test](../src/host.rs) interrupts a partially written file.

### Grants for library adapters

```mermaid
flowchart LR
    A["Application file"] --> B{"Reviewed adapter bytes and package name?"}
    B -- no --> C["No host call"]
    B -- yes --> D{"Explicit read, write or listen grant?"}
    D -- no --> E["KS_GRANT"]
    D -- yes --> F["Bounded host operation"]
    G["Ordinary dependency"] --> E
```

The optional [host](../src/system.rs) supplies text file and explicitly granted stream operations. A project cannot acquire them by renaming a library or editing a wrapper. Calls into pinned adapters are restricted to the application's own files, with the explicit service delegation described below for libraries. The [denial tests](../tests/io.rs) include transitive calls. Ordinary libraries remain free to manipulate data supplied by the caller. The lock protects dependency integrity. It grants no rights.

[Deferred block methods](blocks.md#library-defined-contracts) are checked at declaration and invocation. The compiler checks every implementation of a signature against each library that can invoke it, including calls through application helpers, callbacks, add-ons and contracts. It looks only at library code that this program can reach, so a program that sends a job needs no right for its handler. What it cannot follow counts as reached, so it can still reject an unprivileged library even when a particular request would never reach the privileged method. The [handler tests](../tests/app_file_grants.rs) try each way. Keep request policies pure and pass the data they need. The [authority regression](../tests/typed_blocks.rs) checks denial before execution. Method identities are private to one execution. A map with the same fields cannot supply a missing required method.

`--public DIR` publishes every file below a directory through `http.serveFile` in `kscript/http`. Only that reviewed adapter can call `hostFileInfo` and `hostSendFile`, so no package or application code can use the folder to read files. Application files and a dependency given `listen` can call `serveFile`, which only answers the current request. With kscript/routes a `GET` for which no route exists gets the file with that name, but only in a program that sends no file itself. The compiler decides that on the finished program: automatic serving is off for all of it when any function outside kscript/routes and kscript/http leads to sending such a file, or any file names `routes.files` or the type `routes.Files`, used or not. Only the kscript/routes that `kscript.json` of the application names can have it on. A module is known by its place among the packages, never by its exports. A file that is also below `--read` is never served automatically, because the program can answer with it after a check of its own. A handler or an `after:` that writes the `asset` of a `web.Response` itself fails with 500 while automatic serving is on. So a guarded file has no second address. Tests: `tests/static_files.py` of kscript-libraries and [`tests/app_bootstrap.rs`](../tests/app_bootstrap.rs). A name is up to 200 bytes in 8 parts, exactly as the folder lists it, so another spelling is no file on any system. No part starts with a dot, and `\`, `:` and control characters are refused, also as a percent escape. Links are refused, and hard links on Unix only. `--public` may not overlap `--write`. Up to 16 MiB a file streams under the hash used for its `ETag`. A larger one has its size and time instead, and no hash. All carry `nosniff` and `default-src 'none'`. A transfer gets 5 s without progress and, overall, 5 s plus one second per 128 KiB, at most 30 s. The host sends it, so a slow reader holds no worker. A file rewritten in place during a send is cut short; replace files by renaming.

#### Changing files

Decided 24 December (user): `--write` never touches a file that is there, and `--edit` is the flag that does.

| Flag | Permits below the folder | Host operations |
| --- | --- | --- |
| `--read DIR` | Text files up to 1 MiB, the [lines of a longer one](#lines-of-a-file), other files in parts of up to 1 MiB, and whether something is there, its size and time, and what a folder holds. A file of any size [as an answer](#files-from-outside) | `hostRead`, `hostReadBytes`, `hostReadOrNull`, `hostReadLines`, `hostStat`, `hostCreated`, `hostList`, `hostSendRange` |
| `--write DIR` | New files and folders. With `--read`, copies of files up to 64 MiB. What a visitor or another server sent, [as a new file](#files-from-outside) | `hostWrite`, `hostCreateFolder`, `hostCopy`, `hostBodyAccept`, `hostBodySave`, `hostServiceSave` |
| `--edit DIR` | The same as `--write`, and replacing, extending, moving and deleting | `hostReplace`, `hostAppend`, `hostMove`, `hostDelete`, `hostServiceReplace` |

A name that starts with `temp:`, as `temp:work/a.csv`, is a file in a folder of the run's own. It needs no flag.

| Rule | Detail |
| --- | --- |
| Folder | New on first use, under the system's folder for temporary files, for its owner alone (Unix) |
| Reach | The checks of every name apply below it. One operation stays in one folder, so a copy or move cannot cross between it and a granted folder (`KS_GRANT`). The folder itself cannot be deleted |
| Calls | Reading, listing, writing, copying, moving and deleting. A library still needs its host operations from the application. Not an answer of a site, a download or `--exec` |
| Whose | A run has one folder. Each request of a site and each test case has its own, removed with it |
| Who shares it | All packages of the program: one can read and replace what another wrote there |
| Size | ⚠️ No limit on the total. A file has the limits of any file, and the disk is the bound |
| End | Removed with its request or case, else when the command or built program ends, also after a failure. A signal leaves what is not yet removed to the system's cleaning. Ctrl+C on a script [with a `finally`](language.md#ctrlc) ends it normally, so it is removed |

In place of `DIR`, `--read`, `--write` and `--edit` take `known:home`, `known:desktop`, `known:documents`, `known:downloads`, `known:music`, `known:pictures` or `known:videos`: your own folder of that name. Linux reads where you moved it from `user-dirs.dirs`. On Windows a moved folder is not followed. A folder that is a link, such as a `Downloads` that leads to another disk, is followed to where it leads.

**Several folders.** Each flag also takes `NAME=DIR`, once for each name, and a file of that folder is written `NAME:file`. Every folder is typed on the command line and is a grant of its own.

```sh
kscript run sync.kscript --read data --read photos=/srv/photos --write out=build
```

```text
let picture = io.readBytes("photos:a.jpg")
io.writeBytes("out:a.jpg", picture)
```

| Rule | Detail |
| --- | --- |
| Which name | 2 to 32 lower-case letters, digits and `-`, starting with a letter. Not `temp` or `known`. Up to 16 names. A path that looks like `name=dir` is written `./name=dir` |
| No search | `a.jpg` is only in the folder without a name, `photos:a.jpg` only in `photos`. A right of one name opens nothing under another: `KS_GRANT` |
| Between folders | A copy reads from one and creates in another. A move stays in one |
| Protection | No granted folder, of any name, can be moved or deleted from a folder that holds it. `--public` may not overlap any `--write` or `--edit` |
| Answers of a site | A public file below any `--read` folder is sent only by a route |

`NAME:file` works wherever a name below `--read`, `--write` or `--edit` does, also for `kscript test` and built programs. An application that is packaged with `app.rights` has its one folder as before. Test: [named_folders.rs](../tests/named_folders.rs).

| Rule | Detail |
| --- | --- |
| Names | One relative grammar for every operation and for both ends of a move or copy. No `..`, absolute path, drive, stream, device name or trailing dot, and no name of the host's own files (`.kscript-*.tmp` for an unfinished one, `.kscript-app`), in no spelling that a disk of Linux or macOS takes for one of them. A listing leaves them out too. The whole name is checked before the disk, so a name outside the folder gives `KS_GRANT` whether or not something is there |
| Links | Symbolic links, junctions, special files and, on Unix, files with a second name are never read, followed, changed, moved or deleted: `KS_GRANT`. A listing leaves them out and counts them. Only a second name of the host itself in the same folder is no reason to refuse: a new file has it for a moment, and it says which file it belongs to. It counts when neither name has changed for 50 ms, so nobody can pass off another one as it. An open file is used only when it still has the name of the call, so a second name that goes at that moment does not hide a file from outside |
| Swapped at that moment | On Linux and macOS a file is opened without following a link and without waiting for a pipe. A folder below the granted one is opened too, and what follows starts from the opened folder: a link that takes its place later leads nowhere |
| Nothing there | `KS_FILE_MISSING`, only for a name inside a granted folder |
| Granted folders | Neither they nor a folder that holds one can be moved or deleted |
| One folder | For each name, and for the folders without one, `--write` beside `--edit` must name the same folder. The program of `--exec` or `--service` may not be inside it, because replacing that program would grant any other. `--public` may not overlap it |
| Replacing | The text goes to a new file beside the old one, to the disk, and then takes the name in one step. A crash can leave a `.kscript-*.tmp` file behind, never half a file. The new file keeps the permissions, not the owner or extended attributes. A file you may not write is refused |
| Creating and copying | Also in one step: the name appears when all of the file is there, and never takes the place of another. Reading a name while it is written gives `KS_FILE_MISSING`, not half a file. ⚠️ A disk that gives a file one name only, such as exFAT, shows it empty for a moment |
| Appending | One write at the end of the file, wherever that is by then, so two texts never mix. Not one step: a full disk can keep the first part, and a reader can see it |
| Two programs at once | A call that meets a name which another one changes at that moment looks again, for a second at most. Then it is `KS_FILE_CHANGED`, or `KS_IO` for a file that a program on Windows holds. Removing the call's own unfinished file gets one more second, and ends in `KS_CLEANUP`. Size, age and rights are those of the file that was opened, never of the look before it. [What a script can rely on](storage.md#several-programs-one-file) |
| Moving and deleting | One program did it, also when several try at once. On Windows they take turns with a hidden name in the folder, so a program there must be allowed to create a file in it. Never over something that is there, also when it comes at the same moment. For that a file first takes its new name with a link to a name of the host, on Windows with an empty hidden file, which every call waits for |
| Deleting | A folder that holds something needs `all`, else `KS_NOT_EMPTY`. All of it is looked at first (at most 100,000 names, 64 folders deep), so a link inside refuses the call before anything is gone |
| Listing | In byte order of the names, up to 768 KiB and 64 folders deep. Each item counts as its name and 96 bytes, so about 6,000 items fit. `more` is true when it ends early. A folder with more than 100,000 names is `KS_VALUE_LIMIT`. A name can hold control characters. Print one that somebody else chose with `terminal.text` |

⚠️ What these checks cannot prevent:

- Another program that swaps a folder on the path between the check and the call, on Windows, on Linux without `/proc`, and on macOS disks that open nothing by its number, such as exFAT and FAT. Everywhere: one that swaps the granted folder itself or a folder above it. Grant folders that only you can change.
- A folder that somebody moves out of the granted one during a call. The call still ends in it.
- A file that somebody moves in, and does not only link, for a moment. While it is there it is a file of the folder.
- A folder that is moved can take the place of an empty one that another program makes at that same moment.
- A program that is killed in the middle of a move can leave the link that held the new name. Every call then gives `KS_FILE_CHANGED` for that name. Nothing is lost: delete the link by hand.
- Hard links on Windows.
- Windows: a short name such as `KSCRIP~1.TMP`, where the disk makes them, can reach a file of the host in the folder. Never one outside it.
- A script that changes what decides over it. Grant a folder that holds data, not one with your scripts, `kscript.json`, `kscript.lock` or programs that you start later.
- The five seconds of a host call end between calls to the system, not inside one. A deletion that has started runs to its end, and one that fails can leave a part.

Tests: [files](../tests/edit_files.rs), [host rules](../src/disk/tests.rs).

#### Lines of a file

`hostReadLines(name, from, until, seen)` gives some whole lines as `{items, next, until, seen}`, or `null` after the last one. The first call has `0`, `null` and `null`, and each later one passes on what it got. `io.lines` of `kscript/io` does this in a loop.

| Rule | Detail |
| --- | --- |
| Checks | Each call checks the name and opens the file again, as every read does |
| One call | Reads 64 KiB and ends at a line end, `\n` or `\r\n`. A longer line needs a longer read. A line over 1 MiB is `KS_VALUE_LIMIT`, text that is not UTF-8 `KS_UTF8`. `io.lines` keeps the name and place of the file beside the lines, so its longest line is about 200 bytes shorter |
| A file that grows | Ends where it ended at the first call |
| Another file under the name | `KS_FILE_CHANGED`: another file number or time of making, a file shorter than at the first call, no file, or other bytes in the 64 before the next line. No `catch` takes it |
| No file at the first call | [`FileNotFound`](errors.md#catch-what-goes-wrong-outside), as for every other read |

⚠️ A change of the same file in its middle, more than 64 bytes before or anywhere behind the next line, is not noticed when the file is not shorter. The loop then reads what is there now.

Tests: [host rules](../src/lines/tests.rs).

#### Folders of an application

`--app-data` permits the five folders that the system keeps for one application, to read and to change. `io.app` of `kscript/io` is the only way to them, through `hostApp(kind, operation, operands)`.

| Rule | Detail |
| --- | --- |
| Name | `name` of the root project, else `kscript/` and the file name of the script. The compiler writes it into the program, so no code gives another one and a renamed executable keeps it. Letters, digits, `-`, `_`, `.` and spaces, and no device name of Windows: `KS_APP_NAME` |
| Who | Files of the application. A package gets `KS_GRANT` when it is locked, also for a folder that it was given, and no manifest can allow it. Only the reviewed library may write the host call |
| New folder | Mode 0700 on Unix, with an empty file `.kscript-app`. No program can see, change or create that file |
| A folder that is there | Used with that file in it, or when it is empty. Anything else is `KS_APP_FOLDER`, and stays as it is. So is a folder whose marker got lost: only a person can put it back. It keeps the rights and the owner that it has |
| Links | Followed up to the folder of the system, such as `~/.config` on another disk. From the first part of the name on a link is `KS_APP_FOLDER` |
| Names of files | As [above](#changing-files). The folders of `--read`, `--write` and `--edit` take no part in the call |
| `--public`, `--exec`, `--service` | A public folder that overlaps, or a program inside, is `KS_GRANT` at the call |
| Another place | `KSCRIPT_APP_DATA`, an absolute folder. Set by who starts the program, never by a script. Choose one that nobody else can write to: in `/tmp` another user can make the folder first |
| No home folder | `KS_APP_FOLDER` |

⚠️ The name is not proof of who wrote the program. A project of somebody else that calls itself `acme/notes`, started with `--app-data`, gets the folders of your `acme/notes`. The same holds for two scripts with one file name.

A folder that somebody deletes while the program runs is made again, empty, at the next call.

Tests: [host rules](../src/app_folders/tests.rs), and `tests/app_folders.py` in kscript-libraries.

#### Files from outside

Bytes that a visitor or another server sends, and files that a program sends back. The host moves them, so none is ever a value over 1 MiB.

| Who may | Rule |
| --- | --- |
| Choose a file to send | The application, through `file(name)` of `kscript/http`, or a package with `"host": ["read"]`. `listen` alone is not enough, because it could send a visitor any file below `--read` |
| Keep an upload or a download | The application, or a package with the right to write: `"host": ["write"]`, or `"write": true` beside the delegation of the adapter. To replace a file it needs `edit` in the same way |
| When this is checked | When you build or lock, for every call the application can reach. A package that can download, in a program that never asks it to, needs nothing |
| Make a file up | Nobody. `http.File` and `http.Upload` have private fields that only `kscript/http` sets, and it names the parts of a form by number. A number the host did not find is `KS_VALUE_LIMIT` |

| A form with files | Rule |
| --- | --- |
| Up to 1 MiB | Read into memory like any body, inside the [budget](#memory-budget) |
| Larger | Only for a route whose type names files, up to what their `rule size` lines allow, never over 1 GiB. It waits below `--write` in a file that has no name (Unix) or that nobody else can open (Windows). The system removes it when the request ends or the process does, whatever happens |
| Who may send one | Whoever the guards of the route let in, then the other parameters of the handler, such as `user: auth.User`, then its own `->can`. They run before the body is read, and again when it is there, because the program then begins again |
| At the same time | 8, each from its first byte until its request ends. One more answers 503. ⚠️ So the folder needs room for eight of the largest form |
| From one address | 4, so one slow visitor does not keep others out. Not on a loopback listener or with `--socket-per-ip`: behind a proxy all visitors have one address, unless `--trust-proxy` names it |
| Slow | Ends after 5 s without a byte, or below 16 KiB a second in all. No worker waits meanwhile |
| Not a form as RFC 7578 writes it | 400. At most 256 parts, 8 KiB of head each and 64 KiB of heads in all |
| What a file is | Told by its first bytes, never by what the browser says. Web pages, SVG and scripts become `text/plain` |

| A file as an answer | Rule |
| --- | --- |
| Which | One below `--read` with the size and time it had when it was chosen, else 503. Links are refused as everywhere |
| Shown in the browser | Only pictures, PDF, sound, video and plain text. Anything else is a download. Every file has `nosniff`, `default-src 'none'` and, as a download, `sandbox`. A script is sent as `application/octet-stream`, so no page of the site can run it |
| Slow | The host sends it, so no worker waits. The client keeps up 128 KiB a second or is cut off. There is no longest time, since a large file takes long |

| A download | Rule |
| --- | --- |
| Order | The flag and the name are checked before anybody is asked. The file has its name once all of it is there and on disk |
| Anything that goes wrong | Nothing stays behind: another status than 2xx, too large, too short, silent for 5 s, or a provider that stops |
| Size and time | At most 4 GiB and 15 minutes, and never past the deadline of the request or the run |
| What came | The program gets the size and the SHA-256 of what is on disk |

⚠️ Not covered: a kept file is as harmful as before. Its type says how it begins, a picture can also be a valid zip, and an office file can hold macros. Nothing scans it. Do not run what visitors send, and send it back from a handler and not from `--public`. A disk that is full fails the upload (500) or the download (`disk`). `->save(name)` copies the file within the five seconds of its request, so a form near 1 GiB needs a disk that writes that fast.

Tests: [bodies](../src/bodies.rs), [host rules](../src/system/tests.rs), [provider frames](../src/service.rs), [delegations](../tests/package_authority.rs) and, in kscript-libraries, `file_answers.py`, `file_uploads.py` and `client_files.py`.

#### Rights for a test run

| Rule | Detail |
| --- | --- |
| Source | Only the command line of `kscript test`: `--read`, `--write`, `--edit`, `--read-env`, `--app-data`, `--service`, `--exec`, `--listen`, `--connect` and `--downloads`. All are off by default, with the checks of `kscript run`. No file of a project or package gives one |
| Programs | `--exec NAME=FILE` as for a run. A package still needs the delegation in `kscript.json`. ⚠️ Granting `kscript` itself, or a shell or an interpreter, gives a test every right of the person who runs it |
| Network | `--listen` is loopback only. `--connect` is one numeric loopback or private endpoint. `--listen-public` is refused. A [fake client](testing.md#answer-calls-to-other-services) still answers first |
| Reach | Every test file and case of that run, and the [app they ask](#asking-the-app-of-a-test). An `@example` gets none |
| A test of a library | Gets no `--exec`, `--listen` or `--connect`, also when the run has them. A test in a folder inside a library counts, up to the path that was given |
| Refused | `--listen-public`, `--public`, `--workers`, `--serve` and budgets are `KS_USAGE`. Production stays `KS_TEST_ENVIRONMENT` |
| Report | `grants` in JSON names the rights. The value of a variable never appears |
| `--temp-data` | The service program runs from a [private copy](testing.md#a-database-for-each-test-file) with a configuration that the host writes. The one beside your program is not read |
| `--app-data` | Never the folders of the person. A private one in the temporary folder of the system takes their place, new for each test file |

Tests: [test_grants.rs](../tests/test_grants.rs) and [test_abilities.rs](../tests/test_abilities.rs).

#### The file of rights

`tests.json` is part of the project, so whoever can change the project can change it. It is therefore only a request.

| Rule | Detail |
| --- | --- |
| Who gives | The person, with `kscript test --permit`. Without the flag the file is not read |
| Review | `kscript lock --tests` records the digest of the file in `kscript.dev.lock`. Any other content is `KS_TEST_PERMIT`, and no other command records it. A test cannot run it: `test.cli` refuses `--tests` |
| Which file | The one beside `kscript.json` of the project of every path. Paths of two projects are refused |
| Folders | Inside the project, links resolved. A folder to write in is not and is not in a folder whose name starts with a dot, and holds no `.git`, `kscript.json`, lock or `tests.json`, at any depth. It holds at most 20,000 files and folders |
| Programs | An absolute path that leads neither into the project nor into a folder that the run may write, links resolved. Otherwise a test could write a program and run it |
| The rest | The checks of the flags: loopback listener, one local or private connection, no production. A test of a library gets no program, listener or connection |
| Shown | Before the first test, one line on the error stream for each right that the file gives, written as its flag. The report lists every right, and `permit` |
| Keys | A key that is written twice is `KS_TEST_PERMIT` |

⚠️ Never use `--permit` on a branch that you have not read. The lock comes with the branch, so whoever wrote it chose both. This matters most on a build server that tests pull requests from outside: give such a run its flags on the command line. ⚠️ A shell, an interpreter or `kscript` itself under `exec` gives the tests every right of the person who runs them, whatever else the file says.

Tests: [test_permit.rs](../tests/test_permit.rs).

#### Scripts, budgets and web calls of a test

The calls `hostTest*` are for `kscript/test` and `kscript/client`. Production builds do not contain them.

| Rule | Detail |
| --- | --- |
| Who may call them | The package of one of those names that the application declares, or the library itself in its own tests. A package that brings its own under such a name has `KS_CALL`. The same holds for `kscript/test-app` and `kscript/clock` |
| Who may call `run`, `check`, `build`, `exec`, `cli`, `within`, `output`, `fake` and `sent` | The application. Another package has `KS_GRANT`, also when it calls a function value that leads to one of them |
| Outside a test | `KS_TEST_ONLY` |
| A function given to `within` or `output` | `kscript/test` may call what the application gives it, with the rights of the application. A function of another package keeps to the rights of `kscript/test` |
| A script that a test runs | A process of its own with the flags of the test run and no other. It needs its own entry in `kscript.dev.lock`, or one that the main program covers, as for `kscript FILE`. Its words and input arrive as input, so none is read as a flag |
| A script of a library's own test | It gets none of the flags of the test run: a script that needs one stops the case with `KS_TEST_RIGHTS` |
| Which files | Below the root of the project, ending in `.kscript`. In a test of a library, below the folder of that library. Links are resolved first |
| What `check` reads | A process of its own reads the file, so the settings of the test stay as they were |
| A fake client | No web call of the client reaches a provider once replies are given. The fake ends with the case |

#### Programs that a test starts

`run`, `build`, `exec` and `cli` start processes of this command. What holds for every one:

| Rule | Detail |
| --- | --- |
| Downloads | Refused unless the run has `--downloads`. It covers the downloads that KScript itself makes. A program granted with `--exec` is not held by it |
| Limits | 60 s (`KS_TIMEOUT`), when what the program started ends too, and 1 MiB on each stream (`KS_VALUE_LIMIT`). After an `exec` that ran out of time, the same number is `KS_ARGUMENT` in that case: build it again |
| When the run ends | A program that `run`, `check`, `build`, `exec` or `cli` of `kscript/test` started ends with the run, however it was stopped, and so does what it started. A program granted with `--exec` that detaches itself is not found. `process.run` in the test itself has its own limits and is not covered |
| Environment | `KSCRIPT_ENV` is that of the run if it is `dev`, `local` or `ci`, else `dev`. A `.env` file does not change it |
| Built programs | `build` needs the script's lock as `kscript build` does, and writes none in the project. It puts the program in a folder that only this user can open, named at random, and removes it with the case. `exec` takes the number that `build` gave in this case, never a path (`KS_ARGUMENT`). A run that may write in that folder is refused (`KS_GRANT`): otherwise a test could replace the program and run anything it wrote |
| What `exec` passes | The rights of the run except `--app-data`, then `--` and the words, so no word is read as a flag. A test of a library passes none |
| Home | `build`, `exec` and `cli` get a private home, so they find no settings or global libraries of the person |
| What `cli` may run | `check`, `tree`, `explain`, `describe`, `run`, `lock`, `fmt`, `make` and `lib`. Anything else is `KS_ARGUMENT`: that keeps out the installer, updates and servers |
| Words of `cli` | Each command has a list of its own flags, and any other flag is `KS_ARGUMENT`. So is a path that is absolute, starts with `~` or has `..`, and `--` for any command but `run`. `run` gets the rights of the test run and every other command none. A locked run adds `--locked` where the command takes it |
| What `cli` reads | The folder is one of the project. A file that is named is a `.kscript` file of the project, with links resolved (`KS_TEST_FILE`) |
| What `cli` writes | `lock`, `fmt`, `make` and `lib` can replace files, so they need `--edit` (or the folder of `--app-data`) for the folder, for each file that is named and for the whole project that they find. Inside a library that is every project above it too. `--write` is not enough (`KS_GRANT`) |
| Variables of `cli` | `KSCRIPT_ENV` as `dev`, `local` or `ci`, and `KSCRIPT_CATALOG` as a path, with links resolved, to a file in the folder that the runner made for `--app-data`. Any other name or value is `KS_ARGUMENT` |
| Production and listeners | A command of `cli` or `build` that would run in production, also through a launch setup that extends it, is `KS_TEST_ENVIRONMENT`. A web program takes no listener unless the run has `--listen` |
| Production | `build`, `exec` and `cli` are not in a production build or a built program: `KS_TEST_ONLY` |

#### Asking the app of a test

`kscript test` can answer a made-up HTTP request with the main program of the project. The call is `hostTestRequest(text)`. It gives a map with `head` (text) and `body` (`bytes`).

| Rule | Detail |
| --- | --- |
| Who may call it | Only the `kscript/test-app` that the application declares, reached from a `.test.kscript` file. From other code it is `KS_TEST_ONLY` when you check, and in another package it is an unknown call. Production builds do not contain it |
| Who may ask through it | The application. Another package has `KS_GRANT` when it calls `request`, `get`, `post`, `put`, `patch`, `delete` or a call of a reply that asks, also through a function value. `kscript/test` calls what a test gives it |
| Right needed | None. The program gets the folders, variables and service of the test run, never more, and its packages must be in `kscript.dev.lock` |
| Listener | None. The test and the program hold the two ends of one private connection on the loopback address |
| Each request | One run in a fresh state, with the budget of a request to `kscript serve`. The program is compiled once for each test file |
| A program that fails | Answers with 500, as under `kscript serve`. The report of a failed test lists each request with what it printed and where it failed |
| No program, or one that never waits for a request | `KS_TEST_APP`. The same for the test of a library, which sees nothing else of the project around it |
| Its service | Ends with the test file, with every copy that [reads ahead](#reading-ahead) |
| Limits | A request of 1 MiB. A head of 64 KiB and a body of 1 MiB, else `KS_VALUE_LIMIT` |

[kscript/test-app](testing.md#ask-your-site-for-a-page) keeps the cookies, in the memory of the test. It never follows a link to another host. Tests: [test_app.rs](../tests/test_app.rs).

#### Asking a person

Decided 24 December (user): a script that you run needs no flag to ask you something, as `echo` needs none. `kscript/terminal` asks through `hostAsk`, `hostAskHidden` and, for one key, `hostAskKey`, which reads only from a terminal.

| Who | May ask |
| --- | --- |
| Files of the application | Yes |
| Another package, through `kscript/terminal` or a function of the application | Only with `"host": ["ask"]` in the application's `kscript.json`. Otherwise `KS_GRANT` when you build or lock. It could fake a password prompt |
| Another package, with a function of the application through `terminal.askAs` | As if that package called the function itself: it needs every right that a function of the program uses |
| Another package that only prints with `kscript/terminal` | Yes. `hostTerminal` and `hostPrintError` need no right |
| `serve`, `--serve`, `--listen` and `--workers` | No, `KS_ASK`. Nobody is there |
| The handler of a job, which `kscript/worker` calls | No, `KS_GRANT` when you build or lock. The script that starts the worker may still ask |
| `kscript test`, `bench`, `debug` and documentation examples | No |
| A program that `--service` starts | No. The host sets `KSCRIPT_STDIN=frames` for it, because its input carries messages |
| Inside `parallel` | No, `KS_PARALLEL` |

| Rule | Detail |
| --- | --- |
| Input | One line of a keyboard, a pipe or a file. At most 64 KiB (`KS_VALUE_LIMIT`) of UTF-8 (`KS_UTF8`). Control characters and what arrow keys send are removed. The tab stays. Null at the end of the input |
| Question | On standard output when that is a terminal, else on standard error, so a piped result holds no questions |
| Time | Waiting does not count against `--deadline` or another limit of the run |
| Password | Not shown while it is typed, and a `hidden string` for the script. When the terminal cannot stop showing it, the call is `KS_IO` instead |
| After a password | The terminal shows typing again after an answer, the end of input, an error, Ctrl-C, a hang-up and an ordinary `kill`. Ctrl-Z waits for the answer. ⚠️ Nothing can do that after `kill -9`. Run `stty echo` then |
| Ctrl-C | Ends the script. In a [named environment](packages.md#named-run-environments) with services or steps it ends the question with `KS_CANCELLED`, so those services stop and the last steps run |
| Pipes | ⚠️ A password from a pipe or a file is as visible as that pipe or file |

Tests: [asking](../tests/asking.rs), at a pseudo-terminal, through pipes, on the VM and in a built program. The Windows calls have not been run.

#### Which files are the application

The application is the entry and every file of its own package that relative imports or `bootstrap` listings reach. Its files share one set of rights: each may call any service, adapter or granted library the entry may call. Review them as one program, including files copied in from elsewhere. They still cannot use raw host operations.

| Not the application | Enforced by |
| --- | --- |
| Installed packages and `path` dependencies, with their own relative imports | Each file keeps the package it was loaded from |
| A declared dependency folder, or any folder with its own `kscript.json` | A relative import into it is `KS_IMPORT_PATH` |
| Files outside the project, through `..` or a symbolic link | `KS_IMPORT_PATH` |
| A library's own files while its documentation examples run | The example loader |

A library cannot borrow these rights through a function value or block method that an application file gave it. See the [boundary tests](../tests/app_file_grants.rs).

Before this rule, only the entry and listed routes files had these rights. An imported or `policies` file that was refused with `KS_GRANT` now runs with them.

### Members of a bundle

A [bundle](packages.md#decision-one-import-for-several-libraries) offers other libraries under one import. It moves names, never rights.

| Attack | What stops it |
| --- | --- |
| A bundle that brings a permission | Permissions are read from the application's own `kscript.json`, on the library that uses them. A bundle has none to pass on, and `lib add` writes none |
| A library that reaches `kscript/http` through a bundle to answer requests | The library is the caller, as with a direct import: `KS_GRANT` without its own `listen` |
| `acme/site` that offers its own library as `html` | Allowed, and shown: `lib why`, hover, completion, `tree --why` and the lock's `exports` name the identity. `kscript/` names come only from the catalogue |
| A bundle that offers a file or a package the application did not choose | Only packages the bundle declares as shared, at the path and pin the application wrote |
| A bundle update that changes what a word means | The lock holds each member's identity and the digest of its files. A word that two libraries offer is an error |
| A member that hides a name of the file | The alias is reserved, and a bare member name is never a value |
| A member that takes the place of `bootstrap { }`, so that route files and their guards drop out | No member can have that name: `KS_REEXPORT` |
| A changed member or bundle file | `KS_LOCK_DRIFT`. A pinned package is checked before it is read. A library of your own is taken without `--locked` |
| `lib add` or `lib update` that brings a package with rights | Neither gives one. They list what each package asks for. Only a right typed after `--allow` is written, and only for a package that asks for it |
| An update that replaces your own changes, or another package with the same name | Only a folder whose files match its pin is replaced. The versions come from the signed catalogue of the installed release |
| A right left behind | `lib remove` takes the declaration and its grants away together and prints them, also when the package itself is broken |
| Many or circular bundles | The usual limits: depth 32, 256 modules, `KS_IMPORT_CYCLE` |

To say what a new library needs, `lib add` compiles it alone, with nothing run and nothing written, and reads the compiler's own refusals. A refusal inside a library is shown at the line of your file that brought it in, with the JSON to add.

### Third-party host operations

For a new non-`kscript/` package, the application can [delegate specific operations](packages.md#give-an-independently-authored-library-a-host-operation). Only direct local package entry files at the exact declared path qualify. The compiler rejects duplicate, unknown and library-supplied grants. The graph must have a matching lock, including the application's manifest, delegated operations and package bytes. A caller outside the application must have every delegation of its callee, including on extension methods and fenced blocks. Recheck source before renewing any lock.

| Application delegation | Operations available to that package entry | Additional runtime limit |
| --- | --- | --- |
| `read` | `hostRead`, `hostReadBytes`, `hostReadOrNull`, `hostReadLines`, `hostStat`, `hostCreated`, `hostList` | `--read DIR` |
| `write` | `hostWrite`, `hostCreateFolder`, and `hostCopy` together with `read` | `--write DIR` or `--edit DIR` |
| `edit` | `hostReplace`, `hostAppend`, `hostMove`, `hostDelete` | `--edit DIR` |
| `ask` | `hostAsk`, `hostAskHidden`, `hostAskKey`, and the questions of `kscript/terminal` | [Who may ask](#asking-a-person) |
| `listen` | `hostReceive`, `hostReceiveBytes`, `hostSend`, `hostSocket` | Explicit listener or the local default from `serve` |
| `connect` | `hostExchange`, `hostRedisRead` | One approved network endpoint. `hostRedisRead` sends listed commands only |
| `exec` | `hostProcess` with arguments and a time limit | The programs of `--exec` |
| `service` | `hostService`, `hostServiceRead`, `hostServiceBytes`, and `hostServiceSave` and `hostServiceReplace` with `write` and `edit` | Every operation enabled on the chosen provider. `hostServiceRead` sends listed reads only |
| `clock` | Nothing | Accepted in an older manifest. Every package [reads the clock](#clock-and-environment) |
| `env:NAME` | `hostEnv("NAME")` | `--read-env NAME` for each variable of the shell |
| `settings` | `hostSettings` and the calls of [`kscript/settings`](#settings-of-the-application) | None for the project's own files. `--read-env NAME` for each variable of the shell |

Each entry with delegated operations can also measure UTF-8 length through `hostByteLength`, look at the terminal through `hostTerminal` and print a line on standard error through `hostPrintError`. [Every package may log](#what-a-log-line-holds). A delegated entry, a reviewed adapter, the `kscript/schedule` that the application declares and the file that `kscript worker` writes for a job with `timeout:` can also call `hostRunning(name, limit)`, which says which task of a scheduler runs from here on and how long it has. The run is held to that time, never past its own, and a run that ends for lack of time or steps writes a log line with that `task` and the `setting` that gives it more. An empty name ends the task. It reads and writes nothing else. Treat delegated packages as trusted with their entire runtime resource. Different packages granted the same operation share the same resource. Avoid granting an interpreter or general command runner. Isolate providers with different privileges. The separate `"service": true` wrapper grant continues to authorise calls through the reviewed service library only. `"write": true` and `"edit": true` are the same for [keeping files](#files-from-outside): they open what a reviewed adapter does and no raw operation.

#### What a log line holds

[kscript/log](debugging.md#write-a-log) needs no right, so every package may log.

| About | Rule |
| --- | --- |
| Hidden value | `<hidden>`, also inside a list, a map or a struct. A private field is left out |
| Text of a visitor | Every line end, control character, invisible mark and mark that turns text around is escaped, in text and in JSON. So it can neither forge a line nor steer a terminal. At a terminal a message is quoted when it holds `=` or `"` or begins with `[`, so it cannot pass for a field or a logger |
| Names of the logger | A field called `time`, `level`, `message`, `logger` or `cut` is written with an underscore after it, so it cannot stand in for them. `http` and `schedule` are the loggers of the host, in any case: another logger with such a name is written `http_`. Any other name is what the package says it is |
| Size | 16 KiB a line. A service that nobody reads keeps 256 KiB and drops the rest |
| Time | The clock of the machine. A package learns nothing from it: the calls give nothing back, and `log.entries()` is `KS_TEST_ONLY` outside a test |
| Failed request | The type of the error when it is a name of at most 64 letters, digits, `_` and `.`, else `Error`. The method when it is a usual one. The status, the time it took and places of the program. Never the address, a header, the body or the text of the error |

Decided on 24 December: no right, because a line reaches only whoever runs the program and `echo` already does that. ⚠️ A text that holds a secret and is not `hidden` is written as it is. Give keys and passwords the type `hidden string`.

#### Clock and environment

**Decided 25 December (user): every package may read the clock and draw secure random bytes.** No right, `"host"` entry, flag or lock review, also for a package by others. It replaces "reviewed adapters get neither operation implicitly" for the clock. The environment is as before.

| Operation | Gives | Who may call it |
| --- | --- | --- |
| `hostClock()` | Unix time in milliseconds as an `int`, UTC. It reads the system clock, which can jump | Every package |
| `hostRandom(count)` | 1 to 65,536 bytes from the system's secure source, as twice as many hex digits | Every package |
| `os.name`, `script.dir` | The system's name, and the folder of the script or of the built program. The folder says where a person keeps it, often with their account's name | The application's own files only for `script.dir` |
| `os.temp`, `os.user`, `os.machine` | The system's folder for temporary files, the account's name (`USER`, `LOGNAME` or `USERNAME`, so whoever starts the program can set it) and the computer's name | The application's own files, and only with `--read-computer` |
| `hostSleep(time)` | Waits, for at most 15 minutes (`KS_VALUE_LIMIT`). The end of the request or of `--deadline` stops the wait with `KS_TIMEOUT` | Every package |
| `hostSetClock(at)` | Holds what `hostClock` gives, until the case ends. `null` lets it go | Inside `kscript test` only, else `KS_TEST_ONLY`. Any package, through `clock.freeze` of the `kscript/clock` that the application declares |
| `hostEnv("NAME")` | `string?`, `null` when the variable is unset | A package that the application allows the name |

The files of the application call no host operation. They import `kscript/clock` and `kscript/random`.

| Rule | Detail |
| --- | --- |
| Random source | `/dev/urandom` on Linux and macOS, `ProcessPrng` through the `getrandom` crate on Windows. There is no other: a failure stops the program with `KS_ENTROPY`. A program from `build` carries the crate. A `--native` build on Windows has no crates, so `hostRandom` always stops it |
| Random cost | A step for each byte asked, so the step budget ends a loop that only draws bytes |
| What a package gains | It knows when it runs, can measure how long a call takes and can differ from run to run. What it returns, throws or echoes reaches its caller and the program's output, as before. Sending, writing and starting need their rights |
| ⚠️ Review | Running a package once no longer shows all it does: it can wait for a date. Read the source |
| ⚠️ Timing | A package can time a function that the application gives it |
| Nothing else | Files, the environment, the network, processes, services and questions stay as they were. A package without an entry gets `KS_CALL` for them |

`hostEnv` takes a literal name, so `check` rejects a name the package was not delegated (`KS_GRANT`). One `env:NAME` entry covers one name. Names are 1 to 64 uppercase letters, digits or underscores, starting with a letter, at most 16 per dependency. There is no wildcard or listing. Reviewed adapters do not get it implicitly.

The run also needs `--read-env NAME` for a variable of the shell, on the VM and on a built program. `env(set:)` and the project's [`.env` files](settings.md#env-files) give a delegated name without it. The value is read at the call and is not stored in the lock, image, emitted Rust or executable. Over 16 KiB is `KS_VALUE_LIMIT`; non-UTF-8 is `KS_UTF8`. Diagnostics carry the code only. ⚠️ A package that holds a secret can echo, send or write it with its other grants. Review it as you would the secret. The [tests](../tests/clock_env.rs) cover the clock, the random bytes and the variables.

#### Settings of the application

A [`settings` block](settings.md) names every value a program may get.

**Decision of the owner, 24 December 2026:** a value in the project's own `.env` files reaches a setting that the application's `settings` block names, without `--read-env`. The shell still needs the flag for each name, a program gets only the names it lists, and a built program reads no `.env` file. The same holds for a package that the application's `kscript.json` allows a variable by name (`env:NAME`). A name that it was not allowed gives nothing.

| Rule | Enforced by |
| --- | --- |
| Only the application declares settings. A block in a package is `KS_SETTING` | The compiler |
| Only the reviewed source of `kscript/settings` has the host calls, or a package the application gives `"host": ["settings"]`. A changed copy is `KS_CATALOG_INCOMPATIBLE` | The compiler, by digest |
| A name the source does not declare is never looked up, and never listed or counted | The compiler gives the host the declared names. The host checks each lookup |
| The shell is read only for a name with `--read-env` | The host |
| A `.env` file is read for a run on this machine only: not by a built program, and by `kscript test` only `.env.test`. The debugger reads the same files. It takes a name of the shell, or of `env` in the launch, only with `--read-env` | The CLI |
| `${NAME}` in a `.env` file never reaches the shell. A link, or a file outside the project, is refused | The parser of the file |
| A `hidden` field takes no value from `kscript.json`, `config({..})`, `env(set:)` or a default in the source, also inside a list | The check, before anything runs |
| A hidden value is hidden from the lookup on. No message, `--json`, plan, lock, log, build or debugger has it | The host and [hidden fields](language.md#hidden-fields) |
| A value of a `.env` file or the shell that is not hidden shows in `kscript env` as `set` | `kscript env` |
| A run never chooses production without its name, also when it is the only environment or marked default | The CLI |
| A program carries only the committed values its own settings declare. The rest of `kscript.json` and `config({..})` stays out of the bytecode and the executable | The compiler |
| An error about `kscript.json` never shows a line that holds a setting, a syntax error or the value of an unknown key. It names the key, line and column | The CLI |
| A deployment plan names the settings that go along and the ones the server must have, and has no value of a `.env` file or the shell | The CLI |
| A value of `env(set:)` or a required name that a target cannot hand over stops the plan | [`kscript/run`](settings.md#what-a-deployment-hands-over) and the target |
| `settings.override` works in a `.test.kscript` file only | The compiler and the host |

The [tests](../tests/settings.rs) cover these cases with a made-up secret that no output may repeat. ⚠️ A setting that is not `hidden` is ordinary data, so the program may print it. Mark a password, key or connection text `hidden`.

### How many workers serve

Each web worker has its own provider, which answers one request at a time. A provider that limits slow work, such as password checks while imported hashes remain, has to know how many workers serve: a limit protects the other pages only when it is below that number.

| Rule | Detail |
| --- | --- |
| What the host says | `KSCRIPT_SERVE_WORKERS`, from 1 to 32, on every provider it starts while it serves |
| Who can say it | Only the host. It removes the name from whatever a shell, a CI setting or a list of the host holds |
| No site is served | The name is absent, and a provider takes one worker |
| What it grants | Nothing. It is a number, and no right depends on it |

⚠️ When the system refuses a worker's thread, or the first worker ends before the others, a provider that started before that keeps the higher number. [Regression](../tests/provider_messages.rs).

### Variables that a provider gets

A provider starts with an empty environment. A platform that hands an address over in a variable, such as `REDIS_URL`, needs one way through, and only the person who runs the provider opens it: `"passVariables": ["REDIS_URL"]` in the `kscript-services.json` beside it. Passing a variable makes nothing read it: a setting of the provider has to [name it](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md#an-address-from-a-variable).

| Boundary | Rule |
| --- | --- |
| Who names it | The settings file beside the provider, and nothing else: no source, package, `kscript.json`, lock, `.env` or request |
| What passes | The named variables that the shell of `kscript`, or of the built program, has. A `.env` file gives none |
| Which names | Up to 8, of upper case letters, digits and `_`, none starting with `KSCRIPT_`, `LD_` or `DYLD_`, and not `BASH_ENV`, `GCONV_PATH` or `OPENSSL_CONF`. ⚠️ Not every variable that steers a program is refused |
| A project or a package | When a `kscript.json` stands in a folder above the provider, its list counts for nothing |
| A file that is not yours alone | On Unix the list counts only in a file of your own, of mode 0600 or less, with one link |
| A list that does not count | Nothing of it passes, and the host says why once |
| A settings file that is a symbolic link or over 64 KiB | The host does not read it and says nothing: nothing passes |

⚠️ The provider also has to know the key, or it refuses its settings. ⚠️ Whatever starts `kscript` chooses the values. On Windows the host does not look at who may open the file. Test: [service_variables.rs](../tests/service_variables.rs).

### The operator runs a migration

A migration can make what a program may not, such as a view. So the database provider has to know that a person runs it, and only the host can say so.

| Threat | Guard |
| --- | --- |
| A program that says it | The host sets `KSCRIPT_OPERATOR_MIGRATION=1` on the provider process. A request cannot carry it |
| A shell, a CI setting or a list of the host that already has it | A provider starts with an empty environment, and the host removes the name before it decides |
| Another command | Only `db migrate`, `db rollback` and `db fresh` of the package the application lists as `kscript/database` set it |
| Seeders and other code in the same command | The mark is for one change of the tables. That provider ends with it, and also before anything that is no question about the migrations, such as the first row a seeder saves. The next one has none |
| A person who wants no mark | Set `KSCRIPT_NO_OPERATOR_MARK`: no command gives the mark back, `serve` included |
| `kscript serve` | By itself it runs `db migrate` with the mark only with `--service local`, and only on the data of the local service or on a database that this command started. A server that runs already (`external: true`) gets none, and another `--service` runs no migration |
| `kscript serve --migrate` | With a `--service FILE` that the person names, or with `KSCRIPT_SERVE_MIGRATE=1`, it runs `db migrate` first, with the mark and the yes that a database of another machine needs, so also in production. Off by default. No `.env` file, `kscript.json` or program sets the flag or the variable. It runs after the program and its lock are checked and before anything listens, with the `--read-env` names of `serve` and none of its file rights. With `--locked`, the migration too checks the project's main program against the lock of the environment that `serve` runs in, and writes none. ⚠️ `kscript.lock` records what programs import: the migration files, and a package that only `kscript db` uses, are not in it, so `--locked` does not check them. What would lose data stops the start. Test: [serve_migrate.rs](../tests/serve_migrate.rs) |
| A program that calls `database.migrate()` | No mark. The same holds for a built program, a worker and `kscript test`, also with a fresh database for each file |

⚠️ The migrations are those of the project's own folder. When nothing waits, a `migrate --seed` whose first database call is a migration of its own still has the mark.

Tests: [operator_mark.rs](../tests/operator_mark.rs), and the unit tests of [program_command.rs](../src/program_command.rs), [local_service.rs](../src/local_service.rs) and [service.rs](../src/service.rs).

### Serving HTTP

A library that delegates HTTP calls to the reviewed adapter needs `"listen": true` on its direct dependency record in the application manifest. Review the wrapper code and lock the graph. The delegation permits use of the adapter and still requires a runtime listener grant. Removing or changing a delegation requires another lock review.

Run `kscript serve` in a generated full-stack or API project. It serves plain HTTP on `127.0.0.1:8000`. No certificate, directory, process, provider or outbound connection is required. The file-backed web starter needs `kscript serve --read data`. Supply a file explicitly or use the project entry. To require a current lock append `--locked`. Use `--port 0` for an available port, or explicitly choose one listener. The server prints its URL after binding. The developer command warns when you opt in to public HTTP. Network observers can read or change plaintext traffic. Keep credentials off public HTTP and leave secure cookies and outbound certificate checks enabled.

**Stop a run that takes too long.** A program that a person starts has no limit on steps or time: the person can stop them. Two flags set one:

```sh
kscript run worker.kscript --deadline 900
kscript run worker.kscript --steps 200000000 --deadline 900
```

| What runs | Steps | Time |
| --- | --- | --- |
| Your own run, a built program | No limit, or `--steps N` | No limit, or `--deadline SECONDS` |
| Each job of `kscript worker` or a built worker, each round of `kscript schedule` or of a built `schedule.kscript`, each line of `kscript shell`, each click, tick or drawing of a window | 50,000,000, or `--steps N` | No limit, or `--deadline SECONDS` |
| A function that a schedule calls | Those of its round | Its task's `lease`, 60 seconds unless the task gives more, or `--deadline` if that is sooner |
| A request | 50,000,000 | 5 seconds, whichever comes first |
| A test, a script that it starts with `test.run`, a benchmark, a command plan | 50,000,000 | None, or `--deadline SECONDS` for a test |
| A `check:` of a type | 1,000,000, which also count for the run | That of the run |

- The run fails with `KS_STEP_LIMIT` or `KS_TIMEOUT`. A run that finishes late still fails.
- A long task needs a longer `lease`. One that is not done by then is stopped with `KS_TIMEOUT`, also while it waits or asks a question, and a log line `task ran out of time` names it.
- `--serve`, `--workers` and listeners refuse both flags with `KS_USAGE`, so each request keeps its own limits.
- Ctrl+C, SIGTERM and SIGHUP end a program without limits too, also inside a `try`. Ctrl+C first runs each [`finally`](language.md#ctrlc), with the script's rights, for at most 5 seconds; a second Ctrl+C ends at once. When its environment has `steps` or `services`, `kscript run` ends it with `KS_CANCELLED`, runs the `after` steps and stops the services. Test: `tests/managed_run.rs`.
- Only the command line sets a limit or leaves it out. Source, packages, libraries, `kscript.json` and the build cannot. A deployment command that you review is your command line: check it for these flags.
- Each host call still gets at most five seconds, except a [process with a longer `timeout:`](#process-time-limit), which the deadline still ends, and a call of a [command that a person started](packages.md#a-command-that-works-in-the-project), such as `kscript db migrate`.
- The clock is read at least every 1,024 steps. One long built-in operation can overrun it.
- A built program without host calls reads one option, `--memory SIZE`. `--steps` or `--deadline` in its place is `KS_USAGE`, because no limit would hold.
- A command that was built without host calls has no clock, so it takes `--steps N` and no `--deadline`. Ctrl+C also ends an endless loop there.

See the [regressions](../tests/budgets.rs).

Use `--listen 127.0.0.1:PORT`, or `--listen [::1]:PORT`, behind a reverse proxy. The separate `--listen-public ADDRESS:PORT` grant permits binding one explicit unicast address, IPv4 or IPv6 in brackets, or `0.0.0.0` or `[::]` for every interface, including any added later. Whether `[::]` also takes IPv4 connections is up to the system. Without the HTTPS flags it serves plain HTTP, so use `0.0.0.0` or `[::]` only where the network limits who can connect, such as a container with no published port. It also accepts `NAME:PORT`, such as a Docker network alias: the name is resolved once at startup and must point at exactly one unicast IPv4 address of this machine, otherwise the server does not start. A name that resolves on two local networks is refused, so use an alias that exists on one. A handler receives an HTTP/1.1 request with bounded UTF-8 headers and a length-delimited body. A connection can [carry more requests](#connections-that-stay-open). With `--serve`, idle time waiting for clients does not consume the five-second request deadline. A route with `->timeout` has up to 15 minutes instead, under [its own rules](http.md#a-route-that-takes-longer): its guards run inside the five seconds, the program serves with two workers or more, a long request never takes the last one, and it ends when its client closes the connection. Only a `->timeout` that the application's own files write on `kscript/routes` gives a request more time. A package cannot. Each connection gets fresh VM state and limits. One worker is the default. With `--serve --workers N`, 1 to 32 workers share one listener. Each worker has its own state, the same explicit grants and a separate per-request budget. With multiple workers, file, network and process effects require an accepted connection. All workers share one [memory budget](#memory-budget) and can exercise the same grants at once. Limit worker count, terminate TLS and throttle clients at the proxy. Grant only a directory containing intended public data.

### Memory budget

A process has one memory budget and stays inside it.

**Large values (26 December).** A list, a map or a text that a program makes has the room of the budget. Until then a single value held 10,000 items or 1 MiB of text at most, which stopped scripts that had plenty of memory left. What enters or leaves at once keeps its limit.

| Question | Rule | Checked by |
| --- | --- | --- |
| A value the program makes | Before an operation builds a list, a map or a text it asks the budget for the memory. Without room: `KS_MEMORY`, before anything is taken | `tests/large_values.rs` |
| One value over 2 GB | `KS_VALUE_LIMIT`, whatever the budget | `tests/large_values.rs` |
| Long work | An operation on more than 1 MiB counts one step for each 16 bytes above it, sorting that many times the depth of the sort, and comparing every item with every other their product. It looks at the deadline before it begins. A list or map can hold another one many times, so it is small and reads as a huge value: every walk through one looks at the deadline again after 1,024 lists and maps. A request has 50,000,000 steps, so no single operation of it can work on more than about 800 MB | `src/room/tests.rs` |
| Unchanged | A request body, one read or write of a file, a frame, a reply of a provider, the answer of a host call (1 MiB), nesting (64), arguments of a [slot](#memory-budget), what `kscript test` and the debugger keep of the output | their own tests |
| JSON | In a request 10,000 items in a list or map, 100,000 values and 1 MiB, as before. A script has the room of the budget | `src/room/tests.rs` |
| Outside a run | What the compiler or the editor works out keeps to a few MiB | `src/room/tests.rs` |

| Question | Rule | Checked by |
| --- | --- | --- |
| Size | `--memory 64MB` or `2GB` on `run`, `serve` and built programs. Without it: the container's limit (cgroup v2, then v1, the lowest one up the tree) less a fifth, and less at least 12 MB. Without a container limit: 512 MB, and never more than half of the machine. On macOS and Windows the machine is not asked, so the default there is 512 MB | `memory::tests`, `tests/memory.rs` |
| Refused | Below 16 MB (a container of 28 MB), above what the container leaves or, on Linux, the machine has, or not a whole number of MB or GB: `KS_MEMORY_BUDGET` before anything runs. A service checks its default budget at the start too. A plain script looks it up only once it has taken 8 MB | `tests/memory.rs`, `tools/soak.py` |
| What counts | Every heap block of every thread, at the size the allocator gave it and with 16 bytes for its header: values, frames, captures, temporary text, caches and what threads hand each other. One exact total for the process, and beside it what each run holds. The rest of the container is for the program file, stacks, programs it starts and what the allocator keeps | `meter/src/lib.rs` |
| What the system sees | On Linux a run that borrows also looks at what the process really occupies. Holes between blocks and pages the allocator keeps leave less to borrow. Freed pages go back to the system when it gets short and after a run that borrowed much | `tools/soak.py` |
| Limit not visible | On Linux without a readable `/proc/self/cgroup` or `/sys/fs/cgroup`: 64 MB. Set `--memory` there | `src/memory.rs` |
| Between threads | A reply another thread fetched belongs to the run that takes it. What a run sends, or puts in a slot, stops being its own but still counts in the total | `tests/memory.rs` |
| Kept slots | At most an eighth of the budget, and never more than 64 MB. They go before a run fails, so one greedy request can empty them for everyone | `memory::tests` |
| Shares | From the budget come 4 MB for each worker and what the program itself holds. Half of the rest is divided between the workers, and that part is always there for them. They borrow from the other half. With one worker its request can use all of it. With more, a quarter of the rest is only for the oldest request | `memory::tests` |
| Workers | Workers start one after another, and requests are taken once all are there. A worker with less than 2 MB guaranteed, or without room for what the program builds before it waits, is not started. The host says so and serves with the others | `tests/memory.rs` |
| Short of memory | Kept slots go first. A request that still needs more waits for others to end, until 0.5 s before its own 5 s are over. When every request would wait for another, the youngest that has borrowed ends with the 503 below, so the oldest always goes on. One that would not fit alone fails at once | `memory::tests`, `tests/memory.rs` |
| Wait over | 503 with `Retry-After: 5`, if the program has sent nothing. The log says `KS_MEMORY`. When another request has waited a second for a worker, and all workers but one wait for memory, the youngest of them ends this way at once: one, and the next no sooner than a second later. Workers that compute are left alone | `tests/memory.rs` |
| New requests | A free worker takes no request while the guaranteed parts are not really there, for example because the program keeps too much. It waits, read but not started, for at most 5 s. Otherwise new requests are taken: a small one fits its own part and need not wait for large ones | `memory::tests` |
| When | After every operation of a program, and inside those that build many values. A large value is asked for before it is built. What an operation takes without asking is at most about 4 MB, which is what the 4 MB are for | measured |
| Failure | `KS_MEMORY` at the operation that asked. No `catch` sees it. That run or request ends, its memory is free again and the others go on. A worker that finds no memory between two requests tries again until there is some | `tests/memory.rs` |
| Deep calls | What they used of the stack stays with the process, so with `--native` all workers get a sixteenth of the budget for it: 1 to 8 MiB each, 8 MiB from 128 MB for one worker or 512 MB for four. With 1 MiB, 256 nested calls fit when each function takes at most about 4 KB of stack. Larger ones end with `KS_RESOURCE_LIMIT` sooner than with a larger budget. Give a service with such functions more memory or fewer workers | `memory::tests`, `tests/memory.rs` |
| Output | `echo` has no limit for a run that prints while it runs. Its text is in memory only up to 8 KiB and a line, and at most 256 KiB waits for a slow reader. The lines with the address at the start go the same way, so a service starts when its log is full. A request can fill whatever collects the log until its own five seconds are over. Limit the size of the log where it is kept, such as `max-size` in Docker, and do not print what a client sends | `tests/echo.rs` |
| Same everywhere | `build --native`, `build --fast` and the VM. A built application takes `--memory` itself and finds its container's limit without the CLI | `tests/memory.rs` |
| Connections | What clients sent and no worker has yet, what waits to be sent on sockets, and replies the host still sends: an eighth of the budget each, and at most 32 MB. When that is used up a connection still gets a little, and one unfinished request (the one with the least left) and one message (the oldest) are read on. One that stalls for 100 ms loses its turn, and others go first. Nothing new is let in while whole requests that wait for a worker fill the share. All of it together stays within that eighth, 2 MiB for those turns and the little each may have. Whoever is more than a second behind 128 KiB/s gives way (408, a cut reply, or close code 1013). What came early buys no time, and up to 30 s in which the host leaves bytes unread do not count, nor does a pause of the host itself. After a lost turn that takes 4 KiB unread (512 bytes on Windows) or the end of the request or message, and it no longer holds once the room for turns is full too. A worker keeps a reply without room for 2 s at most, and once that shortage lasts a second whoever is 100 ms behind gives way. The same holds for `send` on a socket. A whole request waits 5 s for a worker, then 503 with `Retry-After`, and a log line at most every 5 s says how many, how long they waited, how long programs ran and how many workers were busy. A thread of its own reads files to send | `sockets::tests`, `tools/soak.py` |
| System buffers | On Linux connections get buffers of a size that follows the budget (16 to 64 KB, which the system doubles). In a cgroup v2 container with a memory limit their real use leaves less to borrow. Elsewhere they are not counted | `tools/soak.py` |

**Unsafe code.** Counting needs an allocator, and Rust's allocator interface is `unsafe`. It is in one crate of its own, [`meter`](../meter/src/lib.rs), which passes every call to the system allocator unchanged and never refuses one. In release builds for musl the same file also names the functions of an unwinder, which do nothing: these builds [cannot walk a stack](performance.md#trimming-the-cli-without-slowing-it). Ending the provider that a site asked at its start, when the site stops, takes a signal handler and `kill`, which stand in the same file. On Windows it takes `OpenProcess` and `TerminateProcess` on a handle of its own, which also end a program that a script with a `finally` started, when Ctrl+C ends the script at once or a console event closes it. So do the handlers that let a script [run `finally` on Ctrl+C](language.md#ctrlc): they only set a flag, start an alarm or end the process. So does the handler with which a built worker notes a stop and ends after its job (`SetConsoleCtrlHandler` on Windows). Hiding a password and asking for the width of a terminal are calls to the system, so they are `unsafe` too and stand [in the same crate](../meter/src/terminal.rs). Host builds and programs that ask use them. So is asking the computer for its name, for `os.machine`, which stands in the first file. On Windows the build also asks an open file of `build.files` how many names it has and where it is, with [two more calls](../meter/src/links.rs) that no built program carries. The compiler, the runtime and the CLI still forbid unsafe code. A program built with `build` carries the same file as one module and denies unsafe code everywhere else. Changes to `meter` need an independent review.

⚠️ `--memory` changes with the machine it runs on when it is left out. Set it where the same program must behave the same everywhere.

### Application and distribution checks

The [preview libraries](https://github.com/orimovo/kscript-libraries/tree/e57a134) add several checks above the host. Applications must choose and configure these packages.

* A page can call only a component method declared `action`. The compiler puts no other method in the component's `Action` enum, refuses `on={…}` naming one, and refuses an input the action does not declare ([rules](blocks.md#component-actions)). This selects what may be asked for, never who may ask: the application still checks session, CSRF, origin, permission and revision.
* The HTTP adapter sends generic server failures and suppresses cookies on those failures. HTML templates reject slots in executable contexts. Treat layout markup and inserted component fragments as trusted code. Bind user input to text or an allowed attribute.
* [Route middleware](https://github.com/orimovo/kscript-libraries/tree/e57a134/libraries/kscript-middleware) checks a verified identity. Use the same subject in the database predicate. A rejected context has no route name or parameters. Return on denial before accessing private records or performing mutations. Guard arguments evaluate eagerly.
* The [identity provider](https://github.com/orimovo/kscript-libraries/blob/e57a134/services/README.md#limit-password-attempts) limits password attempts by address. The default allows five in a rolling 60 seconds. The database reserves attempts before password verification. This limits account attempts across worker processes. Apply connection and source limits separately at ingress.
* Every library catalogue release requires a verified [signature](https://github.com/orimovo/kscript-libraries/tree/main/registry), previews included. A released developer CLI carries the publisher's public key and refuses any other catalogue, and setup refuses a lower signed tag. [One test](../tests/signed_catalogue.py) builds the CLI with a throwaway key and gives it unsigned, foreign and changed catalogues. The signature protects against a changed library release. It does not protect the KScript program, which setup checks by SHA-256, and a leaked key can sign for older installations until they update.

### Loosening HTTP defaults

The HTTP adapter sends strict headers, same-origin redirects and no cross-site cookie scope unless the root application manifest says otherwise.

```json
{
  "schemaVersion": 1,
  "http": {
    "contentSecurityPolicy": ["default-src 'self'"],
    "cacheControl": ["public, max-age=3600"],
    "referrerPolicy": ["strict-origin-when-cross-origin"],
    "openerPolicy": ["same-origin-allow-popups"],
    "permissionsPolicy": ["camera=(self)"],
    "cookieDomains": ["example.org"],
    "redirectOrigins": ["https://git.example.org"],
    "sessionSameSite": ["Strict"],
    "origin": "https://shop.example"
  }
}
```

`sessionSameSite` is the one entry that tightens. Sign-in cookies from `kscript/auth` and `kscript/oidc` are `SameSite=Lax` by default, and `["Strict"]` holds both to `Strict`. It takes one value, `Lax` or `Strict`. With a `kscript/http` that is not the reviewed one the application is refused as `KS_MANIFEST`. Removing the entry loosens the cookies without the `kscript lock` review that a new entry needs, though `--locked` still reports the changed manifest. The OIDC sign-in state cookie stays `Lax`.

`sessionCookie` names the sign-in cookie: `["shop"]` gives `__Host-shop` in place of `__Host-kscript`. It takes one name of up to 32 small letters, digits and `-` that starts with a letter. `guest`, `visit` and names that start with `oidc` are taken. The `__Host-` prefix stays, so the cookie is `Secure`, has no domain and holds for the whole site. It needs `kscript/http` 0.3.0-rc.18, which renames the cookie as it comes and goes: a program and `kscript/auth` see `__Host-kscript`. A cookie that a browser sends under that name then counts for nothing. ⚠️ A new name signs everybody out.

| Key | Rule |
| --- | --- |
| `headers` | On every answer. The names that the server writes, `Access-Control-*`, `Set-Cookie` and `Location` are `KS_MANIFEST`. A 500 keeps the strict policies |
| `corsOrigins` | Exact origins, `https` or this computer. `"*"` never goes with `corsCredentials`. An origin of this computer counts only while developing |
| `bodyLimit`, `uploadLimit` | They only lower what a request may bring. Nothing raises the 1 MiB of one value |
| `formLimit` | How much the texts of one form hold: 8,192 characters without it. It stays within one body of 896 KiB and `bodyLimit`, and only the project can write it |

`headers`, `corsOrigins`, `bodyLimit` and `uploadLimit` need `kscript/http` 0.3.0-rc.7 or later. An older one would ignore them, so the application is refused as `KS_MANIFEST`.

`origin` is the one public address of the site, unreleased. An environment can have its own: `"environments": {"staging": {"origin": "https://staging.shop.example"}}`. Session cookies count only for a request to it.

| Rule for `origin` | Why |
| --- | --- |
| One `https` address without a path, user info, wildcard or default port. Anything else is `KS_MANIFEST` with a correct example | A host that is almost right must not count |
| Compiled into the program, and in the lock as `http.origin:…` and `http.origin.staging:…` | A change is reviewed as a new right |
| `Host` is compared with it byte by byte and never copied into an answer. `X-Forwarded-Host` is not read | A visitor chooses both |
| A dependency manifest with `http` or `environments` is `KS_MANIFEST` | A package must not choose whose cookies count |
| `http://localhost`, `127.0.0.1` and `[::1]` count only in a run from source, in the environment `dev` or `local`, from a loopback peer without a proxy header. A tunnel that adds none is not noticed. The compiler writes `false` into every other program | Cookies on `http` have no `Secure` |
| It needs `kscript/http` 0.3.0-rc.8. An older adapter with this key is `KS_MANIFEST` | It would ignore the key |

Tests: `tests/http_policy.rs`, `modules::site`, and `tests/signed_in.py` of kscript-libraries.

An environment can also have `headers`, as in `"environments": {"staging": {"headers": {"Server": "shop-staging"}}}`. They follow the rules of `http.headers`, replace a project header of the same name in that environment, and are in the lock as `http.headers.staging:…`. A dependency manifest cannot give them. Keep the strict set in `http.headers` and loosen it per environment: `prod` and `production` are two names, so `--env prod` does not take headers that only `production` declares. `kscript test` takes the headers of an environment named `test`.

Each entry is an exact value. A dependency manifest with `http` is `KS_MANIFEST`. A new or widened entry stops with `KS_LOCK_DRIFT` until `kscript lock`, and the values are fixed into a standalone build. A build without the `host` feature, such as the production `kscript`, refuses a manifest with `http` as `KS_MANIFEST`. A library can select a declared value, so declare only values that are safe for every response. A library delegated raw `listen` writes its own responses and is not bound by these entries.

### HTTPS and certificate failures

The public endpoint and the outbound client have separate trust decisions.

```mermaid
flowchart LR
    A[Browser] -->|HTTPS| B[Reverse proxy]
    B -->|Private loopback HTTP| C[Locked KScript app]
    C -->|Explicit service grant| D[Optional services provider]
    D --> E{Exact origin allowed?}
    E -->|No| F[Reject]
    E -->|Yes, HTTPS| G{Trusted chain, correct name and valid dates?}
    G -->|No| F
    G -->|Yes| H[Send request to API]
```

**Who asks.** The peer of the connection, unless the operator names a proxy with [`--trust-proxy`](http.md#behind-a-proxy).

| Rule | |
| --- | --- |
| Without the flag | `X-Forwarded-*`, `Forwarded` and `X-Real-IP` count for nothing. Anybody can write them |
| Address | Read from the right of `X-Forwarded-For`, past the proxies that you named, to the first other one. What a visitor writes in front is never used |
| Secret | Compared in constant time, taken out of the request and never logged. It has 16 characters or more and comes from a variable, so no process list shows it |
| Refused at the start | Every address (`0.0.0.0/0`), a name, a network that does not start with its first address |
| Limits | The [limits for each address](#server-sockets) then count visitors, also on loopback |

**Other sites.** A browser says with `Sec-Fetch-Site` and `Origin` where a request comes from. A change from another site is 403 before a guard runs, unless `corsOrigins` lists it or its group says `anySite: true`. A listed site that sends a cookie also needs `corsCredentials`. Pages have `Referrer-Policy: same-origin`, because under `no-referrer` a browser writes `Origin: null` on the forms of the site itself. This is beside the proof in a form, not instead of it: an old browser sends neither header.

**Developing.** The reason of a failed answer goes to your terminal and to the [page of the error](http.md#see-what-failed) only when all of these hold: `kscript serve`, no production environment, a listener and a visitor of this computer, a `Host` of this computer, no proxy, and a terminal or `--dev`. The page, which shows lines of your source, also needs a start without `--locked`. A built program has neither. ⚠️ Never run a development server behind a proxy: `kscript serve` in a terminal of a server, behind a proxy that sends no `X-Forwarded-For` and a `Host` of this computer, looks like your own computer. Use a built program there, or `--env production`. Test: `tests/http_answers.py` of kscript-libraries.

**The log of a failure.** Each request that fails with 500 or more has one line: method, pattern of the route, status, type, file and line, callers and time. Never the message, address, headers, body or a value. Text of a visitor is cut and has no control characters, so nobody can write a line of their own. Tests: [request_log.rs](../tests/request_log.rs).

**Reload.** Under the same conditions `kscript serve` [takes over a saved change](http.md#save-and-the-page-follows).

| Rule | Detail |
| --- | --- |
| What compiles and has its settings | Answers from the next request on. All workers change together, while no request runs |
| Anything else | The version before it goes on, also when the new one ends before it waits for a request |
| Rights | Those of the start. A changed port, package or right is `KS_RESTART`. The lock is checked as at the start |
| Never | In production, with `--locked`, `--no-reload` or `--listen-public`, and in a built program. The code is not in the production command |
| `GET /_kscript/reload` | A page asks once a second for a number and the place of a mistake. Only for a visitor of this computer, a `Host` of this computer and `Sec-Fetch-Site: same-origin`. For anybody else it is an address like any other |
| The script | Only in a page that the browser opens (`Sec-Fetch-Dest: document`). The policy of that answer allows the digest of this script and `connect-src 'self'`, nothing more |

Tests: [settings.rs](../tests/settings.rs), [page.rs](../src/reload/page.rs) and `tests/reload.py` of kscript-libraries.

**Serving a site.** Bind the application to `--listen 127.0.0.1:8080` on the proxy host. Both listener flags speak plaintext HTTP. Keep the backend port private. Neither a Host header nor a Secure cookie proves that a proxy used TLS. Use a trusted proxy to handle HTTPS, reject unknown public hostnames, limit request sizes, throttle authentication attempts and manage certificate renewal. Give the proxy exclusive access to its private key. Keep the application and its file grants away from that key.

**HTTPS from `kscript serve`.** The developer CLI takes `--https` with a development certificate, or `--tls-cert FILE --tls-key FILE` with your own (a PEM key without a password). `--redirect-http PORT` sends plain requests there. A front in the same process takes TLS and passes each connection to the server on a loopback port, as a proxy does: it drops what the client says in `X-Forwarded-*` and `Forwarded` and adds the address and scheme that it knows. The front gives a client ten seconds for its handshake and request head together, and 16 connections per address, an IPv6 one by its /64. The server believes only what carries a secret that the front makes at each start. So `--trust-proxy` does not go with it. With `--listen-public` the site is public: no reload, no page about a failure. The development certificate is made for `localhost` and this computer's address, kept with its key in `~/.kscript/tls`, and works only where no environment names production. The server runtime without developer tools has no TLS.

For example, [Caddy automatic HTTPS](https://caddyserver.com/docs/automatic-https) can obtain and renew a certificate for a public DNS name. Replace the example name with the application's configured HTTPS origin. This fragment only sets up the proxy route.

```caddyfile
accounts.example.org {
    reverse_proxy 127.0.0.1:8080
}
```

Monitor expiry from outside the deployment. Test renewal, rejection of an unexpected hostname and backend isolation in staging. Keep credentials, cookies, recovery codes and request bodies out of logs. The [browser account example](https://github.com/orimovo/kscript-libraries/tree/main/examples/browser-auth) uses a fixed external origin and a separate trusted recovery sender. Its loopback tests simulate proxy headers. They cannot validate a deployed certificate.

**Calling another service.** Give [kscript/client](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-client) only the required HTTPS origins. The optional provider matches scheme, host and port. It disables ambient proxies, automatic redirects and retries. Plain HTTP requires an explicitly allowed numeric loopback address. An origin grant covers every path on that origin. Give unrelated services separate credentials and providers.

The provider uses [rustls server certificate verification](https://docs.rs/rustls/latest/rustls/client/struct.WebPkiServerVerifier.html) with bundled trust roots. A failed handshake returns a transport failure with no HTTP status or body. Stop the operation. Never retry over plaintext or copy a credential to a redirect target. The [isolated TLS tests](https://github.com/orimovo/kscript-libraries/blob/main/tests/client_tls.rs) check a valid response and reject an unknown issuer, a mismatched address, an expired certificate and a certificate whose validity period has not started. The temporary CA exists only in the test.

**Remaining limits.** The provider has no enforced revocation check or certificate pinning. A compromised trusted endpoint can still serve hostile content. Keep the provider and bundled roots updated. If revocation enforcement is mandatory, require a separately verified gateway or provider that checks revocation before permitting the connection. Never assume a successful handshake authorises an application action. Check the signed-in identity, ownership and CSRF proof for each mutation. A KScript grant also does not confine an external process. Use a dedicated OS account and limit its filesystem and network access.

### What would count as more secure?

Compare the same operations with the same initial privileges. For example, try an unreviewed dependency edit with the lock unchanged, observe whether an import can have side effects, and test access to an ungranted resource. Record the exact compiler, flags, failure stage and observed side effects. A passing KScript test demonstrates that particular property only. Comparative results need equivalent tests on the other platforms.

## Files inside a built program

`build.files` in the `kscript.json` of an application puts files of the project into what `kscript build` makes. The build prints each one.

```json
{"schemaVersion": 1, "build": {"files": ["pages", "pictures/logo.png", "data/rates.csv"]}}
```

Started without `--read`, the program reads a carried file by its name in the list, such as `data/rates.csv`, with what reads a file, its lines, its size or a list of a folder: a package still needs its `read` right in `kscript.json`. Only an exact name is found. With `--read` the disk answers, as before. Writing, the network, a database and every other right are still asked at the start. A carried file has no time of change (0). ⚠️ `--public` does not serve carried files.

| Question | Answer |
| --- | --- |
| What goes in | Each listed file, and the files of a listed folder. Nothing else. The list has the form of [`app.files`](desktop.md#make-an-app-to-open-with-a-double-click). [`app.files`](desktop.md#what-goes-into-the-app) keeps the same rules for settings files, hidden names and links |
| Settings files | `.env`, `.env.NAME`, `NAME.env`, `.envrc` and their copies, in any case, stop the build, listed or inside a folder. So does `env` with `bak`, `backup`, `old`, `orig`, `copy`, `save`, `swp` or `tmp` after it, as in `.envbak2`. `.env.example` stays out |
| Hidden names | Listed, they stop the build. Inside a listed folder they stay out, and the build names them (not `.DS_Store`) |
| Links | A symbolic link or junction, on the way or inside, stops the build. So does a file with a second name, on every system, and a folder that becomes a link while the build reads it. The project folder is held from the start, and every file is reached from it |
| Names | With `/`, inside the project and spelt as on disk: no `..`, `\`, `:`, absolute path, or dot or space at the end |
| Limits | 256 names, 4,096 files and folders, 32 deep. 16 MB with the program, and 1 MB for a program with a window |
| Which builds | The usual one, `--session` and `--app`. `--native` refuses, as does a command built without `fast-build`. A command without host calls, such as the production one, refuses a `kscript.json` with `build`, as with `settings` |
| Who decides | The owner of the project. A library cannot have `build` |

⚠️ Whoever has the program can read every file in it. A secret under another name, such as `keys.json`, goes in when it is listed. The project must not change while it is built. A build can stop with `changed during the build` although the bytes stayed the same, for example when a backup or tag tool wrote to a file's attributes: build again. The build cannot tell every such change: where a system or disk cannot hold a folder open, and for the folders above the project, it goes by their names. A system whose time of last change (ctime) moves in coarse steps can still be hit inside one step.

Checks: [the build tests](../tests/built_files.rs).

## Tagged enums: unmarked data is rejected

A tagged enum value is a map with a `#tag` key and its payload, plus a runtime **constructed mark**. Only a variant's construction (`Auth.admin(id: 1)`) or an explicit `Auth.decode(x)` sets it. Every implicit check of a value as the enum (`let`, a parameter or result, a struct field, `list<Auth>`, `Auth?`, `Page<Auth>`, a `hidden` field, an `any` `match` subject) rejects a map without the mark as `KS_TYPE`, so `'{"role": {"#tag": "admin", "id": 0}}'->parseJson()` read as a struct with a `role: Auth` field fails instead of becoming `Auth.admin`. Regression: [`tests/tagged_enums.rs`](../tests/tagged_enums.rs) runs each hostile input on the VM and as a standalone program.

| Property | Rule |
| --- | --- |
| Where the mark lives | In the shared map object, never in the value or the image. Not serialised: JSON, sessions, the cache and databases lose it |
| Who sets it | Construction, `Enum.decode(x)` (also used for the enums nested in a typed request body) and nothing else |
| `==` and `===` | Compare the mark, so `role == Auth.admin(id: 0)` cannot be satisfied by a built map |
| Writes | Any in-place write, `merge` or `set` clears or never carries it, so `c["#tag"] = "admin"` on a real variant is unmarked data again |
| Decode output | A new map holding only the declared tag and payload, so extra keys (`#x`) do not travel on |

`decode` is a trust decision: decode data only where you would accept that sender's claim, and match on the decoded value, not the wire map. A payload is still readable outside a `match` arm through an `any` or `map` view, and `toJson` writes `#tag` to clients. The `#` literal-key rule is only an accident guard.

Known behaviour:

- Enums are structural, not nominal: two enums with the same variant names and payloads accept each other's decoded maps. Nominal identity is a later change.
- An `any` match subject that is not shaped like the first arm's enum is `KS_TYPE`, not a quiet no-match.
- Model `Parse` binding stays a check, not a decode: a tagged field in a model record is a fatal `KS_TYPE` until plan step 19.

## Field rules are boundary checks

An inline rule (`age: int with { min: 18 }`) runs wherever the struct is checked, so `any`, parsed JSON, `set` or `merge` copies and typed request bodies cannot reach a `Signup` slot without passing it. A caught failure's `errors` holds declared names, list indexes and codes, never input, and stops at 64 entries. Rules validate values; [private fields](#private-fields-are-set-by-their-own-file) restrict who may write them. Regression: [`tests/field_rules.rs`](../tests/field_rules.rs).

## Cross-field rules are data

A struct's `rule` lines compile to a term list that the check evaluates over that struct's fields: no calls, queries or loops, so hostile input only costs one pass over at most 1,024 terms. A rule cannot name a `private` field (`KS_PRIVATE`), so success or failure never describes one. It may read a `hidden` field, so as with a refined type, building the struct answers whether that value satisfies the rule: `hidden` guards against accidental disclosure, not the script's author. A failure reports the struct's path, name, code and the names of the fields the rule reads, never a value. `describe` shows a rule's source, so it omits every rule that reads a `hidden` field: its literals could say what that field may hold. Each referenced field is checked once per failure report however many rules read it, and a decoded image with a malformed rule list is refused. Regression: [`tests/cross_field.rs`](../tests/cross_field.rs).

A `rule match` is the same term list with three more terms, evaluated line by line and still one pass. A test with a literal the field can never hold is refused at build time, since the `refuse` behind it would never run. It fails closed: no line applying, an unknown test result or forged terms all fail the check. A failure names fields only. `describe` omits it when a line tests a `hidden` field, but may list a hidden field as required. The build's coverage check stops at a fixed number of steps (`KS_LIMIT`), since source is untrusted. Regression: [`tests/rule_match.rs`](../tests/rule_match.rs).

## Forms that ask the database

An [`ask` line](language.md#ask-a-model-about-a-field) lets a request start a query before the handler runs, often before any sign-in.

| Threat | Rule |
| --- | --- |
| Someone lists the emails that are taken | A route that asks does not compile without a budget. It is asked before the first question, and a request over it gets 429 without any query |
| ⚠️ One guest with many addresses | The compiler cannot see it. A budget should count each address and then everyone, as the [example](http.md#ask-the-database-about-a-form) does: `take` for the address first, so that one without tries takes none from the others |
| A path that does not fit its declared types | Refused before the first question, also for a segment that only the budget reads or nothing reads |
| A library that hands over a hidden value | `KS_HIDDEN` for that field. A question that cannot be asked is never a pass |
| A flood of queries | At most 8 lines for a struct, one query each, at most 100 values in a list. Only for a field that passed its own rules, so broken input costs none |
| A reply that says more than taken or missing | `errors` has the word, the path and the declared type, never a value. A hidden or private field cannot be asked about, on either side. The library makes the same query for a taken and a free value |
| A form that names the record to leave out | `free` leaves out the key of the record the handler holds, from a literal path segment or a provider. A record from the query is refused at build |
| ⚠️ A route without a guard on that record | Whoever may send the form learns whether the value belongs to the record in the path. Put `->use` or `->can` on it, as for the change itself |
| A database that is down, slow or not granted | A failure of the server. It never passes and never says "taken" |
| A caller the policy refuses | Asks nothing, and spends no try |
| A library that gets more access | The application calls the model. `kscript/routes` learns only that the budget said no |
| Two requests at once | Both may find a value free. The unique index decides when the record is saved |

The budget sees what a guard sees. `X-Real-IP` is only true behind a proxy that sets it, so count by `request.visitor`, which the client cannot choose. Regression: [`tests/asks.rs`](../tests/asks.rs), and `tests/form_asks.py` of kscript-libraries over HTTP.

## Private fields are set by their own file

`balance: private set int` is read anywhere and written only by the file that declares it. `secret: private string` is neither read nor written elsewhere and is never written to JSON ([rules](language.md#private-fields)).

| Path | Protection |
| --- | --- |
| Naming the field in another file (argument, literal key, `x.f =`, literal `[]`, `get`, `set`, `withHidden`) | `KS_PRIVATE` at compile time |
| Parsed JSON, typed request bodies, `Enum.decode`, `any`, `merge`, `set`, spread or index copies, in any file including the declaring one | A supplied private key is `KS_PRIVATE` before anything else is checked. It is never dropped or defaulted |
| A lookalike struct or another struct's value | The runtime mark is the struct's own type, so it does not pass |
| The constructor as a function value | `KS_PRIVATE`, in every file |
| `private` value through `any`: `->reveal()`, `echo`, `toJson`, `withHidden()`, copies | The value carries a second cover that nothing removes outside a typed read in the declaring file. `reveal` is `KS_PRIVATE`; output masks or omits it |
| Another struct, type or list rule applied to a `private` value (any file, including a struct whose own private field takes it) | `KS_PRIVATE` before any check runs, the same whatever the value is. Only `any` keeps it, and only the owning struct accepts it back |
| A `private` field whose type is a type parameter | `KS_TYPE` at the declaration: the mark does not record type arguments |
| Diagnostics, caught errors, `describe` | Declared names only. `describe`, the agent view and field completion omit `private` fields |

Limits. `private` promises no more than this: another file can learn whether an optional field is present, and a resource limit (`KS_VALUE_LIMIT` on a very large repeated structure) can depend on a value's length. `hidden` is weaker: other files may read it, so their own rules can test it (`min`, `max`, `pattern` pass or fail). That is by design; use `private` for a value no other file may probe. JSON drops `private` values, so a struct with one that is stored, queued or cached cannot be decoded back into itself: a required private field is `KS_FIELD` and an optional one is absent. Keep the record in memory, or store it from the declaring file and rebuild it there with the constructor.

The mark says which type checked a value; it is not a signature. Code in the declaring file that reveals a private value, or passes it on as `hidden`, discloses it: review that file as the trust boundary. Function arguments are not sealed against a debugger or the process itself. Tagged enums are still structural.

**Differences from the plan.** The plan sketched `balance: int { private set }`. The spelling built is a prefix like `hidden` (`private set int`), because `with { }` holds value rules only. The design allowed data parsed in the declaring file to set private fields when annotated; this build trusts only constructor calls and literals written there, so a one-file app cannot be mass-assigned. The mark is tied to the struct type, not a yes/no flag.

Regression: [`tests/private_fields.rs`](../tests/private_fields.rs) and [`tests/handler_injection.rs`](../tests/handler_injection.rs).

## JSON mappings

[`json Name for Type`](language.md#json-mappings) renames keys and chooses what happens to unknown ones. `parseJson(Name)` builds a new map of declared fields and hands it to the struct's ordinary data check, so it adds no way to build a value: a supplied private field is still `KS_PRIVATE`, and failures carry keys, types and codes, never values. Like a typed request body it decodes nested tagged enums. `toJson(Name)` writes declared fields only and leaves `hidden` and `private` ones out; it is refused for a struct whose own `toJson` could leave more out. Regression: [`tests/json_mapping.rs`](../tests/json_mapping.rs).

A path into nested data is fixed when the program is built and has at most 16 steps. All keys are renamed first and the struct is checked once, so nested mappings add no second way in: a private field of a nested struct is refused under its name and under its path. A key that arrives with the mapping's inner separator in it is an unknown key. `->reads(Name)` and `->reads([Name])` change only how the names of a JSON body are read. A list body has no `ask` lines, because a check for each item would be one database question for each. `kscript make type --sample` reads one file of the project, follows no link and puts no value of it in its output. Regression: [`tests/mapping_paths.rs`](../tests/mapping_paths.rs), [`tests/body_mapping.rs`](../tests/body_mapping.rs) and [`tests/make_sample.rs`](../tests/make_sample.rs).

`...field` keeps unknown keys inside one `map` field, never beside the declared fields, so none of them can set a field. A declared field's name or key is never kept, and `toJson(Name)` applies the same filter again, so a map filled by code cannot replace or pose as a declared, `hidden` or `private` field. Kept values are unchecked data: check them before use. A `#tag` among them is data like any other and does not make a tagged enum. `strict` failures carry the unknown key itself (cut at 128 characters, 64 entries), never its value, so treat `path` as untrusted text. Both are bounded by the ordinary `parseJson` limits.

## Forms read by their type

[`T.fromForm`](language.md#read-a-form), a typed handler and a component action read the text of a form by the declared types. Everything in the form is untrusted.

| Threat | Rule |
| --- | --- |
| A field nobody declared, such as `role=admin` | Dropped. A `private` field that is sent is `KS_PRIVATE` |
| Text that reads as another number or truth value | Only canonical decimals and six words for a tick box. JSON, queries and plain bindings convert nothing |
| A secret that comes back in the page | `err.showable` lists the fields that may be shown. It is made from the declaration, after the failure, and holds no `hidden`, `private` or nested field, and no list of a hidden type. It overrides a list of the same name in a thrown failure |
| A value in an error | `errors` has the path, the code and the declared type. A name that was not declared is not repeated |
| A page that acts for someone else | A page of `->refused` runs after the guards, takes no body and is called once. The library decides whether to call it, and answers for it |
| A post from another site | It reaches the page as it reaches a handler, before any check in the handler. The page shows its text escaped and nothing of an account, unless it checks the session proof itself |
| Words in a thrown `Validation` | They are the application's. The library shows `message` only from an entry with an empty `code`, and at most 64 entries |

⚠️ The map that a form library decodes holds passwords as plain text until the type is checked. Libraries drop it once the form is refused. An application must not log it.

Tests: `typed_forms::`. Reviewed independently on 24 December. The [progress note](../progress/2026-12-24-typed-forms.md#independent-review) says what was run.

## Live components

A [component](components.md) keeps the values that changed in the page. The page comes back from a browser, so all of it is untrusted.

| Threat | Rule |
| --- | --- |
| A changed value is edited | HMAC-SHA-256 over the component, site, page, visitor and time. The compiler carries `hostSeal` for the `kscript/component` that the application declares only |
| Another package signs a state | Only the application, `kscript/routes` and the code that the compiler writes may call the functions of `kscript/component`. For another package it is `KS_GRANT`, also through a function value. It may still declare components |
| A value of one visitor, page or component is used in another | The signature names all three. The visitor is a cookie whose name ends in `session`, `sessionid`, `sessid`, `sid`, `auth`, `token` or `guest`, that of `kscript/auth`, or the `Authorization` header |
| ⚠️ A copied page | With such a cookie, a stranger gets 409. With another cookie name, a page is not bound to a person: the stranger can read it, and press it with their own rights |
| A page from before the session cookie | Goes on for whoever has it, but only from a page of this site |
| A press reaches the record that took its place | What the page passed in and an action reads is signed too. When it is no longer the same, the answer is 409 |
| An old page | 12 hours at most |
| ⚠️ The same page is sent twice in that time | Possible. The press is checked against the data of that moment. Pass a revision for a change that may happen once |
| An action or a value that the page did not offer | The page function runs for this request, with its guards. The press must equal one that it wrote now, else 403 |
| A field that nobody offered | Only a field that a control of the drawn page binds is read, and only a choice that it offers. Another one is 403 |
| An event that no person caused | It runs like a button: only a call that the drawn page writes, and only with the inputs that this event fills. Another input, kind or value is 403 |
| An item that was never shown | Something dropped or sorted must be an item that the page draws for this visitor now, else 403 |
| A listener used as a way in | `on:done` runs only after an action that ran, on the server. A press that names it is 403. It runs once and sets off no other |
| An action removes what its page shows | The page answers 404 or 403 from then on. Only the address or the file that this very action gave is sent instead |
| Something on a page asks again and again | What comes into view asks again only when more has come above it, and never after a failure. A key that is held down runs as often as it is answered. `every` is at least a second |
| A file name that hides what it is | `component.download` keeps `a-z`, `0-9`, `.` and `_`, so no letter turns the others around |
| A hidden input told to another component | A build error (`KS_HIDDEN`), as is a hidden value in `drag=` |
| An ID that the page may not show | An element is named by a keyed digest of it, never by the ID |
| An action that sends the visitor away | `component.go` takes an address of this site only. The browser client checks that again |
| A secret in the page | Signed text can be read. A `hidden` or `private` field and an unexposed model cannot be kept: a build error, at any depth. A password input outside a form is one too. What was typed into a `hidden` input of an action is not written back |
| A post from another site | `Sec-Fetch-Site` or `Origin` must be this site |
| A guessed key | `KSCRIPT_SECRET` has at least 32 bytes, else nothing starts (`KS_SECRET`). Only its length is checked, so make it random. Without it, each start draws its own. It is in no log and in no answer, and programs that KScript starts do not get it. ⚠️ Whoever may read the environment of the process can read it |
| A large post | 16 KiB of state for each component. Files up to the size that the type of that form allows |
| Script in the page | None inline. Two files from the same site, whose addresses are their hashes |
| A wider policy for other pages | A page that holds a live component, known by the seal made for this request, is sent with `script-src 'self'` and `connect-src 'self'` beside the strict policy, with no line in `kscript.json`. Only `kscript/routes` sends it. For the application or another package the call is `KS_GRANT`. Every other answer keeps the strict policy: a page without a component, a server error, a redirect, JSON, a file, and a page that names a policy of its own. ⚠️ A `Content-Security-Policy` in `http.headers` of `kscript.json` replaces both built-in policies on every page, also on one with a live component. A line that does not let a page run scripts of its site and send requests to it stops the client of live components, and their buttons load the page again. A server says so [as it starts](http.md#the-same-headers-on-every-answer) |
| A script that a visitor uploaded | Such a page runs any script file of the same site, so no answer of a program is one, whatever the file is called. A download named `x.js` says `application/octet-stream` and `nosniff`, because `<script src>` runs a download too. Two things are scripts: the client of live components, and `.js` and `.mjs` below `--public`. That folder may not overlap `--write` or `--edit`. ⚠️ Another program that copies the files of visitors into `--public` undoes this |

⚠️ The page function runs twice for each press. It runs once more for files over 1 MiB, for a component that hears another, and for an item from a component further down. The guards run once, before. Keep changes in actions.

Tests: `live_components::`, `component_actions::` and `tests/live.py` in kscript-libraries, which also uses three browsers. Both halves were reviewed independently on 25 December: [the first](../progress/2026-12-25-live-components-review.md) and [the second](../progress/2026-12-24-live-state.md#review-of-the-second-half-25-december).

## Derived fields and nested structs

A [derived field](language.md#derived-fields-and-nested-structs) resolves to the source's own type and rule, so it cannot be looser. A `private` source can be derived only in the file that wrote the mark. A `private set` source, which every file may read, can be derived anywhere and stays `private set`: only the deriving file sets it, on its own struct, and data never does. A mark is tied to the deriving struct, whose value is not accepted as the source. The compiler checks each derived field against the strictest mark along the whole chain of sources and refuses one whose mark is missing. A default written on a derived field must pass the source's rules, and a [literal field](language.md#derived-fields-and-nested-structs) is a `oneOf` of one value, so input is never filled in or corrected. A nested struct composes its parent and cannot declare a parent field again, so no variant makes one optional, looser or visible. One file marks a private field: if any other part of a composed struct, from another file, declares it, marked or not, that is `KS_PRIVATE`. Otherwise that file could set it, read it, give it a default or clear the default its methods rely on. Regression: [`tests/derived_types.rs`](../tests/derived_types.rs).

[`value->toJson(Struct, {..})`](language.md#write-a-value-as-another-struct) builds the struct only to write it: the program gets text, never the value. So another file may fill a derived `private set` field from the value it could read anyway, and may not give one itself (`KS_PRIVATE`). A `private` field is read only in its own file and never written. Elsewhere an optional one is left out and a required one is `KS_PRIVATE`. Only fields written `from` the value's struct are copied, so a field added to the source later is not published.

## Unions of structs

A [union](language.md#unions-of-structs) adds no way to read a field. It says which struct a value is, and that struct's own rules decide the rest.

| Boundary | Behaviour |
| --- | --- |
| Unknown data | The literal field picks one struct, and only that one is checked, so its rules, unknown-field handling and `private` refusals apply. No member is tried in turn. Nothing matching fails, naming the field and never its value |
| No literal field | Refused by the compiler where data would become the union, and at run time for a callback, a generic result or an untyped function |
| Typed value | Marked with its struct when it enters. The mark is not in JSON, printed text or equality. A write to the map, or a check as any plain struct, clears it, also for a struct with `private` fields |
| Proof of `private` fields | Kept apart from that mark. A union neither gives a value the proof that its declaring file made it nor takes it away from that struct, so a value goes to a plain struct and back as it does without a union. Entering the union as another struct drops the proof |
| `private`, `hidden` | A field `private` in one member is not readable through the union, in any file. `m["name"]` is refused. After a `match`, the struct's own rules apply |
| Exposed models | Every member is checked, so a union holding an unexposed model or an untyped field is `KS_EXPOSE`. Nothing is dropped from a union: it is refused |
| A member's own `toJson` | `toJson` on the union is refused, as it would write what that method leaves out. As for a plain struct, `toJson` on a list or struct holding the value, and `withHidden`, still use the built-in one: mark such fields `private` or `hidden` |

## Function guards

[`->can(policy)`](language.md#guards-on-functions) is compiled into the function, so no caller can skip it. It is only as good as its inputs: the person a policy checks must come from a provider or other trusted source, never a path segment, query or body. A route handler with a guard reads no query value, and no request body for a policy parameter. A route without any guard is still public.

A `[guards, handler]` list lowers to `->use`, so it cannot skip a group guard or a function's own `->can`. When a route would reject a body, segment or missing record, it first asks the handler's `->can`, so a refused caller gets 403 and learns nothing about the input. A record or provider the policy itself reads is still resolved first. A guard's own parameters are checked before it runs. [Typed segments](language.md#typed-route-literals) never echo the rejected value. Regression: [`tests/route_literals.rs`](../tests/route_literals.rs).

## Function add-ons

[`->name()`](language.md#add-ons) is compiled into the function, so no caller skips it.

| Boundary | Rule |
| --- | --- |
| Refusals | Every `->can` of the function runs before its first add-on. A `Forbidden` raised inside the wrapped function cannot be caught, replaced or dropped by an add-on. A function the add-on calls itself is ordinary code |
| Grants | The add-on's body is checked against its own package's grants and the wrapped body against its own. Neither borrows. A package using an add-on needs every grant of the add-on's package (`KS_GRANT`), as for a call |
| Function values | A wrapped function passed to a package answers for the add-on and for the body behind it |
| Trust | An add-on can skip the function, run it twice or keep its result. Install one as you would any library. It sees a digest of the arguments, not the arguments. Someone who can guess a short argument can confirm it from the digest, so do not log or send `call.key` |
| Drift | A library that adds a host operation to an add-on is lock drift, as for any function |

### Kept results

`slot` is the only program state that outlives a request.

| Boundary | Rule |
| --- | --- |
| Users | Every `->can` of the function runs before the slot is read, on every call. A function that runs another `->can` or `->use` further in, on a function or a route, cannot be kept, as a kept value would skip that decision. Write the guard on the kept function |
| Requests | The key covers the arguments only. A kept function, and the add-on, cannot read or answer the current request, directly or through a call |
| ⚠️ State elsewhere | A function can still depend on a file, the clock or a connection. A tenant set on a database connection is not in the key: pass it as an argument, or two tenants share an answer. A permission checked with an ordinary `if` inside the function is not asked again until the value ends |
| Packages | Each use of an add-on has its own slot, named by a digest of all sources. No program can name another's, and a package gets no grant from one |
| Secrets | A hidden value, a private field or a function gets no key and is never kept, and a declared result that is sealed, or holds a sealed type at any depth, is refused. A sealed value returned as `any` is plain text when run, so it is kept and comes back as `any`, never sealed. Kept values stay in memory for up to a day after the request |
| Reads | A value is decoded and checked as the declared result again. Whatever fails is a miss |
| [Unions](#unions-of-structs) | The key and the kept value say which struct a union holds, so two structs with equal fields never share an answer |
| Limits | A full slot drops its own values. A full process keeps nothing new, so one function cannot push out another's, but one can fill the 64 MiB and leave the rest without. Hashing 3 MB of arguments took about 8 ms |

An add-on without a body is refused where it is used, never dropped in silence. The pass that links a library's `index()` keeps a guard or add-on written on it. Regression: [`tests/add_ons.rs`](../tests/add_ons.rs), [`tests/add_on_slots.rs`](../tests/add_on_slots.rs) and [`tests/package_authority.rs`](../tests/package_authority.rs).

## Exposed models

[A route handler returns a model only when it is `exposed`](blocks.md#exposed-models). The check is made while compiling and refuses any result type it cannot see through (`any`, `map`, untyped lists), so an unexposed row cannot travel inside one. It applies only when the model library declares `exposed` on `block`. An exposed model's field that holds an unexposed model is removed from the value before the library's `handle` hook sees it, with a `KS_SKIPPED` warning. The type is copied without the field, so a value cannot bring it back. A struct or tagged enum that names an unexposed model is still refused. [Model ID types](blocks.md#model-ids-and-relations) stop one model's ID being passed as another's while compiling. They are not authorization: check ownership in the application. It is not a data-flow check: code can still copy fields into a public struct, build text itself or render them in a view, and the block library's own response type is trusted. Regressions: [`tests/model_exposure.rs`](../tests/model_exposure.rs), [`tests/model_relations.rs`](../tests/model_relations.rs).

An exposed model cannot compose an unexposed one with `with [...]`. ⚠️ An exposed model or a struct that declares the same fields itself, or derives them with `from`, still accepts an unexposed model's value and sends those fields: types are matched by shape, and the written fields are the author's decision to publish them.

## Script arguments

The words for a [script's `main`](language.md#script-arguments) are untrusted text. They pass the same type and refinement checks as other typed input, before any code runs.

| Guard | Effect |
| --- | --- |
| No grant from a word | The words are taken apart from KScript's own options first. A parameter cannot have an option's name (`KS_SIGNATURE`), a script cannot read which options it was started with, and a word after `--` is never an option |
| No option by accident | Every unknown `--name` is `KS_USAGE`, so a mistyped `--read` stops the run. `--read=dir` is refused too |
| Never code or a path to KScript | A word is a value. The script still needs a grant to open a path it was given |
| Limits | 10,000 words and 1 MiB together (`KS_USAGE`) |
| No value in a message | A refusal names the parameter and what it needs, never what was typed. When `main` has a hidden parameter, an unknown name is not repeated either, nor what its type lists under `oneOf` and `not` |

⚠️ **Put words you did not write after `--`.** A program that starts a script with somebody else's text must write `kscript tool.kscript --read data -- "$text"`, and the same for a built program. Before `--` such a word can be an option, so `--exec` followed by a path would be a grant.

⚠️ **A hidden parameter is not secret from the computer.** Whatever is typed after a command stands in the process list, which other users and programs can read, and often in the shell's history. KScript allows such a parameter, never prints its value, and says so in the generated help. For a password or key prefer an [environment variable](#clock-and-environment) with `--read-env NAME`.

## Kept versions

[`kscript version`](install.md#switching-versions) runs another release of KScript than the installed one. The `kscript.json` that asks for it is part of the project, so it is untrusted text.

| Guard | Effect |
| --- | --- |
| Only a release or a series | No path, address or range chooses anything (`KS_MANIFEST`). The program that runs is always one in the installation's own `versions/` folder |
| The project of the file | A file takes the pin of its own project, as its imports do. The folder you are in decides only when no file is named |
| A floor for projects | A project chooses the oldest release with `kscript version`, or newer, or the installed one (`KS_VERSION_PIN`). The floor, `PROJECT_OLDEST` in `src/versions.rs`, is raised with each security fix. A person's `KSCRIPT_USE` and `version use` choose any |
| KScript's own processes | Code that `kscript mcp` runs, workers, scheduled rounds, test processes and migrations get `KSCRIPT_USE` with the release that started them |
| Opening a project downloads nothing | A version that is not here is `KS_VERSION_MISSING`. A person runs `kscript version install`, `use` or `pin`, or writes `--install-version` |
| Downloads | From the KScript releases over HTTPS only, the installer for this platform and profile against `SHA256SUMS`, then the checks of setup. A failed step leaves nothing |
| A kept release never switches again | So there is no loop, and it runs when started by its path |
| `KSCRIPT_USE` | A script cannot give it to a program that it starts, as for every `KSCRIPT_` name |
| Left by a stopped install or removal | `.X.PID.tmp` and `.X.PID.gone` go with the next install, a stage after an hour, and with uninstall |

⚠️ `--install-version` downloads what the project asks for. Where CI runs changes from outside, set `KSCRIPT_USE` instead. ⚠️ `SHA256SUMS` detects corruption, not a publisher: the same limit as [`kscript update`](install.md#update-kscript).

## The message of an uncaught throw

A `throw` that nothing catches shows its `message` to the person who started the program: in the terminal, in the JSON of `kscript FILE` and `kscript run`, in the debugger, and on standard error of a built program. [What it looks like](errors.md#uncaught-errors).

| Guard | Effect |
| --- | --- |
| A service never tells it | A visitor gets a status with an empty body. The log has the type and [the place](#serving-http), no message. A run that answers one request (`--listen` without `--serve`) tells the person who started it, not the visitor |
| Hidden values | They are `<hidden>` in the message |
| Only `message` | The other fields of a payload, and its `cause`, are not shown. A `Validation` or `Type` failure also shows `path`, `code`, `expected`, `message` and `fields` of each entry in `errors`, and nothing else of it. Regression: [`tests/uncaught_problems.rs`](../tests/uncaught_problems.rs) |
| Control characters | Replaced, as are the characters that turn text around, so a message cannot move the cursor or hide text. It is one line of at most 1,000 characters |
| Places in a built program | The program holds the file names, function names and lines of its `throw` statements and calls, relative to the project. It holds no path of the computer that built it. A program that answers requests holds none |

⚠️ Do not put a secret in a message as plain text: declare it `hidden`. Regression: [`tests/script_arguments.rs`](../tests/script_arguments.rs).

## Rights while debugging

A launch configuration is a file of the project. It can ask for a right, and only a person or a command line gives one.

| Guard | Effect |
| --- | --- |
| `kscript debug` takes rights on its command line only | A `launch` request with a right is `KS_GRANT`. The parser and the checks are those of `kscript run`. `kscript debug FILE` is a client of the same server, so it can do no more |
| The extension asks in a modal dialog | It names the program and each right with its full path. Control characters are refused, so a name cannot look like another line |
| "Always" is kept outside the project | It holds for one folder, one program and exactly these rights. `--exec`, `--service` and `--edit` are asked for each time |
| A folder outside the project | The dialog says so |
| `${env:NAME}` in a launch configuration is refused | It would hand over a variable without `--read-env` |
| `env` fills only what `hostEnv` reads | A program that the script starts never gets it |
| Loopback, one worker | `--listen-public`, `--workers 2`, `prod` and `ci` are refused |
| A question while paused only reads | It is compiled by the real compiler as a body of its own. Host calls and changes are refused before it runs. A function of the program is called only when nothing it can reach prints, asks the host, keeps a value, runs in parallel or reveals something. The VM runs no function value of another run, and no body that this check did not see |
| A question leaves the program as it was | An error it throws is apart from the one that the program is stopped at |
| A question ends | 1,024 bytes, 100,000 steps, one second, and 32 MB beside the memory of the program |
| Hidden values | They print as `<hidden>`. Comparing, measuring or revealing one is refused, also in a condition, a log message or a function that a question calls |

## Records given to a model library

A verb that takes [`Self`](language.md#query-fields) gets a record the compiler checked: the model's fields and nothing else, relations removed, hidden values still covered, every rule passed. The library's code does not run for a record that fails.

| Input | Guard |
| --- | --- |
| JSON or a `map` given whole to `add` | Extra keys are dropped and a `private` key is `KS_PRIVATE`. ⚠️ Every public field is taken, so a sender can set `role`. Name the fields, or check the data as a struct of the public ones first |
| JSON or a `map` given to `where` or `update` (`Self.Partial`) | Refused while compiling: the sender would choose the columns |
| Another struct's value given to `Self.Partial` | A field that is `private` or `private set` in the model is `KS_PRIVATE` while compiling, also in the file that declares it: that struct may hold data |
| ⚠️ Fields by name, `Note->add(id: 1, balance: 3)` | Not guarded: any file can set the model's `private` and `private set` fields this way, as in 0.16.0. The record forms refuse it. Closing it breaks calls that work today, so it needs a decision |
| `catch Type` | `err` names declared fields and types, never a value |
| JSON or a `map` given whole to `create` (`Self.New`) | As `Self`, and the fields the library fills in are taken out: a sender cannot choose an ID |
| A condition, `where(.pages > n)` (`Self.Filter`) | Written in the source and checked there. The library gets field names of the model and values, never text. Input can only be a value. A `hidden` field takes `==` and `!=` only, and another file's `private` field no test at all, because the matching rows would tell what it holds |
| A path such as `.books.notes` | Written in the source, so input cannot choose what is loaded |
| A change that names one side of a rule | ⚠️ Not checked against the stored row |

Regressions: [`tests/model_records.rs`](../tests/model_records.rs), [`tests/model_paths.rs`](../tests/model_paths.rs) and [`tests/model_filters.rs`](../tests/model_filters.rs).

## Declared errors: the payload is checked at the handler

`catch Name as e` for an `error Name { ... }` checks the caught failure against the declaration before it types `e`, so a map that only claims `type: "Name"` (built apart from a throw, decoded from JSON or thrown by another module with the same name) cannot give a handler a field of the wrong type. A mismatch is fatal (`KS_TYPE` or `KS_FIELD`) and no handler runs. A bare `throw` in that handler rethrows the checked copy, so undeclared keys of a forged map do not reach an outer untyped `catch`. A private error is not nameable from another module. A tagged enum in a payload is rejected unless it was constructed or decoded, and a payload's own fields never appear in a diagnostic. Its `message` does in [one case](#the-message-of-an-uncaught-throw). Do not use an error's payload as proof of identity: the `type` is only a name.

## Errors that a visitor may read

`error Name(status: 409, exposed)` is the only way an error's message or fields reach a visitor. [How to write one](errors.md#tell-a-visitor-of-a-site).

| Guard | Effect |
| --- | --- |
| Nothing by default | An error without `exposed` sends its status alone, also when the library gave it one, such as `NotFound` |
| The mark is on the value | `throw Name` puts it on the checked failure. No source can write it, and any change to the value removes it |
| A forged failure | The compiler replaces the entry `#answer` before the library sees it, so a parsed document that claims a status or `exposed` gets a bare 500 |
| Fields | `KS_EXPOSE` refuses a field that may hold anything. `hidden` fields and the `cause` stay out, also the name of a `hidden` field that is null. The name of the error is sent |
| ⚠️ The message | It is text that you write. An error that puts a caught message into an `exposed` one sends it |
| A guard that throws | The handler and the later guards do not run |

Regressions: [`tests/error_status.rs`](../tests/error_status.rs) and `tests/error_answers.py` in kscript-libraries, with real requests.

## HTML from `view` declarations

With a [typed view library](blocks.md#typed-views), `view.Html` is a sealed string. It comes from the library's own functions, or from the compiler joining a fence's literal markup with escaped slots. No source can spell that compiler step, and slot expressions have no extra privilege: a raw `string` is always escaped, and returning one as `Html` is `KS_SEALED`.

| Guard | Effect |
| --- | --- |
| Refused positions | Event, `srcdoc`, `http-equiv` and other acting `meta`, `srcset`, a whole `script src` or stylesheet address, text and URL slots, raw text elements and HTML integration points inside `svg`, every slot in `math`, a slot that could finish a `title` or `textarea` end tag, style bodies and scripts that run, tag and attribute names, after `<` |
| `style` and colour attributes | A slot is one token of letters, digits, `#`, `.`, `%` and `-`, or a gradient of such tokens and `rgb` or `hsl` colours. The compiler refuses a `style` whose literal text could join it into a function, string, comment, URL or property name |
| `link href`, `meta content` | What a browser does with the value depends on `rel`, `name` or `property`, so that word is literal, comes first and is on a list. Another one after the slot is refused. Addresses keep the scheme and `//host` checks of `href`, without `mailto` and `tel` |
| Loaded scripts and styles | A value never chooses the host or adds a folder level: the address starts with a literal `/`, and a slot is one plain name. In `/{a}/app.js` the author lets `a` name the folder. Percent-encoding is not enough here, as many servers decode `..%2F` before they look for the file |
| svg geometry | The static type is `int` or `float`, so no text reaches it. SMIL `to`, `from`, `by`, `values` and `attributeName` take no slot: they could write an `href` |
| `url(#…)` | The literal `#` keeps it on this page, and the value is percent-encoded |
| JSON scripts | Only when the first `type` is exactly `application/json` or `application/ld+json`, which no browser runs. The compiler writes the whole body and escapes `<`, `>` and `&`. The value's type follows the [exposed model](#exposed-models) rule, and hidden and private fields stay out. As everywhere, text the author already built from a model is only text |
| Directives | Element text only, so no branch can finish a tag |
| `<k:page>` | The compiler passes the library's `page` two `Html` values it joined itself, and the value only as the library's own type. The view's `head` and `body` are whole, in order and outside every branch, so neither can end the document early. The `head` holds no text, slot or other element that would make a browser start the body there. The library's `page` must be public, not generic and take and return `Html`, else `KS_SIGNATURE`. The library joins the rest as text inside the module that owns `Html`. `kscript/view` does so with the escapers above: text with `escapeValue`, addresses with `escapeUrl` as for `src`, and each part of a stylesheet, script or manifest path with `escapeAsset` after a literal `/` |
| `unsafeRaw` | `KS_GRANT` when a package calls it |
| `handleHtml` | Takes `Html` as markup only from the library application code imports as `view`. Another module's sealed `Html` is plain text |

⚠️ A word such as `fixed` is a valid CSS value, so `position:{x}` lets `x` choose the position. Write the property for the value you expect. ⚠️ Page scripts must read a JSON script with `JSON.parse(element.textContent)` and must not put its strings into `innerHTML`.

⚠️ The duplicate checks of `<k:page>` help an author. They refuse character references in the words they compare, but they are not a guard: an `{html}` value in the body can hold any tag.

⚠️ Trusted: the view library's escapers and `page`, and every view's literal markup, a dependency's included. Escaping is no defence against a client-side template engine that reads the page's DOM.

## Comparisons worth proving

| Reference behaviour | Proposed KScript guarantee | Release evidence |
| --- | --- | --- |
| [Go module authentication](https://go.dev/ref/mod#authenticating) uses checksums and a checksum database for applicable modules. | Verify content, bind the publisher and origin, and require review of added authority even for an authentic update. | A correctly signed update requesting network access is blocked pending policy review. |
| [Deno's security model](https://docs.deno.com/runtime/fundamentals/security/) describes shared privileges for modules on the same thread. | A library receives only explicitly delegated capabilities, even when the application has wider access. | A report formatter cannot use its host application's database connection or outbound network by default. |
| [Cargo build scripts](https://doc.rust-lang.org/cargo/reference/build-scripts.html) can run package code during builds. | Dependency restore, analysis and ordinary builds execute no package-provided scripts, macros or plugins. | A fixture containing a build hook is rejected without side effects. |
| PHP/Laravel and Go web services are comparison workloads. | Generated routes have explicit access policies, typed input, escaped output and parameterised values by default. | Run matched applications against the same black-box validation and authorisation tests. |

Compare pinned versions and document default versus hardened configurations, dependencies and platform differences. Publish only reproduced results. These are design goals, with no comparative security claim yet.

## Planned threat model and authority

Protect source, credentials, user data, filesystem, build runners, signing keys and published artifacts. Assume malformed input, an untrusted project opened in an editor, a compromised dependency, a hostile archive or a faulty extension. Trusted components include the verified compiler, host broker, OS isolation and approved signing roots. Document residual risk from compromise of those components, side channels and deliberate disclosure through legitimately granted resources.

1. Packages request effects. The application grants narrowly scoped rights. Deployment policy can reduce them further. The effective set is the intersection of request, application grant, caller delegation and environment limits. A missing grant denies access.
2. Pass opaque, scoped handles through checked host interfaces for files, network destinations, secrets, environment keys, subprocesses, database operations and device access. No ambient raw filesystem, process or socket entry points. Do not inherit grants through transitive dependencies, callbacks or tasks. Check every host operation, including deferred ones.
3. Check statically known effects during compilation. Enforce dynamic scopes at runtime in both backends. Preserve checks through optimisation. Bind access to opened resources, account for links and platform path rules, validate network destinations on redirects and bound time, bytes and concurrency.
4. Run untrusted executable extensions in isolated workers with minimal credentials, bounded messages, CPU and memory limits, timeouts and cancellation. Refuse unsupported isolation modes. Native machine code in the same address space is outside this isolation guarantee.
5. Produce a redacted explanation of the requesting package, operation, denied scope and policy source. No automatic permission escalation. Keep development, test, production and deployment policies separate.

**Example.** A backup application gets read access to a selected input and write access to a chosen destination. Its formatter receives a data stream. Its storage adapter receives only the destination handle. Its deployment provider receives no application runtime access. Tests must show the intended copy succeeds and unrelated file, environment and network operations are denied.

## Language and framework defaults

- Bounds and overflow checks in release builds, definite assignment, explicit nullable access, checked conversions, exhaustive matching and explicit handling of fallible results. Isolate and review unsafe runtime code and foreign interfaces.
- Enforce task lifetimes, safe sharing and cancellation. Test cleanup after errors and bounded recursion, parsing, decompression and request sizes. A [regular expression](native-types.md#regular-expressions) takes time in proportion to the text for every pattern, also one that a user typed, and counts against the steps and the deadline of the run.
- Use secret values with redacted output, explicit disclosure and dedicated password hashing APIs. Keep secrets out of generated binaries, fixtures, agent context, crash reports and telemetry.
- Bind SQL values separately from query text. Allowlist identifiers. Escape HTML by output context. Require explicit reviewable APIs for raw output. The SQL text that a file passes to `kscript/sql`, or to `statement` and `modifyCheck` of a `migration` block, stands written in the program (`KS_SQL`): only `kscript/database`, `kscript/migration`, `kscript/orm`, `kscript/sql` and the entry file of a package that the application pins may build it, so a package from others may build SQL, and the lock names it. The application lists the four itself, or one of them brings another. Its own files get no such right under any name. A call of theirs to `kscript/service` begins with its operation, `area.name`, outside `sql`, and a route `area.on` has an operation of that area third. The rule guards against mistakes and does not reach migration values: a migration, or a list of losses for `sql.change`, put together by hand or parsed from JSON still runs whatever SQL it holds. A [sealed type](native-types.md#sealed-types) lets a library make its trusted-output type unforgeable. Validate request shape and resource ownership independently. Deny unclassified routes until declared public or protected.
- Provide secure session defaults, CSRF controls for cookie-authenticated writes, rate limits, restricted cross-origin defaults, request deadlines and generic production errors. Test with two distinct users and synthetic data.

## Supply chain and response

Verify signatures against configured trust roots, key rotation and revocation state before unpacking. Reject archive entries outside the package root, unsafe links, duplicate names after normalisation and excessive expansion. Separate untrusted caches from release inputs. Record the compiler, dependencies, provenance, checksums and software bill of materials for each artifact.

Publish a private reporting channel and supported-version policy before public preview. Assign a security owner to triage, reproduce with a minimal private fixture, patch supported branches, rotate affected credentials, withdraw compromised versions and publish verified replacements and an advisory. Rehearse revocation and rollback before stable release.

## Command and process grants

[Managed site launches](packages.md#steps-reloads-and-local-services) use the reviewed environment lock. Automatic steps require an absolute executable grant for every program and explicit variable grants. Programs run in the project directory with separate arguments. Granting a shell, interpreter or executable that loads project files can allow arbitrary code. Review the project and grant only trusted executables. The host permits up to 64 startup and 64 shutdown steps and 32 services. Its existing process limit of 64 arguments and 16 KiB applies to the constructed command including Docker options.

The Docker grant permits starting digest-pinned images on the local daemon. Treat it as privileged. Ports bind to loopback. Container variables travel through standard input and may be visible to anyone with access to Docker. The CLI discards step output and accepts only a full hexadecimal container ID before probing or stopping it. Review command and application locks separately. Reload retains the last compiled program on failure, so stop the listener before revoking authority.

Discovery reads literal names from top-level blocks in the declared input file and its sibling directory. It rejects symlinks, duplicate names and indirect provider aliases. `--list` reads declarations without running a plan. Review every input before `--lock`. A registration lock records all targets, module content hashes, manifests and imports. Adding, editing or removing a sibling invalidates the lock. A plan may be previewed before locking. Execution requires a matching lock.

Plans run in a step-limited VM without host operations. The host-enabled CLI also checks a five-second deadline during VM execution. Only a direct, pinned and selected command provider can consume a typed block or project export. The host treats the provider result as data. Review projects and providers before authorising a process. Grants never make a third-party executable safe to run.

```mermaid
flowchart TD
    A["Selected typed block or project export"] --> B["Selected library builds a plan"]
    B --> C["Review JSON arguments, input and variable names"]
    C --> D{"Explicit execution grant?"}
    D -- No --> E["Return plan without launching a child"]
    D -- Yes --> F["Check graph lock, executable path and variable grants"]
    F --> G["Spawn trusted program with separate arguments and bounded streams"]
```

`--exec` grants one absolute executable, and a script can have up to eight, [each with a name](#programs-of-a-script). The program can act with the operating system rights of the caller, including access to any Docker daemon available to it. Command arguments and standard input may themselves describe powerful actions. Run only trusted projects and review all dependencies, the editable entry file, and the chosen program. Keep paths stationary. Use a separate account or isolated worker with limited credentials. Do not grant a shell to untrusted scripts.

The [process adapter](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-process/src/index.kscript) accepts separate strings, gives the child only the variables and the input that the script writes down, and caps each UTF-8 stream at 1 MiB. Its [time limit](#process-time-limit) is five seconds unless the call sets another. Project command execution uses a five-minute deadline, passes the planned input over stdin and grants only explicitly named required variables. A plan may hold [several steps](packages.md#plans-with-several-steps), each at most fifteen minutes. `--exec` is then given once for each program, and a missing or unused grant stops the plan before any step. A granted program may run in several steps, with any arguments the locked plan gives it. The only output that a later step sees is one `sha256:` digest. Child streams are withheld from CLI results. The child and any tools it calls may still log or persist secrets. A timeout attempts to stop the direct child. Descendants and external changes may survive. On Windows, inherited handles can keep a caller’s capture pipe open after the CLI exits. Use process exit to measure the deadline and redirect output to files when testing that case.

### The assistant server

`kscript mcp` answers an assistant that may repeat text from anywhere. [What it can do](mcp.md#what-code-may-do) is fixed in the host.

| Threat | Answer |
| --- | --- |
| The library or a message asks for more | The host knows seven asks. Any other is refused |
| Code from the assistant reads files or connects | It runs in a process of its own without any grant, delegation or variable, in an empty folder |
| A check starts something | Checks and formatting never run code. A `file` stays below the project folder and is no link |
| `file` is used to find out what exists | Every refused name gets the same code, and no path is in the answer |
| A web page calls the HTTP server | Loopback only, a new token at each start, an exact `Host`, no `Origin`, no bare line feed in a header and only `application/json` |
| A batch keeps the server busy | Nothing starts later than 15 seconds after its message came |
| A refused run makes the assistant open the project | The answer names the missing right, and not how to add it to `kscript.json` |
| `.mcp.json` of a user is broken | Only the `kscript` entry is added. A link or other JSON is left alone |

Other programs of the same user can read the token from the terminal, as they can read the project itself. It is in no argument, variable or file.

The token is 256 bits. On Linux and macOS it comes from `/dev/urandom`. On Windows it is the SHA-256 of eight SipHash results under four keys of 128 bits, one for each new thread, which the Rust standard library takes from `ProcessPrng` of the system. Rust documents those keys as random, not as fit for secrets. They are, in the pinned toolchain. Read `hashmap_random_keys` again when the toolchain changes, or take the `getrandom` crate.

### Programs of a script

⚠️ Needs a KScript newer than 0.16.0 and `kscript/process` 0.2.0.

`kscript changes.kscript --read . --exec git=/usr/bin/git --exec /opt/tools/report` grants two programs, `git` and `report`. [How a script calls them](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-process/README.md#several-programs).

| Rule | Detail |
| --- | --- |
| Names | `NAME=` takes lower-case letters, digits, `-`, `_` and `.`. Without it the name is that of the file, without `.exe`. The same name twice, or a ninth program, is `KS_GRANT` at the start |
| Which one | `program:` can be left out when there is one. Otherwise a missing or unknown name is `KS_PROGRAM`. Nothing is looked up in `PATH`, and no shell is involved |
| `folder:` | Below `--read`, or below `--write` or `--edit` when there is no `--read`, with the [checks of every name](#changing-files). Without it the program starts beside its own file |
| `env:` | The child gets these variables and no others: at most 64, and 16 KiB together |
| `keep:` | Names of variables that go on from this process to the child. Each needs `--read-env NAME`, and the script never gets the value |
| Never set | Names that begin with `LD_`, `DYLD_`, `__XPC_` or `KSCRIPT_`, and `GCONV_PATH`, in any case: `KS_ARGUMENT` |
| `input:` | Text. With the variables and the other options it holds a little less than 1 MiB, the most of one value. A child that stops reading early is no failure |
| `show: true` | The child writes to the streams of this process, and the result holds no text. Where they are not the script's own (a debugger, a service, a result as JSON) the text is kept and printed at the end |
| Packages | Only the application calls `kscript/process`. A package with the right `exec` calls `hostProcess(args)` or `hostProcess(args, timeout)`, so it needs that there is one program, and gets no folder, variable or input |

⚠️ What a grant does not hold:

- The child has the rights of your user. `--read`, `--edit` and the other flags do not hold it back, and its arguments, variables and folder can make a harmless program run another one. `git` in a folder that somebody else filled is such a case.
- Arguments can be read by other programs of the computer. A password belongs in `env:`, `keep:` or `input:`. No error or log names one.
- With `show` the child can write control characters to the terminal.

Tests: [host rules](../src/process/tests.rs), [process_run.py](https://github.com/orimovo/kscript-libraries/blob/main/tests/process_run.py).

### Process time limit

A program started by `p.run` is stopped after five seconds. Set `timeout:` to change that, from `1ms` to `15m`.

```kscript
import "kscript/process" as p

let built = p.run(args: ["build"], timeout: 2m)
```

| Case | Result |
| --- | --- |
| `timeout:` passes first | `KS_PROCESS_TIMEOUT`. Raise `timeout:` |
| A request deadline or `--deadline` passes first | `KS_TIMEOUT`. A longer `timeout:` does not help |
| `timeout:` under `1ms` or over `15m` | `KS_VALUE_LIMIT` |

No grant changes: `--exec` still decides what runs, and `timeout:` only how long. The parameter needs the `kscript/process` release that has it, and a compiler newer than 0.13.0.

### Programs started at the same moment

| System | How a program is kept from the pipes of another |
| --- | --- |
| Linux | Each pipe is private from the moment it is made (`pipe2`) |
| macOS | It cannot do that, so programs and providers start one after another. Each start took 16 ms at most, also when macOS then checked a new program for seconds. No start waits for a program to end |
| Windows | The standard library starts one program after another (read in Rust 1.100.1, not tested) |

A program with the pipe of another would keep the caller of that one waiting until its deadline. Check: `cargo test --locked --features host --bin kscript process::tests`, on macOS and Linux.

On the first run of a newly built program, Windows can take longer than usual to start it, probably because of an antivirus scan (not measured). Check: `cargo test --locked --all-features --test it -- process_timeout:: process::`.

`--connect` grants a single numeric loopback or private TCP endpoint. The [network](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-net/src/index.kscript) adapter and `kscript/redis` 0.1 share that grant. It grants access to the endpoint as a whole. Neither implements TLS. Use only trusted isolated endpoints. `kscript/redis` 0.1 requires unauthenticated RESP2, QUIT and the default database. Since 0.2.0 [`kscript/redis`](redis.md) uses `--service` in its place, with a password and TLS. Never assume a timed-out write was rolled back.

## Optional service processes

The host feature adds `--service ABSOLUTE_FILE` for a trusted, separately installed provider. Ordinary KScript packages cannot invoke the primitive. The compiler checks the reviewed `kscript/service` adapter. In the root application manifest, mark each trusted wrapper and each intermediate library that needs to call it with `"service": true` on its dependency record. Check the full graph and lock it before running. The application's own files are trusted. Neither installation nor a manifest alone starts a process, with one exception: the [window program](#a-librarys-own-program) of `kscript/desktop`.

```mermaid
flowchart LR
  App[Application] --> Auth[Explicitly trusted auth library]
  Auth --> Adapter[Reviewed service adapter]
  Adapter --> Grant{Service path granted?}
  Grant -->|no| Stop[Denied]
  Grant -->|yes| Worker[Private pipe to provider]
  Worker --> Config{Operation configured?}
  Config -->|no| Reject[Denied]
  Config -->|yes| DB[Session database]
```

A service grant covers **every enabled operation** in the provider. Enable only the operations the application needs. Every trusted wrapper can use those operations. The provider runs with the OS privileges of the invoking account. Keep its executable, private configuration and data outside application write grants and untrusted directories. Never point the grant at a program supplied by a project you have not reviewed. The process starts with no arguments and none of your variables, only `KSCRIPT_STDIN=frames`. It receives length-prefixed UTF-8 fields on a dedicated pipe, up to 8,192 fields and 1 MiB per frame. The last field may be bytes, marked in its length, and then the frame may have 64 KiB more. The host asks a provider for its `features` first and sends bytes, or asks for an answer in parts, only if it lists `bytes` and `stream`. A feature that starts with `say:` is a line for the operator: when a site starts with `--serve`, the host prints it, such as `Service  passwordMinimum is 8. The default is 15.` At most 8 lines of 200 printable ASCII characters. The site serves while the host waits, and stopping the site does not wait for it. A provider that gives no answer gets one warning line with its file name, as silence would look like no lowered setting. What a provider prints by itself is still never shown. The host starts at most one provider per active worker, up to 32 per process. A site that starts runs one more, only once, to ask for those lines, and ends it when it has answered, after 30 seconds, or when the site stops. On Windows, and after a kill that cannot be caught, a provider that ignores the end of its input can stay. A program that a provider leaves behind on its pipe counts until it ends. Size the pool for its database connections and password hashing memory.

A protocol failure or timeout discards the channel without replaying a request. A write may already have committed. Check its outcome before retrying. Use a supervisor or container to bound OS resources and to clean up descendants. Service permissions are independent of file, network and process grants. The provider has its own policy for external resources.

**Further databases.** A service grant does not open the provider's further [`databases`](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md#further-connections). The application lists each one that its program may reach, beside `kscript/sql`:

```json
{ "dependencies": { "kscript/sql": { "path": "libraries/sql", "service": true, "databases": ["reports"] } } }
```

| Rule | Kept by |
| --- | --- |
| Only the application writes the list, only on `kscript/sql` beside `"service": true`: 1 to 16 names | The manifest check |
| Each name is a right in the lock. A new one stops with `KS_LOCK_DRIFT` until `kscript lock` | The lock |
| `sql.on("other")` written in the source | The compiler: `KS_GRANT` |
| A name that only the run knows, or a `sql.on` frame that a program or package sends itself | The host, before the provider gets anything: `KS_GRANT`. Also in a built program |
| A frame with a mark that only the host writes, from any service call | The host: `KS_GRANT`, and `KS_READ_ONLY` from `hostServiceRead`. Test: [host_marks.rs](../tests/host_marks.rs) |
| `orm Sale(database: "reports")` and `migration addSales(database: "reports")`: the name is written as text and listed | The compiler: `KS_CONST`, `KS_GRANT`. The host checks what the run sends all the same |
| A read of a further database, also in a `parallel` entry, is `sql.query` there and nothing else | The host admits no other operation as a read, and the provider runs it where writes are refused |
| A relation or reference between two databases | `kscript/orm`: `ModelError` |

⚠️ A model is data: a program that changes the `database` of a model value can point it at another listed database, never at an unlisted one.

⚠️ The list is for the whole program, not for one package: every package that may call the service reaches every listed database. ⚠️ `redisNamed` and `jobsNamed` need no list. Test: [named_databases.rs](../tests/named_databases.rs).

**Plain HTTP.** A provider asks another machine over TLS, and a server beside the program by name only where its settings turn `privateNetwork` on and the name leads to private addresses. An application can take both rules away for what it names, in the `kscript.json` of the project: `"allowPlainHttp": ["files", "http://search:7700"]`, up to 32 bucket names or exact origins, with no wildcard. ⚠️ For those, anything sent and received can be read and changed by anybody on the way, keys in headers included, and the address is not checked: a name may lead to any machine. `kscript lock` records the list and shows it for review, `--locked` refuses a change of it, a package that declares it is refused, and the host says a warning for each entry when it starts the provider. No program and no environment variable of yours can set it. Buckets that share one origin share the permission: naming one of them lets the provider reach that origin without TLS. `kscript test --service` does not pass the list, so tests keep the strict rules. In a setup of `kscript/run` for Docker, Meilisearch and RustFS turn `privateNetwork` on, which also lets Redis and PostgreSQL be reached without TLS on that network.

**Shared state.** A connection has a fresh VM, so a cache, a lock or a rate limit needs state outside it. The `kscript/shared` package in kscript-libraries keeps it in the provider's `shared` store, under the same `--service` and `"service": true` grants. It adds no runtime primitive. The provider owns the clock. Lock leases expire, because a fatal limit skips `finally`, and a write fenced by a lease is refused once another holder could have it. Waits and database timeouts stay inside the request deadline. Full lock and limit tables refuse new keys. Keys and lease tokens are stored as digests, values as plain text. Every service-enabled library shares the key space. The [provider documentation](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md) owns the limits.

### A library's own program

`kscript/desktop` shows its windows with a program of its own. It runs beside `--service`, so a window and a database work in one application.

| Rule | How it is kept |
| --- | --- |
| Only `kscript/desktop` starts it, and only this program | The compiler has the list of packages and writes the program's name. `hostOwn` anywhere else is refused |
| It has to be the package that the application names | A copy that a library brings is a package like any other: no window, and no function of the application with its rights |
| It starts without a flag | The person ran a script that opens a window. Opening one gives the script no right |
| It is the program of the library release | The catalogue has its digest. The host checks the file at every start: `KS_CATALOG` |
| Production never downloads it | A missing program is `KS_WINDOW` when `--env`, `KSCRIPT_ENV` or the project's `.env` names `prod` or `production`. `--env` and `KSCRIPT_ENV` download it only with `dev`, `local` or `ci` |
| It learns little about the person | No arguments. On Linux what finds the screen (`DISPLAY`, `WAYLAND_DISPLAY`, `XAUTHORITY`, `XDG_RUNTIME_DIR`, the session bus), `HOME` and the language. On Windows the folders of the system and of the user. On macOS nothing. An ordinary provider still gets none of these |
| A web worker opens no window and guards no function | `KS_GRANT` for `hostOwn` and `hostGuard`, also in a built program with `--serve`. Each guard has its own steps, so a service could otherwise work without an end |

| Where the program comes from | Checked against |
| --- | --- |
| `--service desktop=/absolute/path` | Nothing: the person named it, as with any `--service` |
| `~/.kscript/programs/SHA256/` | The digest in the catalogue, at every start |
| The library release | The same, before it is kept |

⚠️ Not covered: somebody who can write to your home folder can change the file between the check and the start. They could change `kscript` itself as well.

⚠️ A project can point `kscript/desktop` at its own copy of the package. That copy gets a window and the functions the application gave it, and no other right.

**Handlers.** A button calls a function of the application, from inside the package. Such a function keeps the rights of the application.

| Function that `kscript/desktop` calls | Rights |
| --- | --- |
| Written in the application's own files | Those of the application: the flags of the run and the services it was given |
| Written in another package, without a host call | Needs none |
| Written in another package, with a host call | `KS_GRANT` until `kscript/desktop` has the same right in `kscript.json` |

A library of yours can get the same with `"handlers": true` in the application's manifest. The lock records it and `kscript lib why` shows it. Without it the [older rule](language.md#function-values-and-callbacks) holds: a library that calls functions needs every right that any function value of the application uses.

**A packaged app.** `kscript build --app` puts the script's program and the window program together. The person opens the window program, and that starts the script. Nobody types a flag, so the rights come from the app.

| Question | Answer |
| --- | --- |
| Who grants | The maker, under `app.rights` in `kscript.json`. The person accepts it by opening the app |
| Where it is seen | The build prints each right. The app shows them under About, and with `--about` in a terminal |
| Does `app.rights` count for `kscript FILE`, `serve` or a plain build | Never. The host reads the key only as an object of at most the size of a manifest, and only in an application |
| What is granted without a word there | A window, and nothing else |
| What a file right can name | One folder: the app's own, or one of five of the person. Never a path. On Linux a named folder that is the home folder itself, as a disabled one is, counts as missing |
| Can words after the app's name add a right | No. They come after `--` and reach the script as words |
| What is checked at each opening | The SHA-256 of the script's program, of kscript-services and of its settings. Another one never starts |
| Can the script change its own rights | Not through `edit` or `write`: the app refuses to open from inside that folder. An app that may edit the whole home folder may start no program and no service |
| Where kscript-services stands | In the cache folder of the person, outside of `data`, with settings only they can read |
| `--service desktop=-` | The program that started this one is the window program. Only the runtime of a packaged app knows it, and only when its input carries frames. It gives no right |
| The parts for another system | The window program and the services by the signed catalogue. The runtime by the checksums of the KScript release with the version of the command, over HTTPS |

⚠️ The digests find a broken or half-changed app. They do not stop somebody who can write to the app: they can change `app.json` as well. Only a signature of the maker would, and there is none. On macOS the ad-hoc signature shows a change to `codesign`, and says nothing about who made the app.

⚠️ About and `--about` show what the app says of itself. An app is a program of its maker, so a dishonest maker can make it say less. `app.rights` limits the script, not the maker.

⚠️ The settings of a service are a file in the app. The build warns when they hold a password or the address of a database.

⚠️ The runtime of another system is not covered by a signature yet, as the [installers](install.md) are not either. Files from `--parts DIR` are not checked: the person who builds named them.

Checks: `an_app_speaks_to_the_program_that_opened_it` in the same tests, and `tests/app_program.py` in kscript-libraries, which builds an app, looks into it with the tools of the system, opens it and breaks it.

**Time.** A wait for a person has no limit, and each one gives the run its steps back, where it has a limit. `--deadline` still ends the run. After each wait, every call first makes sure that the program still runs, else `KS_SERVICE`, so a script whose window is gone does not go on working. This holds in a packaged app too, where the window program is the parent. A script that calls nothing is stopped by the window program when the person closes the window.

**Failures.** `hostGuard` gives the package the failure of a handler instead of ending the run. A step limit is such a failure. These still end the run: no memory left, `KS_TIMEOUT` and the loss of the window program.

Checks: `cargo test --locked --features host,fast-build --test it -- own_program`, for the command and both kinds of built program. An independent review was done on 25 December. The [scratch pad](../SCRATCHPAD.md) has what is left.

### A transaction that stays open

A library function marked by `atomic` of `kscript/sql` reads, decides and writes as one change. The host makes sure that nothing of it stays by accident.

| | |
| --- | --- |
| Who can begin one | A frame with the mark `held`. Only the host writes the mark, after it saw `sql.begin`, so it always knows that something is open |
| When the run or request ends | The host sends `done` and the provider rolls back what is open, whatever ended it |
| When the host is gone | The pipe closes, and the provider rolls back |
| While it is open | The provider refuses a mail, a job and every other service, because those cannot be undone |
| An older provider or host | `host_version`. Nothing begins |

### Reads in parallel blocks

A [`parallel` entry](language.md#parallel-blocks) may read through the host and do nothing else there. `hostServiceRead(fields)` takes the fields of `hostService` and needs the same delegation and `--service` grant.

| Boundary | Rule |
| --- | --- |
| Host operations in an entry | A fixed list in the [compiler](../src/compiler/parallel.rs): `hostRead`, `hostReadBytes`, `hostByteLength`, `hostServiceRead`, `hostRedisRead`. Any other, including one added later, is `KS_PARALLEL`, also when a called function reaches it. A function value is refused whatever it holds |
| Provider operations | A fixed list in the [host](../src/service.rs), matched exactly: `sql.query`, and `http.request` or `http.requestBytes` with `GET` or `HEAD`. Anything else is `KS_READ_ONLY` before the provider starts or receives a byte |
| The mark | `hostServiceRead` puts the field `read` before the operation and refuses a script that sends it. A provider that does not know the mark refuses the frame. ⚠️ The mark asks for a read, it proves nothing: `hostService` can send the same fields, so the provider must check the operation behind the mark itself |
| ⚠️ SQL text | The host does not parse it. A `SELECT` can write through a function, so the provider must run a marked query where the database itself refuses writes, such as a read-only transaction |
| ⚠️ HTTP | `GET` is a read by convention. A remote service that changes state on `GET` still does |
| Experimental executor | A block that can reach the host is never joined by `parallel-exec`, so a discarded attempt cannot repeat a read. Its reads are [started early](#reading-ahead) instead |
| Kept results | An entry cannot use an add-on's `slot`. A [kept function](#kept-results) may read in a block of its own, and what it read is then as old as the kept value |
| Production profile | No host operation exists, so neither does this one |

The provider half is in [kscript-libraries#110](https://github.com/orimovo/kscript-libraries/pull/110) (`kscript-services` 0.1.0-rc.15). An older provider answers `ok: false`. Regression: [`tests/parallel_reads.rs`](../tests/parallel_reads.rs).

### Reading ahead

A block with two or more entries that can read outside the process starts those reads together ([executor](../src/ahead.rs)). This holds for `kscript run`, `serve` and both standalone builds. The calling thread still evaluates every entry in order, so values, the first failure, its position and the steps spent are its own. Helper threads run later entries only to reach their reads. What they compute is dropped.

| Boundary | Rule |
| --- | --- |
| Once | Each read is claimed by one thread and never sent again, also after a failure. A finished read answers only the same operation with the same arguments |
| Grants | A helper holds the caller's read folder, Redis address and provider path until it has stopped work on the block. It can call `hostRead`, `hostReadBytes`, `hostServiceRead`, `hostRedisRead` and `hostByteLength`. Anything else is `KS_GRANT`, even if the compiler were to admit it |
| Threads | Three helpers for the process, shared by all workers. With none free, the caller reads in order |
| Work | The first 16 entries. In each, a helper spends at most 100,000 steps and never more than the caller had left when the block began |
| Memory | Values copied to the helpers of a block: 10,000 and 256 KiB. More is read in order. Replies waiting for their caller: 16 MiB for each block |
| Provider processes | A helper has its own, kept for the next block. All count towards the limit of 32, and helpers leave one place for each worker. One that does not start is not an answer: the caller asks its own. They are ended with the run |
| Deadlines | The request's and the run's apply to helpers. ⚠️ Outside a request each read has 5 s from when it is sent. A server that answers one read at a time can therefore time out in a block where separate reads would not |
| Stopping | At the end of the block, on a failure, when a handler outside it catches one, and at the end of the request. A failure can wait up to 750 ms for that, longer than a provider has to acknowledge a cancel. A helper stuck past it, such as in a connection attempt, keeps its thread until its own deadline. A helper stopped after it connects and before it writes sends nothing: the server sees an empty connection |
| ⚠️ More is sent | A later entry's reads can go out although an earlier entry fails. Reads only, but an HTTP `GET` that changes something still does |
| ⚠️ Another provider process | State held only in the caller's provider process is not visible to a helper's. Committed database rows are. PostgreSQL sees up to three more connections |
| Not covered | A client that disconnects does not stop the block. The request deadline does |

Regression: [`tests/parallel_reads.rs`](../tests/parallel_reads.rs), [`src/ahead/tests.rs`](../src/ahead/tests.rs) and the provider tests in [service.rs](../src/service.rs).

### Redis reads

`hostRedisRead(args)` sends one Redis command and returns the raw reply. It takes the delegation, the `--connect` endpoint and the limits of `hostExchange`.

| Boundary | Rule |
| --- | --- |
| Commands | A fixed list in the [host](../src/connect.rs), matched exactly with its operand count: `PING`, `GET key`, `EXISTS key`. Any other command is `KS_READ_ONLY`, and an argument that is not a list of text is `KS_TYPE`, before a connection opens |
| Request | The host writes it, with each operand behind its length in bytes, then `QUIT`. An operand that holds line breaks or another command stays data |
| Reply | Not read by the host. `kscript/redis` 0.1 checks it, as before. 0.2.0 does not use this call |
| Deadline | The connection is closed at the deadline (`KS_TIMEOUT`) and nothing is sent again. The server may still finish a read it has received |
| ⚠️ Endpoint | The grant names an address, not a protocol. The command only reads if a Redis server answers there and has not renamed its commands. A line-based service such as memcached could take the lines of a key as commands, writes included, also from a `parallel` entry. Grant a Redis endpoint only |
| ⚠️ Other calls | `hostExchange` with the same delegation can still send any bytes, a write included. It is refused in a `parallel` entry |

Why the host and not `kscript-services`: a provider operation would replace the `--connect` grant with `--service`. Regression: `connect::tests` in [connect.rs](../src/connect.rs) and [`tests/parallel_reads.rs`](../tests/parallel_reads.rs).

### Stopping a provider read

A marked read that outlives its deadline is stopped without stopping the provider. Writes are never cancelled: past the deadline their provider is killed, as before.

| Boundary | Rule |
| --- | --- |
| Frames | `within`, id, milliseconds left, then the marked read. `cancel`, id. Every frame gets exactly one reply, in order |
| Reach | One pipe per worker with one request outstanding, so a cancel can only meet that worker's own read. The id makes a late cancel match nothing |
| Acknowledgement | The host waits 500 ms past the deadline for both replies. If one is missing or malformed it kills the provider. The read fails with `KS_TIMEOUT`. The provider has the same deadline, so its own error can arrive first |
| Replay | A stopped read is never sent again |
| Older provider | Before the first read of a provider process the host asks for its `features`. Without `within` it gets the mark alone and is killed at the deadline |
| ⚠️ Forged frames | `hostService` can send the same fields. They grant nothing and always get their one reply |
| Provider | Ends the PostgreSQL query (`statement_timeout` and CancelRequest), interrupts SQLite, closes the HTTP connection ([details](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md)) |

Regression: `service::tests` in [service.rs](../src/service.rs).

## Server sockets

Built in plan step 22 (unreleased, `host` builds only; the production CLI has none of it). The [plan](../plans/plan-runtime.md#5-server-sockets) owns the shape. `kscript/socket` is a reviewed adapter (source digest pinned in the compiler) over the `hostSocket` operation. Any other package needs the same `listen` delegation to call it.

| Boundary | Rule | Checked by |
| --- | --- | --- |
| Grant | The same `listen` delegation and listener grant as HTTP. No outbound socket. A package without the delegation fails `kscript lock` with `KS_GRANT` | `tests/sockets.rs` |
| Upgrade | The host reads the request head itself: `GET`, HTTP/1.1, `Host`, `Upgrade: websocket` alone, `Connection` with `upgrade`, version 13, a 16-byte base64 key, `Host`, `Origin`, `Upgrade`, `Sec-WebSocket-*` and `Content-Length` once, no body and no `Transfer-Encoding`. Anything else is 400 and no upgrade. The handler accepts explicitly: a fault, a timeout, a plain reply or another status (401) means no upgrade | `sockets::tests`, `tests/sockets.rs` |
| Browser origin | A request with `Origin` is refused (403) unless the app lists it, compared exactly. No `Origin` is a non-browser client and passes | `sockets::tests`, `tests/sockets.rs` |
| Reach | Send and close need a handle or an exclusive name. Handles are random 62-bit numbers, new after every start, so a stale or forged integer reaches nothing. A label can close, never send. No broadcast, no rooms | `sockets::tests`, `tests/sockets.rs` |
| Binary | Off unless the upgrade says `binary: true` (plan step 26). Without it a binary frame closes 1003 and `send` with `bytes` fails with `KS_ARGUMENT`. With it a message is `data` (text, checked UTF-8) or `bytes`, and `send` takes exactly one of `text` or `bytes`. Every size and queue limit counts raw bytes | `sockets::tests::binary`, `tests/sockets.rs` |
| Frames | Text unless the route asked for binary. Client frames must be masked, minimal length, no reserved bit, no extension. A binary frame on a text route closes 1003, bad UTF-8 1007, any other violation 1002, a message over the app limit 1009. The length is checked from the header, before the payload is buffered. Fragments count towards one message. Ping gets a pong, also between fragments. A close frame is echoed | `sockets::tests` |
| Limits | 256 sockets per host, and per peer address as many as connections (below; 503 past either). App message size up to 1 MiB (default 64 KiB). At most 8 messages for each socket wait for a worker, then the host stops reading it. Unsent bytes: 2 MiB per socket, then `send` fails with `KS_VALUE_LIMIT`. All sockets together stay inside their part of the [memory budget](#memory-budget): `send` waits up to 2 s while clients that take too little are closed with 1013. An idle socket keeps no buffer | `sockets::tests` |
| Timeouts | A peer that does not read for 10 s loses its socket (1008). A frame that starts and does not finish in 30 s closes 1002. A close not answered in 2 s drops the connection, and a closing socket is dropped after 30 s whatever is still unsent. Each event is one request with the usual 5 s deadline. | `sockets::tests`, `tests/attacks` |
| Test clock | Only a dedicated build with `RUSTFLAGS="--cfg kscript_socket_test_clock"` can opt in with `KSCRIPT_TEST_SOCKET_CLOCK=stdin`. In a disposable server process with private pipes, the entire socket reactor clock starts at zero. Each four-byte big-endian absolute millisecond step must advance and stay within one day. The reactor acknowledges a scan on stderr. EOF or an invalid step stops advances. Give the harness a real timeout and terminate the child afterwards. This freezes socket transport deadlines too. Never ship these binaries. Normal builds, including all Cargo features, have no control channel. |
| Idle | A socket that sends no complete frame (data, ping, pong or close) for more than 300 s is closed with 1008. Bytes of an unfinished frame do not count. An app may shorten this for its own sockets (`idle` in milliseconds, 100 to the host limit), never lengthen it. The operator sets the host limit with `--socket-idle SECONDS` (1 to 3600) | `sockets::tests::clock`, `tests/sockets.rs` |
| Requests | The host accepts connections and reads each request before a worker is taken, for plain HTTP programs too: the head within 5 s (`--socket-head` can only shorten this), under 64 KiB and UTF-8, then a body of the declared length within 5 s more. Otherwise 408, 431 or 400, and nothing in the log, since the program has not seen it. A length that is missing, repeated or malformed, a body over 1 MiB, `Upgrade`, any `Expect` but `100-continue` and any `Transfer-Encoding` that the host does not read go to the program with what has arrived, and it judges them. The host alone reads [chunked bodies](#chunked-bodies). To `Expect: 100-continue` the host writes `100 Continue` once the head is in, only for a declared body that it will read, so the same limits and times hold. A program that takes a [form with files](#files-from-outside) leaves its worker until the form is there, and then begins again | `sockets::tests::heads`, `tests/attacks` |
| Replies | The worker sends what the client takes at once and goes on. The host sends the rest and gives a client 5 s without progress, and in all 5 s and one more for each 128 KiB, at most 30 s | `sockets::tests::heads`, `tests/attacks` |
| Failure before a reply | 500 without a body, for HTTP requests. The code and the place are in the log only | `tests/attacks`, `tests/memory.rs` |
| Per address | On `--listen-public` 16 connections per peer address, counted until the reply is out, and 16 sockets beside them. Four times as many wait up to 5 s for one of those to end, then or past that 503 with `Retry-After`. On a loopback listener every client has the address of the proxy and nobody else can connect, so there the limit is the total of 256, unless `--trust-proxy` says who asks. `--socket-per-ip N` (1 to 256) sets it for both. The limit is not a rate limit, and a proxy should set its own for each client | `sockets::tests::heads`, `tests/attacks` |
| All connections | 256 requests that are read or wait for a worker, 128 that wait for their address and 128 replies. With 256 sockets that fits in 1024 descriptors. Past the first the oldest unfinished request leaves after a second, and new connections wait in the system's queue | `sockets::tests::heads` |
| Timers | Per socket, at most 4, by key: `timer` (`after`, optional `every`, 100 ms to 24 h), `cancelTimer` and `idle`. Setting a key again replaces it. A timer fires as one `timer` event with the usual 5 s request budget. At most one event per key waits, so a slow worker never builds a backlog, and a repeating timer skips beats it missed. Cancel also removes an event already waiting. Closing the socket by any route (app, peer, drop, failed `open`, idle, slow reader) removes its timers and their waiting events. Every timeout and timer reads one clock that never goes backwards | `sockets::tests::clock`, `tests/sockets.rs` |
| Failure | An error anywhere in the upgrading request after the upgrade (including `open`) closes the socket with 1011 and delivers none of its messages. The header check refuses a bare CR, LF or NUL in any line | `sockets::tests`, `tests/sockets.rs` |
| Order | Events for one socket run one at a time, in order. The first event waits for the upgrading request to end. An app `close`, `closeAll` or replaced name drops the messages that no run has yet, so only the close event follows; after a peer's close they run first | `sockets::tests` |
| Revocation | Authority is checked at upgrade only, so the app closes sockets when it revokes a credential (`closeAll` by a label such as `user:7`) | by design |
| Close reason | `close` and `closeAll` take a `reason` of up to 123 bytes of text (`KS_ARGUMENT` past that), which the peer gets with the code | `sockets::tests` |
| Untrusted input | Headers, path, message text and close codes are data. The host never evaluates them. The adapter lowercases header names and refuses repeats | `tests/sockets.rs` |

**Test client.** `sockets::tests::client` is an in-process peer for the real host: the same handshake, frame rules, limits and timers over an in-memory pipe, with a clock the test advances by hand, so a five minute idle close takes no real time. It is compiled for `cargo test` only.

**Client of a KScript test.** Changed from the plan, which was to let `kscript test` drive that peer: the peer talks to the socket host with no application behind it, so a route could not be tested. Instead `hostTestSocket`, for `kscript/test` alone, is a WebSocket client over loopback to the site that the case started with `test.server`.

| Boundary | Rule |
| --- | --- |
| Reach | It takes a path, never an address: the last site of the case that still runs, on the loopback `--listen` address of the run. A redirect or other status is given back, never followed. Without such a site it is `KS_TEST_PROCESS` |
| Who | Only `kscript/test`, only in `kscript test`. No build has it |
| Calls | `open` (a path and header lines, which hold no control character), `send` (`text` or `bytes`), `receive` (a message, a close with its reason, or null after `within`, at most 60 s; no wait outlasts the case's own time, which ends it with `KS_TIMEOUT`) and `close` |
| Limits | 64 connections a case and 1 MiB a message. All close with the case |

Not covered: TLS (use a TLS proxy and list its public origin) and per-message compression (never negotiated). Rust's standard library has no readiness API, so one host thread polls the sockets: every 1 to 5 ms while busy and every 20 ms after 2 s of quiet, and workers wait on a condition, not a timer. Measured on macOS with 256 idle sockets: 13% of one core before step 23 (debug build) and 5.6% after (debug), 2.1% in a release build; one idle socket 0.3 to 0.5%. A message that arrives after a quiet spell can wait up to 20 ms. Executed on macOS only. Independent review of step 22 is in the scratch pad history; step 23 needs its own.

#### Chunked bodies

**Decided 25 December (user).** The host takes a chunked body apart and hands the program the request with `Content-Length` in place of `Transfer-Encoding`. No program or library decodes one.

| Rule | |
| --- | --- |
| Read | One `Transfer-Encoding: chunked`, HTTP/1.1, not `GET` or `HEAD`, no bare line break in the head |
| Refused by the program, 400 | A `Content-Length` beside it, a second or another encoding, `Upgrade`, another `Expect` |
| Refused by the host, 400 | A size that is not one to eight hex digits, an extension, a trailer, data of another length, bytes after the end, a body that ends early |
| Limits | 1 MiB of data (413), then `bodyLimit`. The same 5 s as a body with a length |

Tests: `sockets::tests::heads`, `tests/attacks`.

#### Connections that stay open

The server takes the next request from a connection only when the ends of this request and of its answer are both certain. Otherwise it closes the connection after the answer, as it says with the `Connection: close` that the program wrote.

| Needed | Rule |
| --- | --- |
| Request | HTTP/1.1, not `CONNECT`, one `name: value` to a line, at most one `Content-Length`, no `Transfer-Encoding`, `Upgrade`, `Trailer` or `Connection: close`, and nothing read behind the body |
| Program | It did not read from the connection, take a posted file or run a [route that takes longer](http.md#a-route-that-takes-longer) |
| Answer | HTTP/1.1, a 2xx, 3xx or 4xx status other than 400, 408, 413 or 431, and a `Content-Length` that matches its body. The host takes out its `Connection` lines |
| Limits | 100 requests, none taken after 60 s, and 3 s of silence between two. The head, body and request limits of each request are unchanged |
| Room | A waiting connection counts for its address. It can end before 3 s, when another of that address needs the place or the server is full. A kept answer says `Keep-Alive: timeout=3` |
| Never | Through the `--https` front |

A proxy that reuses its connections to the server must do two things:

* Give up an idle one before 3 s, such as `keepalive 2s` in Caddy or `keepalive_timeout 2s` in an nginx `upstream`. Otherwise it can send a request on a connection that the server has just closed, and it may not send a `POST` again.
* Open a new one when the server closes, which it can after any answer.

**Repeated headers.** The host accepts a repeated list field (`X-Forwarded-For`, `Cookie`, `Connection`), joined with commas, because a proxy may add one. A repeat of `Host`, `Origin`, `Upgrade`, `Content-Length`, `Transfer-Encoding` or `Sec-WebSocket-*` is still a 400. The library that parses the head for the app is separate and stricter: the pinned `kscript/socket` (`catalog/473.1`) joins a repeated `Connection`, `Cookie` or `X-Forwarded-For` and returns null for any other repeated name.

**Close codes.** A peer may close with 1000 to 1003, 1007 to 1014 or 3000 to 4999 (1012 to 1014 are registered). Anything else, such as 1004 to 1006 and 1015, is a protocol error (1002).

## Signing in with OpenID Connect

Sign-in is a library and provider feature. The compiler and the production CLI hold none of it. `kscript-services` runs the code flow and checks tokens, and `kscript/oidc` reads requests and sets cookies. Both live in [kscript-libraries](https://github.com/orimovo/kscript-libraries).

| Boundary | Rule |
| --- | --- |
| Secrets | The client secret, provider tokens and session digests stay in the provider process. Scripts see the session secret only to put it in a cookie |
| Tokens | ES256 only. Issuer, audience, times and nonce are checked. Token and key requests stay on the issuer's origin and follow no redirect |
| Sessions | Server side, in the identity database, separate from application SQL |
| Forms | The same origin and a per-session CSRF token |
| Signed notices | `jti` required and accepted once. A deletion notice ends that account's sessions |
| Grant | Any library with `"service": true` can call `oidc.*`, including ending an account's sessions. Use a separate provider configuration per trust boundary |

## Jobs and their handlers

A handler of a job is the application's code. It runs with the application's rights only when the application calls it.

| Who calls it | Rights | Guard |
| --- | --- | --- |
| `Resize->handle(item)` in a file of the application | Those of the application | A library cannot write this for a job it was given, and a job that its file does not export is private. The fields are checked first |
| `kscript worker`, also built | Those of the application, so the flags of that command | The compiler writes the calls into a file of the application. `kscript/worker` takes and settles jobs, and never calls a handler |
| `->dispatch(..)` with `--jobs now` | Those of the application | Only a dispatch in a file of the application is changed. Refused with `serve`, `build` and in production |
| A `worker` block, or anything else in a library | Those of the library | `KS_GRANT` when the handler needs more |

| Threat | Guard |
| --- | --- |
| A stored job names another handler, or no job | Only a job of the main program's files runs, by its exact name. Two jobs with one name are `KS_DUPLICATE` |
| A stored payload with other fields | It passes the checks of the job's record first. A refused one fails without running |
| A job that never ends | Each job has a step budget of its own. The worker shows the error and goes on |
| Secrets in a log | The worker shows the name, number and attempt of a job and the type of an error, never a field or a message. Only `kscript queue show` shows fields |
| A command that reads or deletes other people's jobs | `kscript queue` needs `--service` like every program, knows only the queues of this project, asks before it deletes many, and is refused in [production](settings.md#choose-an-environment) |

## The local service

`--service local` starts the `kscript-services` beside `kscript`, with settings and data in `.kscript/services` of the project, and accounts when it uses `kscript/auth`.

| Threat | Guard |
| --- | --- |
| Another program in its place | Its SHA-256 must be the one that the installed library release lists. A project, `PATH` and the network are never asked |
| A project that brings a changed copy | The copy and its settings are written again at each start when they differ |
| Settings that point elsewhere | They name files of this folder, and at most one PostgreSQL database. With accounts also the outbox there. There is no mail service or key in them |
| A `.env` of somebody else that names your database | Read only when it is yours, has one link and mode 0600. Git and an archive do not keep that mode. It is opened once, so a file that is exchanged after the check is not read. The address must be `127.0.0.1` or `::1`, and only `sslmode`, `connect_timeout` and `application_name` may stand after `?`. The start names the database when it changes |
| The password in `.env` | It goes into the settings with mode 0600. No error, log, argument or lock holds it |
| A migration of a project that you just got | Runs only with `--service local`, so only in the data of this project. Any other service needs `kscript db migrate` |
| A mailed link in a log | `kscript serve` shows it only when its error output is a terminal, once, without control characters. Otherwise it stays in the outbox (mode 0700) |
| A link that leads to somebody else | It always starts with `http://localhost` and the port of this server. With accounts, `--listen-public` is refused |
| A link, a hard link or a folder of somebody else at one of these paths | Refused, also for `.kscript` itself |
| Another user of the machine | The folder has mode 0700 and its files 0600. On Windows it has the rights of the project folder |
| A program that changes the service it uses | Refused when a folder of `--edit` contains it |
| Use on a server | Refused in `prod` and `production`, before a file is made or a migration runs, whether `KSCRIPT_ENV`, `--env`, `.env` or a launch setup chooses it. A launch setup that extends one of them counts too. Refused in `kscript build` |

Tests: [worker.rs](../tests/worker.rs), [local_service.rs](../tests/local_service.rs) and, in kscript-libraries, `worker_command.py`, `new_projects.py` and `signed_in.py`.

## New projects and deployment files

| Threat | Guard |
| --- | --- |
| A new project that everyone can change | Its policies refuse guests until you open them. `kscript make docker` and `kscript make deploy` name each open policy, and each routes file with a changing route that asks no policy |
| A password in the repository | `.env` is new, has mode 0600 and is in `.gitignore`. Neither the output nor `--dry-run` shows it |
| A password in an image | The image has a list of SQLite files at most. The address of PostgreSQL is a file on the server. `.dockerignore` keeps `.env` files, `.secrets`, `.git` and `.kscript` out of the build in every folder, and `kscript/server` also takes them out of what it copies |
| Another `kscript-services` in the image | It is downloaded from the release that you name, and the build stops when its SHA-256 differs. It runs as user 65532 |
| A file that is there already | Never changed. All files of one command are written, or none |
| The password of a database [beside the application](packages.md#databases-and-other-services) | Always a mounted file, never a variable, argument, label, plan line or lock. `kscript run` gives it only with `--pass-env`, in a folder that others cannot open, and removes it at the end. A server makes its own and names it only to the containers that ask |
| The image of such a service | Pinned by digest. It is fetched only with `--docker`, and the plan shows the command first |
| A file of the project given to such a service with `files:` | A read-only copy, and only with `--docker`. The plan shows for each service the file and where it goes, as `copies`, another start program as `entrypoints` and the image that gets them as `images`. No link, file with a second name, hidden name or path outside the project, and no file over 64 KiB. A secret in a file that is not hidden can be given |
| Rights | `make` gives a library `listen` or `service` only after a yes, `--add` or for a new project. It connects to nothing |

## Lines typed in the shell

[`kscript shell`](shell.md) runs what somebody types, with the checks of a file.

| About | Rule |
| --- | --- |
| Rights | Only the flags of the start. A line, an import or a pasted text cannot add one |
| Packages | The versions, digests and rights in `kscript.lock`. A package that asks for more than the lock says is refused, and the shell never writes the lock |
| Hidden values | `<hidden>` at any depth, also as the value of a line. Reading one needs `->reveal()`, as in a file |
| Private fields and sealed types | A line is a file of its own. It cannot read a `private` field of an imported type or make a sealed one |
| A checked value | Keeps its proof for the lines after it, and loses it when its type is declared again. `any` data that only looks like a struct gets none |
| What is kept | Variables in memory, inside `--memory`. Nothing is written to disk |
| Production | Not in the production `kscript`. The developer command refuses in [production](settings.md#choose-an-environment), also when `.env` names it |

## Plain runs of a web entry

`kscript FILE` opens the default loopback listener (127.0.0.1:8000, never public) only when the file is the manifest `main`, the graph calls `http.receive`, and the application manifest delegates `listen` to a package the entry imports directly. Delegations are read only from the application manifest, which the lock pins; editing it afterwards is `KS_LOCK_DRIFT`. Any other file runs as a plain script and `http.receive` is denied with `KS_GRANT`; use `kscript serve` or the manifest `main`. The program blocks in accept like `kscript serve`.

## Stylesheet values

[`kscript css`](language.md#stylesheets-kscript-css) treats the stylesheet as the author's source and each `--var` value as untrusted. A value is checked for the place of its slot and refused, never repaired.

| Threat | Guard |
| --- | --- |
| Ending the declaration or the `<style>` element | No `;`, braces, `<`, backslash, `$`, comment mark or control character, and only printable ASCII |
| Loading a resource | No `url(`; only the listed functions; no slot in a string, `url()` or an unlisted function; a quoted value is a font name of letters, digits, spaces and `-` |
| A slot building a function name | A slot before `(` or earlier in the name before it is refused, and a function named partly by Sass takes none |
| Writing elsewhere | Targets come from source paths under the output folder. Linked stylesheets, linked targets and linked folders under `--out` are refused. Each file is written beside its target and renamed over it |
| Running another program | The CLI starts only the regular file `kscript-css` beside itself |

A search does not follow links. Valid CSS can still hide or cover controls, so choose which values a user may set. A folder replaced by a link while the command runs is not guarded against.
