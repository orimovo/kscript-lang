# Install KScript

[Quick start](../README.md#install-kscript) · [Release downloads](https://github.com/orimovo/kscript-lang/releases) · [Package selection](packages.md#choose-libraries-by-label)

The [installer](../install.py) uses Python 3.10+ and the standard library. It selects a prebuilt archive for the operating system, CPU and profile. There is no compilation, toolchain bootstrap, dependency restore or fallback to source. The command is `kscript`.

## Install or update

**Linux and macOS**

```sh
curl -fsSL https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.py | python3 -I -
export PATH="$HOME/.kscript/bin:$PATH"
kscript --version
```

**Windows PowerShell**

```powershell
Invoke-RestMethod https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.py | py -3 -I -
$env:Path = "$HOME\.kscript\bin;" + $env:Path
kscript --version
```

These commands execute a downloaded installer. Review it before use. Use a release tag such as `v0.1.0` in place of `main` to pin the installer and its release version. The installer checks the selected ZIP against the release's `SHA256SUMS`, permits only the expected regular executable files, then checks the staged version and tool profile. Checksums from the same GitHub release detect corruption. Publisher signatures and notarisation remain future work.

The PATH commands affect this shell. To make the change persistent add the printed bin directory to your user PATH. Repeating the install command upgrades a managed installation. The default root is `~/.kscript`. An unmanaged or linked bin directory is refused. To choose a different location, append `--root DIR` after the final `-`. The installer prints the corresponding shell command. Stop running commands before updating on Windows. Preserve project sources and user configuration when uninstalling.

## Select a profile

| Profile | Contents | Intended use |
| --- | --- | --- |
| Default | Prebuilt CLI with host support, web starter, MCP and LSP, plus `kscript-fmt` | Local development and CI |
| `--production` | Prebuilt CLI with optional tools and host adapters excluded | Scripts that need no file or socket grants |

Append `--production` after the final `-` to switch profiles. Switching replaces the managed binaries, preserving user manifests. A standalone web program built on a development machine carries the host support it needs. The production CLI cannot run the web starter.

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
