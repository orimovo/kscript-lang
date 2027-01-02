// Offline help must work even in a broken project and never start a tool.
use crate::json::json;
use crate::{COMMANDS, Result};
const OVERVIEW: &str = r#"
Usage
  kscript FILE.kscript [WORDS]       Run a script and print its output
  kscript FILE.kscript --help        Show the words a script takes
  kscript -r 'CODE' [WORDS]          Run code from the command line
  kscript COMMAND [OPTIONS]          Run a command
  kscript help COMMAND               Show options and examples

Start a project
  kscript make app demo
  cd demo
  kscript main.kscript

Installation
  update      Update this managed CLI in place

Development
  make        Create an application or a library
  run         Run a file with explicit permissions
  check       Check a file and its imports without running it
  build       Create a standalone executable
  bench       Measure execution time over nine runs

Libraries
  lib         Add, list or select libraries
  tree        Show imports and explain a dependency
  routes      List every route with its handler, guards and types
  lock        Record the checked dependency graph

Developer tools
  test        Run .test.kscript files
  fmt         Format files in place
  css         Compile .ks.css, .ks.scss and .ks.sass stylesheets
  ide         Install the VS Code extension
  lsp         Start the language server
  debug       Stop, step and look inside a running file
  mcp         Start the Model Context Protocol server

Inspect
  context     Show the CLI version, environment and linked tools
  describe    List language features or describe a program
  docs        Serve or export the offline guide and reference
  explain     Show functions, types and instruction counts
  complete    List completions at a UTF-8 byte offset
  bytecode    Show compiled instructions
  emit-rust   Print the generated Rust source

Options
  -h, --help       Show help
  -V, --version    Print the installed version
  --env NAME       Select prod, dev, local or ci
  --json           Request machine-readable output as the last option
"#;

const FOOTER: &str = "\nTry 'kscript help build' or 'kscript lib --help'.\n";

macro_rules! run_usage {
    () => {
        r#"kscript run FILE [WORDS] [--gc-stats] [--timings] [--locked]
  kscript FILE.kscript [WORDS]
  kscript -r 'CODE' [WORDS]     Run code as a file of this folder would

Words for the script's main function
  VALUE, --NAME VALUE  Fill a parameter. 'kscript FILE --help' lists them
  --                   Every word after this is for the script

Named environments (developer CLI with kscript/run)
  kscript run [--env NAME] [--list | --plan]
  --step-exec ABSOLUTE_FILE   Grant a startup or shutdown program
  --docker ABSOLUTE_FILE      Grant Docker for pinned local services
  --pass-env KEY              Grant a declared variable by name

Permissions for host programs
  --read DIR           Allow reads below a directory, or known:downloads and the like
  --write DIR          Allow new files below a directory
  --edit DIR           Also allow replacing, moving and deleting there
                       Write NAME=DIR for a further folder, read as NAME:file
  --app-data           The program's own folders for settings, data and logs
  --read-computer      Allow os.temp, os.user and os.machine
  --exec [NAME=]FILE
                       Allow one program (up to 8 times)
  --read-env NAME      Allow reading one environment variable (repeatable)
  --service FILE       Grant a trusted service by absolute path, or 'local'
                       for a queue of this project while you develop
  --jobs now           Run each job where it is dispatched, without a service
  --connect IP:PORT    Allow an outbound connection
  --connect-host HOST  Fetch from HOST over https, up to 32 hosts
  --listen 127.0.0.1:PORT
  --listen-public IPV4:PORT
  --serve [--workers 1..32]

"#
    };
}

