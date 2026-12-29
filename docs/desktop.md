# Windows on your desktop

A script can open a window with buttons, fields and lists that look like the system they run on: macOS, Windows or Linux.

```kscript fragment
import "kscript/desktop" as ui

fn counter(count: int): ui.Element => ui.column([
    ui.title("Counter: {count}"),
    ui.menu("Counter", [
        ui.item("Add one", fn() => count + 1, keys: "mod+n"),
        ui.line(),
        ui.item("Close", fn() => ui.close(count), keys: "mod+w"),
    ]),
    ui.text("{count}", size: 32, align: "center"),
    ui.button("Add one", fn() => count + 1, primary),
    ui.timer(1s, fn() => count + 1),
])

echo ui.window("Counter", 0, counter, width: 320, height: 200)
```

```sh
kscript lib add kscript/desktop@rc
kscript counter.kscript
```

The function draws a state. A click returns the next state, and the window is drawn again. After closing, the last count is printed.

⚠️ This needs the next KScript release: 0.16.0 has no window support. Until then build KScript and [the window program](https://github.com/orimovo/kscript-libraries/tree/main/desktop) from source, and add `--service desktop=/absolute/path/to/kscript-desktop`.

## Everyday tasks

| You want to | Write |
| --- | --- |
| Start a project with a window | `kscript make app my-notes --desktop`, or `kscript make window Notes` in one you have |
| Close from a button | `ui.button("Done", fn() => ui.close(notes))` |
| Ask before you delete | `ui.confirm("Remove all?") ? [] : notes` in a handler |
| Open a second window | `ui.window(...)` in a handler. It returns the last state of that window |
| Save a file from a button | `io.replaceText("note.txt", text)` in a handler, and run with `--edit notes` |
| Run a program from a button | `process.run(args: ["--version"])` in a handler, and run with `--exec /path/to/it` |
| Use a database or an HTTP client | Their packages as in any script, and `--service /path/to/kscript-services` |
| Show 100,000 rows | `ui.column([ui.list(rows.length, fn(at) => ui.text(rows[at]))], scroll)` |

The [samples](https://github.com/orimovo/kscript-libraries/tree/main/examples/desktop) are a counter, a recipe card and Life Lab. The [guide of the package](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-desktop/README.md) has every element, the layout, styles and what a window can hold.

## Menus

`ui.menu` stands anywhere in the view. macOS shows it at the top of the screen, Windows on the window and Linux inside the window.

| Write | It gives |
| --- | --- |
| `ui.item("Save", save, keys: "mod+s")` | A line with a shortcut. `mod` is Cmd on macOS and Ctrl elsewhere |
| `disabled: note == ""` | A grey line |
| `ui.line()` | A line between two groups |
| `ui.menu(...)` inside a menu | A menu that opens beside it |
| `ui.menu("Notes", [...], app)` | Items in the menu with the name of the app on macOS, and an ordinary menu elsewhere |

The same keys twice, or a key that does not exist, is an error in the window.

## Text from right to left

Arabic, Hebrew and other such text needs nothing in the script. `kscript/desktop` 0.3.0-rc.4 draws it in reading order, joins Arabic letters and keeps numbers and Latin words inside it readable. A `ui.text` or a field that starts with such a letter stands at the right, unless you give `align`. The computer needs a font with those letters.

| Not yet | How it behaves |
| --- | --- |
| Mirrored window | Rows, check boxes and sliders stay left to right |
| Highlight of a selection | Over both directions, or over several rows, it can cover the wrong part. Copying gives the right text |
| Arrows where the direction changes | One of the two places that share a spot is passed over |

## Make an app to open with a double click

Name it in `kscript.json`. Every setting has a default, and `"app": {}` or nothing works too.

```json
{
  "schemaVersion": 1,
  "main": "notes.kscript",
  "app": {
    "name": "Notes",
    "version": "1.2.0",
    "id": "uk.co.example.notes",
    "icon": "notes.png",
    "files": ["templates"],
    "rights": { "read": "data", "edit": "data" }
  }
}
```

```sh
kscript build --app
```

| System | What is in `dist` | Send it as |
| --- | --- | --- |
| macOS | `Notes.app` | A zip made with `ditto -c -k --keepParent Notes.app Notes.zip` |
| Windows | The folder `Notes` with `Notes.exe`. No console opens | A zip of the folder |
| Linux | The folder `Notes` with the program `Notes`. `./Notes --add-launcher` puts it in the menu of the desktop, and `--remove-launcher` takes it out | A tar.gz, which keeps the program startable |

The other computer needs no KScript. The window program and the script are inside.

| Setting | Default | Accepted |
| --- | --- | --- |
| `name` | The name of the script | Up to 64 characters and 200 bytes that a file can have on every system |
| `version` | `1.0.0` | Three numbers with dots |
| `id` | `app.kscript.` and the name | Words with dots, like a domain backwards. The data folder has this name, so keep it |
| `icon` | The one of KScript | A PNG of at least 256 x 256, better 1024 x 1024 |
| `files` | None | Files and folders of the project. The app gets its own copies. [Not all of a folder goes in](#what-goes-into-the-app) |
| `rights` | None | The table below |

### What the app may do

| `rights` | Example | The script gets |
| --- | --- | --- |
| `read`, `edit`, `write` | `"data"` | One folder: `data`, `documents`, `downloads`, `desktop`, `pictures` or `home`. The same one for all three |
| `exec` | `{ "macos": "/usr/bin/say" }` | One program, with a path for each system or one for all |
| `env` | `["LANG"]` | These settings of the computer |
| `connect` | `"127.0.0.1:6379"` | One address |
| `service` | `"service.json"` | [kscript-services](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md) with these settings, for a database or an HTTP client. `{data}` in them is the folder of the app |

`data` is the app's own folder: `Library/Application Support/ID` on macOS, `AppData\Roaming\ID` on Windows and `.local/share/ID` on Linux. The app starts there, with a copy of each of `files` that is not there yet. A file the person changed stays.

| Who | What they grant |
| --- | --- |
| You, the maker | What is under `rights`. `kscript build --app` prints it, and warns when the script needs more |
| The person | They accept it by opening the app. It stands under About in the menu |
| Words after the app's name in a terminal | Nothing. They reach the script as words |
| `kscript notes.kscript` | Your flags only. It never reads `rights` |

⚠️ `"edit": "home"` lets the script change everything of the person. The app does not start from inside the folder it may edit or write, because it could then give itself more rights.

| [Settings](settings.md) of the script | In the app |
| --- | --- |
| `settings` in `kscript.json` | Packed into it |
| `environments` | The one of `kscript build --app --env NAME`. Without `--env` none, whatever this computer has |
| `.env` and `.env.NAME` | Never read, neither at the build nor where the app starts. Name a variable under `rights.env` instead |

⚠️ A person can read what is in the app: the settings of the service, with a password in them, are a file inside. The file of `rights.service` is checked as one of [`build.files`](security.md#files-inside-a-built-program), and the build names it.

### What goes into the app

`files` keeps the rules of [`build.files`](security.md#files-inside-a-built-program) for what goes to other people.

| In `files` | What the build does |
| --- | --- |
| A settings file, such as `.env` or `live.env.bak`, listed or in a folder | Stops |
| A hidden file or folder in a listed folder, such as `.git` or `.npmrc` | Leaves it out, says how many and names up to ten. `.DS_Store` is not named |
| A hidden name in the list | Stops. Writing its name does not put it in |
| A link, or a file with a second name (hard link) | Stops |
| A name spelt in another case, or one that ends in a dot or a space | Stops |
| A file that changes during the build | Linux and macOS stop: build again. Windows lets no other program rename or delete it while it is read, and does not see a write into it |

⚠️ An app that needs a hidden file stops getting it: give the file a name without a dot in front. ⚠️ A secret under another name, such as `keys.json`, goes in when it is listed or in a listed folder.

### The first opening on another computer

The app is not signed by a developer. That needs an account with Apple or a certificate for Windows, and KScript has neither for you.

| System | What the person sees | What they do, once |
| --- | --- | --- |
| macOS 15 and later | Apple could not check the app | System Settings, Privacy & Security, Open Anyway |
| Windows | Windows protected your PC | More info, Run anyway |
| Linux | Nothing | |

| Later | What the person sees |
| --- | --- |
| A part of the app is missing | Keep the program and its folder together |
| The script's program is not the one you packed | The app is damaged. Nothing starts |
| The computer has no OpenGL 2, as over some remote desktops | On Windows a message of the system says so. Elsewhere the terminal does |
| The script ended with an error | The last lines it wrote, with a button to copy them |

### Build for other systems

```sh
kscript build --app --target macos-arm64,windows-x64,linux-x64
```

The names are `macos-arm64`, `macos-x64`, `windows-x64`, `windows-arm64`, `linux-x64` and `linux-arm64`. The parts for another system come from the release of KScript and of the libraries, and are checked against their digests. `--parts DIR` takes them from a folder instead, without that check.

With several names, each system gets a folder of its own, such as `dist/windows-x64`. With one, the app is in `dist` itself.

An app made on another system has not been opened on its own. This workflow on GitHub builds each where it belongs:

```yaml
jobs:
  app:
    strategy:
      matrix: { os: [macos-15, windows-2022, ubuntu-24.04] }
    runs-on: ${{ matrix.os }}
    steps:
      - uses: actions/checkout@v5
      # Install KScript here.
      - run: kscript build --app --locked
      - run: tar -czf app.tar.gz -C dist .   # an artifact alone forgets which files start
      - uses: actions/upload-artifact@v4
        with: { name: "app-${{ matrix.os }}", path: app.tar.gz }
```

## How long it runs

| What | Limit |
| --- | --- |
| Waiting for the person | None |
| One click, one tick, one drawing | 50,000,000 steps |
| The whole run | None, unless you give `--deadline SECONDS` |

A handler that fails, or takes too many steps, shows a message in the window. The window stays open with the state it had. The terminal also lists each field that was refused, and never a value.

A [command of a library](packages.md#a-command-that-works-in-the-project) and a web worker cannot open a window: `KS_GRANT`.

## Who may do what

| Who | What they grant |
| --- | --- |
| You, when you run a script | Files, programs and services, with the flags above. A window needs no flag |
| Your `kscript.json` | Nothing for the window, and the `rights` of a [packaged app](#what-the-app-may-do). `"handlers": true` for a library that runs functions of yours |
| The library release | Which window program may start, by its digest |

A handler can do what your script was allowed to do, and nothing more. The window package has no right to files or programs of its own. The [exact rules](processes.md#a-librarys-own-program) are in the security chapter.

| Problem | Answer |
| --- | --- |
| `KS_WINDOW` | There is no window program for this system. Check the network, or give one with `--service desktop=PATH` |
| `KS_CATALOG` | The program was not the one of the release, and did not start. Run the command again to get it again |
| `KS_APP` | The app was not built. The message names the setting and shows a right one |
| `KS_GRANT` for `kscript/desktop` | A library passes the window a function that needs a right. The message says which line to add to `kscript.json` |

A web worker cannot open windows.
