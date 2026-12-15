# Install KScript

[Quick start](../README.md#install-kscript) · [Release downloads](https://github.com/orimovo/kscript-lang/releases) · [Package selection](packages.md#choose-libraries-by-label)

The [POSIX bootstrap](../install.sh) and [Windows bootstrap](../install.ps1) select a prebuilt native installer for your operating system, CPU and profile. The [installer](../tools/setup.rs) contains its executables. It can run offline with an empty PATH. It needs no external language runtime or build tools. The [publisher](../tools/dist.py) builds the installers in CI.

## Install or update

Choose a [prebuilt release](https://github.com/orimovo/kscript-lang/releases) for Linux, macOS or Windows on x64 or ARM64. The commands below detect the platform, verify the native installer and install KScript with its VS Code extension. VS Code must already be installed. No Python, npm, Git or Rust is needed to install or run scripts.

**Linux and macOS**

```sh
curl -fsSL https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.sh | sh -s -- --developer
```

**Windows PowerShell**

```powershell
& ([scriptblock]::Create((Invoke-RestMethod https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.ps1))) -Developer
```

Omit `--developer` or `-Developer` to skip editor setup. For the smallest CLI, use `--production` or `-Production`.

The commands execute a downloaded script. Review it before use. Replace `main` with a release tag such as `v0.1.1` to pin a version. The bootstrap checks the selected executable against the release's SHA256SUMS. This detects corruption. It does not establish independent publisher identity. Signing and notarisation remain future work.

The POSIX bootstrap can also run from a local file with curl or wget and a system SHA-256 tool. Windows uses PowerShell and system libraries. For a machine without these utilities, download and verify the appropriate `kscript-setup-OS-CPU-PROFILE` file on a trusted machine, transfer it and run it directly. Windows files end in `.exe`. On Unix mark the file executable using `chmod +x`. Linux builds currently target glibc. The OS and CPU must match.

The default root is `~/.kscript`. Pass `--root DIR` or `-Root DIR` to override it. Run the printed PATH command in your shell. Repeat to update. The installer verifies the staged version and profile before replacing its managed bin directory. It preserves unrelated configuration, rejects linked or unmanaged bin directories and restores the prior installation on a failed promotion. Stop busy executables before upgrading on Windows.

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

Direct invocation prints the program output. The `run` command returns JSON. The IDE command is `kscript lsp --env dev`. To serve the read-only model catalogue, use `kscript mcp --env local` in the starter. Both commands wait for requests over standard input.

Run `kscript new --web site` with the developer profile for a [working component and HTTP example](packages.md#web-starter). These workflows run in the included VM. The separate command `kscript build main.kscript --out demo` compiles your own standalone application and currently requires Rust and a native linker on the build machine. Use `demo.exe` on Windows.

The installed command checks its installation root for user-wide tool declarations. A local project manifest takes precedence. An absolute `KSCRIPT_HOME` overrides the user directory.

## How the developer package is built

The [IDE library build](https://github.com/orimovo/kscript-libraries/tree/ad897e0fb8388bb9c9d5b45fafc5dab4a09469c4/.github/actions/build-library) checks two builds byte for byte and publishes a VSIX artifact. The release jobs consume the same artifact on every OS. Its [reviewed digest](../tools/ide.sha256) must match during packaging and before `kscript ide install` invokes the editor. Release ZIPs and native setup include the file only in the developer profile. The installed CLI can run applications without reading it.