pub(crate) fn topic(name: &str) -> Result<&'static str> {
    Ok(match name {
        "help" => text!("kscript help [COMMAND]\n  kscript COMMAND --help"),
        "update" => {
            text!(
                r#"kscript update            The newest release above the one in use
  kscript update --rc       Join the newest release candidate
  kscript update --stable   The newest final release, up or down
  kscript update X          Exactly this release, such as 0.18.0
  kscript update --check    Only ask. Status 1 when there is one, 0 when not,
                            2 when it could not ask
  kscript update --force    Install the one in use again when none is newer

The developer profile then takes the newest signed libraries into the shared
store, when they were tested with this release.

A release is checked and installed in the same directory and profile. An older
one is kept beside the installed one. A candidate ends with its final release."#
            )
        }
        #[cfg(all(feature = "host", feature = "ide"))]
        "version" => {
            r#"kscript version                    Which KScript runs here, and what chose it
  kscript version list               The versions on this computer
  kscript version install [X]        Keep a version, or the one asked for here
  kscript version use X|latest       Choose the version of this computer
  kscript version pin X|0.66|latest  Write the version into kscript.json
  kscript version unpin              Take it out again
  kscript version remove X           Delete a kept version

X is a release such as 0.18.0, or a series such as 0.18, its newest release.
KSCRIPT_USE=X runs one command with a version. A version that a project asks
for is never downloaded by itself: in CI write --install-version in front.
For changes from outside, set KSCRIPT_USE: the change could choose otherwise.
A project cannot choose releases older than this command; you can.

Example
  kscript --install-version test"#
        }
        #[cfg(not(feature = "host"))]
        "run" => concat!(
            run_usage!(),
            "  --memory SIZE        Stay inside this much memory, such as 64MB or 2GB\n",
            "  --steps N            Stop after N steps. Without this there is no limit\n\n",
            "Example\n  kscript run main.kscript --gc-stats"
        ),
        #[cfg(feature = "host")]
        "run" => concat!(
            run_usage!(),
            r#"Stop a run that takes too long (not with --serve or a listener)
  --deadline SECONDS   Stop the whole run after this many seconds
  --steps N            Stop it after N steps. Without this there is no limit

Memory
  --memory SIZE        Stay inside this much, such as 64MB or 2GB. The default
                       is what the container leaves, or 512MB without one

What kscript/log writes, on standard error
  --log-level LEVEL    debug, info, warn or error. The default is info
  --log-format FORMAT  text or json. The default is text at a terminal
  --log-file FILE      Add the lines to this file, as JSON, not standard error

"#,
            "Example\n  kscript run main.kscript --gc-stats"
        ),
        #[cfg(feature = "host")]
        "serve" => {
            r#"kscript serve [FILE] [OPTIONS] [--env NAME] [--locked]

Serve the project entry or a .kscript file that calls http.receive().
The default URL is http://127.0.0.1:8000/ and no certificate is required.

  --https                    HTTPS with a development certificate
  --tls-cert FILE            HTTPS with your certificate, with --tls-key FILE
                             A key's password: KSCRIPT_TLS_KEY_PASSWORD, shell or .env
  --redirect-http PORT       With HTTPS, send plain requests on PORT there
  --port PORT                Choose a loopback port (0 for an available port)
  --migrate                  Run the migrations that wait before listening, with
                             --service FILE. Or set KSCRIPT_SERVE_MIGRATE=1
  --with-docs                Also serve kscript docs, at --docs-port (4180)
  --listen 127.0.0.1:PORT    Specify the loopback address and port
  --listen-public ADDR:PORT  Expose plain HTTP on an IPv4 or [IPv6] address or NAME:PORT
  --workers 1..32            Set the number of workers (default 1)
  --memory SIZE              Stay inside this much memory, such as 64MB or 2GB
  --public DIR               Let http.serveFile send static files below DIR
  --socket-idle SECONDS      Close sockets silent this long (1..3600, default 300)
  --socket-head SECONDS      Time for a request head (1..5, default 5)
  --socket-per-ip N          Connections and sockets per address (1..256, default 16, 256 on loopback)
  --log-level LEVEL          debug, info, warn or error (default info)
  --log-format FORMAT        text or json (default text at a terminal)
  --log-file FILE            Add log lines to this file, not standard error
  --trust-proxy WHO          Believe X-Forwarded-For of your proxy: 127.0.0.1, 10.0.0.0/8 or env:NAME
  --dev                      Reload on a save and say why an answer failed, also without a terminal
  --no-reload                Keep the version that started
  --open-browser             Open the address in your browser, in development
  --locked                   Require the matching dependency lock

Choose at most one listener option. --https or --tls-cert serve HTTPS from the
developer CLI. A TLS proxy in front stays the better choice for a public site.
File, process, service and outbound grants are explicit, as in 'kscript help run'.

Examples
  kscript serve --locked
  kscript serve web.kscript --read data --port 8080 --locked"#
        }
        "build" if cfg!(feature = "fast-build") => {
            r#"kscript build FILE (--out PATH | --session) [--fast | --native [--release]]
              [--target x86_64-unknown-linux-musl] [--no-places] [--locked]
  kscript build [FILE] --out PATH --target SYSTEM [--parts DIR] [--locked]
  kscript build [FILE] --app [--out DIR] [--target NAME,...] [--service PATH]
              [--parts DIR] [--locked]

  --out PATH   Write a new executable without replacing an existing file
  --session    Read one JSON request per line, e.g. {"out":"demo"}
  --fast       Use the bundled runtime (default)
  --native     Compile generated Rust with an external compiler and linker
  --release    With --out and --native: a smaller executable, slower to build
  --no-places  Leave out file and function names: a stop names numbers only
  --locked     Verify the dependency lock before each build

Desktop apps, for a script with windows
  --app        Make something a person opens with a double click, with the name,
               the icon and the rights under app in kscript.json
  --out DIR    Where it goes (default dist, beside kscript.json). Several
               systems get a folder each
  --target     macos-arm64, macos-x64, windows-x64, windows-arm64, linux-x64
               or linux-arm64. The default is this system
  --service    kscript-services, for an app with that right
  --parts DIR  A folder with the programs of a release, instead of the network

Examples
  kscript build main.kscript --out demo
  kscript build --app
  kscript build --app --target macos-arm64,windows-x64"#
        }
        "build" => {
            text!(
                "kscript build FILE (--out PATH [--native --release] | --session) [--locked]\n\nThis minimal CLI uses rustc. Install the developer CLI for bundled builds."
            )
        }
        "lib" => {
            text!(
                r#"kscript lib list [--global]
  kscript lib add PACKAGE[@VERSION] [--allow RIGHT,...] [--global]
  kscript lib update [PACKAGE...] [--dry-run] [--anyway] [--offline]
  kscript lib update [PACKAGE...] --global [--dry-run]
  kscript lib remove PACKAGE...
  kscript lib why PACKAGE
  kscript lib repo add|remove URL [--global]
  kscript lib repo list [--global]
  kscript lib get [--global] [--omit=LABEL,...] [--locked] [--offline]
  kscript lib vendor [PACKAGE...]
  kscript lib vendor --undo [PACKAGE...]
  kscript lib vendor --undo --discard-changes PACKAGE...

  A package from git is URL[@VERSION], URL#NAME[@VERSION] for one of several
  in a repository, or owner/name[@VERSION] once its repository is listed with
  repo add. VERSION is a commit, a tag, 1.2.0, a series such as 1 or 1.2, or
  latest, which is the default. It comes with what it needs, or not at all. The
  line keeps the address, commit and digest, and the package gets no right.
  Besides github.com, only a server in the command or in your list of
  repo add --global is contacted. A project's own list does not allow one. An
  address that you add from is put in your list, which lib add says

  list, ls  Show project libraries or global tools without changing selection
  add       Add a package from the installed catalogue or a local directory,
            with the packages it needs. Lists the rights they need and gives
            none but those after --allow: service, listen, write, edit
  update    Move libraries up to the newest signed list, which it fetches. With
            --offline or no network, to the newest list this computer has.
            Each line keeps its form. Changes nothing when the main program
            would not compile, except with --anyway. Gives no rights. With
            --global it moves your user-wide tools to the versions of this
            KScript release and leaves the project alone
  remove    Take packages out of the project with their permissions
  why       Show which libraries need a package and which offer it as a member
  get       Save the selection for the current manifest. Downloads every
            library of a line without "path" that this computer lacks, of
            the tests too. --locked changes no file, --offline forbids the
            network, as on run, check, build and test
  vendor    Keep libraries of lines without "path" in libraries/, to commit
            them. --undo moves one back when the publisher has exactly its
            files, and leaves a changed copy unless --discard-changes

Examples
  kscript lib add kscript/html
  kscript lib add kscript/worker --allow service
  kscript lib add https://github.com/acme/slugs@1.2
  kscript lib repo add https://example.com/acme/tools
  kscript lib update --dry-run
  kscript lib update --global
  kscript lib list --global
  kscript lib get --omit=dev,local,ci"#
            )
        }
        #[cfg(feature = "ide")]
        "chrome" => {
            "kscript chrome extension\n\nDownload and verify the KScript Chrome extension. Open chrome://extensions, enable Developer mode and choose Load unpacked with the printed directory."
        }
        "ide" => {
            text!(
                r#"kscript ide install [--editor NAME] [--vsix FILE]
kscript ide list
kscript ide uninstall [--editor NAME]
kscript ide config nvim|helix|sublime|emacs

Install, list or remove the KScript extension of VS Code, Cursor, VSCodium or
Windsurf. NAME is vscode, cursor, vscodium or windsurf; without it the first
one found is used. The extension starts the installed language server and debug
adapter. config prints the settings of another editor: where they go and what
to write there.

Setup
  kscript lib add kscript/ide
  kscript ide install

Set KSCRIPT_CODE to the absolute launcher path of another editor if needed."#
            )
        }
        #[cfg(feature = "host")]
        "agents" => {
            r#"kscript agents [DIR] [--print | --check] [--env dev|local|ci]
kscript agents [DIR] --watch

Generate the managed section of AGENTS.md and offline project and language
references in .kscript/agents from the application entry and its imports.

  --print    Print the generated section without writing files
  --check    Report missing or stale files without writing (exit 1 on drift)
  --watch    Write them again after each saved .kscript file or kscript.json. It
             does not follow the files that kscript.json lists for agents"#
        }
        #[cfg(all(feature = "host", feature = "ide"))]
        "schedule" => {
            r#"kscript schedule [WORDS] [OPTIONS]

Run the scheduled tasks of schedule.kscript, beside kscript.json.
'kscript make schedule' writes a first one. Ctrl-C ends it.

  (no words)   Keep running and do what is due
  once         Do what is due and end, for cron or a systemd timer
  list         Show each task and when it is next
  run NAME     Do one task now

The options are those of 'kscript help run'. A queue needs --service FILE,
or --service local while you develop.

Example
  kscript schedule --service /srv/app/kscript-services"#
        }
        #[cfg(all(feature = "host", feature = "ide"))]
        "shell" => {
            r#"kscript shell [OPTIONS]

Type a line and see its value. Later lines see the imports, functions, types
and variables of earlier ones. A line that fails changes no variable.
End with exit or Ctrl-D.

It has no rights except those that you give here, and no line can add one:
  --read DIR, --write DIR, --edit DIR, --read-env NAME, --connect IP:PORT,
  --service FILE, --exec FILE. 'kscript help run' explains them.
  --memory SIZE, --deadline SECONDS and --steps N set the limits.

Lines can also come from a pipe. The exit code is then 1 if one failed.

Examples
  kscript shell --read .
  echo '1 + 1' | kscript shell"#
        }
        #[cfg(all(feature = "host", feature = "ide"))]
        "worker" => {
            r#"kscript worker [WORDS] [OPTIONS]
  kscript build worker --out FILE [--locked]

Run the jobs of the project's queues: every job of a file that the main
program imports. Ctrl-C lets the running job finish. Press it again to stop now.
A change to a file of the project is taken up between two jobs. A job with
`timeout:` is stopped when its time is over, which counts as a try.

  (no words)     Keep running and wait for jobs
  once           Do the jobs that are ready and end
  list           Show the queues and their jobs
  --queue A,B    Only these queues, the first one first
  --workers N    Work on up to N jobs at once (1..16, default 1)
  --max-time N   End after N seconds, between two jobs
  --json         One JSON line for each job

The other options are those of 'kscript help run'. A handler has the rights
that you give here. Build the worker to run it in production.

Example
  kscript worker --service local --read covers"#
        }
        #[cfg(feature = "host")]
        "make" => {
            r#"kscript make [--list]
  kscript make TYPE NAME[,NAME...] [--dry-run]
  kscript make TYPE NAME name:type... [--dry-run]
  kscript make model NAME name:type... [--all|--migration|--policy|--controller|--seeder|--component]
  kscript make enum NAME --values VALUE,VALUE...
  kscript make type NAME --sample FILE
  kscript make module|extension|controller NAME --functions NAME,NAME...
  kscript make error NAME name:type... [--status 400-599]
  kscript make controller|policy|seeder|component NAME --model MODEL
  kscript make route PATH --to FILE.FUNCTION|--view VIEW|--resource FILE
              [--method get] [--name NAME] [--api]
  kscript make templates [TYPE...] [--dry-run]
  kscript make app DIR [--web|--desktop|--issues|--defaults]
  kscript make component NAME --for window|terminal|document [--dry-run]
  kscript make app DIR --api|--fullstack [--database sqlite|postgres|mysql|mariadb|none]
              [--no-auth] [--cache] [--port N] [--docker] [--deploy TARGET] [--dry-run]
  kscript make docker [--dry-run] [--add]
  kscript make deploy [--to server|fly|kubernetes|systemd] [--dry-run] [--add]
  kscript make auth [--api] [--passkeys] [--dry-run] [--add]
  kscript make lib NAME DIR
  kscript help make TYPE
  --force writes over files that are there, --dir FOLDER puts a file elsewhere

Examples
  kscript make app shop --api
  kscript make app shop --fullstack --cache --deploy server
  kscript make component InvoiceCard --dry-run
  kscript make model Invoice,Customer
  kscript make model Book title:string pages:int --all
  kscript make type Address street:string "city?:string"
  kscript make enum Size --values small,medium,large
  kscript make type Repo --sample data/repo.json
  kscript make module Prices --functions subtotal,total
  kscript make route /books/:book/cover --to books.cover
  kscript make test Invoice
  kscript make route Ping --dry-run
  kscript make env Staging --dry-run
  kscript make schedule
  kscript make schedule --every 15m

A new API saves in SQLite. With only a directory, a terminal asks what to make.
Route files use kscript/routes with explicit listener delegation and a lock.
Use the generated .routes.kscript file as an entry or copy the GET into a routes block.
Environment files register a Docker plan with kscript/docker 0.2+.
Run kscript lib add kscript/docker before generating an environment.
With kscript/run installed, a name like Staging generates a named environment.
Hyphenated and reserved names keep the Docker block.
Review the image digest and inspect kscript deploy --env staging --plan.
Run it with --exec ABSOLUTE_FILE for each program and --pass-env NAME for each value.
auth writes the pages to sign up and sign in, adds the packages they import
and says which rights they get. --api adds tokens for programs, --passkeys
makes accounts without a password. Generators install a library and allow
what it needs only after a yes, or with --add."#
        }
        #[cfg(not(feature = "host"))]
        "make" => {
            text!("kscript make app DIR\n  kscript make lib NAME DIR\n\nChoose a new directory.")
        }
        #[cfg(feature = "testing")]
        "test" => {
            r#"kscript test [FILE|DIR...] [CHOICE...] [RIGHT...] [--locked] [--env dev|local|ci]

Run every test. Choices, before the rights
  --filter TEXT     The test of that name, or every one with TEXT in its name
                    or /// line
  --failed          Only what failed the last time it ran
  --changed         Only files that fail, or changed since their last whole run
  --watch           Run again after each saved file
  --parallel        One process for each file, as many as there are cores
  --set NAME        The paths, workers, timeout and data of test.sets.NAME in
                    kscript.json, in place of those of test
  --junit FILE      Also write a JUnit report for a build server

In a test file
  fn beforeEach()   Runs before every test. A test with one parameter gets
                    what it gives
  @cases(rows)      One test for each row that fn rows() gives
  @only             Run only the marked tests. Refused with --env ci or --locked
  test.skip("why")  Leave this test out, and count it

Rights, for every test of this run
  --read DIR        Read files in DIR
  --write DIR       Create files in DIR
  --edit DIR        Create and change files in DIR
  --read-env NAME   Read one variable. Repeat it for more
  --service FILE    Use the service program FILE, or 'local' for a fresh queue
  --exec [NAME=]FILE
                    Allow one program. Repeat it for more
  --listen 127.0.0.1:PORT
  --connect IP:PORT Allow one local or private connection
  --downloads       Let programs that a test starts download
  --jobs now        Run each job where it is dispatched, without a service
  --temp-data       With fresh data for each test, deleted afterwards. With
                    "data": "file" under test, for each test file
  --app-data        The program's own folders, fresh for each test
  --read-computer   Allow os.temp, os.user and os.machine
  --permit          Take the rights that tests.json beside kscript.json asks
                    for

A test reads the files of its own project, without the hidden ones. Nothing
else in a project gives a test a right without --permit. Examples get none.
--locked stops when the lock of the tests is missing or old. Write it with
kscript lock --tests, or by a run without --locked."#
        }
        #[cfg(not(feature = "testing"))]
        "test" => {
            text!(
                "kscript test [FILE|DIR] [--env dev|local|ci]\n\nDiscover and run .test.kscript files."
            )
        }
        "check" => {
            macro_rules! check {
                ($strict:literal) => {
                    concat!(
                        r#"kscript check FILE [--fix] [--warnings-as-errors] [--print-config] [--locked]
kscript check FILE --watch
kscript check DIR | FILE FILE...

List every mistake in a program and its imports without executing it. A folder,
or several files, checks each script, also one that nothing imports.

--fix                    Correct what is certain in the files of the project first
"#,
                        $strict
                    )
                };
            }
            if cfg!(feature = "lsp") {
                check!("--warnings-as-errors     End with exit code 1 when there is a warning")
            } else {
                check!(
                    "--warnings-as-errors     Needs the developer command, which looks for warnings"
                )
            }
        }
        "lock" => {
            text!(
                r#"kscript lock [FILE] [--env dev|local|ci|prod]
  kscript lock --tests

Write the lock beside kscript.json: the versions and digests of the packages
that are loaded. A run without --locked writes it too.

Without FILE     The main program
FILE             This program
--tests          The tests, in the development lock only"#
            )
        }
        "tree" => text!("kscript tree FILE [--why PACKAGE] [--locked]"),
        "routes" => {
            text!(
                "kscript routes [FILE] [--locked]\n\nList every route with its method, handler, name, guards and types."
            )
        }
        #[cfg(feature = "host")]
        "env" => {
            "kscript env [FILE] [--env NAME] [--read-env NAME]\n\nList the environments of the project, the one that runs and why, and where each\nsetting has its value from. A value from a .env file or the shell is never shown."
        }
        "css" if cfg!(feature = "testing") => {
            "kscript css [FILE|DIR]... [--out DIR] [--var name=value] [--watch]\nkscript css --components FILE [DIR]...\n\nFill the {$name} slots of .ks.css, .ks.scss and .ks.sass files and write the CSS.\n--components writes the ```css blocks of the views to one file. kscript serve runs\nboth for --public while you develop.\n\n--watch runs the command again after each saved .kscript, .ks.css, .ks.scss or\n.ks.sass file, or kscript.json. It does not follow the plain .css and .scss files\nthat one imports. It waits for a file that is not there yet."
        }
        "css" => {
            "kscript css [FILE|DIR]... [--out DIR] [--var name=value]\nkscript css --components FILE [DIR]...\n\nFill the {$name} slots of .ks.css, .ks.scss and .ks.sass files and write the CSS.\n--components writes the ```css blocks of the views to one file. kscript serve runs\nboth for --public while you develop."
        }
        "fmt" => {
            text!(
                r#"kscript fmt [--check | --stdout] [FILE or FOLDER ...]

Format files in place, or the whole project without a path.

--check    Write nothing, list the untidy files and exit with 1
--stdout   Print one file and leave it as it is"#
            )
        }
        "debug" => {
            #[cfg(not(feature = "debug"))]
            {
                text!(
                    "kscript debug FILE [WORDS]\n\nRun a file and stop, step and look in the terminal. Needs the developer CLI."
                )
            }
            #[cfg(feature = "debug")]
            r#"kscript debug FILE [WORDS] [--break LINE]... [RIGHTS]
  kscript debug --env dev [RIGHTS]

With a file, run it and stop at its first statement, or at each --break 12 or
--break lib/a.kscript:3. Then type what to do:

break 12          Stop at line 12. Also: break lib/a.kscript:3, break 12 if n > 5
continue          Go on to the next stop
step, next, out   Go to the next statement: into a function, over it, out of it
print total       Show a value, or what comes of an expression
names, where      Show the names here, or the calls that led here
list              Show the lines around this one
help, quit

Without a file, serve the debug adapter protocol for an editor. A launch
request cannot give a right. Name each one here, as for kscript run:

--read, --write, --edit DIR    Files below DIR
--app-data                     The program's own folders
--read-computer                The computer's temporary folder and names
--read-env NAME                An environment variable
--connect HOST:PORT            One address
--service, --exec PROGRAM      One program, by its absolute path
--listen 127.0.0.1:PORT        Web requests from this computer"#
        }
        "lsp" => {
            text!(
                "kscript lsp [--workspace DIR]... --env dev\n\nServe editor requests over stdio. Each of up to 8 --workspace folders lets it read the scripts under DIR."
            )
        }
        #[cfg(feature = "mcp")]
        "mcp" => {
            r#"kscript mcp [--dir DIR] [--http [--port N]] --env local

Serve assistants: search and read the docs, look names up, and check, format or run code.

Options
  --dir DIR   The project folder. Default: this folder
  --http      Serve http://127.0.0.1:4181/mcp instead of standard input and
              output. It prints the token that a client must send
  --port N    Another port"#
        }
        #[cfg(not(feature = "mcp"))]
        "mcp" => {
            text!(
                "kscript mcp --env local\n\nServe the language catalogue over standard input and output."
            )
        }
        "context" => {
            text!("kscript context [--env NAME]\n\nInspect available commands and tool libraries.")
        }
        #[cfg(feature = "docs")]
        "describe" => {
            "kscript describe [FILE | kscript/NAME]\n\nOmit FILE for the language catalogue. Name an installed library for its exports."
        }
        #[cfg(not(feature = "docs"))]
        "describe" => text!("kscript describe [FILE]\n\nOmit FILE for the language catalogue."),
        #[cfg(feature = "docs")]
        "docs" => {
            r#"kscript docs [--port N]
  kscript docs --export DIR [--config FILE] [--published] [--hide LIST]
                            [--versions URL] [--stylesheet URL]
  kscript docs --quickstart
  kscript docs --print [chapter | kscript/NAME]
  kscript docs --search WORDS
  kscript docs --project
  kscript docs --reference

Serve the offline guide, the reference and the installed library pages on
127.0.0.1. In a project, /project lists its routes, functions and types. The default port is 4180. Use --export for a static copy in a
new or empty directory, --quickstart for a compact guide, --print for one
page as text and --reference for the generated reference as JSON. Site
options come from --config or their own flags. Each LIST entry names a page,
a folder of pages, playground or edit-links."#
        }
        "explain" => {
            text!(
                "kscript explain FILE [--locked]\nkscript explain CODE\n\nWith a KS_ code, print its title, why and help from the offline registry."
            )
        }
        "complete" => {
            text!("kscript complete FILE BYTE_OFFSET\n\nUse a zero-based UTF-8 byte offset.")
        }
        "bench" => {
            text!(
                "kscript bench FILE [--locked]\n\nTime nine runs and verify that their outputs agree."
            )
        }
        "emit-rust" => text!("kscript emit-rust FILE [--locked]"),
        "bytecode" => text!("kscript bytecode FILE [--locked]"),
        _ => {
            return Err(crate::diagnostic(
                "KS_USAGE",
                text!("Unknown help topic. Run kscript --help to list commands."),
            ));
        }
    })
}

