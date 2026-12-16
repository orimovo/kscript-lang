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

Omit `--developer` or `-Developer` to skip editor setup. Both developer options download the [latest stable libraries](https://github.com/orimovo/kscript-libraries/releases/latest). Use `--production` or `-Production` for the minimal CLI without those downloads.

Run `kscript help` for examples and `kscript help lib` to inspect package options. Interactive output is formatted for the terminal. Use `--json` as the final argument for tooling. Protocol traffic and build sessions keep their own framing.

The commands execute a downloaded script. Review it before use. Replace `main` with a release tag such as `v0.1.5` to pin a version. The bootstrap checks the selected executable against the release's SHA256SUMS. This detects corruption. It does not establish independent publisher identity. Signing and notarisation remain future work.

The POSIX bootstrap can also run from a local file with curl or wget and a system SHA-256 tool. Windows uses PowerShell and system libraries. For a machine without these utilities, download and verify the appropriate `kscript-setup-OS-CPU-PROFILE` file on a trusted machine, transfer it and run it directly. Windows files end in `.exe`. On Unix mark the file executable using `chmod +x`. The Linux x64 production CLI and its native installer use static musl. The developer CLI and Linux ARM64 packages use glibc. The OS and CPU must match.

The default root is `~/.kscript`. Pass `--root DIR` or `-Root DIR` to override it. Default installs persist the bin directory in the zsh, Bash, sh or fish startup configuration or in the Windows user PATH. Open a new terminal. A child process cannot update an existing POSIX shell, so use the printed activation command for that shell. Custom roots and `--no-modify-path` or `-NoModifyPath` skip persistent edits. The installer verifies the staged version and profile before replacing its managed bin directory. It preserves unrelated configuration, rejects linked or unmanaged bin directories and restores the prior installation on a failed promotion. Stop busy executables before upgrading on Windows.

## FlowIDE desktop

Use the installer above without `--developer` or `-Developer`. The default developer profile includes the language server. The extra flag installs the extension in VS Code.

1. In FlowIDE, open **Extensions**. If the bundled KScript pack is active, disable it so only one extension handles KScript files.
2. Choose **+ → From a file** and select `kscript-ide.vsix` from [the library releases](https://github.com/orimovo/kscript-libraries/releases). You can also use the copy in `~/.kscript/bin/` from a matching developer installation. On macOS press **Cmd+Shift+G** in the file chooser to enter that directory.
3. Run `kscript new --app demo` in a terminal, open the **demo** folder, then edit `main.kscript`. Use **KScript: Check File**, hover over a symbol, or run `kscript main.kscript` in the project terminal.

The extension uses the executable under `~/.kscript/bin` by default. For a custom installation set `kscript.server.path` to the absolute executable path. Version 0.4.0 of the [native extension](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-ide) includes generated snippets, **Add Import** and the Docs and Make panels. Project actions, Make and filtered tests need a developer CLI built after the 0.1.5 preview. FlowIDE 0.20.1 accepts the command registrations but skips VS Code walkthroughs, theme colours and MCP providers. See [the first application guide](guide.md) for a project with multiple files and tests.

## Update KScript

Run `kscript update` for either managed profile. The updater detects a developer installation automatically. Use `kscript --version` to confirm the installed version. **Preview 0.1.5 predates the update command.** To move from 0.1.5 to 0.2.0 or later, rerun the online installer once with your original profile and root. Use `kscript ide install` to refresh the VS Code extension separately.

On Linux the updater uses curl and sha256sum. On macOS it uses curl and shasum. Windows uses Windows PowerShell. The updater reads the release version selected by the online installer and checks the downloaded native setup against that release’s SHA-256 manifest. It keeps the install location and profile. It skips downgrades and leaves project dependencies and locks alone. Updating a CLI does not update extensions already installed in an editor. To change profiles or select another library catalogue, rerun the installer with the desired options.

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

The scripts remove managed binaries and bundled assets and clean the default installer’s persistent PATH entries. They preserve projects, user files and extensions installed in editors. Remove those extensions from the editor if desired. Open a new terminal to pick up PATH changes.

## Try the calendar, CSV and query libraries

With 0.1.5, select [catalogue 14.1](https://github.com/orimovo/kscript-libraries/releases/tag/catalog/14.1) to try the release candidates. This selects the entire catalogue, including the HTTP release candidate. The ordinary online install keeps the stable catalogue. Production needs no catalogue to run an application with local dependencies.

```sh
curl -fsSL https://raw.githubusercontent.com/orimovo/kscript-lang/v0.1.5/install.sh | sh -s -- --libraries-tag catalog/14.1
```

In PowerShell use `-LibrariesTag catalog/14.1`. After setting PATH, try these commands in a fresh directory.

```sh
kscript new --app calendar-demo
cd calendar-demo
kscript lib add kscript/calendar@rc
kscript lib add kscript/csv
kscript lib add kscript/query@rc
```

See the [calendar program](https://github.com/orimovo/kscript-libraries/blob/0b9f58df8d1eb70ec3005cc2b3061844e07855a9/examples/calendar/main.kscript) and [CSV and query round trip](https://github.com/orimovo/kscript-libraries/blob/0b9f58df8d1eb70ec3005cc2b3061844e07855a9/examples/codecs/main.kscript). Run `kscript lock main.kscript` after choosing imports, then `kscript run main.kscript --locked`.

## Select a profile

| Option | Contents |
| --- | --- |
| No flag | Developer CLI, host adapters, formatter, language server, debugger, test runner and offline library catalogue |
| `--developer` | Same CLI plus `kscript lib add kscript/ide` followed by `kscript ide install` |
| `--production` | Minimal CLI without optional host and developer tools |

The editor step requires VS Code. The CLI searches for the editor launcher on the system and supports `KSCRIPT_CODE` pointing at an absolute CLI executable. The installer leaves the working CLI installed if the editor step fails. Fix the reported editor error and rerun the developer install. In a custom location set the VS Code user setting `kscript.server.path` to the absolute path of the installed command. F5 starts the [VM debugger](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-debug) in trusted projects.

## Try the installation

```sh
kscript new --app demo
cd demo
kscript lib get
kscript main.kscript
kscript run main.kscript
kscript fmt main.kscript --env dev
```

Direct invocation prints the program output. In a terminal, `kscript run main.kscript` also displays the output. Use `kscript run main.kscript --json` for a structured reply. Editors can start the language server with `kscript lsp --env dev`. To serve the read-only model catalogue, use `kscript mcp --env local` in the starter. Both commands wait for requests over standard input.

Run `kscript new --web site` with the developer profile for a [working component and HTTP example](packages.md#web-starter). These workflows run in the included VM. The developer CLI builds a [standalone application](compiler.md#self-contained-builds) with `kscript build main.kscript --out demo` without Rust. The optional `--native` backend and the minimal production CLI’s build command require Rust. Use `demo.exe` on Windows.

The installed command checks its installation root for user-wide tool declarations. A local project manifest takes precedence. An absolute `KSCRIPT_HOME` overrides the user directory.

## How the developer package is built

The [catalogue action](https://github.com/orimovo/kscript-libraries/tree/0b9f58df8d1eb70ec3005cc2b3061844e07855a9/.github/actions/catalog) builds the IDE extension and collects 22 packages for the offline installer and ZIP. The language repository keeps the action revision and the reviewed host adapter hashes. The library repository owns package source, tests and release assets.

The online bootstrap downloads `kscript-libraries-v1.json` and `kscript-ide.vsix` from the latest stable library release. Use `--libraries-tag catalog/NUMBER.ATTEMPT` or `-LibrariesTag catalog/NUMBER.ATTEMPT` with a tag from [library releases](https://github.com/orimovo/kscript-libraries/releases) to pin that channel separately. A compiler tag alone pins only the CLI. For a fully offline installation use the native setup file directly.

Both downloads must match the library release checksums. The staged CLI verifies the editor digest, compiler-specific adapter hashes and protocol entry points. An incompatible release stops the upgrade. The developer installation reads its own files when needed. The production profile skips both downloads. Updating the installer leaves existing applications and their locks unchanged.
