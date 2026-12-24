# Desktop alerts and confirmations

`kscript/desktop` shows a short alert or yes/no dialog on a local Linux display. It does not build windows, forms or menus; for a richer interface, write a web application.

## What you need

| Need | Detail |
| --- | --- |
| System | Linux. Other systems answer `unavailable` |
| Display | X11 with `/usr/bin/xmessage`, or Wayland with `/usr/bin/zenity` |
| Provider | The `kscript-services` program, downloaded separately from the [library releases](https://github.com/orimovo/kscript-libraries/releases) |
| Packages | `kscript/service` and `kscript/desktop` |

Use it in a trusted program on your own desktop. Do not use it in a web worker.

## Smallest example

Save this as `main.kscript`.

```kscript service
import "kscript/desktop" as desktop

let answer = desktop.confirm("Notes", "Save this draft?")
if answer == desktop.Answer.accepted {
    echo "Save requested"
}
```

## Set it up

1. Add the two packages. They are pre-releases, so name the `rc` channel.

```sh
kscript lib add kscript/service@rc
kscript lib add kscript/desktop@rc
```

2. In `kscript.json`, add `"service": true` to the `kscript/desktop` dependency. Keep the other fields that `lib add` wrote.

3. Record the change.

```sh
kscript lib get
kscript lock main.kscript
```

4. Download the `kscript-services` file for your Linux machine. Check it against the release checksum, put it in a private directory and make it executable.

5. Beside it, create `kscript-services.json` with mode 0600. For X11, use your real display number and authority file.

```json
{"desktop":{"backend":"x11","display":":0","xauthority":"/home/alex/.Xauthority"}}
```

For Wayland, give the absolute socket path.

```json
{"desktop":{"backend":"wayland","socket":"/run/user/1000/wayland-0"}}
```

6. Run with the provider's absolute path.

```sh
kscript run main.kscript --service /opt/kscript/kscript-services --locked
```

A built program needs the same grant.

```sh
kscript build main.kscript --out notes --locked
./notes --service /opt/kscript/kscript-services
```

## Show an alert

`alert` has a single button. Both functions take a title, a message and an optional `seconds`.

```kscript service
import "kscript/desktop" as desktop

let shown = desktop.alert("Backup", "The copy has finished.\nYou can unplug the drive.", seconds: 3)
echo shown
```

## Handle every answer

The script waits for the dialog. Both functions return an `Answer`. Act only on `accepted`, and treat everything else as "no".

| Answer | Meaning |
| --- | --- |
| `accepted` | The user pressed OK |
| `cancelled` | The user refused or closed a confirmation |
| `timeout` | Nobody answered in time |
| `denied` | The provider configuration does not allow dialogs |
| `invalid` | The text is empty, too long or has control characters |
| `unavailable` | No usable display or dialog program, or the system is not Linux |
| `protocol` | The provider sent an unexpected reply |

```kscript service
import "kscript/desktop" as desktop

fn mayDelete(name: string): bool {
    let answer = desktop.confirm("Delete", "Delete the draft {name}?")
    if answer == desktop.Answer.accepted => return true
    echo "Kept: {answer}"
    return false
}

if mayDelete("notes") {
    echo "Deleting"
}
```

Two failures are errors rather than answers. Running without `--service` stops with `KS_GRANT`. A provider that cannot be run or does not reply stops with `KS_SERVICE`.

## Limits

| Item | Limit |
| --- | --- |
| Title | 128 bytes, no line breaks |
| Message | 2,048 bytes. Line feeds are the only control characters allowed |
| `seconds` | 1 to 4, default 4 |
| Window title | Always `KScript`. Your title appears inside the dialog |

On Wayland, dialog text can appear in the local process list. Keep secrets out of it.

## Permissions

Installing the package grants nothing. A dialog needs all three of `"service": true` in your manifest, `--service` when you run, and a `desktop` entry in the provider configuration. Scripts cannot choose the program, display or options.

The provider configuration is shared by every service-enabled library in the application. See [optional service processes](security.md#optional-service-processes).

## Reference

See [kscript/desktop](https://kscript.orimovo.co.uk/docs/lib/desktop/).
