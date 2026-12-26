# Full-text search

| You want to search | Use |
| --- | --- |
| Records in your database | [`Book->search(..)`](#search-your-records), in `kscript/orm` |
| A few texts that a program holds | [`kscript/search`](#an-index-in-memory), in memory |
| Very many records, or with typos forgiven | [A search server](#a-search-server), `kscript/search-server` |

## Search your records

The table is the index. There is nothing to build, fill or clear: saving a row is enough.

```kscript next
import "kscript/orm" as orm
import "kscript/database" as database

orm Book { id: orm.Id, title: string, body: string, pages: int }
database.migrate([database.tables([Book])])
Book->create(title: "Café Cosmos", body: "A diner among the stars", pages: 120)
Book->create(title: "Dune", body: "Frank Herbert", pages: 412)

echo Book->search("cafe cosm", [.title, .body])->rows(10)->map(fn(book) => book.title)

let page = Book->search("", [.title])->where(.pages > 100)->orderBy(.pages, desc)->paginate(20, page: "1")
echo page.total
```

It prints `[Café Cosmos]` and `2`. [Set up a database](database.md#set-up) first.

| Rule | |
| --- | --- |
| Words | A row must hold every word, each in any of the fields |
| Match | Part of a word is enough. Letter case and accents do not count |
| Order | The best match first: a word in an earlier field counts for more. After `orderBy` your order comes first |
| No text | `null`, `""` or only spaces keeps every row, so a handler's `q: string?` goes in as it is |
| Filters | `where`, in either order. Owned and soft-deleted rows stay out as in every read |
| Fields | 1 to 8 text fields. A `hidden` field is refused |
| Long input | The first 8 words of the first 512 characters. A word is cut at 64 |
| Size | The database reads every row that `where` leaves |

### Pages from a folder of Markdown

A table can hold documents that are not records of yours. This script fills one from `pages/`, then searches it. Run it again after a page changed.

```kscript next
import "kscript/io" as io
import "kscript/orm" as orm
import "kscript/database" as database

orm Page { id: orm.Id, path: string(unique), title: string, body: string }
database.migrate([database.tables([Page])])

for file in io.list("pages", pattern: "*.md", deep: true).items {
    let text = io.readText(file.name)
    let title = (text->split("\n")->first() ?? "")->replace("# ", "")
    let id = Page->findBy(path: file.name)?.id ?? Page->create(path: file.name, title: title, body: text).id
    Page->update(id, title: title, body: text)
}

for page in Page->search("boil wat", [.title, .body])->rows(10) => echo "{page.title} ({page.path})"
```

With `pages/tea.md` starting `# Making tea` and holding "Boil the water", it prints `Making tea (pages/tea.md)`. Give it the folder with `--read .`. A page whose file is gone stays until you delete its row.

## An index in memory

`kscript/search` is a small index that needs no database and no permissions, for up to 256 short documents.

```sh
kscript lib add kscript/search@rc
```

```kscript
import "kscript/search" as search

let books = search.index()
    ->upsert({id: "b", title: "Dune", body: "Frank Herbert"})
    ->upsert({id: "a", title: "Frank Herbert", body: "Author of Dune"})

let hits = books->query("DUNE")
echo hits.ids   // ["b", "a"]
echo hits.total // 2
```

It needs no permissions. A search returns IDs, so you fetch and show the records yourself.

### Keep the index up to date

An index never changes in place. `upsert` and `forget` return a new one, so keep the result.

```kscript
import "kscript/search" as search

var index = search.index()
index = index->upsert({id: "1", title: "Tea guide", body: "How to brew"})
index = index->upsert({id: "1", title: "Coffee guide", body: "How to brew"})
echo index->query("tea").total // 0

index = index->forget("1")
echo index->query("coffee").total // 0
```

Call `upsert` after you save a record and `forget` after you delete it. `upsert` with a known ID replaces all the old words.

The index is not saved for you. Each run starts empty, so build it from your records when you need it.

### How matching works

- A document must contain every word in the query.
- Case is ignored. Only whole words match.
- A word in the title scores 2. A word in the body scores 1.
- Best scores come first. Equal scores are ordered by ID.
- An empty query finds nothing.

### Pages

```kscript
import "kscript/search" as search

let index = search.index()
    ->upsert({id: "1", title: "Garden notes", body: ""})
    ->upsert({id: "2", title: "Garden plan", body: ""})

let second = index->query("garden", limit: 1, offset: 1)
echo second.ids   // ["2"]
echo second.total // 2
```

`limit` is 1 to 100 and defaults to 20. `offset` is 0 to 256. `total` counts every match, not just the page.

### Who may see a result

The index has no filters. Put only searchable text in it, keep a separate index for each group that must not see the others, and check access again when you fetch each record.

### Limits

| Item | Most |
| --- | --- |
| Documents in one index | 256 |
| ID | 128 characters, not blank |
| Title | 256 characters |
| Body | 4,096 characters |
| Distinct words in a document, title plus body | 256 |
| Query | 512 characters and 16 distinct words |

Going over a limit fails with `SearchError` or a type error.


Reference: [kscript/search](https://kscript.orimovo.co.uk/docs/lib/search/).

## A search server

`kscript/search-server` talks to [Meilisearch](https://www.meilisearch.com/): typos forgiven, any number of records. You run the server, and fill it from your records.

```kscript next
import "kscript/search-server" as searchserver

let books = searchserver.index("books", url: "http://127.0.0.1:7700", key: "a-key-of-your-server")
books->configure(searchable: ["title"], filterable: ["pages"], sortable: ["pages"])
books->fill([{id: 1, title: "Dune", pages: 412}])
let found = books->find("dune", filter: "pages > ?", values: [100], sort: ["pages:desc"])
for hit in found.hits => echo hit.title
```

| Call | Does |
| --- | --- |
| `find(text, filter:, values:, sort:, limit:, page:)` | One page of hits with `total` and `lastPage` |
| `put(rows)`, `forget(id)` | Keep it beside each save and delete of a record |
| `fill(rows)`, `clear()`, `status()` | From a script, with `kscript run`: there is no `kscript search` command |

Name the server's origin in `kscript-services.json`, and keep the key in a setting, such as `searchKey: hidden string`. Changes are done after the server answered. The package's README has the rest.
