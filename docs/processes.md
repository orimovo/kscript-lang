# Processes and services

[Plan](../README.md) · [Security](security.md) · [Packages](packages.md)

The rules for what runs as its own process or serves a connection. [Security](security.md) has the rules for files, values and limits.

## Command and process grants

[Managed site launches](packages.md#steps-reloads-and-local-services) use the reviewed environment lock. Automatic steps require an absolute executable grant for every program and explicit variable grants. Programs run in the project directory with separate arguments. Granting a shell, interpreter or executable that loads project files can allow arbitrary code. Review the project and grant only trusted executables. The host permits up to 64 startup and 64 shutdown steps and 32 services. Its existing process limit of 64 arguments and 16 KiB applies to the constructed command including Docker options.

The Docker grant permits starting digest-pinned images on the local daemon. Treat it as privileged. Ports bind to loopback. Container variables travel through standard input and may be visible to anyone with access to Docker. The CLI discards step output and accepts only a full hexadecimal container ID before probing or stopping it. Review command and application locks separately. Reload retains the last compiled program on failure, so stop the listener before revoking authority.

Discovery reads literal names from top-level blocks in the declared input file and its sibling directory. It rejects symlinks, duplicate names and indirect provider aliases. `--list` reads declarations without running a plan. Review every input before `--lock`. A registration lock records all targets, module content hashes, manifests and imports. Adding, editing or removing a sibling invalidates the lock. A plan may be previewed before locking. Execution requires a matching lock.

Plans run in a step-limited VM without host operations. The host-enabled CLI also checks a five-second deadline during VM execution. Only a direct, pinned and selected command provider can consume a typed block or project export. The host treats the provider result as data. Review projects and providers before authorising a process. Grants never make a third-party executable safe to run.

```mermaid
flowchart TD
    A["Selected typed block or project export"] --> B["Selected library builds a plan"]
    B --> C["Review JSON arguments, input and variable names"]
    C --> D{"Explicit execution grant?"}
    D -- No --> E["Return plan without launching a child"]
    D -- Yes --> F["Check graph lock, executable path and variable grants"]
    F --> G["Spawn trusted program with separate arguments and bounded streams"]
```

`--exec` grants one executable, [named by its path or found on PATH](#naming-a-program), and a script can have up to eight, [each with a name](#programs-of-a-script). The program can act with the operating system rights of the caller, including access to any Docker daemon available to it. Command arguments and standard input may themselves describe powerful actions. Run only trusted projects and review all dependencies, the editable entry file, and the chosen program. Keep paths stationary. Use a separate account or isolated worker with limited credentials. Do not grant a shell to untrusted scripts.

The [process adapter](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-process/src/index.kscript) accepts separate strings, gives the child only the variables and the input that the script writes down, and caps each UTF-8 stream at 1 MiB. Its [time limit](#process-time-limit) is five seconds unless the call sets another. Project command execution uses a five-minute deadline, passes the planned input over stdin and grants only explicitly named required variables. A plan may hold [several steps](packages.md#plans-with-several-steps), each at most fifteen minutes. `--exec` is then given once for each program, and a missing or unused grant stops the plan before any step. A granted program may run in several steps, with any arguments the locked plan gives it. The only output that a later step sees is one `sha256:` digest. Child streams are withheld from CLI results. The child and any tools it calls may still log or persist secrets. A timeout attempts to stop the direct child. Descendants and external changes may survive. On Windows, inherited handles can keep a caller’s capture pipe open after the CLI exits. Use process exit to measure the deadline and redirect output to files when testing that case.

### The assistant server

`kscript mcp` answers an assistant that may repeat text from anywhere. [What it can do](mcp.md#what-code-may-do) is fixed in the host.

| Threat | Answer |
| --- | --- |
| The library or a message asks for more | The host knows seven asks. Any other is refused |
| Code from the assistant reads files or connects | It runs in a process of its own without any grant, delegation or variable, in an empty folder |
| A check starts something | Checks and formatting never run code. A `file` stays below the project folder and is no link |
| `file` is used to find out what exists | Every refused name gets the same code, and no path is in the answer |
| A web page calls the HTTP server | Loopback only, a new token at each start, an exact `Host`, no `Origin`, no bare line feed in a header and only `application/json` |
| A batch keeps the server busy | Nothing starts later than 15 seconds after its message came |
| A refused run makes the assistant open the project | The answer names the missing right, and not how to add it to `kscript.json` |
| `.mcp.json` of a user is broken | Only the `kscript` entry is added. A link or other JSON is left alone |

Other programs of the same user can read the token from the terminal, as they can read the project itself. It is in no argument, variable or file.

The token is 256 bits. On Linux and macOS it comes from `/dev/urandom`. On Windows it is the SHA-256 of eight SipHash results under four keys of 128 bits, one for each new thread, which the Rust standard library takes from `ProcessPrng` of the system. Rust documents those keys as random, not as fit for secrets. They are, in the pinned toolchain. Read `hashmap_random_keys` again when the toolchain changes, or take the `getrandom` crate.

### Programs of a script

⚠️ Needs a KScript newer than 0.16.0 and `kscript/process` 0.2.0.

`kscript changes.kscript --read . --exec git=/usr/bin/git --exec /opt/tools/report` grants two programs, `git` and `report`. [How a script calls them](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-process/README.md#several-programs).

#### Naming a program

Decided 29 December 2026 by the owner. `--exec git`, `--exec py=python3` and `--exec /usr/bin/python3` all work. A name alone is looked up in the folders of `PATH` that are absolute and not the current one. Links are followed once, as the run starts, and the real file is what runs. When `PATH` or a link chose it, the run says so: `--exec py runs /usr/bin/python3.12`. A file that you name by its full path, with no link in it, is run without a line. A refusal says why on the line before `KS_GRANT`. `--step-exec`, `--service` and `tests.json` still take an absolute path.

⚠️ No longer guaranteed: that the person wrote out the file that runs. `PATH`, and whoever can change a folder in it or a link on the way, now choose it. A program that does different things by the name it is started with, such as `busybox` or a `rustup` proxy, is started by its real name. Give the absolute path in scripts and in CI. Tests: `process::tests::a_name_is_found_on_path_and_a_link_is_followed_once`.

| Rule | Detail |
| --- | --- |
| Names | `NAME=` takes lower-case letters, digits, `-`, `_` and `.`. Without it the name is that of the file, without `.exe`. The same name twice, or a ninth program, is `KS_GRANT` at the start |
| Which one | `program:` can be left out when there is one. Otherwise a missing or unknown name is `KS_PROGRAM`. Nothing is looked up in `PATH`, and no shell is involved |
| `folder:` | Below `--read`, or below `--write` or `--edit` when there is no `--read`, with the [checks of every name](security.md#changing-files). Without it the program starts beside its own file |
| `env:` | The child gets these variables and no others: at most 64, and 16 KiB together |
| `keep:` | Names of variables that go on from this process to the child. Each needs `--read-env NAME`, and the script never gets the value |
| Never set | Names that begin with `LD_`, `DYLD_`, `__XPC_` or `KSCRIPT_`, and `GCONV_PATH`, in any case: `KS_ARGUMENT` |
| `input:` | Text. With the variables and the other options it holds a little less than 1 MiB, the most of one value. A child that stops reading early is no failure |
| `show: true` | The child writes to the streams of this process, and the result holds no text. Where they are not the script's own (a debugger, a service, a result as JSON) the text is kept and printed at the end |
| Packages | Only the application calls `kscript/process`. A package with the right `exec` calls `hostProcess(args)` or `hostProcess(args, timeout)`, so it needs that there is one program, and gets no folder, variable or input |

⚠️ What a grant does not hold:

- The child has the rights of your user. `--read`, `--edit` and the other flags do not hold it back, and its arguments, variables and folder can make a harmless program run another one. `git` in a folder that somebody else filled is such a case.
- Arguments can be read by other programs of the computer. A password belongs in `env:`, `keep:` or `input:`. No error or log names one.
- With `show` the child can write control characters to the terminal.

Tests: [host rules](../src/process/tests.rs), [process_run.py](https://github.com/orimovo/kscript-libraries/blob/main/tests/process_run.py).

### Process time limit

A program started by `p.run` is stopped after five seconds. Set `timeout:` to change that, from `1ms` to `15m`.

```kscript
import "kscript/process" as p

let built = p.run(args: ["build"], timeout: 2m)
```

| Case | Result |
| --- | --- |
| `timeout:` passes first | `KS_PROCESS_TIMEOUT`. Raise `timeout:` |
| A request deadline or `--deadline` passes first | `KS_TIMEOUT`. A longer `timeout:` does not help |
| `timeout:` under `1ms` or over `15m` | `KS_VALUE_LIMIT` |

No grant changes: `--exec` still decides what runs, and `timeout:` only how long. The parameter needs the `kscript/process` release that has it, and a compiler newer than 0.13.0.

### Programs started at the same moment

| System | How a program is kept from the pipes of another |
| --- | --- |
| Linux | Each pipe is private from the moment it is made (`pipe2`) |
| macOS | It cannot do that, so programs and providers start one after another, and `serve` takes no connection while one starts. Each start took 16 ms at most, also when macOS then checked a new program for seconds. No start waits for a program to end |
| Windows | The standard library starts one program after another (read in Rust 1.100.1, not tested) |

A program with the pipe of another would keep the caller of that one waiting until its deadline, and one with a client's connection would keep that client waiting after the host closed it. Check: `cargo test --locked --features host --bin kscript process::tests`, on macOS and Linux.

On the first run of a newly built program, Windows can take longer than usual to start it, probably because of an antivirus scan (not measured). Check: `cargo test --locked --all-features --test it -- process_timeout:: process::`.

`--connect` grants a single numeric loopback or private TCP endpoint. The [network](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-net/src/index.kscript) adapter and `kscript/redis` 0.1 share that grant. It grants access to the endpoint as a whole. Neither implements TLS. Use only trusted isolated endpoints. `kscript/redis` 0.1 requires unauthenticated RESP2, QUIT and the default database. Since 0.2.0 [`kscript/redis`](redis.md) uses `--service` in its place, with a password and TLS. Never assume a timed-out write was rolled back.

## Optional service processes

The host feature adds `--service ABSOLUTE_FILE` for a trusted, separately installed provider. Ordinary KScript packages cannot invoke the primitive. The compiler checks the reviewed `kscript/service` adapter. In the root application manifest, mark each trusted wrapper and each intermediate library that needs to call it with `"service": true` on its dependency record. Check the full graph and lock it before running. The application's own files are trusted. Neither installation nor a manifest alone starts a process, with one exception: the [window program](#a-librarys-own-program) of `kscript/desktop`.

```mermaid
flowchart LR
  App[Application] --> Auth[Explicitly trusted auth library]
  Auth --> Adapter[Reviewed service adapter]
  Adapter --> Grant{Service path granted?}
  Grant -->|no| Stop[Denied]
  Grant -->|yes| Worker[Private pipe to provider]
  Worker --> Config{Operation configured?}
  Config -->|no| Reject[Denied]
  Config -->|yes| DB[Session database]
```

A service grant covers **every enabled operation** in the provider. Enable only the operations the application needs. Every trusted wrapper can use those operations. The provider runs with the OS privileges of the invoking account. Keep its executable, private configuration and data outside application write grants and untrusted directories. Never point the grant at a program supplied by a project you have not reviewed. The process starts with no arguments and none of your variables, only `KSCRIPT_STDIN=frames`. It receives length-prefixed UTF-8 fields on a dedicated pipe, up to 8,192 fields and 1 MiB per frame. The last field may be bytes, marked in its length, and then the frame may have 64 KiB more. The host asks a provider for its `features` first and sends bytes, or asks for an answer in parts, only if it lists `bytes` and `stream`. A feature that starts with `say:` is a line for the operator: when a site starts with `--serve`, the host prints it, such as `Service  passwordMinimum is 8. The default is 15.` At most 8 lines of 200 printable ASCII characters. The site serves while the host waits, and stopping the site does not wait for it. A provider that gives no answer gets one warning line with its file name, as silence would look like no lowered setting. What a provider prints by itself is still never shown. The host starts at most one provider per active worker, up to 32 per process. A site that starts runs one more, only once, to ask for those lines, and ends it when it has answered, after 30 seconds, or when the site stops. On Windows, and after a kill that cannot be caught, a provider that ignores the end of its input can stay. A program that a provider leaves behind on its pipe counts until it ends. Size the pool for its database connections and password hashing memory.

A protocol failure or timeout discards the channel without replaying a request. A write may already have committed. Check its outcome before retrying. Use a supervisor or container to bound OS resources and to clean up descendants. Service permissions are independent of file, network and process grants. The provider has its own policy for external resources.

### Fetching from a few hosts

`kscript changes.kscript --connect-host api.example.com` lets [`kscript/client`](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-client) ask that host over HTTPS, without `--service` and without settings. Repeat it for up to 32 hosts, each a name or `name:port`. The package still needs `"service": true` in `kscript.json`.

Decided 29 December 2026 by the owner. `kscript` starts the `kscript-services` beside it, after checking that it is the one of its release, from `.kscript/connect-…` of the project, with settings that list these origins and nothing else: no database, store or queue. **The program that enforces the list is the provider**, not the host: it answers `denied` for another address, and it follows no redirect, so each hop that `client.get` follows is checked again (checked by hand with `catalog/1305.1`). A listed host is reached wherever its name resolves. It cannot stand beside `--service`, and `build` and `test` refuse it. Tests: `local_service::connect_host_starts_the_service_beside_kscript_for_those_hosts_only`.

⚠️ No longer guaranteed: that nothing is fetched unless a person names a service program. A flag with a host name now starts one. Anything that may call the client in that run reaches those hosts.

**Further databases.** A service grant does not open the provider's further [`databases`](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md#further-connections). The application lists each one that its program may reach, beside `kscript/sql`:

```json
{ "dependencies": { "kscript/sql": { "path": "libraries/sql", "service": true, "databases": ["reports"] } } }
```

| Rule | Kept by |
| --- | --- |
| Only the application writes the list, only on `kscript/sql` beside `"service": true`: 1 to 16 names | The manifest check |
| Each name is a right that `kscript.json` gives. `--locked` refuses a change of the list | The manifest and the lock |
| `sql.on("other")` written in the source | The compiler: `KS_GRANT` |
| A name that only the run knows, or a `sql.on` frame that a program or package sends itself | The host, before the provider gets anything: `KS_GRANT`. Also in a built program |
| A frame with a mark that only the host writes, from any service call | The host: `KS_GRANT`, and `KS_READ_ONLY` from `hostServiceRead`. Test: [host_marks.rs](../tests/host_marks.rs) |
| `orm Sale(database: "reports")` and `migration addSales(database: "reports")`: the name is written as text and listed | The compiler: `KS_CONST`, `KS_GRANT`. The host checks what the run sends all the same |
| A read of a further database, also in a `parallel` entry, is `sql.query` there and nothing else | The host admits no other operation as a read, and the provider runs it where writes are refused |
| A relation or reference between two databases | `kscript/orm`: `ModelError` |

⚠️ A model is data: a program that changes the `database` of a model value can point it at another listed database, never at an unlisted one.

⚠️ The list is for the whole program, not for one package: every package that may call the service reaches every listed database. ⚠️ `redisNamed` and `jobsNamed` need no list. Test: [named_databases.rs](../tests/named_databases.rs).

**Plain HTTP.** A provider asks another machine over TLS, and a server beside the program by name only where its settings turn `privateNetwork` on and the name leads to private addresses. An application can take both rules away for what it names, in the `kscript.json` of the project: `"allowPlainHttp": ["files", "http://search:7700"]`, up to 32 bucket names or exact origins, with no wildcard. ⚠️ For those, anything sent and received can be read and changed by anybody on the way, keys in headers included, and the address is not checked: a name may lead to any machine. `--locked` refuses a change of it, a package that declares it is refused, and the host says a warning for each entry when it starts the provider. No program and no environment variable of yours can set it. Buckets that share one origin share the permission: naming one of them lets the provider reach that origin without TLS. `kscript test --service` does not pass the list, so tests keep the strict rules. In a setup of `kscript/run` for Docker, Meilisearch and RustFS turn `privateNetwork` on, which also lets Redis and PostgreSQL be reached without TLS on that network.

**Shared state.** A connection has a fresh VM, so a cache, a lock or a rate limit needs state outside it. The `kscript/shared` package in kscript-libraries keeps it in the provider's `shared` store, under the same `--service` and `"service": true` grants. It adds no runtime primitive. The provider owns the clock. Lock leases expire, because a fatal limit skips `finally`, and a write fenced by a lease is refused once another holder could have it. Waits and database timeouts stay inside the request deadline. Full lock and limit tables refuse new keys. Keys and lease tokens are stored as digests, values as plain text. Every service-enabled library shares the key space. The [provider documentation](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md) owns the limits.

### A library's own program

`kscript/desktop` shows its windows with a program of its own. It runs beside `--service`, so a window and a database work in one application.

| Rule | How it is kept |
| --- | --- |
| Only `kscript/desktop` starts it, and only this program | The compiler has the list of packages and writes the program's name. `hostOwn` anywhere else is refused |
| It has to be the package that the application names | A copy that a library brings is a package like any other: no window, and no function of the application with its rights |
| It starts without a flag | The person ran a script that opens a window. Opening one gives the script no right |
| It is the program of the library release | The catalogue has its digest. The host checks the file at every start: `KS_CATALOG` |
| Production never downloads it | A missing program is `KS_WINDOW` when `--env`, `KSCRIPT_ENV` or the project's `.env` names `prod` or `production`. `--env` and `KSCRIPT_ENV` download it only with `dev`, `local` or `ci` |
| It learns little about the person | No arguments. On Linux what finds the screen (`DISPLAY`, `WAYLAND_DISPLAY`, `XAUTHORITY`, `XDG_RUNTIME_DIR`, the session bus), `HOME` and the language. On Windows the folders of the system and of the user. On macOS nothing. An ordinary provider still gets none of these |
| A web worker opens no window and guards no function | `KS_GRANT` for `hostOwn` and `hostGuard`, also in a built program with `--serve`. Each guard has its own steps, so a service could otherwise work without an end |

| Where the program comes from | Checked against |
| --- | --- |
| `--service desktop=/absolute/path` | Nothing: the person named it, as with any `--service` |
| `~/.kscript/programs/SHA256/` | The digest in the catalogue, at every start |
| The library release | The same, before it is kept |

⚠️ Not covered: somebody who can write to your home folder can change the file between the check and the start. They could change `kscript` itself as well.

⚠️ A project can point `kscript/desktop` at its own copy of the package. That copy gets a window and the functions the application gave it, and no other right.

**Handlers.** A button calls a function of the application, from inside the package. Such a function keeps the rights of the application.

| Function that `kscript/desktop` calls | Rights |
| --- | --- |
| Written in the application's own files | Those of the application: the flags of the run and the services it was given |
| Written in another package, without a host call | Needs none |
| Written in another package, with a host call | `KS_GRANT` until `kscript/desktop` has the same right in `kscript.json` |

A library of yours can get the same with `"handlers": true` in the application's manifest. `kscript tree --why` shows it. Without it the [older rule](language.md#function-values-and-callbacks) holds: a library that calls functions needs every right that any function value of the application uses.

A package without `handlers` cannot hand a function on to a package that has them (`KS_GRANT`), as it could be yours and would run there with your rights and that package's arguments. This covers a function, also inside a list, a typed map or a record, unless it is written at that call. Nor can it take a function of such a package as a value when a parameter of that function could hold a function (`KS_GRANT`): call it by name. ⚠️ A function hidden in `any` or in an untyped `map` still passes, and so does one that a package gives back when it is asked. Trust a package with `handlers` as you trust the code it is given.

**A packaged app.** `kscript build --app` puts the script's program and the window program together. The person opens the window program, and that starts the script. Nobody types a flag, so the rights come from the app.

| Question | Answer |
| --- | --- |
| Who grants | The maker, under `app.rights` in `kscript.json`. The person accepts it by opening the app |
| Where it is seen | The build prints each right. The app shows them under About, and with `--about` in a terminal |
| Does `app.rights` count for `kscript FILE`, `serve` or a plain build | Never. The host reads the key only as an object of at most the size of a manifest, and only in an application |
| What is granted without a word there | A window, and nothing else |
| What a file right can name | One folder: the app's own, or one of five of the person. Never a path. On Linux a named folder that is the home folder itself, as a disabled one is, counts as missing |
| Can words after the app's name add a right | No. They come after `--` and reach the script as words |
| What is checked at each opening | The SHA-256 of the script's program, of kscript-services and of its settings. Another one never starts |
| Can the script change its own rights | Not through `edit` or `write`: the app refuses to open from inside that folder. An app that may edit the whole home folder may start no program and no service |
| Where kscript-services stands | In the cache folder of the person, outside of `data`, with settings only they can read |
| `--service desktop=-` | The program that started this one is the window program. Only the runtime of a packaged app knows it, and only when its input carries frames. It gives no right |
| The parts for another system | The window program and the services by the signed catalogue. The runtime by the checksums of the KScript release with the version of the command, over HTTPS |

⚠️ The digests find a broken or half-changed app. They do not stop somebody who can write to the app: they can change `app.json` as well. Only a signature of the maker would, and there is none. On macOS the ad-hoc signature shows a change to `codesign`, and says nothing about who made the app.

⚠️ About and `--about` show what the app says of itself. An app is a program of its maker, so a dishonest maker can make it say less. `app.rights` limits the script, not the maker.

⚠️ The settings of a service are a file in the app. The build warns when they hold a password or the address of a database.

⚠️ The runtime of another system is not covered by a signature yet, as the [installers](install.md) are not either. Files from `--parts DIR` are not checked: the person who builds named them.

Checks: `an_app_speaks_to_the_program_that_opened_it` in the same tests, and `tests/app_program.py` in kscript-libraries, which builds an app, looks into it with the tools of the system, opens it and breaks it.

**Time.** A wait for a person has no limit, and each one gives the run its steps back, where it has a limit. `--deadline` still ends the run. After each wait, every call first makes sure that the program still runs, else `KS_SERVICE`, so a script whose window is gone does not go on working. This holds in a packaged app too, where the window program is the parent. A script that calls nothing is stopped by the window program when the person closes the window.

**Failures.** `hostGuard` gives the package the failure of a handler instead of ending the run. A step limit is such a failure. These still end the run: no memory left, `KS_TIMEOUT` and the loss of the window program.

Checks: `cargo test --locked --features host,fast-build --test it -- own_program`, for the command and both kinds of built program. An independent review was done on 25 December. The [scratch pad](../SCRATCHPAD.md) has what is left.

### A transaction that stays open

A library function marked by `atomic` of `kscript/sql` reads, decides and writes as one change. The host makes sure that nothing of it stays by accident.

| | |
| --- | --- |
| Who can begin one | A frame with the mark `held`. Only the host writes the mark, after it saw `sql.begin`, so it always knows that something is open |
| When the run or request ends | The host sends `done` and the provider rolls back what is open, whatever ended it |
| When the host is gone | The pipe closes, and the provider rolls back |
| While it is open | The provider refuses a mail, a job and every other service, because those cannot be undone |
| An older provider or host | `host_version`. Nothing begins |

### Reads in parallel blocks

A [`parallel` entry](language.md#parallel-blocks) may read through the host and do nothing else there. `hostServiceRead(fields)` takes the fields of `hostService` and needs the same delegation and `--service` grant.

| Boundary | Rule |
| --- | --- |
| Host operations in an entry | A fixed list in the [compiler](../src/compiler/parallel.rs): `hostRead`, `hostReadBytes`, `hostByteLength`, `hostServiceRead`, `hostRedisRead`. Any other, including one added later, is `KS_PARALLEL`, also when a called function reaches it. A function value is refused whatever it holds |
| Provider operations | A fixed list in the [host](../src/service.rs), matched exactly: `sql.query`, and `http.request` or `http.requestBytes` with `GET` or `HEAD`. Anything else is `KS_READ_ONLY` before the provider starts or receives a byte |
| The mark | `hostServiceRead` puts the field `read` before the operation and refuses a script that sends it. A provider that does not know the mark refuses the frame. ⚠️ The mark asks for a read, it proves nothing: `hostService` can send the same fields, so the provider must check the operation behind the mark itself |
| ⚠️ SQL text | The host does not parse it. A `SELECT` can write through a function, so the provider must run a marked query where the database itself refuses writes, such as a read-only transaction |
| ⚠️ HTTP | `GET` is a read by convention. A remote service that changes state on `GET` still does |
| Experimental executor | A block that can reach the host is never joined by `parallel-exec`, so a discarded attempt cannot repeat a read. Its reads are [started early](#reading-ahead) instead |
| Kept results | An entry cannot use an add-on's `slot`. A [kept function](security.md#kept-results) may read in a block of its own, and what it read is then as old as the kept value |
| Production profile | No host operation exists, so neither does this one |

The provider half is in [kscript-libraries#110](https://github.com/orimovo/kscript-libraries/pull/110) (`kscript-services` 0.1.0-rc.15). An older provider answers `ok: false`. Regression: [`tests/parallel_reads.rs`](../tests/parallel_reads.rs).

### Reading ahead

A block with two or more entries that can read outside the process starts those reads together ([executor](../src/ahead.rs)). This holds for `kscript run`, `serve` and both standalone builds. The calling thread still evaluates every entry in order, so values, the first failure, its position and the steps spent are its own. Helper threads run later entries only to reach their reads. What they compute is dropped.

| Boundary | Rule |
| --- | --- |
| Once | Each read is claimed by one thread and never sent again, also after a failure. A finished read answers only the same operation with the same arguments |
| Grants | A helper holds the caller's read folder, Redis address and provider path until it has stopped work on the block. It can call `hostRead`, `hostReadBytes`, `hostServiceRead`, `hostRedisRead` and `hostByteLength`. Anything else is `KS_GRANT`, even if the compiler were to admit it |
| Threads | Three helpers for the process, shared by all workers. With none free, the caller reads in order |
| Work | The first 16 entries. In each, a helper spends at most 100,000 steps and never more than the caller had left when the block began |
| Memory | Values copied to the helpers of a block: 10,000 and 256 KiB. More is read in order. Replies waiting for their caller: 16 MiB for each block |
| Provider processes | A helper has its own, kept for the next block. All count towards the limit of 32, and helpers leave one place for each worker. One that does not start is not an answer: the caller asks its own. They are ended with the run |
| Deadlines | The request's and the run's apply to helpers. ⚠️ Outside a request each read has 5 s from when it is sent. A server that answers one read at a time can therefore time out in a block where separate reads would not |
| Stopping | At the end of the block, on a failure, when a handler outside it catches one, and at the end of the request. A failure can wait up to 750 ms for that, longer than a provider has to acknowledge a cancel. A helper stuck past it, such as in a connection attempt, keeps its thread until its own deadline. A helper stopped after it connects and before it writes sends nothing: the server sees an empty connection |
| ⚠️ More is sent | A later entry's reads can go out although an earlier entry fails. Reads only, but an HTTP `GET` that changes something still does |
| ⚠️ Another provider process | State held only in the caller's provider process is not visible to a helper's. Committed database rows are. PostgreSQL sees up to three more connections |
| Not covered | A client that disconnects does not stop the block. The request deadline does |

Regression: [`tests/parallel_reads.rs`](../tests/parallel_reads.rs), [`src/ahead/tests.rs`](../src/ahead/tests.rs) and the provider tests in [service.rs](../src/service.rs).

### Redis reads

`hostRedisRead(args)` sends one Redis command and returns the raw reply. It takes the delegation, the `--connect` endpoint and the limits of `hostExchange`.

| Boundary | Rule |
| --- | --- |
| Commands | A fixed list in the [host](../src/connect.rs), matched exactly with its operand count: `PING`, `GET key`, `EXISTS key`. Any other command is `KS_READ_ONLY`, and an argument that is not a list of text is `KS_TYPE`, before a connection opens |
| Request | The host writes it, with each operand behind its length in bytes, then `QUIT`. An operand that holds line breaks or another command stays data |
| Reply | Not read by the host. `kscript/redis` 0.1 checks it, as before. 0.2.0 does not use this call |
| Deadline | The connection is closed at the deadline (`KS_TIMEOUT`) and nothing is sent again. The server may still finish a read it has received |
| ⚠️ Endpoint | The grant names an address, not a protocol. The command only reads if a Redis server answers there and has not renamed its commands. A line-based service such as memcached could take the lines of a key as commands, writes included, also from a `parallel` entry. Grant a Redis endpoint only |
| ⚠️ Other calls | `hostExchange` with the same delegation can still send any bytes, a write included. It is refused in a `parallel` entry |

Why the host and not `kscript-services`: a provider operation would replace the `--connect` grant with `--service`. Regression: `connect::tests` in [connect.rs](../src/connect.rs) and [`tests/parallel_reads.rs`](../tests/parallel_reads.rs).

### Stopping a provider read

A marked read that outlives its deadline is stopped without stopping the provider. Writes are never cancelled: past the deadline their provider is killed, as before.

| Boundary | Rule |
| --- | --- |
| Frames | `within`, id, milliseconds left, then the marked read. `cancel`, id. Every frame gets exactly one reply, in order |
| Reach | One pipe per worker with one request outstanding, so a cancel can only meet that worker's own read. The id makes a late cancel match nothing |
| Acknowledgement | The host waits 500 ms past the deadline for both replies. If one is missing or malformed it kills the provider. The read fails with `KS_TIMEOUT`. The provider has the same deadline, so its own error can arrive first |
| Replay | A stopped read is never sent again |
| Older provider | Before the first read of a provider process the host asks for its `features`. Without `within` it gets the mark alone and is killed at the deadline |
| ⚠️ Forged frames | `hostService` can send the same fields. They grant nothing and always get their one reply |
| Provider | Ends the PostgreSQL query (`statement_timeout` and CancelRequest), interrupts SQLite, closes the HTTP connection ([details](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md)) |

Regression: `service::tests` in [service.rs](../src/service.rs).

## Server sockets

Built in plan step 22 (unreleased, `host` builds only; the production CLI has none of it). The [plan](../plans/plan-runtime.md#5-server-sockets) owns the shape. `kscript/socket` is a reviewed adapter (source digest pinned in the compiler) over the `hostSocket` operation. Any other package needs the same `listen` delegation to call it.

| Boundary | Rule | Checked by |
| --- | --- | --- |
| Grant | The same `listen` delegation and listener grant as HTTP. No outbound socket. A package without the delegation fails `kscript lock` with `KS_GRANT` | `tests/sockets.rs` |
| Upgrade | The host reads the request head itself: `GET`, HTTP/1.1, `Host`, `Upgrade: websocket` alone, `Connection` with `upgrade`, version 13, a 16-byte base64 key, `Host`, `Origin`, `Upgrade`, `Sec-WebSocket-*` and `Content-Length` once, no body and no `Transfer-Encoding`. Anything else is 400 and no upgrade. The handler accepts explicitly: a fault, a timeout, a plain reply or another status (401) means no upgrade | `sockets::tests`, `tests/sockets.rs` |
| Browser origin | A request with `Origin` is refused (403) unless the app lists it, compared exactly. No `Origin` is a non-browser client and passes | `sockets::tests`, `tests/sockets.rs` |
| Reach | Send and close need a handle or an exclusive name. Handles are random 62-bit numbers, new after every start, so a stale or forged integer reaches nothing. A label can close, never send. No broadcast, no rooms | `sockets::tests`, `tests/sockets.rs` |
| Binary | Off unless the upgrade says `binary: true` (plan step 26). Without it a binary frame closes 1003 and `send` with `bytes` fails with `KS_ARGUMENT`. With it a message is `data` (text, checked UTF-8) or `bytes`, and `send` takes exactly one of `text` or `bytes`. Every size and queue limit counts raw bytes | `sockets::tests::binary`, `tests/sockets.rs` |
| Frames | Text unless the route asked for binary. Client frames must be masked, minimal length, no reserved bit, no extension. A binary frame on a text route closes 1003, bad UTF-8 1007, any other violation 1002, a message over the app limit 1009. The length is checked from the header, before the payload is buffered. Fragments count towards one message. Ping gets a pong, also between fragments. A close frame is echoed | `sockets::tests` |
| Limits | 256 sockets per host, and per peer address as many as connections (below; 503 past either). App message size up to 1 MiB (default 64 KiB). At most 8 messages for each socket wait for a worker, then the host stops reading it. Unsent bytes: 2 MiB per socket, then `send` fails with `KS_VALUE_LIMIT`. All sockets together stay inside their part of the [memory budget](security.md#memory-budget): `send` waits up to 2 s while clients that take too little are closed with 1013. An idle socket keeps no buffer | `sockets::tests` |
| Timeouts | A peer that does not read for 10 s loses its socket (1008). A frame that starts and does not finish in 30 s closes 1002. A close not answered in 2 s drops the connection, and a closing socket is dropped after 30 s whatever is still unsent. Each event is one request with the usual 5 s deadline. | `sockets::tests`, `tests/attacks` |
| Test clock | Only a dedicated build with `RUSTFLAGS="--cfg kscript_socket_test_clock"` can opt in with `KSCRIPT_TEST_SOCKET_CLOCK=stdin`. In a disposable server process with private pipes, the entire socket reactor clock starts at zero. Each four-byte big-endian absolute millisecond step must advance and stay within one day. The reactor acknowledges a scan on stderr. EOF or an invalid step stops advances. Give the harness a real timeout and terminate the child afterwards. This freezes socket transport deadlines too. Never ship these binaries. Normal builds, including all Cargo features, have no control channel. |
| Idle | A socket that sends no complete frame (data, ping, pong or close) for more than 300 s is closed with 1008. Bytes of an unfinished frame do not count. An app may shorten this for its own sockets (`idle` in milliseconds, 100 to the host limit), never lengthen it. The operator sets the host limit with `--socket-idle SECONDS` (1 to 3600) | `sockets::tests::clock`, `tests/sockets.rs` |
| Requests | The host accepts connections and reads each request before a worker is taken, for plain HTTP programs too: the head within 5 s (`--socket-head` can only shorten this), under 64 KiB and UTF-8, then a body of the declared length within 5 s more. Otherwise 408, 431 or 400, and nothing in the log, since the program has not seen it. A length that is missing, repeated or malformed, a body over 1 MiB, `Upgrade`, any `Expect` but `100-continue` and any `Transfer-Encoding` that the host does not read go to the program with what has arrived, and it judges them. The host alone reads [chunked bodies](#chunked-bodies). To `Expect: 100-continue` the host writes `100 Continue` once the head is in, only for a declared body that it will read, so the same limits and times hold. A program that takes a [form with files](security.md#files-from-outside) leaves its worker until the form is there, and then begins again | `sockets::tests::heads`, `tests/attacks` |
| Replies | The worker sends what the client takes at once and goes on. The host sends the rest and gives a client 5 s without progress, and in all 5 s and one more for each 128 KiB, at most 30 s | `sockets::tests::heads`, `tests/attacks` |
| Failure before a reply | 500 without a body, for HTTP requests. The code and the place are in the log only | `tests/attacks`, `tests/memory.rs` |
| Per address | On `--listen-public` 16 connections per peer address, counted until the reply is out, and 16 sockets beside them. Four times as many wait up to 5 s for one of those to end, then or past that 503 with `Retry-After`. On a loopback listener every client has the address of the proxy and nobody else can connect, so there the limit is the total of 256, unless `--trust-proxy` says who asks. `--socket-per-ip N` (1 to 256) sets it for both. The limit is not a rate limit, and a proxy should set its own for each client | `sockets::tests::heads`, `tests/attacks` |
| All connections | 256 requests that are read or wait for a worker, 128 that wait for their address and 128 replies. With 256 sockets that fits in 1024 descriptors. Past the first the oldest unfinished request leaves after a second, and new connections wait in the system's queue | `sockets::tests::heads` |
| Timers | Per socket, at most 4, by key: `timer` (`after`, optional `every`, 100 ms to 24 h), `cancelTimer` and `idle`. Setting a key again replaces it. A timer fires as one `timer` event with the usual 5 s request budget. At most one event per key waits, so a slow worker never builds a backlog, and a repeating timer skips beats it missed. Cancel also removes an event already waiting. Closing the socket by any route (app, peer, drop, failed `open`, idle, slow reader) removes its timers and their waiting events. Every timeout and timer reads one clock that never goes backwards | `sockets::tests::clock`, `tests/sockets.rs` |
| Failure | An error anywhere in the upgrading request after the upgrade (including `open`) closes the socket with 1011 and delivers none of its messages. The header check refuses a bare CR, LF or NUL in any line | `sockets::tests`, `tests/sockets.rs` |
| Order | Events for one socket run one at a time, in order. The first event waits for the upgrading request to end. An app `close`, `closeAll` or replaced name drops the messages that no run has yet, so only the close event follows; after a peer's close they run first | `sockets::tests` |
| Revocation | Authority is checked at upgrade only, so the app closes sockets when it revokes a credential (`closeAll` by a label such as `user:7`) | by design |
| Close reason | `close` and `closeAll` take a `reason` of up to 123 bytes of text (`KS_ARGUMENT` past that), which the peer gets with the code | `sockets::tests` |
| Untrusted input | Headers, path, message text and close codes are data. The host never evaluates them. The adapter lowercases header names and refuses repeats | `tests/sockets.rs` |

**Test client.** `sockets::tests::client` is an in-process peer for the real host: the same handshake, frame rules, limits and timers over an in-memory pipe, with a clock the test advances by hand, so a five minute idle close takes no real time. It is compiled for `cargo test` only.

**Client of a KScript test.** Changed from the plan, which was to let `kscript test` drive that peer: the peer talks to the socket host with no application behind it, so a route could not be tested. Instead `hostTestSocket`, for `kscript/test` alone, is a WebSocket client over loopback to the site that the case started with `test.server`.

| Boundary | Rule |
| --- | --- |
| Reach | It takes a path, never an address: the last site of the case that still runs, on the loopback `--listen` address of the run. A redirect or other status is given back, never followed. Without such a site it is `KS_TEST_PROCESS` |
| Who | Only `kscript/test`, only in `kscript test`. No build has it |
| Calls | `open` (a path and header lines, which hold no control character), `send` (`text` or `bytes`), `receive` (a message, a close with its reason, or null after `within`, at most 60 s; no wait outlasts the case's own time, which ends it with `KS_TIMEOUT`) and `close` |
| Limits | 64 connections a case and 1 MiB a message. All close with the case |

Not covered: TLS (use a TLS proxy and list its public origin) and per-message compression (never negotiated). Rust's standard library has no readiness API, so one host thread polls the sockets: every 1 to 5 ms while busy and every 20 ms after 2 s of quiet, and workers wait on a condition, not a timer. Measured on macOS with 256 idle sockets: 13% of one core before step 23 (debug build) and 5.6% after (debug), 2.1% in a release build; one idle socket 0.3 to 0.5%. A message that arrives after a quiet spell can wait up to 20 ms. Executed on macOS only. Independent review of step 22 is in the scratch pad history; step 23 needs its own.

#### Chunked bodies

**Decided 25 December (user).** The host takes a chunked body apart and hands the program the request with `Content-Length` in place of `Transfer-Encoding`. No program or library decodes one.

| Rule | |
| --- | --- |
| Read | One `Transfer-Encoding: chunked`, HTTP/1.1, not `GET` or `HEAD`, no bare line break in the head |
| Refused by the program, 400 | A `Content-Length` beside it, a second or another encoding, `Upgrade`, another `Expect` |
| Refused by the host, 400 | A size that is not one to eight hex digits, an extension, a trailer, data of another length, bytes after the end, a body that ends early |
| Limits | 1 MiB of data (413), then `bodyLimit`. The same 5 s as a body with a length |

Tests: `sockets::tests::heads`, `tests/attacks`.

#### Connections that stay open

The server takes the next request from a connection only when the ends of this request and of its answer are both certain. Otherwise it closes the connection after the answer, as it says with the `Connection: close` that the program wrote.

| Needed | Rule |
| --- | --- |
| Request | HTTP/1.1, not `CONNECT`, one `name: value` to a line, at most one `Content-Length`, no `Transfer-Encoding`, `Upgrade`, `Trailer` or `Connection: close`, and nothing read behind the body |
| Program | It did not read from the connection, take a posted file or run a [route that takes longer](http.md#a-route-that-takes-longer) |
| Answer | HTTP/1.1, a 2xx, 3xx or 4xx status other than 400, 408, 413 or 431, and a `Content-Length` that matches its body. The host takes out its `Connection` lines |
| Limits | 100 requests, none taken after 60 s, and 3 s of silence between two. The head, body and request limits of each request are unchanged |
| Room | A waiting connection counts for its address. It can end before 3 s, when another of that address needs the place or the server is full. A kept answer says `Keep-Alive: timeout=3` |
| Never | Through the `--https` front |

A proxy that reuses its connections to the server must do two things:

* Give up an idle one before 3 s, such as `keepalive 2s` in Caddy or `keepalive_timeout 2s` in an nginx `upstream`. Otherwise it can send a request on a connection that the server has just closed, and it may not send a `POST` again.
* Open a new one when the server closes, which it can after any answer.

**Repeated headers.** The host accepts a repeated list field (`X-Forwarded-For`, `Cookie`, `Connection`), joined with commas, because a proxy may add one. A repeat of `Host`, `Origin`, `Upgrade`, `Content-Length`, `Transfer-Encoding` or `Sec-WebSocket-*` is still a 400. The library that parses the head for the app is separate and stricter: the pinned `kscript/socket` (`catalog/473.1`) joins a repeated `Connection`, `Cookie` or `X-Forwarded-For` and returns null for any other repeated name.

**Close codes.** A peer may close with 1000 to 1003, 1007 to 1014 or 3000 to 4999 (1012 to 1014 are registered). Anything else, such as 1004 to 1006 and 1015, is a protocol error (1002).

## Signing in with OpenID Connect

Sign-in is a library and provider feature. The compiler and the production CLI hold none of it. `kscript-services` runs the code flow and checks tokens, and `kscript/oidc` reads requests and sets cookies. Both live in [kscript-libraries](https://github.com/orimovo/kscript-libraries).

| Boundary | Rule |
| --- | --- |
| Secrets | The client secret, provider tokens and session digests stay in the provider process. Scripts see the session secret only to put it in a cookie |
| Tokens | ES256 only. Issuer, audience, times and nonce are checked. Token and key requests stay on the issuer's origin and follow no redirect |
| Sessions | Server side, in the identity database, separate from application SQL |
| Forms | The same origin and a per-session CSRF token |
| Signed notices | `jti` required and accepted once. A deletion notice ends that account's sessions |
| Grant | Any library with `"service": true` can call `oidc.*`, including ending an account's sessions. Use a separate provider configuration per trust boundary |

## Jobs and their handlers

A handler of a job is the application's code. It runs with the application's rights only when the application calls it.

| Who calls it | Rights | Guard |
| --- | --- | --- |
| `Resize->handle(item)` in a file of the application | Those of the application | A library cannot write this for a job it was given, and a job that its file does not export is private. The fields are checked first |
| `kscript worker`, also built | Those of the application, so the flags of that command | The compiler writes the calls into a file of the application. `kscript/worker` takes and settles jobs, and never calls a handler |
| `->dispatch(..)` with `--jobs now` | Those of the application | Only a dispatch in a file of the application is changed. Refused with `serve`, `build` and in production |
| A `worker` block, or anything else in a library | Those of the library | `KS_GRANT` when the handler needs more |

| Threat | Guard |
| --- | --- |
| A stored job names another handler, or no job | Only a job of the main program's files runs, by its exact name. Two jobs with one name are `KS_DUPLICATE` |
| A stored payload with other fields | It passes the checks of the job's record first. A refused one fails without running |
| A job that never ends | Each job has a step budget of its own. The worker shows the error and goes on |
| Secrets in a log | The worker shows the name, number and attempt of a job and the type of an error, never a field or a message. Only `kscript queue show` shows fields |
| A command that reads or deletes other people's jobs | `kscript queue` needs `--service` like every program, knows only the queues of this project, asks before it deletes many, and is refused in [production](settings.md#choose-an-environment) |

## The local service

`--service local` starts the `kscript-services` beside `kscript`, with settings and data in `.kscript/services` of the project, and accounts when it uses `kscript/auth`.

| Threat | Guard |
| --- | --- |
| Another program in its place | Its SHA-256 must be the one that the installed library release lists. A project, `PATH` and the network are never asked |
| A project that brings a changed copy | The copy and its settings are written again at each start when they differ |
| Settings that point elsewhere | They name files of this folder, and at most one PostgreSQL database. With accounts also the outbox there. There is no mail service or key in them |
| A `.env` of somebody else that names your database | Read only when it is yours, has one link and mode 0600. Git and an archive do not keep that mode. It is opened once, so a file that is exchanged after the check is not read. The address must be `127.0.0.1` or `::1`, and only `sslmode`, `connect_timeout` and `application_name` may stand after `?`. The start names the database when it changes |
| The password in `.env` | It goes into the settings with mode 0600. No error, log, argument or lock holds it |
| A migration of a project that you just got | Runs only with `--service local`, so only in the data of this project. Any other service needs `kscript db migrate` |
| A mailed link in a log | `kscript serve` shows it only when its error output is a terminal, once, without control characters. Otherwise it stays in the outbox (mode 0700) |
| A link that leads to somebody else | It always starts with `http://localhost` and the port of this server. With accounts, `--listen-public` is refused |
| A link, a hard link or a folder of somebody else at one of these paths | Refused, also for `.kscript` itself |
| Another user of the machine | The folder has mode 0700 and its files 0600. On Windows it has the rights of the project folder |
| A program that changes the service it uses | Refused when a folder of `--edit` contains it |
| Use on a server | Refused in `prod` and `production`, before a file is made or a migration runs, whether `KSCRIPT_ENV`, `--env`, `.env` or a launch setup chooses it. A launch setup that extends one of them counts too. Refused in `kscript build` |

Tests: [worker.rs](../tests/worker.rs), [local_service.rs](../tests/local_service.rs) and, in kscript-libraries, `worker_command.py`, `new_projects.py` and `signed_in.py`.
