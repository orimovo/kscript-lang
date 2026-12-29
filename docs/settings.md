# Settings and environments

Declare what your application needs as one typed value. Each value comes from the environment, a `.env` file, `kscript.json` or a default.

```sh
kscript lib add kscript/settings@rc
```

```kscript
import "kscript/settings" as settings

settings App {
    name: string = "Shop"
    port: int = 8080
    databaseUrl: hidden string
}

echo "{App.name} listens on {App.port}"
```

Put your own values in `.env`, which stays out of Git.

```sh
echo 'DATABASE_URL=sqlite://shop.db' >> .env
kscript shop.kscript
```

`kscript/settings` needs a release after 0.16.0.

## Declare a setting

| Write | Meaning | Variable |
| --- | --- | --- |
| `port: int = 8080` | May be left out | `PORT` |
| `replyTo: email?` | May be left out, and is then `null` | `REPLY_TO` |
| `databaseUrl: hidden string` | Required, and secret | `DATABASE_URL` |
| `mail: Mail` | A group. `Mail` is an interface with `from: email` and its own defaults | `MAIL_FROM` |
| `settings Mail(prefix: "mail") { host: string }` | A block of its own | `MAIL_HOST` |

- Read one with `App.port`. `echo App` shows all of them, and `<hidden>` for a secret.
- A field has any type that text can give: `string`, `int`, `bool`, `duration`, `email`, your own `type` or `enum`. A list or a map comes from `kscript.json` only.
- Write `export settings App { .. }` to read one block in several files of your application.
- A library cannot declare or read settings. Pass it the value it needs.
- A program has at most 128 settings.

## Where a value comes from

The first source with a value wins.

| | Source | `from` | Good for |
| --- | --- | --- | --- |
| 1 | `settings.override(App, {..})` | `test` | One test |
| 2 | `env(set: {..})` in `environments.kscript` | `env(set:)` | One environment |
| 3 | A variable of the shell, with `--read-env PORT` | `process` | A server |
| 4 | `.env.NAME` of the environment, or the file of `env(file:)` | `.env.staging` | Your own machine |
| 5 | `.env` | `.env` | Your own machine |
| 6 | `config({..})` in `environments.kscript` | `config` | One environment |
| 7 | `"environments"` in `kscript.json` | `kscript.json staging` | One environment |
| 8 | `"settings"` in `kscript.json` | `kscript.json` | Everyone |
| 9 | The default in the source | `default` | |

```json
{
  "schemaVersion": 1,
  "settings": { "name": "Shop", "mail": { "from": "shop@example.com" } },
  "http": { "port": 8080 },
  "environments": {
    "local": { "default": true },
    "staging": { "settings": { "name": "Shop (staging)" }, "port": 8081 }
  }
}
```