pub fn show(args: &[String], json_mode: bool) -> Result<bool> {
    let flag = |s: &str| matches!(s, "--help" | "-h");
    let name = match args {
        [] if !json_mode => None,
        [a] if a == "help" || flag(a) => None,
        #[cfg(feature = "ide")]
        [a] if a == "chrome" => Some("chrome"),
        #[cfg(feature = "ide")]
        [a, b] if a == "chrome" && flag(b) => Some("chrome"),
        [a] if a == "ide" => Some("ide"),
        #[cfg(feature = "host")]
        [a, b, c] if a == "help" && b == "make" => return kind_help(c, json_mode),
        #[cfg(feature = "host")]
        [a, b, c] if a == "make" && flag(c) && crate::make::help(b).is_some() => {
            return kind_help(b, json_mode);
        }
        [a, b] if a == "help" || flag(a) => Some(b.as_str()),
        [a, b] if flag(b) && (COMMANDS.contains(&a.as_str()) || a == "ide" || a == "fmt") => {
            Some(a.as_str())
        }
        [a, b, c] if a == "make" && matches!(b.as_str(), "app" | "lib") && flag(c) => Some("make"),
        [a, ..] if a == "help" => return Err(crate::usage()),
        _ => return Ok(false),
    };
    print_help(name, json_mode)
}

