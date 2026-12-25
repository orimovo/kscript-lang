# Bytes in and out

Unreleased, `host` builds. Security-relevant: new host operations, two new delegations, a new form reader and larger bodies.

| What | Where | Rows |
| --- | --- | --- |
| Read, write, replace and append bytes, whole or a part | [guide](../docs/storage.md), `kscript/io` 0.3.0 | 05-022, 10-089, 12-010 |
| A handler answers with bytes, or with a file of any size below `--read` | [guide](../docs/http.md#files) | 06-046 |
| A form with files reaches a typed handler (`http.Upload`) | [rules](../docs/security.md#files-from-outside) | 06-036, part of 07-023 |
| Bytes of another server, and a download that goes into a file | `kscript/client` 0.1.0-rc.6 | 06-058, 05-050, 05-052 |
| Files that go with a mail | [guide](../docs/mail.md#attach-a-file), `kscript/mail` 0.1.0-rc.8 | 11-008, partly |

| New operation | Who |
| --- | --- |
| `hostReadBytes` | `read`. `hostWrite`, `hostReplace` and `hostAppend` take bytes as well as text |
| `hostFileInfo` | The application, or a package with `read`, through `kscript/http` |
| `hostSendFile`, `hostSendRange`, `hostReceiveRaw`, `hostBodyAccept`, `hostBodyParts`, `hostBodyBytes` | The reviewed `kscript/http` adapter |
| `hostBodySave` | The same, and the application or a package that may write |
| `hostServiceBytes` | `service` |
| `hostServiceSave`, `hostServiceReplace` | `service`, and `write` or `edit` |

⚠️ Changed for existing programs:

| Before | Now |
| --- | --- |
| A body has up to 524,288 bytes | 917,504 |
| A body that is not UTF-8 answers 400 | Text types still do. Any other type reaches the handler, with `request.bytes` |
| `web.form` refuses `multipart/form-data`, and a picture in it is a 400 | A route whose type names files takes it. The guards of a route with a form over 1 MiB run twice |
| `client` answers and bodies stop at 512 KiB | 917,504 bytes for an answer with `maxBytes:`, 1 MiB for a body |

**Order.** This change first, then `feat/binary-data` in kscript-libraries, whose reviewed adapters are pinned here, then a release of `kscript-services` 0.1.0-rc.20 and the catalogue raise. An older `kscript-services` answers `unavailable` to the new calls, and nothing is sent. After the raise, take `fragment` off the new examples in [storage](../docs/storage.md), [http](../docs/http.md) and [mail](../docs/mail.md).

| Not done | Why |
| --- | --- |
| Mail files over 716,800 bytes together, or through a queue | One request to the provider has 1 MiB, one queue entry 65,536 bytes |
| Sending a file over 1 MiB, or a `multipart/form-data` body, from `client` | No row asked for it at high priority (05-048) |
| Files for an action of a component, progress of an upload | 07-023 stays open |
| Scanning what visitors send | [Where to put it](../docs/security.md#files-from-outside) |

Checks: `cargo test --features host,fast-build --bin kscript -- bodies:: service:: system::`, `cargo test --features host,fast-build --test it -- package_authority`, and in kscript-libraries `io_files.py`, `file_answers.py`, `file_uploads.py`, `client_files.py` and `mail.py` under `tests`, each in the VM and in a built program.

| Measured by CI at `67a6110a` | Figure | Limit |
| --- | ---: | ---: |
| Production CLI, `x86_64-unknown-linux-musl` | 2,734,400 bytes, as before | 3,000,000 |
| Production CLI, host target | 2,885,232 bytes | 3,000,000 |
| Peak memory of the built starter | 4,140 KiB | 4,149 KiB |
| Instructions for the `html` request of the issues app | 372,951 | 373,954 |

⚠️ The last two are near their limit, and a run of the same check failed at 4,172 KiB. Other branches without this change measured 3,956 to 4,108 KiB on the same day, against a baseline of 3,772 from 23 December. The baseline stays as it is: whoever raises it decides that for all of these changes.

In a browser (Chromium 159, macOS): a form with a picture of 2,701,788 bytes and a second one arrived unchanged, and a PNG, a PDF and a text opened with `show`.

An [independent security review](../SCRATCHPAD.md) followed. It changed these rules:

| Before | Now |
| --- | --- |
| A form over 1 MiB was read after the guards of the route | After the handler's other parameters and its own `->can` too |
| Eight such forms arrive at a time | Eight are there at a time, until their requests end, and four from one address |
| Files in a list did not count for the largest form | They do, up to 16 |
| Part heads up to 2 MiB in all | 64 KiB |

Not run: sound and video in a browser, Firefox and Safari, and a real mail account.
