//! What `kscript shell` typed so far, loaded as one file that nobody wrote.
//! Its imports are those of any file in the current folder: from the project's
//! kscript.json, with the pins and rights that it gives.
use super::*;

/// The entry that stands for the typed lines. It is never read or written.
pub(crate) const FILE: &str = ".shell.kscript";

/// The code of `kscript -r`, which stands for the entry of this run.
static CODE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// `-r CODE` and `run -r CODE` become a run of the file that nobody wrote. The
/// words after the code are those of the program.
pub(crate) fn from_command_line(mut args: Vec<String>) -> Vec<String> {
    let at = usize::from(args.first().is_some_and(|first| first == "run"));
    // An option is not code, so that `-r --json` says how to write it.
    let code = args.get(at + 1).filter(|code| !code.starts_with("--"));
    if args.get(at).is_none_or(|flag| flag != "-r") || code.is_none() {
        return args;
    }
    let code = args.remove(at + 1);
    let _ = CODE.set(code);
    args.splice(..=at, ["run".to_owned(), FILE.to_owned()]);
    args
}

/// The modules of the code from the command line, when there is one.
pub(crate) fn command_line(path: &Path, dev: bool) -> Option<Result<Vec<Module>>> {
    let code = CODE.get().filter(|_| path == Path::new(FILE))?;
    if let Ok(mut typed) = crate::codes::TYPED.lock() {
        typed.clone_from(code);
    }
    Some(crate::syntax::parse(code).and_then(|stmts| Typed::open()?.load(code, stmts, dev)))
}

/// A file is read when a line imports it, and stays as it was then.
pub(super) type Texts = BTreeMap<PathBuf, Rc<str>>;

pub(super) fn read(
    path: &Path,
    known: &Texts,
    new: &mut Texts,
    budget: &mut u64,
) -> Result<String> {
    if let Some(text) = known.get(path).or_else(|| new.get(path)) {
        let left = budget.checked_sub(text.len() as u64);
        *budget =
            left.ok_or_else(|| error("KS_MODULE_LIMIT", "Module graph exceeds size limit"))?;
        return Ok(text.to_string());
    }
    let text = super::read(path, budget)?;
    new.insert(path.to_owned(), text.as_str().into());
    Ok(text)
}

pub(crate) struct Typed {
    app: Rc<Package>,
    library: Option<PathBuf>,
    omit: Labels,
    texts: Texts,
    packages: BTreeMap<String, Rc<Package>>,
    /// What the line that runs now read for the first time.
    new: (Texts, BTreeMap<String, Rc<Package>>),
}

impl Typed {
    pub(crate) fn open() -> Result<Self> {
        let dir = std::env::current_dir().and_then(|dir| dir.canonicalize());
        let dir = dir.map_err(|_| error("KS_INPUT", "Cannot read the project folder"))?;
        let entry = dir.join(FILE);
        let (app, library) = program_package(dir, entry)?;
        let omit = app.selection(false)?;
        Ok(Self {
            app: Rc::new(app),
            library,
            omit,
            texts: BTreeMap::new(),
            packages: BTreeMap::new(),
            new: Default::default(),
        })
    }

    pub(crate) fn entry(&self) -> &Path {
        &self.app.entry
    }

    pub(crate) fn load(&mut self, text: &str, stmts: Vec<Stmt>, dev: bool) -> Result<Vec<Module>> {
        if text.len() as u64 > MAX_BYTES {
            return Err(error("KS_MODULE_LIMIT", "Module exceeds size limit"));
        }
        let mut graph = Graph::new(&self.app, self.omit.clone(), dev, Some(stmts));
        graph.within(self.library.clone());
        graph.text = Some(text.to_owned());
        graph.packages.extend(self.packages.clone());
        graph.texts = Some((std::mem::take(&mut self.texts), BTreeMap::new()));
        let visited = graph.visit(&self.app, self.app.entry.clone(), 0);
        let (texts, new) = graph.texts.take().unwrap_or_default();
        self.texts = texts;
        visited?;
        graph.find_blocks()?;
        link_factories(&mut graph.modules)?;
        session_policy(&graph.modules)?;
        self.new = (new, graph.packages);
        let modules = graph.modules;
        locks::lock_auto(&modules, false).map_err(|mut e| {
            if e.get("help").is_some() {
                e["help"] = json!(
                    "Import the library from the main program of the project, review it with kscript lock, and start the shell again."
                );
            }
            e
        })?;
        Ok(modules)
    }

    /// The line ended well, so its files stay as they were read.
    pub(crate) fn keep(&mut self) {
        let (texts, packages) = std::mem::take(&mut self.new);
        self.texts.extend(texts);
        self.packages.extend(packages);
    }
}
