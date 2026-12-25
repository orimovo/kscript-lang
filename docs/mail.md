# Mail

Write a mail, send it now or from a queue, and look at it in a test with `kscript/mail`. The program says what the mail is. A separate program, `kscript-services`, knows the mail server, the password and who may be the sender.

⚠️ Needs a KScript newer than 0.16.0.

## Set up

```sh
kscript lib add kscript/service@rc
kscript lib add kscript/terminal@rc
kscript lib add kscript/mail@rc
```

In `kscript.json`, add `"service": true` to the record of `kscript/mail`. Then run `kscript lib get`.

To try it, save the `kscript-services` file for your system from the [library releases](https://github.com/orimovo/kscript-libraries/releases) beside `kscript`, as `kscript-services`.

## Your first message

```kscript service
import "kscript/mail" as mail

let sent = mail.compose(from: "shop@books.test", to: "joan@shop.test", subject: "Welcome", text: "Hi Joan")->send()
if not sent.accepted { echo sent.code }
```

```sh
kscript lock main.kscript
kscript run main.kscript --service local --locked
```

With no mail settings nothing leaves the machine: who, the subject and the text are printed on standard error. A mail needs a sender: `from:`, or `mail.from` in the settings.

## Send real mail

Put a mailer in `kscript-services.json` beside your own copy of the provider, and keep the password in a file that only you may read.

```json
{
  "mail": {
    "default": "shop",
    "from": { "email": "shop@books.example", "name": "Books" },
    "mailers": {
      "shop": { "transport": "smtp", "host": "smtp.books.example", "user": "shop", "passwordFile": "/srv/books/private/smtp.key" },
      "bulk": { "transport": "sendgrid", "keyFile": "/srv/books/private/sendgrid.key" }
    }
  }
}
```

```sh
kscript run main.kscript --service /srv/app/bin/kscript-services --locked
```

The [provider's guide](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md#send-mail) has every option, also for a local inbox such as Mailpit.

| `mail.default` | What `send` does | `sent.via` |
| --- | --- | --- |
| `log`, or no settings | Prints the mail on standard error | `log` |
| `fake` | Keeps the mail for a test | `fake` |
| The name of a mailer | Sends it | that name |

## Common tasks

### People and files

```kscript service
import "kscript/mail" as mail

let sent = mail.compose(to: "ann@shop.test", name: "Ann", subject: "Your invoice", html: "<p>Thank you, Ann.</p>")
    ->from("billing@shop.test", name: "The Shop")
    ->cc("bo@shop.test", name: "Bo")
    ->bcc("archive@shop.test")
    ->replyTo("help@shop.test")
    ->attach("may.csv", "Tea;4.00"->toBytes())
    ->send(mailer: "bulk", timeout: 10s)
echo sent.accepted
```

| Part | Rule |
| --- | --- |
| `text`, `html` | One is enough. From HTML alone the provider makes the text. Escape what people typed, or use a `mail` block |
| `from` | Required unless the settings name a sender. A real mailer refuses a sender that is not in `mail.from` or `mail.allowFrom` |
| `to`, `cc`, `bcc` | 50 people together. Nobody sees `bcc` |
| `attach(name, data)` | 8 files, 716,800 bytes together. The end of the name gives the type |

### A mail with a name

A `mail` block holds the templates. Fields fill the `{field}` places. Use single quotes so KScript leaves the braces alone.

```kscript service
import "kscript/mail" as mail

mail Welcome(from: "shop@books.test", subject: 'Welcome, {name}', html: '<p>Hi {name}, <a href="{link}">start here</a>.</p>') {
    to: email,
    name: string,
    link: string
}

echo Welcome->send(to: "ann@shop.test", name: "Ann", link: "https://shop.test/start").accepted
echo Welcome->message(to: "bo@shop.test", name: "Bo <b>", link: "/start").html
```

`send` sends it and `message` gives the mail itself, to add people or files. A missing or wrong field is a compile error. Values are escaped in `html`.

### Send in the background

A page stores the mail and is done. A worker sends it, tries again when that fails and keeps the reason. Set up the [queue](queues.md#set-up) packages too, with `"service": true` on `kscript/queue`. Your own settings also need `jobs`, the queue's database.

```kscript service
import "kscript/mail" as mail
import "kscript/queue" as queue

queue Letters {}
queue Outbox(retries: 5, backoff: 1m, deadLetter: Letters) {}

let note = mail.compose(from: "shop@books.test", to: "ann@shop.test", subject: "Your order", text: "Thank you, Ann.")
echo note->queue(on: Outbox, key: "order-42")

// The worker does this, usually in a program of its own.
let result = queue.work(Outbox, fn(job) => mail.deliver(job), maxIdlePolls: 1)
echo result.status
```

| Question | Answer |
| --- | --- |
| Where is the mail? | In the provider's `state` file, with its files. The queue has only its name |
| How long? | Until it was sent, or `mail.keepDays` (7) |
| With a `key`? | The same mail again adds nothing while the first waits |
| Can it come twice? | Only when the connection ended before the answer, or the worker or provider died while sending |
| Failed? | `Outbox->failures()` has the code and the server's number. `Outbox->rerunAll()` tries again |
| Workers on several servers? | ⚠️ Not yet. The worker needs the same `state` file |

### Test it

`mail.fake()` starts with an empty box, and no mail leaves the machine.

```kscript test
import "kscript/mail" as mail

mail.fake()
let sent = mail.compose(from: "shop@books.test", to: "ann@shop.test", subject: "Hi", text: "Hi Ann")->send()
assert(sent.accepted)
assert(mail.hasSent("ann@shop.test"))
assert(mail.sent()[0].subject == "Hi" and mail.queued().length == 0)
```

Put it in a file ending `.test.kscript` and run `kscript test --service local`. `mail.fake()` throws where real mail is sent.

### Hear about failures

```kscript service
import "kscript/mail" as mail { reported }

fn checkout(order: int): string->reported("checkout") {
    if order < 1 => throw Payment "No such order"
    return "Paid"
}
echo checkout(7)
```

`->reported()` mails a failure of the function and passes it on. `mail.report(err, where: "checkout")` does the same for an error that you caught. `mail.errors` in the settings says who gets it.

## When a send fails

A mail that breaks a rule throws `MailError` before anything is sent. A server that says no does not throw.

| `sent.code` | Meaning |
| --- | --- |
| Empty | Accepted. That does not say that it arrived |
| `refused` | The server said no, with its number in `sent.status`. Nobody got it |
| `mailer`, `sender` | No such mailer, or this sender is not allowed |
| `limit`, `busy` | More than `mail.maxPerMinute`, or eight sends at once. Try later |
| `tls`, `auth`, `network`, `timeout` | Nothing was sent |
| `unknown` | The connection ended after the mail and before the answer. ⚠️ It can have been sent |

Not here: pictures inside the HTML, DKIM, sign-in with OAuth, and news about delivery.

Reference: [kscript/mail](https://kscript.orimovo.co.uk/docs/lib/mail/).