/// The help of one type of `kscript make`.
#[cfg(feature = "host")]
fn kind_help(kind: &str, json_mode: bool) -> Result<bool> {
    let text = crate::make::help(kind).ok_or_else(crate::usage)?;
    if json_mode {
        println!("{}", json!({"schemaVersion":1,"result":{"help":text}}));
    } else {
        println!("{text}");
    }
    Ok(true)
}

/// What a developer build says of a command beside its topic.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn developer(command: &str) -> &'static str {
    match command {
        "run" => DEVELOPER_RUN,
        "serve" => DEVELOPER_SERVE,
        "check" => DEVELOPER_CHECK,
        _ => "",
    }
}

#[cfg(all(feature = "host", feature = "ide"))]
const DEVELOPER_RUN: &str = r#"
While you develop
  --watch            Start the program again after each saved file
  --timings          Say how long loading, compiling and each function took
  --trace FILE.json  Write the same as a trace for Perfetto or speedscope
"#;
#[cfg(all(feature = "host", feature = "ide"))]
const DEVELOPER_SERVE: &str = r#"
While you develop
  --with-worker      Run 'kscript worker' beside the site, with its rights
  --with-scheduler   Run 'kscript schedule' beside the site, with its rights
"#;
#[cfg(all(feature = "host", feature = "ide"))]
const DEVELOPER_CHECK: &str = r#"
  --timings          Say how long loading and compiling took
