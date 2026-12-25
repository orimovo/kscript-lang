# A server says at start what would quietly not work

`kscript serve`, a web script that `kscript` runs and a built program with `--serve` write one line each, after the address, on stderr. Nothing else changes.

| Case | Before | Line says |
| --- | --- | --- |
| `--read` holds the `--public` folder, and routes would send its files | Every public file was 404 | `public="DIR" read="DIR"`, and to give `--read` another folder |
| The `Content-Security-Policy` of `http.headers` stops the client of [live components](../docs/components.md) | Buttons loaded the page again | `setting=http.headers script=LEVEL connect=LEVEL`, with `allowed`, `may` or `stops` |

The message is constant. There is no line for a program with its own files route, a `--public` folder that `--read` holds only a part of, a policy that allows the client, or a program without live components.

## How a level is chosen

The policy is read as a browser reads it: the first rule of a name counts, `default-src` stands in for a missing rule, and each policy of a list holds. So `default-src 'self'` and `frame-ancestors 'none'` write no line.

| Level | When |
| --- | --- |
| `allowed` | No rule for it, or the rule has `'self'` or `*` |
| `stops` | The rule has only quoted words (`'none'`, `'unsafe-inline'`, a nonce or hash), `'strict-dynamic'` for the script, or a `sandbox` without scripts of its own site |
| `may` | An address or scheme that can be the site's own, or `require-trusted-types-for` |

## How it works

The compiler knows the policy, the live components and whether routes send files. It puts one byte beside the program (`Ahead`), which a built program carries too, also through both standalone emitters. The host knows the folders and writes the lines when the listener starts.

## Reproduce

```sh
cargo test --features host --test it start_notices
cargo test --features host,fast-build --test it start_notices
cargo test --features host --bin kscript modules::http
```

The tests look at the fields, not the words. The component and routes libraries in them are stand-ins: the pinned catalogue has no live components yet.

## Not covered

| Gap | |
| --- | --- |
| A policy that changes while a development server reloads | No second line |
| A handler that writes its own `Content-Security-Policy` | Not checked |
| Browsers | The levels come from the CSP rules, not from a browser run |
