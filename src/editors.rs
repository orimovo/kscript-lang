//! Editors that take the VS Code extension, and the settings that point any
//! other editor at the language server.
use crate::{Result, json::json};
use serde_json::Value;
use std::{env, path::PathBuf, process::Command};

/// The extension's name in an editor.
pub const EXTENSION: &str = "orimovo.kscript-ide";

#[cfg_attr(not(all(unix, windows)), allow(dead_code))]
struct Editor {
    name: &'static str,
    /// The launcher on the PATH.
    launcher: &'static str,
    /// Its folder on Windows, below the local or the common program folder.
    folder: &'static str,
    /// Its application on macOS.
    app: &'static str,
}

const EDITORS: &[Editor] = &[
    Editor {
        name: "vscode",
        launcher: "code",
        folder: "Microsoft VS Code",
        app: "Visual Studio Code",
    },
    Editor {
        name: "cursor",
        launcher: "cursor",
        folder: "cursor",
        app: "Cursor",
    },
    Editor {
        name: "vscodium",
        launcher: "codium",
        folder: "VSCodium",
        app: "VSCodium",
    },
    Editor {
        name: "windsurf",
        launcher: "windsurf",
        folder: "Windsurf",
        app: "Windsurf",
    },
];

fn launcher(editor: &Editor) -> Option<Command> {
    #[cfg(windows)]
    for (var, sub) in [("LOCALAPPDATA", "Programs"), ("ProgramFiles", "")] {
        let Some(base) = env::var_os(var) else {
            continue;
        };
        let root = PathBuf::from(base).join(sub).join(editor.folder);
        let exe = root.join(match editor.name {
            "vscode" => "Code.exe".to_owned(),
            name => format!("{name}.exe"),
        });
        let script = root.join("resources/app/out/cli.js");
        if exe.is_absolute() && exe.is_file() && script.is_file() {
            let mut cmd = Command::new(exe);
            cmd.env("ELECTRON_RUN_AS_NODE", "1").arg(script);
            return Some(cmd);
        }
    }
    #[cfg(unix)]
    {
        let paths = env::var_os("PATH").unwrap_or_default();
        let app = format!(
            "/Applications/{}.app/Contents/Resources/app/bin",
            editor.app
        );
        for bin in env::split_paths(&paths).chain([PathBuf::from(app)]) {
            if bin.is_absolute()
                && bin.join(editor.launcher).is_file()
                && bin.canonicalize().ok() != env::current_dir().ok()
            {
                return Some(Command::new(bin.join(editor.launcher)));
            }
        }
    }
    None
}

