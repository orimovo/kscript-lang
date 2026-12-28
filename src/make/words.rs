//! What was typed after `kscript make`: the type, the name, one word for each
//! field, and flags for everything that is no field.
use super::*;
use std::io::IsTerminal;

/// The flags that a value follows.
const VALUED: [&str; 25] = [
    "--every",
    "--template",
    "--extends",
    "--vars",
    "--layout",
    "--max",
    "--message",
    "--min",
    "--subject",
    "--template",
    "--title",
    "--database",
    "--dir",
    "--deploy",
    "--functions",
    "--method",
    "--model",
    "--name",
    "--port",
    "--resource",
    "--sample",
    "--status",
    "--to",
    "--values",
    "--view",
];
/// The flags of each type, beside `--dry-run`.
const FLAGS: &[(&str, &[&str])] = &[
    (
        "app",
        &[
            "--api",
            "--fullstack",
            "--web",
            "--desktop",
            "--issues",
            "--database",
            "--auth",
            "--no-auth",
            "--cache",
            "--port",
            "--docker",
            "--deploy",
            "--defaults",
            "--template",
        ],
    ),
    (
        "model",
        &[
            "--migration",
            "--policy",
            "--controller",
            "--seeder",
            "--component",
            "--all",
            "--add",
            "--timestamps",
            "--soft-deletes",
        ],
    ),
    ("docker", &["--add", "--redis", "--valkey", "--storage"]),
    (
        "deploy",
        &["--to", "--add", "--redis", "--valkey", "--storage"],
    ),
    ("controller", &["--model", "--functions", "--add"]),
    ("policy", &["--model", "--add"]),
    ("seeder", &["--model", "--add"]),
    ("component", &["--model", "--add", "--form"]),
    ("markdown", &["--title", "--layout"]),
    ("schedule", &["--every"]),
    ("document", &["--title", "--template"]),
    ("mail", &["--subject", "--vars"]),
    ("native", &["--min", "--max"]),
    ("type", &["--sample"]),
    ("view", &["--add"]),
    ("enum", &["--values"]),
    ("module", &["--functions"]),
    ("extension", &["--functions"]),
    ("error", &["--status", "--message", "--extends"]),
    (
        "route",
        &[
            "--method",
            "--to",
            "--resource",
            "--view",
            "--name",
            "--api",
            "--add",
        ],
    ),
];

/// The types that take fields, each with a complete command to show.
const FIELDS: &[(&str, &str)] = &[
    ("model", "kscript make model Book title:string pages:int"),
    (
        "type",
        "kscript make type Address street:string city:string",
    ),
    (
        "request",
        "kscript make request NewBook title:string \"pages?:int\"",
    ),
    (
        "component",
        "kscript make component BookCard title:string pages:int",
    ),
    ("event", "kscript make event BookLent book_id:int"),
    ("error", "kscript make error CardRefused reason:string"),
    ("config", "kscript make config Shop \"perPage:int = 20\""),
    ("view", "kscript make view BookPage title:string pages:int"),
    ("job", "kscript make job SendReport account:int"),
    ("const", "kscript make const Limits \"size:int = 10\""),
];

#[derive(Default)]
pub(super) struct Words {
    pub kind: String,
    pub name: Option<String>,
    pub fields: Vec<String>,
    pub flags: BTreeMap<String, String>,
    pub dry: bool,
}

pub(super) fn refused(message: &str, help: &str) -> Value {
    json!({"code":"KS_MAKE","message":message,"help":help})
}

/// A refusal of one word that was typed.
pub(super) fn bad_word(word: &str, message: &str, help: &str) -> Value {
    let mut e = refused(&format!("{message}: {word}"), help);
    e["word"] = json!(word);
    e
}

/// What `kscript help make KIND` says.
pub(crate) fn help(kind: &str) -> Option<String> {
    let listed = TEMPLATES.iter().find(|t| t.0 == kind);
    let (what, path) = match (kind, listed) {
        (_, Some((_, path, what, _))) => (*what, Some(path.replace("{{file}}", "NAME"))),
        ("app", _) => ("A new project", None),
        ("docker", _) => ("Docker for the project", None),
        ("deploy", _) => ("A production environment", None),
        _ => return None,
    };
    let mut text = format!("{what}\n\nExample\n  {}\n", example(kind));
    if let Some(path) = path {
        text.push_str(&format!(
            "\nWrites {path}. A name can have folders, such as blog/sidebar.\n"
        ));
    }
    let mut flags = vec!["--dry-run"];
    let known = FLAGS.iter().find(|(name, _)| *name == kind);
    flags.extend(known.map_or(&[][..], |(_, flags)| flags));
    if kind != "app" {
        flags.push("--force");
        flags.push("--add");
    }
    if listed.is_some() && kind != "route" {
        flags.push("--dir");
    }
    text.push_str(&format!("\nFlags: {}", flags.join(", ")));
    Some(text)
}

pub(super) fn takes_fields(kind: &str) -> bool {
    FIELDS.iter().any(|(name, _)| *name == kind)
}

pub(super) fn example(kind: &str) -> &'static str {
    let fields = FIELDS.iter().find(|(name, _)| *name == kind);
    fields.map_or_else(
        || match kind {
            "enum" => "kscript make enum Size --values small,medium,large",
            "module" => "kscript make module Prices --functions subtotal,total",
            "extension" => "kscript make extension Text --functions shout,whisper",
            "controller" => "kscript make controller Books --model Book",
            "policy" => "kscript make policy Book --model Book",
            "seeder" => "kscript make seeder Books --model Book",
            "route" => "kscript make route /books/:book/cover --to books.cover",
            "app" => "kscript make app shop",
            "docker" => "kscript make docker",
            "deploy" => "kscript make deploy --to server",
            _ => "kscript make script Report",
        },
        |(_, line)| line,
    )
}