"#;

#[cold]
fn print_help(name: Option<&str>, json_mode: bool) -> Result<bool> {
    let version = env!("CARGO_PKG_VERSION");
    let mut text = match name {
        None => format!("KScript {version}\n{OVERVIEW}"),
        Some(name) => format!(
            "KScript {version}   /   {name}\n\nUsage\n  {}\n",
            topic(name)?
        ),
    };
    #[cfg(all(feature = "host", feature = "ide"))]
    if let Some(name) = name {
        text += developer(name);
    }
    // Each command belongs to its section, never after the footer.
    #[cfg(feature = "host")]
    if name.is_none() {
        text = text
            .replace(
                "  run         Run a file with explicit permissions\n",
                "  run         Run a file with explicit permissions\n  serve       Serve an HTTP application on loopback by default\n  env         Show the environments and where each setting comes from\n",
            )
            .replace(
                "  mcp         Start the Model Context Protocol server\n",
                "  mcp         Start the Model Context Protocol server\n  agents      Generate or check offline project guides\n",
            );
    }
    #[cfg(feature = "ide")]
    if name.is_none() {
        text = text.replace("  fmt         Format files in place\n", "");
        let update = text!("  update      Update this managed CLI in place\n");
        let version = "  version     Keep several versions and switch between them\n";
        text = text.replace(update, &[update, version].concat());
        #[cfg(feature = "host")]
        {
            let serve = "  serve       Serve an HTTP application on loopback by default\n";
            let shell = "  shell       Type lines and see their values\n";
            text = text.replace(serve, &format!("{serve}{shell}"));
        }
        // These are listed as their packages declare them.
        text = without(&text, "ide");
        for (command, _, entry) in crate::modules::commands::menu() {
            text = without(&text, command);
            if let Some(entry) = entry {
                // Whose words these are is said, as for library commands.
                let package = entry.package;
                let (summary, group) = match entry.listed {
                    Some((summary, group)) => (format!("{summary} ({package})"), group),
                    None => (package.to_owned(), "Developer tools"),
                };
                let at = text.find(&format!("\n{group}\n")).map(|at| at + 1);
                let end = at.and_then(|at| Some(at + text[at..].find("\n\n")? + 1));
                if let Some(end) = end {
                    text.insert_str(end, &format!("  {:<11} {summary}\n", entry.command));
                }
            }
        }
        let commands = crate::modules::commands::discovery();
        if !commands.is_empty() {
            text.push_str("\nLibrary commands (use the full name on a clash)\n");
            for item in commands {
                text.push_str(&format!(
                    "  {:<12} {} ({})\n",
                    item["command"].as_str().unwrap(),
                    item["package"].as_str().unwrap(),
                    item["scope"].as_str().unwrap()
                ));
            }
        }
    }
    #[cfg(all(feature = "host", feature = "ide"))]
    if name.is_none() {
        let programs = crate::modules::commands::programs();
        if !programs.is_empty() {
            text.push_str("\nThis project\n");
        }
        for (command, library) in programs {
            text.push_str(&format!("  {command:<12} {library}\n"));
        }
    }
    #[cfg(feature = "ide")]
    if let Some(name) = name {
        for (command, package, entry) in crate::modules::commands::menu() {
            if command == name && entry.is_none() {
                text.push_str(&format!(
                    "\nNeeds {package}. Add it: kscript lib add {package}\n"
                ));
            }
        }
    }
    if name.is_none() && !cfg!(feature = "ide") {
        text.push_str(text!(
            "\nDeveloper tools require the developer installation.\n"
        ));
    }
    if name.is_none() {
        text.push_str(FOOTER);
    }
    if json_mode {
        println!(
            "{}",
            json!({"schemaVersion":1,"result":{"version":version,"commands":listed(),"topic":name,"help":text}})
        );
    } else {
        print!("{text}");
    }
    Ok(true)
}

/// The commands that can be used here: without those whose package is not.
pub(crate) fn listed() -> Vec<&'static str> {
    #[allow(unused_mut)]
    let mut commands = COMMANDS.to_vec();
    #[cfg(feature = "ide")]
    for (command, _, entry) in crate::modules::commands::menu() {
        if entry.is_none() {
            commands.retain(|name| *name != command);
        }
    }
    commands
}

/// The menu without the line of one command.
#[cfg(feature = "ide")]
fn without(text: &str, command: &str) -> String {
    let start = format!("  {command} ");
    let kept = text.split_inclusive('\n');
    kept.filter(|line| !line.starts_with(&start)).collect()
}

/// Command names with their one-line summaries, read from the overview.
#[cfg(feature = "docs")]
pub(crate) fn summaries() -> Vec<(&'static str, &'static str)> {
    OVERVIEW
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("  ")?;
            let (name, summary) = rest.split_once("  ")?;
            let summary = summary.trim();
            (!name.contains(' ') && !name.starts_with('-') && !summary.is_empty())
                .then_some((name, summary))
        })
        .collect()
}