- 6 to 8 are laid over each other, key by key.
- `"origin": "https://shop.example"` under `http`, or under an environment, names the [address of the site](auth.md#browser-sign-in). It is a right and no setting, so with `--locked` a change needs `kscript lock`.
- ⚠️ A secret in `kscript.json`, `config({..})` or `env(set:)` is refused, because other people read those files. That counts inside a list too, so give each secret a setting of its own. Put it in `.env.NAME`, or give the server a variable.
- A misspelt key or a value of the wrong type is an error with its line.
- `--read-env NAME` is needed for a variable of your shell, and never for a `.env` file. The file is part of your project. The shell is not.

`sources(App)` lists `field`, `variable` and `from` for each setting. It never holds a value.

```kscript more
for each in settings.sources(App) { echo "{each.field} from {each.from}" }
```

## See every setting

```sh
kscript env main.kscript
kscript env main.kscript --env staging --json
```

It lists the environments, also those that only a `.env.NAME` file gives, which one runs here and why, and each setting with its source. A value from a `.env` file or the shell shows as `set` or `missing` only.

## Choose an environment

An environment is a name under `"environments"` in `kscript.json`, or a block of [environments.kscript](packages.md#named-run-environments).

| First match | Reason |
| --- | --- |
| `--env staging` | `flag` |
| `KSCRIPT_ENV=staging` in the shell | `variable` |
| `KSCRIPT_ENV=staging` in `.env`. A line that cannot be read is an error | `dotenv` |
| Only one `.env.NAME` file is here | `file` |
| The one with `"default": true` | `default` |
| The only one there is | `sole` |

- A run in a terminal says it on one line of standard error: `ENV staging - chosen with --env`. With `--json` the result has `environment` and `reason`.
- `production` and `prod` are never chosen for a run. Name them with `--env` or `KSCRIPT_ENV`. That holds when it is the only one, when its file is here and for `environment production(default)`. [`kscript deploy`](packages.md#environment-and-deployment-commands) takes the only target there is.
- `--env none` runs without an environment and without its file. `.env` still counts.
- An environment that extends `production` counts as production for `kscript shell`, `worker` and `queue`, `--jobs now` and `--service local`. Give one that you develop in a parent of its own.
- Two `.env.NAME` files and no other hint stop with `KS_ENV_CHOICE`, which has the names.
- A name nobody declared is `KS_ENVIRONMENT`.
- `prod`, `dev`, `local` and `ci` also choose which packages may be imported. See [environments and packages](packages.md#install-and-select-tools).

A program asks for the name with `settings.environment()`. It is `null` without one.

## When a setting is missing

The start stops before a service, a step or a line of your program runs, and names every problem at once.

```text
error[KS_SETTING]: A setting is missing or wrong
  --> main.kscript:3:1
  = note: App: databaseUrl is missing. Put DATABASE_URL=.. in .env.local, or allow the shell's with --read-env DATABASE_URL
```

With `--json`, `problems` has the `field`, `variable`, `reason` and `from` of each one, never the value. A test can catch it by name.

```kscript more
try { echo App.port } catch settings.Invalid as error {
    echo error.problems[0].variable
}
```

## `.env` files

```text
# One name on a line.
PORT=8080
export NAME="Tea shop"
GREETING='literally ${NAME}'
HOST=shop.test
URL=https://${HOST}/shop
```

| Rule | Detail |
| --- | --- |
| Quotes | `"..."` knows `\n`, `\t`, `\"`, `\\` and `\$`. `'...'` is as written |
| `${NAME}` | A name from an earlier line, or from `.env`. It never reaches the shell. `${NAME:-default}` is an error |
| More than one line | Write `\n` in `"..."`. A quote that stays open is an error with its line |
| `NAME=` | No value. The next source counts |
| Place | The folder of `kscript.json`. A link, a folder or a file that is not UTF-8 is `KS_SETTING` with its name |
| Size | 64 KiB a file, 16 KiB a value |
| Other names | Ignored. A program gets the names its own settings declare |

These files are read while you develop. They are in no lock, build, image or deployment.

## Test with settings

`kscript test` sees the defaults, `kscript.json`, the environment `test` and `.env.test`. It never reads `.env` or `.env.local`, so a test gives the same answer on every machine. A variable of the shell needs `kscript test --read-env NAME`.

```kscript more
fn testAnotherPort() {
    settings.override(App, {port: 9000, databaseUrl: "sqlite://test.db"})
    assert(App.port == 9000)
}
```

The other values end with the test. Outside a `.test.kscript` file it is `KS_TEST_ONLY`. The main program that a test [asks](security.md#asking-the-app-of-a-test) has the settings of `test`, without the other values.

## Ship it

```sh
kscript build main.kscript --env production --out shop
./shop --read-env DATABASE_URL
```

The program holds the name of the environment and the values that `kscript.json`, `config` and `env(set:)` give its declared settings. Any other key stays out. It reads no `.env` file. Everything else comes from the variables you allow with `--read-env`, at most 16.

### What a deployment hands over

`kscript deploy` with [kscript/run](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-run) says which settings go along and which ones the server must have. It shows names, never a value.

```text
environment production {
    run(as: site, entry: "web.kscript", port: 8080)
    config({name: "Shop"})
    env(set: {DEBUG: "false"})
    deploy(to: fly(app: "shop", image: pin, secrets: ["DATABASE_URL"]))
}
```

```sh
kscript deploy --env production --plan
```

```json
{"settings": {"carried": ["DEBUG", "NAME"], "server": ["DATABASE_URL"], "optional": ["MAIL_FROM"]}}
```

| Key | Settings with | What to do |
| --- | --- | --- |
| `carried` | A value of `kscript.json`, `config({..})` or `env(set:)` | Build the program with `--env production` |
| `server` | No value, and the program does not start without one | Give the target a place for it. A target without one stops the plan and names it. You need no `env(require:)` |
| `optional` | No value, and the program can do without | Nothing |
| `unread` | The entry is not in this folder. The code says why | Run it where the source is |

A `.env` file on your machine is never part of this. A misspelt key, a value of the wrong type or a secret in a file stops the plan and the deployment.

| Target | `env(set:)` | A name the server must have |
| --- | --- | --- |
| [docker](https://github.com/orimovo/kscript-libraries/tree/main/providers/kscript-docker) | ⚠️ Refused by name. Use `config({..})` | You allow the value with `--pass-env NAME` |
| [fly](https://github.com/orimovo/kscript-libraries/tree/main/providers/kscript-fly), [kubernetes](https://github.com/orimovo/kscript-libraries/tree/main/providers/kscript-kubernetes) | Sent | A secret you set there, named in `secrets:` |
| [server](https://github.com/orimovo/kscript-libraries/tree/main/providers/kscript-server) | Sent, when it runs containers | Named in `variables:`, or in `secrets:` for a random key |
| [systemd](https://github.com/orimovo/kscript-libraries/tree/main/providers/kscript-systemd) | Refused by name. Use `config({..})` | Named in `variables:` with its value in a file on the server, or in `secrets:` for a random key |

The program must also be allowed to read each of these. server and systemd write `--read-env NAME` into the command. fly and kubernetes do it when you give `command:`. For docker, put it in the command of your image.

A block with a body of its own, such as `fn build(setup: Setup)`, gets the list too. Its target is not told the names, so add `env(require: [..])` there.

The [lock](packages.md#environments-in-the-lock) holds the name, variable and type of each setting of a program, never a value. With `--locked` a new setting needs a new lock.

## The port of a site

`kscript serve` and `kscript run` take the first of these.

| | Where |
| --- | --- |
| 1 | `--port 8082` or `--listen` |
| 2 | `port:` of the run environment |
| 3 | `"environments": {"staging": {"port": 8081}}` |
| 4 | `"http": {"port": 8080}` |
| 5 | 8000 |

The address is always this machine. Only `--listen-public` opens a port to others.

## The `http` settings

They hold for the whole site and go into a built program. `--locked` stops when they changed, until you run `kscript lock`.

```json
{
  "http": {
    "port": 8080,
    "headers": { "Content-Security-Policy": "default-src 'self'" },
    "corsOrigins": ["https://app.example.com"],
    "bodyLimit": "64KB",
    "uploadLimit": "20MB"
  }
}
```

| Key | Value | Default |
| --- | --- | --- |
| `port` | See [above](#the-port-of-a-site) | 8000 |
| `headers` | Up to 32 headers for [every answer](http.md#the-same-headers-on-every-answer) | Strict ones |
| `corsOrigins`, `corsPaths`, `corsHeaders`, `corsCredentials` | [Other sites](http.md#answer-a-page-of-another-site) that may read and change things | None |
| `bodyLimit` | `"1KB"` to `"896KB"` | `"896KB"` |
| `formLimit` | The texts of one form, `"1KB"` to `"896KB"`. Needs `kscript/http` 0.3.0-rc.15 or later | 8,192 characters |
| `uploadLimit` | A form with files, `"1KB"` to `"1024MB"` | What the types of the route allow |
| `contentSecurityPolicy`, `cacheControl`, `referrerPolicy`, `openerPolicy`, `permissionsPolicy`, `cookieDomains`, `redirectOrigins`, `sessionSameSite`, `sessionCookie` | What one answer may set itself. See the [security guide](security.md#loosening-http-defaults) | Nothing looser |

A proxy is not a setting: it belongs to the server, so [`--trust-proxy`](http.md#behind-a-proxy) is in its command.