impl Words {
    pub fn parse(kind: &str, args: &[String]) -> Result<Self> {
        let mut words = Self {
            kind: kind.to_owned(),
            ..Self::default()
        };
        let known = FLAGS.iter().find(|(name, _)| *name == kind);
        let known = known.map_or(&[][..], |(_, flags)| flags);
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if arg == "--dry-run" {
                words.dry = true;
            } else if matches!(arg.as_str(), "--force" | "--add") && kind != "app" {
                words.flags.insert(arg.clone(), String::new());
            } else if arg == "--dir" && !matches!(kind, "app" | "route" | "docker" | "deploy") {
                let value = args.next().filter(|v| !v.starts_with('-') && !v.is_empty());
                let help = "Write a folder of the project, such as app/models";
                let value =
                    value.ok_or_else(|| bad_word(arg, "Write a value after this flag", help))?;
                words.flags.insert(arg.clone(), value.clone());
            } else if arg.starts_with('-') {
                let is_known = known.contains(&arg.as_str());
                let value = if is_known && !VALUED.contains(&arg.as_str()) {
                    String::new()
                } else if is_known {
                    let value = args.next().filter(|v| !v.starts_with('-') && !v.is_empty());
                    let help = format!("Example: {}", example(kind));
                    value
                        .ok_or_else(|| bad_word(arg, "Write a value after this flag", &help))?
                        .clone()
                } else {
                    let mut list = known.to_vec();
                    list.push("--dry-run");
                    let help = format!("kscript make {kind} takes {}", list.join(", "));
                    let mut e = bad_word(arg, "Unknown flag", &help);
                    e["flags"] = json!(list);
                    return Err(e);
                };
                if words.flags.insert(arg.clone(), value).is_some() {
                    return Err(bad_word(arg, "Write this flag once", example(kind)));
                }
            } else if words.name.is_none() {
                words.name = Some(arg.clone());
            } else {
                words.fields.push(arg.clone());
            }
        }
        Ok(words)
    }

    pub fn has(&self, flag: &str) -> bool {
        self.flags.contains_key(flag)
    }

    /// `--all`, or the flag itself.
    pub fn wants(&self, flag: &str) -> bool {
        self.has(flag) || self.has("--all")
    }

    pub fn value(&self, flag: &str) -> Option<&str> {
        self.flags.get(flag).map(String::as_str)
    }

    /// Refuses two flags that say different things.
    pub fn one_of(&self, flags: &[&str]) -> Result<()> {
        let given: Vec<_> = flags.iter().filter(|f| self.has(f)).copied().collect();
        if given.len() < 2 {
            return Ok(());
        }
        let text = format!("Use one of {}", flags.join(", "));
        let mut e = bad_word(given[1], "These flags contradict each other", &text);
        e["flags"] = json!(given);
        Err(e)
    }

    /// Asks for what is missing, only when a person sits at the terminal.
    pub fn ask(&mut self, human: bool) -> Result<()> {
        let person = human && attended();
        if self.name.is_none() {
            if !person {
                let help = format!("Example: {}", example(&self.kind));
                return Err(refused("Write a name after the type", &help));
            }
            let name = answer("Name: ")?.unwrap_or_default();
            names(&name)?;
            self.name = Some(name);
        }
        if !person || !self.fields.is_empty() || !self.flags.is_empty() {
            return Ok(());
        }
        self.ask_flags()?;
        if !takes_fields(&self.kind) || !self.flags.is_empty() {
            return Ok(());
        }
        println!("One field on each line, such as title:string. Press Enter when done.");
        while let Some(line) = answer("Field: ")? {
            self.fields.push(line.trim().to_owned());
            if let Err(e) = fields::parse_all(&self.kind, &self.fields) {
                self.fields.pop();
                println!("{}", terminal::clean(e["message"].as_str().unwrap_or("")));
                println!("{}", terminal::clean(e["help"].as_str().unwrap_or("")));
            }
        }
        Ok(())
    }
}

impl Words {
    /// Offers the flags of the kind, typed as on the command line.
    fn ask_flags(&mut self) -> Result<()> {
        let Some((_, known)) = FLAGS.iter().find(|(name, _)| *name == self.kind) else {
            return Ok(());
        };
        println!("Flags of this type: {}", known.join(", "));
        loop {
            let Some(line) = answer("Flags (Enter for none): ")? else {
                return Ok(());
            };
            let args: Vec<_> = line.split_whitespace().map(str::to_owned).collect();
            match Words::parse(&self.kind, &args) {
                Ok(typed) if typed.name.is_none() => {
                    self.flags = typed.flags;
                    self.dry |= typed.dry;
                    return Ok(());
                }
                Ok(_) => println!("Write flags, such as {}", known[0]),
                Err(e) => println!("{}", terminal::clean(e["message"].as_str().unwrap_or(""))),
            }
        }
    }
}

/// Whether a person reads the output and types the input.
pub(crate) fn attended() -> bool {
    env::var_os("CI").is_none() && std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// One line that is typed, or `None` for an empty one or the end.
pub(crate) fn answer(question: &str) -> Result<Option<String>> {
    print!("{question}");
    let failed = |_| refused("Cannot read the answer", "Write the fields in the command");
    std::io::stdout().flush().map_err(failed)?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).map_err(failed)?;
    let line = line.trim();
    Ok((!line.is_empty()).then(|| line.to_owned()))
}
