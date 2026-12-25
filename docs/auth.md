# Sign-in

KScript signs people in with its own accounts ([kscript/auth](https://kscript.orimovo.co.uk/docs/lib/auth/)) or with an OpenID Connect provider ([kscript/oidc](https://kscript.orimovo.co.uk/docs/lib/oidc/)). A separate service program keeps passwords, sessions and secrets away from your code.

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

Passwords need at least 15 characters (`auth.minimumPasswordLength`). `register` gives `null` for a duplicate or invalid input. `login` gives `null` for wrong details. `auth.logout(token)` ends a session.

Store `user.subject` as the owner of records. Compare it on every read and write.

## Browser sign-in

Browsers use a cookie and a CSRF token. On `GET`, call `auth.browser(request, origin)`. It gives the identity, the token and any cookie to send. On `POST`, the `auth.browser...` helpers check the origin, cookie and token.

`origin` is your public HTTPS address, written in code. Never take it from a request.

```kscript service
import "kscript/auth" as auth
import "kscript/http" as http
import "kscript/routes" as routes
import "kscript/web" as web

const origin: string = "https://accounts.example.test"

fn home(request: http.Request): web.Response {
    let view = auth.browser(request, origin)
    let page = view.identity->isSignedIn() ? "Signed in" : '<form method="post" action="/login"><input type="hidden" name="csrf" value="' + view.csrf + '"><input name="address" type="email"><input name="password" type="password"><button>Sign in</button></form>'
    var reply = routes.html(page)
    if view.setCookie != "" => reply = reply->withSession(view.setCookie)
    return reply
}

struct SignIn { csrf: string, address: email, password: string }

fn login(input: SignIn, request: http.Request): web.Response {
    let cookie = auth.browserLogin(request, origin, input.csrf, input.address, input.password)
    if cookie == null => return routes.text("", http.forbidden)
    return routes.redirect(home)->asResponse()->withSession(cookie ?? "")
}

routes {
    get("/", home)->name(home)
    post("/login", login)
}
```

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
| Not provided | Email address verification, passkeys, two-factor codes, roles |
| Logs | Keep passwords, tokens and cookies out |

More: [OpenID Connect boundaries](security.md#signing-in-with-openid-connect).
