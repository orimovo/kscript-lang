# Web pages and views

A view is a function that turns typed values into HTML. Slots are escaped for you, and mistakes such as an unknown field stop at `kscript check`.

Views live in [kscript/view](https://kscript.orimovo.co.uk/docs/lib/view/). Routes send them to the browser with [kscript/routes](https://kscript.orimovo.co.uk/docs/lib/routes/).

## Smallest page

Create a project with `kscript make app site --api --database none`, then add the view packages.

```sh
cd site
kscript lib add kscript/html
kscript lib add kscript/view
kscript lock main.kscript
kscript serve --locked
```

Save this as `main.kscript` and open `http://127.0.0.1:8000/`.

````kscript service
import "kscript/routes" as routes
import "kscript/view" as view

view Hello(name: string) {
    ```html
    <p>Hello {name}</p>
    ```
}

fn home(name: string = "you"): view.Html => Hello(name)

routes {
    get("/", home)
}
````

A handler that returns `view.Html` answers 200 as `text/html`. `?name=Ada` fills the parameter. A name of `<b>` shows as text.

## Write a view

A view name starts with a capital letter. You can check a view on its own, without a server.

````kscript service
import "kscript/html" as html
import "kscript/view" as view

view Books(titles: list<string>, note: string? = null) {
    ```html
    <h1 title={note}>Books</h1>
    <k:if (titles.length == 0)><p>No books yet.</p><k:else />
    <ul><k:for title in titles><li>{title}</li></k:for></ul>
    </k:if>
    ```
}

let page: view.Html = Books(["Dune", "<script>"])
echo page
````

| Write | Meaning |
| --- | --- |
| `{expr}` | A value or call, escaped |
| `<k:if c>` `<k:else if c />` `<k:else />` | Branches. Put a comparison in brackets: `<k:if (a > b)>` |
| `<k:for x in xs>` | Loop, also `i in 0..n` and `key, value in map` |
| `<k:match e>` `<k:case p />` | First equal case |
| `<k:let n = e />` | A local inside the view |
| `<k:raw>` | Copied as written, for braces |
| `title={note}` | An allowed attribute. Left out when `null` |

The full rules are in [typed views](language.md#typed-views).

## Layouts and the document

A layout is a view with a `content: view.Html` parameter. `<k:layout>` goes first in the fence, and the rest becomes `content`. `<k:page>` writes the doctype, `<head>` and `<body>` from a typed value.

````kscript service
import "kscript/html" as html
import "kscript/view" as view

view Site(title: string, content: view.Html) {
    ```html
    <k:page view.Page(title: title, lang: "en", styles: ["/static/app.css"])>
      <body><main><h1>{title}</h1>{content}</main></body>
    </k:page>
    ```
}

view About() {
    ```html
    <k:layout Site(title: "About") />
    <p>A small site.</p>
    ```
}

echo About()
````

`view.Page` also takes `description`, `url`, `image`, `alternates`, `icon`, `light`, `dark` and `scripts`. To share a part, call one view inside another: `{Card(book)}`. Export it with `export view` and import its file.

## Keep values safe

| Position | What happens |
| --- | --- |
| Element text and quoted attributes | Escaped |
| `href`, `src`, `action` | `http`, `https`, `mailto`, `tel` or relative. An unsafe value leaves the attribute out and logs a warning. A form that loses its `action` posts to the current page |
| `style="--c:{color}"` | One colour, word, number or gradient |
| `<script type="application/json">{data}</script>` | Written as safe JSON |
| Event attributes and script bodies | Refused (`KS_VIEW`) |

`view.inline(text)` allows `<b>`, `<i>`, `<em>`, `<strong>`, `<code>` and `<br>` only. `view.unsafeRaw(text)` skips escaping. Never pass it user text.

This example is meant to fail, because a value cannot go in an event attribute.

````kscript error
import "kscript/html" as html
import "kscript/view" as view

view Bad(name: string) {
    ```html
    <button onclick="{name}">Go</button>
    ```
}
````

## Forms

A form posts to a route. A handler parameter typed as a struct receives the checked fields.

````kscript service
import "kscript/routes" as routes
import "kscript/view" as view

struct NewBook { title: string }

view Form() {
    ```html
    <form method="post" action="/books">
      <label>Title <input name="title" required></label>
      <button>Add</button>
    </form>
    ```
}

fn form(): view.Html => Form()

fn create(input: NewBook): routes.Redirect {
    echo input.title
    return routes.redirect(books)
}

routes {
    get("/books", form)->name(books)
    post("/books", create)
}
````

A post with a missing field answers 422. A redirect after a post stops a reload from posting twice.

A form sends only text. The struct says what each field is:

| Field | In the form | Reads as |
| --- | --- | --- |
| `pages: int`, `price: float` | `<input name="pages">` | A number |
| `lent: bool` | `<input type="checkbox" name="lent">` | `true` when ticked, else `false` |
| `tags: list<string>` | Checkboxes or a multiple select with one name | A list, also of one value or none |
| `by?: int` | Left blank | Not sent |

See [the full rules](language.md#read-a-form).

### Show a refused form again

`->refused(page)` calls a page of yours with what was typed and a message for each field. A client that did not post from a browser gets JSON. Needs `kscript/routes` 0.6.0-rc.7 and a KScript after 0.16.0.

````kscript fragment
struct NewBook { title: string with { min: 1 }, pages: int, code: hidden string }

view BookPage(form: web.Form) {
    ```html
    <form method="post" action="/books">
      <input name="title" value="{form->old("title")}"> <p>{form->message("title")}</p>
      <input name="pages" value="{form->old("pages")}"> <p>{form->message("pages")}</p>
      <input name="code" type="password"> <p>{form->message("code")}</p>
      <button>Add</button>
    </form>
    ```
}

fn create(input: NewBook): routes.Redirect {
    if input.title == "Dune" => web.refuse("title", "That title is taken")
    return routes.redirect(books)
}

routes {
    post("/books", create)->refused(BookPage)
}
````

To say "that email is taken" beside the other problems, let the type [ask the database](http.md#ask-the-database-about-a-form).

⚠️ A `hidden` or `private` field is never shown again. Mark a field that holds a secret `hidden`. The [guide of kscript/routes](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-routes/README.md#show-a-refused-form-again) has every case.

⚠️ A plain form has no CSRF protection. Anything that changes data for a signed-in person needs a token and an origin check. Use [sign-in](auth.md), which gives you both.

For forms that update one part of a page, see [components](components.md).

## Static files and CSS

`http.serveFile` sends files below `/static/` from the folder you grant with `--public`. Call it before the routes. A program that calls it sends files nowhere else. Without the call, [routes send them by themselves](http.md#files-of-your-site).

```kscript service
import "kscript/http" as http
import "kscript/routes" as routes

let request = http.receive()
if not http.serveFile(request) {
    routes(request: request) {
        get("/") { return "home" }
    }
}
```

```sh
kscript serve --public public --locked
```

`public/app.css` is then at `/static/app.css`. Build `.ks.css` and `.ks.scss` files with [`kscript css`](language.md#stylesheets-kscript-css).

## Limits and permissions

- Routes need `"listen": true` on `kscript/routes` in `kscript.json`, then `kscript lock`.
- Views need no grant.
- A view holds at most 1 MiB of source or output, 4096 slots and 32 nested blocks.
- The server speaks plain HTTP on loopback. Put a TLS proxy in front. See [serving HTTP](security.md#serving-http).
- Responses carry strict headers by default. To load scripts or other sites, declare a [Content-Security-Policy](security.md#loosening-http-defaults).

Also useful: [kscript/html](https://kscript.orimovo.co.uk/docs/lib/html/), [kscript/markdown](https://kscript.orimovo.co.uk/docs/lib/markdown/), [kscript/i18n](https://kscript.orimovo.co.uk/docs/lib/i18n/) and [routes and APIs](http.md).
