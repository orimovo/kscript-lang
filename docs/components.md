# Components

A component is a typed state, a view and the actions a page may call. Forms post to your server, so it works without JavaScript.

Components come from [kscript/component](https://kscript.orimovo.co.uk/docs/lib/component/). They are experimental and need the developer `kscript`. For plain pages, use [views](web.md).

## Smallest component

````kscript
import "kscript/component" as component
import "kscript/html" as html
import "kscript/http" as http
import "kscript/query" as query
import "kscript/router" as router
import "kscript/view" as view
import "kscript/web" as web

component Counter {
    count: int

    action add(by: int) => {count: count + by}

    ```html
    <form on:submit={add}><input name="by" value="1"><button>Count: {count}</button></form>
    ```
}

let key = component.key("counter", "a"->repeat(64), 0)
let shown = Counter.view({count: 1}, key)
let next = Counter.apply({count: 1}, Counter.Action.add, {by: "2"})
echo next.count
````

It prints `3`. The extra imports are the packages that `kscript/component` uses. Listing them lets one file check on its own. In a project, add them with `kscript lib add`.

| Generated | Meaning |
| --- | --- |
| `Counter.Action` | An enum of the `action` methods. Nothing else can be called from a page |
| `Counter.apply(state, action, input)` | Returns the next state. It stores nothing |
| `Counter.view(state, key)` | The markup. The key is needed when the view has `on:submit` |

## Write actions and inputs

````kscript
import "kscript/component" as component
import "kscript/html" as html
import "kscript/http" as http
import "kscript/query" as query
import "kscript/router" as router
import "kscript/view" as view
import "kscript/web" as web

type Title with [string] { max: 80 }

component Rename {
    title: string
    computed caption(): string => "Rename {title}"
    action rename(title: Title) => {title: title->toString()}
    action clear() => {title: "Untitled"}

    ```html
    <form on:submit={rename}>
      <label>{caption()} <input bind={title} value="{title}"></label><button>Save</button>
    </form>
    <button on:click={clear}>Clear</button>
    ```
}
````

| Write | Meaning |
| --- | --- |
| `action name(...)` | Returns only the fields it changes. A plain `fn` is private |
| `<form on:submit={name}>` | A real POST form for one action, with its hidden fields |
| `<input bind={title}>` | Names an input of that action. A form binds all of them or none |
| `on={clear}` or `on:click={clear}` | A submit button for an action with no inputs |
| `action add(by: int, live: bool, tags: list<string>)` | Inputs are read [like form fields](language.md#read-a-form). A blank `int` is refused |
| `computed name(): Type` | A value worked out from fields, read as `{name()}` |
| `->can(policy)` | Refuses an action unless the policy allows it |

A bad input is a `Validation` failure and the action does not run. `component.inputErrors(err)` turns it into a map of field names to failed checks. See [component actions](language.md#component-actions) for the full rules.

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

## Handle the post safely

Your server does the trust work. In order:

1. Check the session, CSRF token and origin. [Sign-in](auth.md) does this with `auth.browserPost`.
2. Load the state from your own store. Never build it from the request.
3. Split the posted values with `component.submission(values, ["csrf", "revision"])`.
4. Turn the action text into `Counter.Action`, then call `apply`.
5. Write the result only if the stored revision still matches.
6. Redirect, or show the page again.

`component.form(path, controls, content)` wraps a view in a form that posts to your own path, with your tokens as hidden fields.

## Update in place (optional)

`component.enhanced` or `component.region` marks a part of a page. A small script then sends the same form and swaps the answer in. It never guesses a result or retries a POST. Without the script the form still works.

| Server side | Use |
| --- | --- |
| `component.asked(request, id)` | True when the script wants one component |
| `component.partial(content, status)` | Answer with just that component |
| `component.policy` | The `Content-Security-Policy` to declare and send |

The script is `component.js`, served from your own site. The issue tracker template ships it in `public/`. See it all working with:

```sh
kscript make app tracker --issues
```

## Share between files

`export component` lets another file use the state type, `Action`, `apply` and `view`. Its private methods stay private.

## Test a component

Actions are plain functions. Call `apply` and assert on the result.

````kscript test
import "kscript/component" as component
import "kscript/html" as html
import "kscript/http" as http
import "kscript/query" as query
import "kscript/router" as router
import "kscript/view" as view
import "kscript/web" as web

component Counter {
    count: int

    action add(by: int) => {count: count + by}

    ```html
    <button>{count}</button>
    ```
}

fn testAdd() {
    let next = Counter.apply({count: 1}, Counter.Action.add, {by: "4"})
    assert(next.count == 5)
}
````

Save it as `counter.test.kscript` and run `kscript test`.

## Limits and permissions

| Item | Rule |
| --- | --- |
| Grant | None for the component itself. Routes need `"listen": true` |
| Build | `component` blocks need a developer build. The production `kscript` does not lower them |
| Not available | No `on:keydown`, drag, timers, file uploads or client state |
| Markup | No `formaction`, `formmethod` or `<base>` in a component view (`KS_VIEW`) |
| Trust | Input is checked before `->can`, so bad input from a refused caller shows `Validation` |
