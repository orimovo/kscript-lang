# Install KScript

[Quick start](../README.md#install-kscript) · [Release downloads](https://github.com/orimovo/kscript-lang/releases) · [Package selection](packages.md#choose-libraries-by-label)

The [POSIX bootstrap](../install.sh) and [Windows bootstrap](../install.ps1) select a prebuilt native installer for your operating system, CPU and profile. The [installer](../tools/setup.rs) contains its executables. It can run offline with an empty PATH. It needs no external language runtime or build tools. The [publisher](../tools/dist.py) builds the installers in CI.

## Install the CLI

Choose a [prebuilt release](https://github.com/orimovo/kscript-lang/releases) for Linux, macOS or Windows on x64 or ARM64. The commands below detect the platform, verify the native installer and install KScript with its VS Code extension. VS Code must already be installed. No Python, npm, Git or Rust is needed to install or run scripts.

**Linux and macOS**

```sh
curl -fsSL https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.sh | sh -s -- --developer
```

**Windows PowerShell**

```powershell
& ([scriptblock]::Create((Invoke-RestMethod https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.ps1))) -Developer
```

Omit `--developer` or `-Developer` to skip editor setup. Both developer options download the library catalogue that the release was tested with. Use `--production` or `-Production` for the minimal CLI without those downloads.

Run `kscript help` for examples and `kscript help lib` to inspect package options. Interactive output is formatted for the terminal. Text from a project, such as a file name or a source line, cannot control the terminal: control characters are replaced, or escaped where the result is JSON. Use `--json` as the final argument for tooling. Protocol traffic and build sessions keep their own framing.

The commands execute a downloaded script. Review it before use. Replace `main` with a release tag such as `vX.Y.Z` to pin a version. The bootstrap checks the selected executable against the release's SHA256SUMS. This detects corruption. It does not establish independent publisher identity. Signing and notarisation remain future work.

The POSIX bootstrap can also run from a local file with curl and a system SHA-256 tool. It uses no `wget`. Windows uses PowerShell and the `curl.exe` of Windows, version 7.70 or later (`curl.exe --version` says which; a Windows 10 without its updates has an older one, which stops the script), which takes a proxy from `https_proxy` and not from the Windows settings. For a machine without these utilities, download and verify the appropriate `kscript-setup-OS-CPU-PROFILE` file on a trusted machine, transfer it and run it directly. Windows files end in `.exe`. On Unix mark the file executable using `chmod +x`. The Linux x64 production CLI and its native installer use static musl. The developer CLI and Linux ARM64 packages use glibc 2.36 or newer, as in Debian 12 and Ubuntu 24.04. So do the applications they build, except a static Linux x64 one. ⚠️ On Linux that means Debian 12 or newer, or Ubuntu 24.04 or newer. Ubuntu 22.04 does not work: only the static Linux x64 parts run there. The OS and CPU must match.

The default root is `~/.kscript`. Pass `--root DIR` or `-Root DIR` to override it. Default installs persist the bin directory in the zsh, Bash, sh or fish startup configuration or in the Windows user PATH. Open a new terminal. A child process cannot update an existing POSIX shell, so use the printed activation command for that shell. Custom roots and `--no-modify-path` or `-NoModifyPath` skip persistent edits. The installer verifies the staged version and profile before replacing its managed bin directory. It preserves unrelated configuration, rejects linked or unmanaged bin directories and restores the prior installation on a failed promotion. Stop busy executables before upgrading on Windows.

| In the bin directory of an installation | Upgrade | Uninstall |
| --- | --- | --- |
| Your own file, such as `kscript-services.json` | Kept, with the same content and rights | Left and named. Move it out before you install there again |
| A file with a name that the installer uses | Replaced | Removed |
| A link, junction or folder of your own | Refused, with its name. Move it out | Left and named |

Setup deletes only the files that it installs, never a folder with something else in it. A setup that was stopped, such as with Ctrl+C, can leave `.kscript-setup` in the root. The next setup takes it over: it puts the previous installation back, or finishes moving your files to the new one. It refuses, and names the folder, when it does not recognise what is in it, when an earlier release or a failed upgrade left it, or on a disk without file locks. Your files can be in it: move them out before you delete it. `.kscript-setup.lock` in the root says whether a setup is working, and stays.

## Pin a release and library catalogue

The default commands install the catalogue pinned by the release, the one [catalogue.json](../catalogue.json) named when it was cut. The installers keep one pin for the newest final release and one for the newest candidate, which `--rc` uses. To pin a compiler release with a specific catalogue, use the release tag in the script URL and `--libraries-tag` (`-LibrariesTag` on Windows). The tags are listed on the [compiler](https://github.com/orimovo/kscript-lang/releases) and [libraries](https://github.com/orimovo/kscript-libraries/releases) release pages. A preview catalogue can include prerelease packages. If a newer signed catalogue is already installed, the installer refuses to replace it with an older one, so pass its tag or a later one. The script at a candidate's tag still names the final release before it, so add `--rc` (`-Rc`) there too.

```sh
curl -fsSL https://raw.githubusercontent.com/orimovo/kscript-lang/vX.Y.Z/install.sh | sh -s -- --developer --libraries-tag catalog/N.M
```

```powershell
& ([scriptblock]::Create((Invoke-RestMethod https://raw.githubusercontent.com/orimovo/kscript-lang/vX.Y.Z/install.ps1))) -Developer -LibrariesTag catalog/N.M
```

Omit the developer flag to skip VS Code setup. The CLI still installs the catalogue and extension file for [FlowIDE](#flowide-desktop).

## Libraries in the store

⚠️ A developer install puts the libraries of its catalogue into the [store](packages.md#libraries-without-a-path), so a line without `path` for one of them works without a network. The installed `kscript` checks the bundle against the signed index of that catalogue, as `kscript update` checks a newer one. A production install has no store.

| When | The install |
| --- | --- |
| The bundle does not pass the check | Stops with `KS_CATALOG_SIGNATURE`. Run the installer again |
| The bundle cannot be downloaded or read, or the store cannot be written | Finishes and says so. The libraries come on first use or with `kscript update` |
| Stopped during this step | KScript is installed. Run the installer again for the libraries, or `kscript update` |
| The store has a version already | Leaves it. Nothing is removed |
| `kscript update` installs a newer release | Takes the libraries itself, as before |

A setup program run by itself carries the bundle, about 3 MB of it.

## Chrome syntax highlighting

The developer installer registers `kscript/chrome` globally when the catalogue contains it. Setup does not download browser files. With a developer CLI built from this revision, run

```sh
kscript chrome extension
```

Open `chrome://extensions`, enable **Developer mode**, choose **Load unpacked** and select the printed folder. Keep the folder in place. Chrome controls the final approval. The command does not edit browser profiles. If the tool is missing, check `kscript lib list --global`. Run `kscript lib add kscript/chrome` to register it manually. The command is unavailable in production.

The command uses system curl to download `library-chrome.zip` from the GitHub release selected by the installed developer catalogue. It verifies the size, SHA-256, ZIP entries and manifest before writing beneath the KScript home. The archive's version, size and digest come from the index of that catalogue.

Run the command again after updating your library catalogue. An identical installation reuses the same directory. A changed archive gets a new directory. Remove the previous unpacked extension in Chrome and load the new directory. The [extension](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-chrome) refreshes its vocabulary independently.

## FlowIDE desktop

Use the installer above without `--developer` or `-Developer`. The default developer profile includes the language server and `kscript-services`, the program behind `--service local`, from the same catalogue release as the libraries. ⚠️ `kscript update` and a setup program run by hand add none. On Windows an update or a direct setup without a new service keeps the existing executable and its permissions, even when the service is running. Run the installer again to get a new service. ⚠️ Stop a running site first: the installer refuses to replace a service that is in use, and changes nothing. The extra flag installs the extension in VS Code.

1. In FlowIDE, open **Extensions**. If the bundled KScript pack is active, disable it so only one extension handles KScript files.
2. Choose **+ → From a file** and select `kscript-ide.vsix` from [the library releases](https://github.com/orimovo/kscript-libraries/releases). You can also use the copy in `~/.kscript/bin/` from a matching developer installation. On macOS press **Cmd+Shift+G** in the file chooser to enter that directory.
3. Run `kscript make app demo` in a terminal, open the **demo** folder, then edit `main.kscript`. Use **KScript: Check File**, hover over a symbol, or run `kscript main.kscript` in the project terminal.

The extension uses the executable under `~/.kscript/bin` by default. For a custom installation set `kscript.server.path` to the absolute executable path. Version 0.4.1 of the [native extension](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-ide) includes generated snippets, **Add Import** and the Docs and Make panels. Project actions, Make and filtered tests need a developer CLI built after the 0.1.5 preview. FlowIDE 0.20.1 accepts the command registrations but skips VS Code walkthroughs, theme colours and MCP providers. See [the first application guide](guide.md) for a project with multiple files and tests.

## Update KScript

```sh
kscript update            # the newest release above the one in use
kscript update --rc       # join the newest release candidate
kscript update --stable   # the newest final release, up or down
kscript update --check    # only ask: status 1 when there is one, 0 when not, 2 when it could not ask
kscript update 0.18.0     # exactly this release, up or down
kscript update --force    # install the one in use again when none is newer
```

`update X` replaces the installed one; [`version use X`](#switching-versions) keeps both side by side.

A release candidate, such as `0.19.0-rc.1`, is something you join. The next final release ends it.

| In use | `kscript update` goes to |
| --- | --- |
| A final release | The newest final release. Never a candidate |
| A candidate of X, and no final release of X or later | The newest candidate of the same X |
| A candidate of X, and a final release of X or later | The newest final release, and final releases from then on |

### Proxy and certificate file

⚠️ The downloads of KScript itself take a proxy and a certificate file from your environment: `kscript update`, [switching versions](#switching-versions), the libraries, the runtime that `kscript build` gets for another system, and the programs for Chrome and desktop windows. A package that comes from a repository is fetched by `git` and is not one of them.

| Name | What it does |
| --- | --- |
| `https_proxy`, `HTTPS_PROXY` | The proxy |
| `no_proxy`, `NO_PROXY` | Hosts reached without it |
| `CURL_CA_BUNDLE`, else `SSL_CERT_FILE` | The certificate file to trust instead of the system's. One that is missing or cannot be read stops the download |

Only the environment of the command says these, never `.env` or `kscript.json`. Certificate checks cannot be switched off. The value of a proxy is not printed. `KSCRIPT_NO_DOWNLOADS` stops every download of KScript itself. On Windows `kscript update` runs PowerShell with your whole environment, so `curl.exe` also sees what else it reads there, such as `ALL_PROXY`.

The installers are your own scripts: they run `curl` with your environment.

### The libraries

The developer profile of a released `kscript` then takes the newest signed libraries. It needs no new `kscript` for that.

| What | Rule |
| --- | --- |
| Signature | Nothing is used before the publisher's signature over the release index holds, and each file matches the digest that it names |
| Which release | Never an older one than the computer has, nor one below the list of rights minimum |
| Where | The lists under `registry/` of the installation, the newest version of each library in the [shared store](packages.md) |
| Range | A release that was not tested with this `kscript` moves no library, and `update` says so |
| Offline or refused | One line says why, the libraries stay as they are, and the status is 1 |
| `kscript-services` | Where one is installed, the newest release's is added to `registry/` after the lists, checked against the signed index, and run from a private copy. `bin/` is not changed. A start takes that of the highest release that fits this `kscript` and has it, so a fetch of the lists alone steps nothing back. The newest two releases are kept, and the one whose program runs, about 15 MB each with it |

Projects and their locks are not touched: `kscript lib update` moves a project, and fetches the newest signed lists itself. ⚠️ The libraries are those of the newest release, which may not have been tested with this exact `kscript`, only with its range.

"In use" is what `kscript version use` chose, else the installed release. A move up ends that choice and says so. Nothing newer keeps it. A project's pin or `KSCRIPT_USE` stays, and `update` says that the folder still runs that release. A project's files never decide what `update` does.

A release above the installed one replaces it, through that release's own installer. `update` never replaces the installed release with an older one.

| Asked for a release below the installed one | |
| --- | --- |
| Developer CLI | Keeps it beside the installed one and uses it, as `version use` does. The installed `kscript` and its libraries stay. `update` says how to go back. That release needs no `update` command of its own: the installed one always answers `update` and `version` |
| Production CLI | Refused. It keeps one release. Uninstall it, then run that release's installer |

After a move down, a project locked with the newer release may need `kscript lock` again. A release that does not exist, or has no installer for your platform, is an error that changes nothing and names the newest releases.

To install a candidate on a new computer, add `--rc` or `-Rc` to the installer. Without a candidate that is newer than the newest final release, it says so and installs the final release.

A release without the command needs the online installer rerun once with your original profile and root. Use `kscript --version` to confirm the release: at a terminal it says when it is a candidate. Use `kscript ide install` to refresh the VS Code extension separately.

On Linux the updater uses curl and sha256sum. On macOS it uses curl and shasum. Windows uses Windows PowerShell. The updater reads the releases that the online installer names on `main`, and checks each downloaded native setup against its release's SHA-256 manifest. It keeps the install location and profile and leaves project dependencies and locks alone. Updating a CLI does not update extensions already installed in an editor. To change profiles or select another library catalogue, rerun the installer with the desired options.

## Switching versions

`kscript version` keeps releases side by side. The installed `kscript` runs the right one for each command. The developer CLI has it.

```sh
kscript version                  # which version runs here, what chose it, where it is
kscript version list             # the versions on this computer
kscript version install 0.18     # keep a version: a release, a series or latest
kscript version use 0.18.0       # this computer's version. use latest goes back
kscript version pin 0.18         # write "kscript": "0.18" into kscript.json
kscript version unpin
kscript version remove 0.18.0
```

| Asked for by, first wins | Set with |
| --- | --- |
| `KSCRIPT_USE=0.18.0`, for one command | your shell or CI |
| `"kscript"` in the `kscript.json` of the project: that of the file you name, or of the folder you are in when you name none | `kscript version pin` |
| This computer's version | `kscript version use` |
| Otherwise the installed `kscript` | the installer or `kscript update` |

A release is `0.18.0` or a candidate such as `0.19.0-rc.1`. A series such as `0.18` means its newest release. A series and `latest` never pick a candidate.

`kscript.json` is data from the project: it names a release or a series, never a path or an address. Opening a project downloads nothing. A version that is not here stops the command with `KS_VERSION_MISSING`, which names the command to run. `kscript version install` without a version gets the one asked for here. In CI, `--install-version` in front of a command does both:

```sh
kscript --install-version test
```

⚠️ Where CI runs changes from outside, such as a pull request from a fork, set `KSCRIPT_USE`. `--install-version` lets the change choose the release.

A project can choose `0.22.1-rc.1` or newer, and the installed `kscript`. This floor is raised with each security fix, so a project never brings back a fault. An older one stops with `KS_VERSION_PIN`. `KSCRIPT_USE` and `kscript version use` choose any release.

`install`, `use` and `pin` download. They check a release as [`kscript update`](#update-kscript) does: the platform's installer for the same profile against `SHA256SUMS`, then what the installer verifies. Each version has its own folder, `versions/VERSION` below the installation, with its own [global libraries](packages.md). A step that fails changes nothing.

| Limit | What happens |
| --- | --- |
| A release without `kscript version`, 0.17.1 and older among them, cannot read `"kscript"` in a project | A project cannot choose them and `pin` refuses them (`KS_VERSION_PIN`). Use `version use` for them, outside pinned projects |
| The production CLI and built programs | Accept the setting and switch nothing |
| A build from source | Switches nothing |
| [`kscript update`](#update-kscript) | A move up ends this computer's choice and says so. A project's pin and `KSCRIPT_USE` stay |

## Uninstall KScript

Close running KScript processes and editors first. Review the [shell script](../uninstall.sh) or [PowerShell script](../uninstall.ps1) before running it.

**Linux and macOS**

```sh
curl -fsSL https://raw.githubusercontent.com/orimovo/kscript-lang/main/uninstall.sh | sh
```

**Windows PowerShell**

```powershell
& ([scriptblock]::Create((Invoke-RestMethod https://raw.githubusercontent.com/orimovo/kscript-lang/main/uninstall.ps1)))
```

For a custom installation run the downloaded script with `sh uninstall.sh --root /absolute/path` or `.\uninstall.ps1 -Root 'D:\Tools\KScript'`. Supply the installation root containing `bin`. Custom roots skip PATH changes. With the default root, use `--no-modify-path` or `-NoModifyPath` to keep PATH settings.

The scripts remove managed binaries and bundled assets, also of [kept versions](#switching-versions), and clean the default installer’s persistent PATH entries. They preserve projects, user files and extensions installed in editors. Remove those extensions from the editor if desired. Open a new terminal to pick up PATH changes.

## Try the calendar, CSV and query libraries

Install the [CLI](#install-the-cli) and try these commands in a fresh directory. The production profile needs no catalogue to run an application with local dependencies.

```sh
kscript make app calendar-demo
cd calendar-demo
kscript lib add kscript/calendar@rc
kscript lib add kscript/csv
kscript lib add kscript/query@rc
```

See the [calendar program](https://github.com/orimovo/kscript-libraries/blob/e57a134d00c6f952b8e5a66006ee98a6a186a340/examples/calendar/main.kscript) and [CSV and query round trip](https://github.com/orimovo/kscript-libraries/blob/e57a134d00c6f952b8e5a66006ee98a6a186a340/examples/codecs/main.kscript). Run `kscript lock main.kscript` after choosing imports, then `kscript run main.kscript --locked`.

## Select a profile

| Option | Contents |
| --- | --- |
| No flag | Developer CLI, host adapters, formatter, language server, debugger, test runner and offline library catalogue |
| `--developer` | Same CLI plus `kscript lib add kscript/ide` followed by `kscript ide install` |
| `--production` | Minimal CLI without optional host and developer tools |

A server or a Docker image with the production CLI runs a program made with `kscript build`, or the sources of a project that holds its libraries in folders. The production CLI never fetches, and it refuses a [library line without a path](packages.md#libraries-without-a-path), because it has no code that checks a publisher. `kscript lib vendor` of the developer CLI, which gives a project such folders, is planned.

The editor step requires VS Code. The CLI searches for the editor launcher on the system and supports `KSCRIPT_CODE` pointing at an absolute CLI executable. The installer leaves the working CLI installed if the editor step fails. Fix the reported editor error and rerun the developer install. In a custom location set the VS Code user setting `kscript.server.path` to the absolute path of the installed command. F5 starts the [VM debugger](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-debug) in trusted projects.

## Try the installation

```sh
kscript make app demo
cd demo
kscript lib get
kscript main.kscript
kscript run main.kscript
kscript fmt
```

Direct invocation prints the program output. In a terminal, `kscript run main.kscript` also displays the output. Use `kscript run main.kscript --json` for a structured reply. Editors can start the language server with `kscript lsp --env dev`. To serve [assistants](mcp.md), use `kscript mcp --env local` in the starter. Both commands wait for requests over standard input.

Run `kscript make app site --web` with the developer profile for a [working component and HTTP example](packages.md#web-starter). These workflows run in the included VM. The developer CLI builds a [standalone application](compiler.md#self-contained-builds) with `kscript build main.kscript --out demo` without Rust. The optional `--native` backend and the minimal production CLI’s build command require Rust. Use `demo.exe` on Windows.

The installed command checks its installation root for user-wide tool declarations. A local project manifest takes precedence. An absolute `KSCRIPT_HOME` overrides the user directory.

## How the developer package is built

The release bundles the library catalogue named in [catalogue.json](../catalogue.json): one `catalog/*` tag and the SHA-256 of its `kscript-libraries-v1.json`. `python3 -B tools/catalogue.py fetch --output target` downloads it and checks the catalogue, editor and `SHA256SUMS` digests. A mismatch, or a tag older than the previous release's, stops the release. The language repository keeps that pin and the reviewed host adapter hashes. The library repository owns package source, tests and release assets. See [the decision](packages.md#decision-release-the-catalogue-apart-from-the-compiler).

The online bootstrap downloads `kscript-libraries-v1.json` and `kscript-ide.vsix` from the pinned library release and check the catalogue's SHA-256. Use `--libraries-tag catalog/NUMBER.ATTEMPT` or `-LibrariesTag catalog/NUMBER.ATTEMPT` with a tag from [library releases](https://github.com/orimovo/kscript-libraries/releases) to pin that channel separately. A compiler tag alone pins only the CLI. For a fully offline installation use the native setup file directly.

Every download by the installers, `kscript update` and `kscript chrome` stays on HTTPS, through redirects too (checks [of the shell scripts](../tests/downloads.rs) and [on Windows](../tests/installer/powershell.py)). Both downloads must match the library release checksums. Every release after 0.16.0 also carries the publisher's signature of the catalogue, `kscript-registry-v1.json` and `kscript-registry-v1.sig`. The CLI refuses a catalogue without a valid one (`KS_CATALOG_SIGNATURE`). Releases up to 0.16.0 are unsigned and checked by SHA-256 only. Setup refuses a lower signed tag, or an unsigned catalogue over a signed one, so uninstall first to go back to 0.16.0 or earlier. Do the same when an update refuses a damaged index, or a higher tag that another key signed. `kscript update` keeps the installed catalogue when this publisher signed it. An unsigned one, as every release up to 0.16.0 left, is replaced by the catalogue in the new release. The signature covers the libraries and the editor extension, not the KScript program itself: that is checked by SHA-256. A CLI that you build from source has no publisher key and does not check the signature. The staged CLI verifies the editor digest, compiler-specific adapter hashes and protocol entry points. An incompatible release stops the upgrade. The developer installation reads its own files when needed. The production profile skips both downloads. Updating the installer leaves existing applications and their locks unchanged.

On Windows, a virus scanner can briefly hold a just-run executable. Setup retries a refused move for up to 10 seconds. A lock that stays fails the install, naming the directory or file.