/// What `KSCRIPT_CODE` names, which counts before anything that is found.
fn named_by_variable() -> Option<Option<Command>> {
    let exe = PathBuf::from(env::var_os("KSCRIPT_CODE")?);
    let usable = exe.is_absolute()
        && exe.is_file()
        && (!cfg!(windows)
            || exe
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe")));
    Some(usable.then(|| Command::new(exe)))
}

/// Each editor that can be started, with its name. `KSCRIPT_CODE` alone when
/// it is set.
pub fn found() -> Vec<(&'static str, Command)> {
    if let Some(named) = named_by_variable() {
        return named.map(|cmd| ("vscode", cmd)).into_iter().collect();
    }
    EDITORS
        .iter()
        .filter_map(|editor| Some((editor.name, launcher(editor)?)))
        .collect()
}

/// The editor asked for by name, or the first one found.
pub fn chosen(name: Option<&str>) -> Result<(&'static str, Command)> {
    let all = found();
    let picked = match name {
        None => all.into_iter().next(),
        Some(wanted) => all.into_iter().find(|(name, _)| *name == wanted),
    };
    picked.ok_or_else(|| {
        crate::diagnostic(
            "KS_EDITOR_MISSING",
            "Install VS Code, Cursor, VSCodium or Windsurf, or set KSCRIPT_CODE to the absolute path of its command line, then run kscript ide install",
        )
    })
}

/// The version of the extension that this editor holds.
pub fn extension_of(mut editor: Command) -> Option<String> {
    let output = editor
        .args(["--list-extensions", "--show-versions"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|done| done.status.success() && done.stdout.len() <= 1 << 20)?;
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| {
            let (name, version) = line.trim().split_once('@')?;
            name.eq_ignore_ascii_case(EXTENSION)
                .then(|| version.to_owned())
        })
}

pub fn list() -> Value {
    let editors: Vec<_> = found()
        .into_iter()
        .map(|(name, editor)| json!({"editor":name,"extension":extension_of(editor)}))
        .collect();
    json!({"editors":editors})
}

pub fn uninstall(name: Option<&str>) -> Result<Value> {
    let (name, mut editor) = chosen(name)?;
    let done = editor
        .args(["--uninstall-extension", EXTENSION])
        .stdout(std::process::Stdio::null())
        .status();
    if !done.is_ok_and(|status| status.success()) {
        return Err(crate::diagnostic(
            "KS_EDITOR_INSTALL",
            "The editor did not remove the KScript extension",
        ));
    }
    Ok(json!({"removed":EXTENSION,"editor":name}))
}

/// The settings of an editor that needs no extension: where they go and what
/// they are, with the path of this `kscript`.
pub fn config(editor: &str) -> Option<(&'static str, String)> {
    let path = env::current_exe().ok()?;
    // A quoted string is written alike in JSON, TOML, Lua and Emacs Lisp.
    let server = serde_json::to_string(path.to_str()?).ok()?;
    let (file, text) = match editor {
        "nvim" => (
            "~/.config/nvim/init.lua",
            r#"-- Neovim 0.11 or later.
vim.filetype.add({ extension = { kscript = "kscript" } })
vim.lsp.config("kscript", {
  cmd = function(dispatchers)
    local command = { KSCRIPT, "lsp", "--env", "dev" }
    -- The server may read the folder it is given, so only a project's folder,
    -- the one with kscript.json, is handed to it.
    local project = vim.fs.root(0, "kscript.json")
    if project then
      vim.list_extend(command, { "--workspace", project })
    end
    return vim.lsp.rpc.start(command, dispatchers)
  end,
  filetypes = { "kscript" },
  root_markers = { "kscript.json" },
})
vim.lsp.enable("kscript")
"#,
        ),
        "helix" => (
            "~/.config/helix/languages.toml",
            r#"# To check imports and closed files too, add "--workspace", "<project folder>"
# to args in the .helix/languages.toml of a project.
[language-server.kscript]
command = KSCRIPT
args = ["lsp", "--env", "dev"]

[[language]]
name = "kscript"
scope = "source.kscript"
file-types = ["kscript"]
roots = ["kscript.json"]
comment-token = "//"
indent = { tab-width = 4, unit = "    " }
language-servers = ["kscript"]
"#,
        ),
        "sublime" => (
            "Preferences > Package Settings > LSP > Settings",
            r#"// Needs the LSP package. Save .kscript files with a syntax that has the
// scope source.kscript.
{
  "clients": {
    "kscript": {
      "enabled": true,
      "command": [KSCRIPT, "lsp", "--env", "dev"],
      "selector": "source.kscript"
    }
  }
}
"#,
        ),
        "emacs" => (
            "~/.emacs.d/init.el",
            r#";; Emacs 29 or later, with eglot.
(define-derived-mode kscript-mode prog-mode "KScript")
(add-to-list 'auto-mode-alist '("\\.kscript\\'" . kscript-mode))
(with-eval-after-load 'eglot
  (add-to-list 'eglot-server-programs
               '(kscript-mode . (KSCRIPT "lsp" "--env" "dev"))))
"#,
        ),
        _ => return None,
    };
    Some((file, text.replace("KSCRIPT", &server)))
}
