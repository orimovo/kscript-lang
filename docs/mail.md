# Mail

`kscript/mail` builds an email for one recipient, checks it, and sends it through the SendGrid Mail Send API. You can test it with an in-memory mailbox and queue it as a background job.

## Set up

```sh
kscript lib add kscript/service@rc
kscript lib add kscript/http@rc
kscript lib add kscript/client@rc
kscript lib add kscript/json@rc
kscript lib add kscript/csv
kscript lib add kscript/mail@rc
```

In `kscript.json`, add `"service": true` to the `kscript/client` and `kscript/mail` entries. Then run `kscript lib get` and `kscript lock main.kscript`.

## Your first message

This records a message and sends nothing.

```kscript service
import "kscript/mail" as mail

let note = mail.compose("hello@example.test", "jo@example.test", "Welcome", "Hi Jo")
let outbox = mail.fake()->record(note)
echo outbox->hasSent("jo@example.test")
```

```sh
kscript run main.kscript --locked
```

It prints `true`. `compose` takes the sender, recipient, subject and plain text body. Optional `html:` and `replyTo:` add an HTML part and a reply address. Addresses are the native `email` type.

## Common tasks

### Declare a typed message

A `mail` block holds the templates. Fields fill the `{field}` places. Use single quotes so KScript leaves the braces alone.

```kscript service
import "kscript/mail" as mail

mail Welcome(from: "hello@books.test", subject: 'Welcome, {name}', text: 'Hi {name}, thanks for joining.', html: '<p>Hi {name}</p>') {
    to: email,
    name: string
}

let note = Welcome->message(to: "ann@books.test", name: "Ann")
let outbox = Welcome->capture(mail.fake(), to: "bo@books.test", name: "Bo")
```

A `to` field of type `email` is required. A wrong type or unknown field is a compile error.

### Send it

The API key stays in a file or other protected setting, never in your source. Add `kscript lib add kscript/io` to read one.

```kscript service
import "kscript/io" as io
import "kscript/mail" as mail

mail Welcome(from: "hello@books.test", subject: 'Welcome, {name}', text: 'Hi {name}') {
    to: email,
    name: string
}

let key = io.readText("mail.key")->trim()
let result = Welcome->deliver(to: "ann@books.test", name: "Ann", apiKey: key)
if result.accepted { echo "Accepted" } else { echo result.code }
```

Put `{"origins":["https://api.sendgrid.com"]}` in `kscript-services.json` beside the provider (see [queues](queues.md#set-up) for how to install it). Then grant the folder holding the key and the provider.

```sh
kscript lock main.kscript
kscript run main.kscript --read /srv/app/secrets --service /srv/app/bin/kscript-services --locked
```

For the EU region, pass `origin: "https://api.eu.sendgrid.com"` and list that origin instead. To send a composed message, use `note->send(key)`.

`accepted` is true only for HTTP 202. Delivery to the inbox happens later and is not reported. Nothing retries automatically, and after a timeout the outcome can be unknown.

### Attach a file

⚠️ Needs a KScript newer than 0.16.0.

```kscript fragment
import "kscript/io" as io
import "kscript/mail" as mail

let note = mail.compose("shop@books.test", "ann@books.test", "Your invoice", "Hi Ann")
    ->attach("Invoice May.pdf", io.readBytes("invoice.pdf"))
let result = note->send(io.readText("mail.key")->trim())
```

Up to 8 files with 716,800 bytes together. The end of the name says what kind of file it is. A mail with files cannot be stored in a queue: store the name of the file, and attach it in the worker.

### Send in the background

Queue the finished message as text, then let a worker script read the key and send it. Set up the [queue](queues.md#set-up) packages as well, with `"service": true` on `kscript/queue`.

The web app or script that creates the mail runs this.

```kscript service
import "kscript/mail" as mail
import "kscript/queue" as queue

let note = mail.compose("hello@books.test", "ann@books.test", "Welcome", "Hi Ann")
queue.enqueue("outbox", note->payload(), key: "welcome-ann")
```

The worker runs this. It has the key; the queued text does not.

```kscript service
import "kscript/io" as io
import "kscript/mail" as mail
import "kscript/queue" as queue

let key = io.readText("mail.key")->trim()
let worker = queue.worker("outbox")
for turn in 0..100 {
    let job = queue.next(worker)
    if job == null => break
    let result = mail.restore(job?.payload ?? "")->send(key)
    if not queue.finish(job, result.accepted) => throw Mail "The job lease expired"
}
```

`finish` removes the job on success and retries it after 30 seconds otherwise. A queued mail is plain text and must be under 8,192 encoded characters. A job can run twice after a crash, so a recipient can receive two copies.

A typed [job](queues.md#a-first-job) handler cannot read a key file or an environment variable, so use this pattern for mail that needs a key.

### Test it

```kscript test
import "kscript/mail" as mail

mail Welcome(from: "hello@books.test", subject: 'Welcome, {name}', text: 'Hi {name}') {
    to: email,
    name: string
}

let outbox = Welcome->capture(mail.fake(), to: "bo@books.test", name: "Bo", queued: true)
assert(outbox->hasSent("bo@books.test"))
assert(outbox.queued.length == 1)
```

Put `assert` checks in a file ending `.test.kscript` and run `kscript test`. The fake only sees messages you give it. It does not intercept `send` or `deliver`, so keep test code on the fake path.

## Safety checks

The library refuses a bad message with `MailError` before anything is sent:

- A blank subject, one over 256 characters, or one with line breaks or direction-changing characters.
- A blank text body, or bodies over 65,536 characters together.
- An unknown or unclosed `{placeholder}`.
- An unsafe link: a value that starts an HTML attribute, such as `href="{url}"`, must be `http`, `https`, `mailto` or relative.

Values are HTML-escaped in `html`, not in plain text. A `hidden` value in a template stops with `KS_HIDDEN`.

## Limits

| Not supported | Instead |
| --- | --- |
| SMTP, including a local Mailpit inbox | SendGrid over HTTPS |
| CC, BCC, several recipients | One message per recipient |
| Files over 716,800 bytes together | Send a link |
| Template files or views | The `mail` block templates |

The only other accepted origin is `http://127.0.0.1:PORT`, for a local test server.

Reference: [kscript/mail](https://kscript.orimovo.co.uk/docs/lib/mail/) and [kscript/client](https://kscript.orimovo.co.uk/docs/lib/client/).
