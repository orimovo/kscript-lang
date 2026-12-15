# Installing kscript-lang

[Quick start](../README.md#install-beside-c-kscript) · [Packages and tools](packages.md#choose-libraries-by-label) · [Development status](status.md)

The same [Python installer](../install.py) works from a checkout or standard input. It builds from source for the host OS and CPU using Cargo.lock. This preview needs Python 3.10 or later, rustup with Rust 1.91.1 and a native linker. The remote command also needs Git. The first build needs access to the dependencies unless Cargo has cached them. On Linux use a C compiler toolchain, on macOS use Xcode Command Line Tools and on Windows use Visual Studio Build Tools with the C++ workload and Windows SDK.

## Install and update

Check that `rustup run 1.91.1 rustc --version` works. If the toolchain is missing, run `rustup toolchain install 1.91.1 --profile minimal`. Run the appropriate command below to install or update. Both download and execute the installer from the main branch. Review it first when using a new source.

**Linux and macOS**

```sh
curl -fsSL https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.py | python3 -
export PATH="$HOME/.kscript-lang/bin:$PATH"
kscript-lang --version
```

**Windows PowerShell**

```powershell
Invoke-RestMethod https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.py | py -3 -
$env:Path = "$HOME\.kscript-lang\bin;" + $env:Path
kscript-lang --version
```

The PATH change lasts for this shell. To keep it, add the bin directory to your user PATH or the export command to your shell profile. The installer prints the correct command for a custom location. It does not edit your profile, require administrator permissions or replace the original `kscript`.

From a trusted local checkout run `python3 install.py` or `py -3 install.py`. A checkout at a reviewed commit pins both installer and sources. Pass `--revision` followed by a full 40-character Git commit to fetch that source revision from GitHub. This option pins the source only when the installer comes from a moving URL. Use `--source DIR` instead to select a trusted checkout. Avoid running either form from an untrusted project.

| Option | Result |
| --- | --- |
| Default | Developer CLI with optional MCP linked, plus the sibling formatter |
| `--root DIR` | Use DIR/bin for the installation. Reserve this bin directory for the installer. |
| `--production` | Build without either tool, removing the previously managed formatter on upgrade |

For example, run `python3 install.py --production --root "$HOME/.kscript-lang-prod"` in a checkout. Keep a separate developer installation if you still need the tools. Installation replaces the managed bin directory only after a successful build and tool profile check. Stop running commands before updating, especially on Windows. An unrelated bin directory or a legacy installation is refused.

## Run an application

```sh
kscript-lang new --app demo
cd demo
kscript-lang lib get
kscript-lang main.kscript
kscript-lang run main.kscript
kscript-lang fmt main.kscript --env dev
kscript-lang mcp --env local
```

Direct execution prints the program output. `run` returns JSON. The last command waits for JSON-RPC input on standard input. Formatter and MCP commands require a developer installation and the current project's selection. The default environment is production.

Use `kscript-lang lib get --omit=dev,local,ci` followed by `kscript-lang lock main.kscript`, review the lock and run `kscript-lang build main.kscript --out demo --locked`. Use `demo.exe` on Windows. Native emission invokes the `rustc` on PATH and needs a working linker. The resulting program runs independently.

The installed command reads user-wide tool declarations from the installation root, usually `~/.kscript-lang/kscript.json`. A local project manifest takes precedence. An absolute `KSCRIPT_HOME` explicitly overrides the user tool directory. See [selection and permissions](packages.md#choose-libraries-by-label).

To remove the installation, remove its PATH entry and the managed bin directory. Keep any user manifests, project sources and lockfiles you need. The original C# installation remains independent.
