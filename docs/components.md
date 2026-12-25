# Components

A component is a live piece of a page: some values, a view and the actions a visitor may run. It keeps its own values between clicks. You write no store, no route, no token and no JavaScript.

Components come from [kscript/component](https://kscript.orimovo.co.uk/docs/lib/component/). They are experimental and need the developer `kscript`. For plain pages, use [views](web.md).

## Smallest component

````kscript service
import "kscript/component" as component
import "kscript/routes" as routes
import "kscript/view" as view

component Counter {
    count: int = 0

    action add() => {count: count + 1}

    ```html
    <button on:click={add}>Count is {count}</button>
    ```
}

fn home() => ```html
    <h1>Hello</h1>{Counter()}
```

routes { get("/", home) }
````

`{Counter()}{Counter(count: 5)}` puts two on the page. Each keeps its own count. A component that keeps nothing needs no field.

Add the packages with `kscript lib add`, and [one line of policy](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-component/README.md) so that the browser may load the script. Without the script, each button is a plain form that loads the page again.

| Generated | Meaning |
| --- | --- |
| `Counter(count: 5)` | The live component as markup. Name the fields to start from. One with a default may be left out |
| `Counter.Action` | An enum of the `action` methods. Nothing else can be called from a page |
| `Counter.apply(state, action, input)` | Runs an action and returns the next state, for a test or a script |
| `Counter.view(state)` | The markup of that state. A page needs `Counter(..)`: only that one can be pressed |

## Run an action

| Write | Meaning |
| --- | --- |
| `action name(...)` | Returns only the fields it changes. A plain `fn` is private |
| `on:click={add}`, or `on={add}` | A button that runs it |
| `on:click={remove(item.id)}` | With values that the page chose. No form for each row |
| `<form on:submit={save}>` | With what the visitor typed. Each parameter needs one input |
| `on:click={draw}` | Only draws again |
| `computed name(): Type` | A value worked out from fields, read as `{name()}` |
| `->can(policy)` | Refuses an action unless the policy allows it |

````kscript more
struct Item { id: int, name: string }

fn stock(): list<Item> => [{id: 1, name: "Tea"}, {id: 2, name: "Bread"}]

component Basket {
    gone: list<int> = []
    computed items(): list<Item> => stock()->filter(fn(item) => not (item.id in gone))

    action remove(id: int) => {gone: gone->push(id)}

    ```html
    <ul><k:for item in items()>
      <li data-key="{item.id}">{item.name} <button on:click={remove(item.id)}>Remove {item.name}</button></li>
    </k:for></ul>
    ```
}
````

The server runs `remove(1)` only if the page, drawn again for this visitor, still offers that button. Nobody can send `remove(99)`.

## Read inputs

`bind={title}` is the parameter `title` in a form, and the field `title` anywhere else.

````kscript more
fn books(): list<string> => ["Dune", "Emma", "Ulysses"]

component Search {
    query: string = ""
    computed found(): list<string> => books()->filter(fn(title) => title->lower()->contains(query->lower()))

    ```html
    <label>Search <input type="search" bind.live={query} bind.address></label>
    <ul><k:for title in found()><li>{title}</li></k:for></ul>
    ```
}
````

| Write | When it is sent |
| --- | --- |
| `bind={query}` | With the next press |
| `bind.live={query}` | 250 ms after the last key. At once for a select or a tick box |
| `bind.live.500ms={query}` | After your own wait |
| `bind.change={query}` | When the value is complete |
| `bind.blur={title}` | When the visitor leaves the input, to check it |
| `bind.live={query} bind.address` | Also puts the value in the address, so that a link keeps it |

| Control | Type |
| --- | --- |
| Text, `textarea`, a date | `string`, `int`, `float` or a type with rules |
| `type="number"` | `int`, `float`, or `int?` when it may be blank |
| One tick box | `bool` |
| Tick boxes with a `value`, `select multiple` | A list |
| Radio buttons, `select` | An enum, `string` or `int` |
| `type="file"` | `http.Upload`, or a list of them with `multiple` |

A control that cannot send its type is a build error that names the one to use. `{error(title)}` shows what is wrong with an input. The [package guide](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-component/README.md) has a whole form and files with progress.

## Act on what happens

`on:EVENT={action}` on any element runs an action by itself. The build checks the call, the event and its words.

````kscript more
component Note {
    text: string = ""
    help: bool = false

    action save(text: string) => {text: text}
    action show() => {help: true}
    action hide() => {help: false}

    ```html
    <form on:submit={save} on:input.1s={save}>
    <label>Note <textarea bind={text}></textarea></label> <button>Save</button>
    </form>
    <p on:keydown.ctrl.k.page={show} on:keydown.escape.page={hide}>{help ? "Escape closes this" : ""}</p>
    ```
}
````

| Write | When it runs |
| --- | --- |
| `on:keydown.enter`, `on:keydown.ctrl.k.page` | That key, in the element or anywhere on the page |
| `on:input.500ms`, `on:change` | Something in it was typed or chosen. On a form with the same action as `on:submit`, the form saves itself |
| `on:focus`, `on:blur`, `on:press`, `on:release`, `on:dblclick`, `on:close`, `on:cancel` | As in the browser |
| `on:load`, `on:visible`, `on:every.5s` | At first, when it comes into view, and every 5 seconds while it is drawn |
| `.once`, `.limit.2s`, `.self` | Once, not again for 2 seconds, and not for something inside it |

An event fills the inputs that it knows by name: `key`, `value`, `x` and `y`, `item` and `at`.

## Put components in components

Each keeps its own values. `on:done.Row.add={heard}` runs `heard` when a `Row` inside this component has finished `add`. It takes the inputs of the same name.

````kscript more
component Row {
    id: int
    count: int = 0

    action add(times: int) => {count: count + times}

    ```html
    <button on:click={add(1)}>Row {id} is {count}</button>
    ```
}

component Rows {
    total: int = 0

    action heard(times: int) => {total: total + times}

    ```html
    <ul on:done.Row.add={heard}><k:for id in [1, 2]><li>{Row(id: id)}</li></k:for></ul>
    <p role="status">{total} in all</p>
    ```
}
````

A row is known by its `id`, so it keeps its count when the list is sorted. `on:done.Row.add.page` hears every row on the page.

## Drag, wait and go on

| Write | Effect |
| --- | --- |
| `<li drag.card={card.id}>` | A person can drag it, or move it with Alt and an arrow key |
| `<ol on:sort.card={place}>` | `action place(item: int, at: int)` gets what was dropped, and where |
| `<p on:drop.card={erase}>` | `action erase(item: int)` |
| `{Sales(year: 2026, later: "Loading sales")}` | The part and its arguments run when the text comes into view |
| `component.go(routes.url(show, id: 7))` in an action | The browser goes to that page of this site |
| `component.download("sales.csv", data)` in an action | Gives a file |
| `{component.links()}` in the layout | Links of the site without a full load |

The [package guide](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-component/README.md) has an example of each, and the signs for loading, unsent text and no connection.

## Give it a window or terminal look

`html` is the page. `look NAME` draws the same component for the library you imported as `NAME`.

````
component RecipeCard {
    title: string
    likes: int = 0

    action like() => {likes: likes + 1}

    ```html
<h3>{title}</h3><button on={like}>Like ({likes})</button>
    ```

    look ui => ui.column([
        ui.text(title, variant: "title"),
        ui.button("Like ({likes})", like),
    ])
}

let card: RecipeCard = {title: "Pancakes", likes: 0}
let done = ui.window("Recipe", card, RecipeCard.ui)
````

| Write | Meaning |
| --- | --- |
| `look ui => ...` | One expression. Use `look ui { ... return x }` for more |
| `like` | The action as a function. A button calls it and the window shows the state it returns |
| `RecipeCard.ui` | The look as a function of the state |
| `{title: "Pancakes", likes: 0}` | The first state. Write every field, one with a default too |
| No `html` | Fine. A component may have only looks |

A library draws components when it exports `look`. See [looks](language.md#looks-for-windows-and-terminals) for the rules.

## What the server checks

A press posts to the page itself. The page function runs again with its guards, for the visitor who asks.

| Rule | Reason |
| --- | --- |
| Only what the page offers now can run | A button that is gone, disabled or for someone else answers 403 |
| Changed fields travel in the page, signed | They fit only this component, page and visitor, for 12 hours |
| What the page passed in and an action reads must still be the same | Else 409, and the page is drawn again. So `Row(id: 1)` never removes the row that took its place |
| ⚠️ Signed is not secret | A visitor can read a changed field in the source of the page |
| A `hidden` or `private` field, and a model that is not exposed, never travel | An action that changes one does not build. Keep the id instead |
| Only an item that the page shows now can be dropped, and only where the page takes it | Else 403 |
| ⚠️ The page function runs twice for each press, and up to four times | Change data in actions only |

Set `KSCRIPT_SECRET` to at least 32 random characters when you run more than one process, or want open pages to outlive a restart. See [security](security.md#live-components).

## Share between files

`export component` lets another file use the component, its state type, `Action`, `apply` and `view`. Its private methods stay private.

## Test a component

Actions are plain functions. Call `apply` and check the result.

````kscript test
import "kscript/component" as component
import "kscript/view" as view

component Counter {
    count: int = 0

    action add() => {count: count + 1}

    ```html
    <button on:click={add}>{count}</button>
    ```
}

fn testAdd() {
    let now: Counter = {count: 1}
    assert(Counter.apply(now, Counter.Action.add, {}).count == 2)
}
````

Save it as `counter.test.kscript` and run `kscript test`.

## Limits and permissions

| Item | Rule |
| --- | --- |
| Grant | None for the component itself. Routes need `"listen": true` |
| Build | `component` blocks need a developer build. The production `kscript` does not lower them |
| State | At most 16 KiB for each component. Keep an id and read the rest when the page is drawn |
| Not available yet | Text that arrives bit by bit in one action |
| One inside another | Not in a form with `on:submit`, and not right inside `table` or `tr` |
| Markup | No `formaction`, `formmethod` or `<base>` in a component view (`KS_VIEW`) |
