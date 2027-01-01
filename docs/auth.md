# Sign-in

KScript signs people in with its own accounts ([kscript/auth](https://kscript.orimovo.co.uk/docs/lib/auth/)) or with an OpenID Connect provider ([kscript/oidc](https://kscript.orimovo.co.uk/docs/lib/oidc/)). A separate service program keeps passwords, sessions and secrets away from your code.

## Start with one command

```sh
kscript make app shop
cd shop
kscript make auth
```

It writes the pages to sign up, sign in, ask for a new password, confirm an address and look after an account. First it shows the packages and rights that it adds, and asks. Enter means no. In a script add `--add`. Do the three things that it shows: add its line to `main.kscript`, lock, and serve.

```sh
echo 'bootstrap { routes("auth.kscript") }' >> main.kscript
kscript lock main.kscript
kscript serve main.kscript --service local
```

Open the address that is shown, with `/sign-up` behind it. [What the command makes](#the-pages-of-kscript-make-auth).

## Choose a way

| You want | Use |
| --- | --- |
| Email and password accounts in your app | `kscript/auth` |
| Sign-in handled by your identity provider | `kscript/oidc` |
| A token for an API client | `auth.login`, sent as `Authorization: Bearer ...` |

## Set up

Both need the `kscript-services` program. See the [services setup](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md).

```sh
kscript lib add kscript/auth
kscript lib add kscript/service
```

In `kscript.json`, add `"service": true` to the auth dependency. Beside the service program, `kscript-services.json` names the identity database.

```json
{ "identity": "/srv/accounts/data/identity.sqlite" }
```

Then lock, build and run.

```sh
kscript lock main.kscript
kscript build main.kscript --out accounts --locked
./accounts --service /srv/accounts/web/kscript-services --listen 127.0.0.1:8080 --serve
```

## Smallest API sign-in

A handler that asks for `auth.User` gets the person behind a bearer token. Without a valid one it answers 401 and never runs.

```kscript service
import "kscript/auth" as auth
import "kscript/routes" as routes

struct Credentials { address: email, password: string }

fn register(input: Credentials): string {
    let user = auth.register(input.address, input.password)
    return user == null ? "not registered" : "registered"
}

fn login(input: Credentials): string {
    let session = auth.login(input.address, input.password)
    return session?.token ?? throw Forbidden "Wrong details"
}

fn me(user: auth.User): string => user.address->toString()

routes {
    post("/register", register)
    post("/login", login)
    get("/me", me)
    group("/account", use: auth.signedIn) {
        get("/", me)
    }
}
```

Passwords need at least 15 characters (`auth.minimumPasswordLength`). A project can [lower that to 8](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md#a-shorter-password-minimum). `register` gives `null` for a duplicate or invalid input. `login` gives `null` for wrong details. `auth.logout(token)` ends a session.

Store `user.subject` as the owner of records. Compare it on every read and write.

## Browser sign-in

Unreleased: this part needs `kscript/auth` 0.1.0-rc.15 and `kscript/http` 0.3.0-rc.8.

Browsers use a cookie and a CSRF token. Name the public address in the root `kscript.json` and run `kscript lock`. It decides whose cookies count, so it is never taken from a request.

```json
{
  "schemaVersion": 1,
  "http": { "origin": "https://shop.example", "referrerPolicy": ["same-origin"] },
  "environments": {
    "staging": { "origin": "https://staging.shop.example" },
    "local": { "default": true }
  }
}
```

A handler that asks for `auth.User` then takes the cookie too, also for a write.

```kscript service
import "kscript/auth" as auth
import "kscript/routes" as routes

struct Rename { name: string }

fn me(user: auth.User): string => "Hello {user.name}"
fn rename(user: auth.User, input: Rename): string => "{user.name} becomes {input.name}"

routes {
    get("/me", me)
    post("/me", rename)
}
```

| Request with the session cookie | Answer |
| --- | --- |
| GET or HEAD to the address, not from another site | The handler runs |
| Any other method, with `Origin` of the site and the proof of a page in the field `csrf` or the header `X-CSRF-Token` | The handler runs |
| Without that proof, with two different ones, to another host, or with a bearer token beside it | 401. The handler does not run |
| A link on another site, such as web mail, that a signed-in person opens as a whole page: `GET`, and the browser says that it is a navigation | The handler runs |
| Any other request that another site started: a script, an image, a frame, a prefetch, `HEAD` | 401 |
| A `POST`, `PUT`, `PATCH` or `DELETE` that another site started | 403, before the guards of `kscript/routes` |

⚠️ A `GET` handler must change nothing, because another site can send a signed-in person to it. Put sign-out, delete and confirm in a `POST`. [What counts behind such a link](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-auth/README.md#a-link-on-another-site), unreleased, `kscript/auth` 0.1.0-rc.21.

### Sign in on your own computer

```sh
kscript lock main.kscript --env local
kscript serve main.kscript --env local --service local
```

There is nothing to configure. `--service local` keeps accounts in [`.kscript/services`](queues.md#the-local-queue) of the project and mails nobody. When a page asks for a mailed link, your terminal shows it:

```
Serving http://localhost:8000/
MAIL  ada@example.com  Sign in to localhost
      http://localhost:8000/sign-in?code=...
```

- Open the address that is shown there. A cookie of `localhost` does not count on `127.0.0.1`.
- A link opens a session, so it goes to a terminal only. Otherwise the mail stays in `.kscript/services/outbox`, and the program says so.
- The links lead to `/sign-in`, `/verify-address`, `/change-address`, `/reset-password`, `/recover-account` and `/stop-recovery`.
- [Passkeys](#passkeys) work too, at `localhost` and not at `127.0.0.1`. The link for a lost one waits a day on a real site, and not at all here.

`--env local` lets sign-in work on `http://localhost`, `127.0.0.1` and `[::1]` with any port, also in Safari. All of these must hold:

- The program runs from its source. A built program never accepts `http`, whatever a setting says.
- The environment is `local` or `dev`.
- The browser is on this computer. A container, or a proxy that says so in a header, counts as another one. ⚠️ A tunnel without such a header, such as `ssh -R` or the port forwarding of an editor, counts as this one: whoever reaches it can use your local accounts.

Without an address and without localhost, `kscript serve` says at the start that sign-in needs one, and every sign-in page fails.

### The pages of kscript make auth

Unreleased: this part needs `kscript/auth` 0.1.0-rc.21.

| Command | Makes |
| --- | --- |
| `kscript make auth` | Accounts with an address and a password |
| `kscript make auth --passkeys` | Accounts with only a [passkey](#passkeys), a page for a lost one, and `public/passkey.js`. Serve with `--public public` |
| `kscript make auth --api` | Also a page with the tokens of the account, `GET /api/me`, and `POST /api/tokens` for `{"address", "password", "name"}`. With `--passkeys` a person makes the token on the page |
| Any of them with `--add` | The same, without the question about packages and rights |
| Any of them with `--dry-run` | Nothing. It shows what it would do |

| File | Holds |
| --- | --- |
| `auth.kscript` | The routes and what they do. The sign-in time is at the top |
| `auth-views.kscript` | The pages. Put the head and the look of your site in `Site` |
| `auth.test.kscript` | A test of the pages, for `kscript test` |
| `main.kscript` | Only when the project has no program yet |

They are your files from then on. Rename a page in both of the first two files, except the ones that [mailed links open](#sign-in-on-your-own-computer).

| In `kscript.json` | Why |
| --- | --- |
| The packages that the files import | As `kscript lib add` does. A package that you have stays as it is |
| `"service": true` on `kscript/auth`, `"listen": true` on `kscript/routes` | To ask the program that keeps the accounts, and to serve |
| `http.referrerPolicy`, and with `--passkeys` `http.contentSecurityPolicy` | A browser hides where a form comes from without the first. The second lets one script of your site run |
| `environments.local` | Sign-in at `http://localhost`. It becomes the default when no other environment is |

- The command changes all of it or nothing. It stops at a file with one of these names, and at a link in place of a file or a folder. There is no `--force`: move your file first. It also stops when `main` in `kscript.json` names a page, such as `auth.kscript`.
- A value of yours that says something else stays. The command shows the line to change.
- It gives no right to a run. You still type `--service` and `--public`, and review the lock.
- Set `http.origin` before the first build, then run `kscript lib get` and `kscript lock main.kscript`. A built program without it signs nobody in, so `kscript build` for production, which every named run environment is, and `kscript deploy --exec` refuse it with `KS_ORIGIN` and name the environment, and `deploy --plan` lists it under `blockers`. Where the program cannot be read here, or another provider builds it, `--plan` and `--lock` say that the address was not checked. `deploy --lock` locks every environment at once, so it refuses only when none that can be deployed has an address, and names the others. `environments.NAME.origin` gives one environment its own. `check`, `run`, `serve` and `make` say nothing.

⚠️ No page says that an address has an account, but somebody can still conclude it by trying to sign up. A new address gets in: with `--passkeys` at once, with a password at the next sign-in. Do not promise your users more.

⚠️ While the address of an account with only a passkey is not confirmed, a mailed link opens the account for whoever reads the mail, and [removes its passkeys](#passkeys). The account page asks people to confirm it.

Left out: a page to change the address, a page that asks for a sign-in link, names in place of addresses, and backup codes. The [account example](https://github.com/orimovo/kscript-libraries/tree/main/examples/accounts) has the first two.

### Write the pages yourself

On `GET`, call `auth.browser(request)`. It gives the identity, the token and any cookie to send. On `POST`, the `auth.browser...` helpers check the site, cookie and token.

1. Show `view.csrf` in a hidden field of the form, and send `view.setCookie` with `->withSession(..)`.
2. On `POST` call `auth.browserLogin(request, input.csrf, input.address, input.password)`. It gives the new cookie, or `null`.

The [account example](https://github.com/orimovo/kscript-libraries/tree/main/examples/accounts) has every page, and its tests run it.

⚠️ Never send `Referrer-Policy: no-referrer` with a page that has a form. The browser then hides where the form came from, and every form is refused. `kscript/http` 0.3.0-rc.7 or later sends `same-origin`.

| Call | Use |
| --- | --- |
| `auth.browserRegister` | Create an account |
| `auth.browserLogin` | New session cookie, or `null` |
| `auth.browserLogout` | Cookie that clears the session |
| `auth.browserRotate` | Replace the session secret |
| `auth.changePassword` | Needs the current password |
| `auth.requestRecovery` / `auth.resetPassword` | Password reset by one-time code |

Sessions last one hour by default, up to 30 days (`ttlSeconds`). Recovery is off until you set `recoveryOutbox` in `kscript-services.json`. Your own sender then emails the codes. See the [account example](https://github.com/orimovo/kscript-libraries/tree/main/examples/browser-auth).

### Keep values for a visitor

`auth.session(request)` keeps text, numbers, lists, maps, structs and enums with the session, also for a guest.

| Call | Answer |
| --- | --- |
| `session->put("basket", Basket(items: [7, 9]))` | True when it is kept |
| `session->value("basket", Basket(items: []))` | A `Basket` |
| `session->flash("saved", true)` | Kept until it is read once |
| `session->pull("sizes", [1])` | The list, which is then removed |

`value` and `pull` give the type of the fallback. A kept value that does not fit it any more, for example after you changed the struct, gives the fallback. A hidden or private field anywhere in a value is an error that names the field, and nothing is kept.

## Sign in with OpenID Connect

`kscript/oidc` sends people to your provider and reads the answer.

```kscript service
import "kscript/http" as http
import "kscript/oidc" as oidc
import "kscript/routes" as routes
import "kscript/web" as web

fn login(request: http.Request): web.Response {
    let signin = oidc.begin(request)
    if signin == null => return routes.text("", http.serviceUnavailable)
    var reply = routes.html(oidc.landing(signin?.location ?? "/"))
    for cookie in signin?.cookies ?? [] { reply = reply->addCookie(cookie) }
    return reply
}

fn callback(request: http.Request): web.Response {
    let finish = oidc.finish(request)
    var reply = routes.html(oidc.landing(finish.returnTo))
    for cookie in finish.cookies { reply = reply->addCookie(cookie) }
    return reply
}

fn me(user: oidc.Account): string => user.name

routes {
    get("/auth/login", login)
    get("/auth/callback", callback)
    get("/me", me)
}
```

Sign-out uses `oidc.logout(request, origin, csrf)` with the token from `oidc.viewer(request)`. Before a sensitive action, ask the person to sign in again with `oidc.begin(request, "/billing", prompt: "login", maxAge: 300)`. The [example site](https://github.com/orimovo/kscript-libraries/blob/main/examples/oidc-site/main.kscript) has sign-out, step-up and account deletion notices.

## Passkeys

A person can sign up and sign in with a fingerprint, a face or a PIN on their own device. It can be the only way in, or an extra one beside a password. An account always has an address, also without a password.

| Step | Where |
| --- | --- |
| 1. Turn it on | `"passkeys": {}` in the [provider's configuration](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md#passkeys). `--service local` has it already |
| 2. Set the address | `http.origin` in `kscript.json`. A passkey belongs to one site |
| 3. Serve the script | A copy of `client/passkey.js` of `kscript/auth`. It works under `script-src 'self'` |
| 4. Write the forms | [Options, helpers and a page to copy](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-auth/README.md#passkeys), or start from the [example](https://github.com/orimovo/kscript-libraries/tree/main/examples/passkeys) |

| An account with only passkeys | A mailed sign-in link or a reset |
| --- | --- |
| Its address is confirmed | Opens nothing. A person who lost the device gets a link that waits for 24 hours, and the address gets a second link to stop it. The lost passkey works until the person removes it from the list |
| ⚠️ Its address is not confirmed | Opens it for whoever reads the mail, because somebody else may have signed up with that address. It removes every passkey, session, token and waiting code, and confirms the address |

No answer of the server says which of these it is, or whether there is an account.

## Protect routes and records

| Need | Write |
| --- | --- |
| Signed-in people only | A `user: auth.User` parameter, or `group(use: auth.signedIn)` |
| Guests only | `use: auth.guest` |
| Owner only | Load the record, then compare `record.owner` with `user.subject` |
| Permission on a route | `->can(canEdit)` with a function that takes the user and record |

See [routes and guards](http.md#guards-and-groups). A guard does not replace the owner check in your database query.

## Limits and permissions

| Item | Rule |
| --- | --- |
| Grants | `"service": true` on `kscript/auth` or `kscript/oidc`, `"listen": true` on `kscript/routes` |
| Transport | HTTPS through a proxy that keeps `Host` and `Origin`. See [HTTPS](security.md#https-and-certificate-failures) |
| Password attempts | Five in 60 seconds for each address. Add your own limit for each client |
| Cookies | `Secure`, `HttpOnly`, `SameSite=Lax`, or `Strict` if you ask |
| Not provided | Two-factor codes, roles |
| Logs | Keep passwords, tokens and cookies out |

More: [OpenID Connect boundaries](processes.md#signing-in-with-openid-connect).
