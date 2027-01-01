# Databases, models and queries

Keep records in SQLite or PostgreSQL. You describe each table as a typed model with `kscript/orm`, and `kscript db` writes and runs the changes of the tables. `kscript/sql` takes SQL of your own.

⚠️ Needs a KScript newer than 0.16.0.

A script never holds the database address. A separate program, `kscript-services`, opens the database for it.

## Set up

1. Get the `kscript-services` program for your platform from the [library releases](https://github.com/orimovo/kscript-libraries/releases) and check its checksum.
2. Put `kscript-services.json` in the same private folder. On Unix use mode 0600.

```json
{"database": "/srv/books/data/books.sqlite"}
```

3. Add the packages in this order.

```sh
kscript lib add kscript/service@rc
kscript lib add kscript/sql@rc
kscript lib add kscript/orm@rc
kscript lib add kscript/migration@rc
kscript lib add kscript/database@rc
```

4. In `kscript.json`, add `"service": true` to the records of `kscript/sql`, `kscript/orm` and `kscript/database`. Without it the check fails with `KS_GRANT`.
5. Save the new selection, lock and run. Name the service by its absolute path.

```sh
kscript lib get
kscript lock main.kscript
kscript run main.kscript --service /srv/books/bin/kscript-services --locked
```

`kscript serve` takes the same `--service` flag. This needs a KScript build with host support.

## A first example

This program makes the table, saves two rows and reads one back.

```kscript service
import "kscript/orm" as orm
import "kscript/database" as database

orm Book { id: orm.Id, title: string(unique), pages: int = 100 }

database.migrate([database.tables([Book])])

let dune = Book->create(title: "Dune", pages: 412)
Book->create(title: "Emma")

for book in Book->where(.pages > 300)->rows(20) => echo "{book.id}: {book.title}"
```

It prints `1: Dune`. Run it a second time and it stops, because the title is taken. In an application, let [`kscript db`](#migrations) make the tables instead.

## Models

An `orm` block declares the model and a record type with the same name.

| Part | Rule |
| --- | --- |
| `id: orm.Id` | The database numbers the row. For a key of your own write `key: "code"` in the header, and for one of several columns `key: ["shop", "item"]`, with a `kscript/orm` that takes a list |
| Table name | The model name in snake case and plural: `BlogPost` is `blog_posts`. Or write `orm Shelf(table: "shelves")` |
| Field types | `int`, `float`, `bool`, `string`, `email`, `uuid`, `slug`, your own types and enums of text |
| `price: float?` | May be null |
| `pages: int = 100` | Used when you leave the field out |
| `title: string(unique)` | No two rows with the same value |
| `secret: hidden string` | The value stays out of output, logs and JSON |
| `author_id: Author.Id` | The ID of an author, with a foreign key |
| `rule starts < ends` | Checked before anything is saved |

A model only reads and writes its declared fields. The table may have more columns. A model holds at most 64 fields.

## Create, update and delete

```kscript service
import "kscript/orm" as orm

orm Book { id: orm.Id, title: string(unique), pages: int = 100 }

let sea = Book->create(title: "The Sea", pages: 195)
let longer = Book->update(sea.id, pages: 200)
echo "{longer.title}: {longer.pages} pages"

if Book->delete(sea.id) => echo "Gone"
```

It prints `The Sea: 200 pages` and `Gone`.

`create` and `update` give the row back. `update` takes only the fields that change. Each call either works or throws, so there is no code to check:

| Thrown | When | A route answers |
| --- | --- | --- |
| `Type` | A field is missing, or a value breaks its type or a rule | 422 |
| `Validation` | The stored data refuses it. `errors[0].path` names the field, `.code` is `unique`, `reference` or `rule` | 422 |
| `NotFound` | `update` or `save` found no row | 404 |
| `Conflict` | Other rows still need the row you delete, or your own key is taken | 500, so catch it |
| `Unavailable` | The database failed | 500 |

Give a reader an answer of your own with `catch`:

```kscript service
import "kscript/orm" as orm

orm Book { id: orm.Id, title: string(unique), pages: int = 100 }

fn add(title: string): string {
    let book = Book->create(title: title) catch Validation => return "We have {title} already"
    return "Saved {book.title}"
}
echo add("Emma")
```

After the first example it prints `We have Emma already`.

## Read rows

| Call | Gives |
| --- | --- |
| `Book->find(7)` | The book, or null |
| `Book->findBy(title: "Dune")` | The one book that matches, or null. Two matches throw `ModelError` |
| `Book->where(pages: 412)` | Only books with exactly this value |
| `Book->where(.pages > 300 and .title->contains("sea", ignoreCase))` | Only books that pass the condition |
| `Book->search(text, [.title])` | [Books that hold every word](full-text-search.md#search-your-records), best match first |
| `->orderBy(.title)`, `->latest()`, `->oldest(.day)` | The order |
| `->rows(20, offset: 40)` | A list, at most 100 |
| `->paginate(20, page: text)` | `items`, `page`, `lastPage`, `total` and `hasMore` |
| `->count()`, `->sum(.pages)`, `->average(.pages)`, `->min(.pages)`, `->max(.pages)` | One figure |

A condition takes `==`, `!=`, `<`, `<=`, `>`, `>=`, `in`, `and`, `or`, `not`, `startsWith`, `endsWith` and `contains`. Values are always bound, never written into the SQL.

The left side of a test can be worked out from the row: `->lower()` and `->trim()` on a text, `??` for a value that is missing, and `+`, `-`, `*` and `/` on numbers, as in `.title->trim()->lower() == "sea"`, `(.price ?? 0.0) < 9.0`, `.sold * 2 > 10` or `.sold / .stock > 0.5`. `/` gives a float, also for two whole numbers, and a divisor of zero leaves the side with no value, so the row passes no test. Division needs a release later than 0.20.0 and `kscript/orm` 0.1.0-rc.46. This needs a `kscript/orm` that knows it. An older one stops with an error. `->lower()` there folds the letters A to Z only.

`where` also narrows `update` and `delete`. Use it to stop one user changing another's row: `Post->where(author_id: user.id)->update(4, title: "New")` throws `NotFound` if post 4 belongs to someone else.

## Steps of your own

A function that takes `self: Book.Query` is a step on the rows of `Book`, and returning `Book.Query` lets the next call follow:

```
fn novels(self: Book.Query): Book.Query => self->where(.genre == "novel")
fn longerThan(self: Book.Query, pages: int): Book.Query => self->where(.pages > pages)

echo Book->novels()->longerThan(300)->orderBy(.title)->rows(10)
```

Inside a step the compiler checks field names and values against `Book`, and `Film->novels()` is refused. A step that returns `Book.Query` hands back rows of `Book`. Another file writes `models.Book.Query`.

## Relations

A model whose key is a uuid that you give is written `id: orm.Uuid`, and `Country.Id` then links to it as it does for `orm.Id`. Its value is a uuid in small letters, and `create` needs it, since no database numbers it. This needs a `kscript/orm` that has `orm.Uuid`.

A key that is a code or another text you give is `orm.Code`: `orm Country(key: "code") { code: orm.Code, name: string }` declares `Country.Id` for 1 to 191 characters, and `create` needs it. This needs a release later than 0.20.0 and `kscript/orm` 0.1.0-rc.47.

```kscript service
import "kscript/orm" as orm

orm Author { id: orm.Id, name: string, books: orm.HasMany<Book> }
orm Book { id: orm.Id, author_id: Author.Id, title: string, author: orm.BelongsTo<Author> }

let author = Author->with([.books])->find(1) ?? throw NotFound "No author"
for book in author.books->all() => echo book.title
```

| Field | Reads |
| --- | --- |
| `orm.HasMany<Book>` | The books with this author's ID, with `->all()` |
| `orm.HasOne<Profile>` | The one row with this ID, or null, with `->one()` |
| `orm.BelongsTo<Author>` | The row that `author_id` points to, with `->one()` |
| `orm.ManyToMany<Tag>` | Rows linked by a table that KScript makes. `Book->link(1, .tags, 7)` and `unlink` change the links |

Only `with` loads them, with one query for each relation. Reading one you did not name throws `NotLoaded`. `with([.books.notes])` loads the notes of the books too.

## Models in routes

A route handler can take a model, as in `fn show(book: Book): Book`. A missing row answers 404 without running the handler. To return a model from a route, declare it `orm Book(exposed)`. A handler that returns an untyped `map` or `list` fails with `KS_EXPOSE` in a program that imports `kscript/orm`.

## Migrations

`kscript db` compares your models with the database and writes each change as a file.

```sh
kscript db make                          # writes database/migrations/0001_create_books.kscript
kscript db migrate --service SERVICES    # runs it
```

Then change a model and do both again. `SERVICES` is the path of `kscript-services`.

| Command | Does |
| --- | --- |
| `kscript db make [NAME]` | Writes one new file. No database needed |
| `kscript db migrate` | Runs what waits, all of it or nothing |
| `kscript db status` | Shows which files ran and which wait |
| `kscript db rollback` | Undoes the last one. `--steps N` undoes more |
| `kscript db check` | For CI: fails when a file waits or a model changed |

⚠️ A migration that already ran is refused as changed after the update to the [fence rule](language.md#strings), if its SQL is a block whose closing fence is indented, or any block of several lines in a file with Windows line ends. Nothing ran and no data is lost. Give the statement its old text again: move the closing fence to the start of its line. In a file with Windows line ends that does not help, so write the statement as one string, with `\r\n` between its lines and their indentation as it was.

Read a file before you run it, and never change one that ran. Add `--plan` to see the SQL and change nothing. A change that deletes data is refused until you name what may go, with `--lose NAME`. Back up before a rollback.

You can write the files yourself with a [`migration` block](https://kscript.orimovo.co.uk/docs/lib/migration/). `database.tables([Book])` is the migration that makes a model's table: what `Book->schema(dialect)` returns is built SQL, which `sql.migration` does not take.

A developer command such as `kscript db migrate` can also print the database's own message, for a database on this machine. It can quote a row, so it is shown only to a person who watches:

| Rule | |
| --- | --- |
| Shown | The command's errors are a terminal, and nothing says production or CI |
| Not shown | A pipe or a log. `CI` set to anything. The environment is `ci`, `prod` or `production`, from `--env`, `KSCRIPT_ENV`, `.env`, a `.env.ci` file alone or the default, or a launch setup that extends one of them. What cannot be read |
| Form | One line of at most 500 characters, with control characters replaced |

Whatever a provider prints is never shown. A program that runs shows neither.

### When a statement fails

Every file of the run is undone. The message names the file, the statement and a code.

| Code | Means |
| --- | --- |
| `sql_no_table` | No table of that name |
| `sql_no_column` | No column of that name |
| `sql_syntax` | The database cannot read the statement |
| `sql_constraint`, `sql_reference` | A row does not fit |
| `sql_error` | Anything else |

⚠️ The database's own text is never shown, because it can quote a row.

## Seeders

A seeder fills the database. `kscript make seeder books` writes `database/seeders/books.kscript`.

```text
import "kscript/database" as seeder
import "kscript/orm" as orm
import "../../models.kscript" { Book }

export seeder books {
    fn run() {
        Book->create(title: "Dune")
    }
}
```

| Command | Does |
| --- | --- |
| `kscript db seed` | Runs every seeder, in the order of the file names |
| `kscript db seed books` | Runs that one |
| `kscript db migrate --seed` | Runs what waits, then the seeders |
| `kscript db fresh --seed` | Empties the database, then the seeders |

| | |
| --- | --- |
| A file | Exports one `seeder` with `fn run()` |
| Twice | Runs twice. Look before you save what must be there once |
| A failure | Stops the run and names the file. ⚠️ Rows saved before it stay |
| Migrations wait | `seed` is refused |
| Another machine | Needs `--production`. With `KSCRIPT_ENV=prod` there are no `db` commands |
| A seeder that reads a file or a variable | Needs `"handlers": true` on `kscript/database` in `kscript.json`, [the rule for a library that calls your functions](processes.md#a-librarys-own-program). The error says so |
| From a program | `database.seed()`, or `database.seed("books")` |

## Raw SQL and transactions

Use numbered parameters (`$1`, `$2`). Values travel apart from the SQL text.

The SQL that you pass to `kscript/sql` is written in your program: a text, a constant, texts joined or chosen with `? :` or `match`, or a function that returns only such texts. Anything else is `KS_SQL` when the program compiles. A migration that is put together by hand, or parsed from JSON, is not checked. To choose a column, match the word to written texts.

```kscript service
import "kscript/service" as service
import "kscript/sql" as sql

fn column(word: string): string => match word { "pages" => "pages", any => "title" }

var sort = "pages"
let sorted = sql.query("SELECT title, pages FROM books ORDER BY " + column(sort))
if sorted.ok => echo sorted.rows.length
```

Your own function cannot pass SQL on: write it where you call `kscript/sql`. A package that you pin may build SQL.

```kscript service
import "kscript/service" as service
import "kscript/sql" as sql

let rows = sql.query("SELECT title, pages FROM books WHERE pages > $1 ORDER BY pages DESC", params: [300])
if rows.ok { for row in rows.rows => echo row.title }

let moved = sql.transaction([
    sql.statement("UPDATE books SET pages = pages - $1 WHERE id = $2", params: [10, 1]),
    sql.statement("UPDATE books SET pages = pages + $1 WHERE id = $2", params: [10, 2])
])
if not moved.ok => echo "Nothing changed: {moved.code}"
```

| Function | Use for |
| --- | --- |
| `query` | One read |
| `execute` | One write |
| `executeReturning` | A write with `RETURNING` |
| `transaction` | 1 to 128 writes that succeed or fail together |

Use raw SQL for what a model cannot say, such as a join or a group. A transaction is a fixed list of writes. An update that matches no row still succeeds, so check `affected`.

## PostgreSQL

Put a connection URI in `kscript-services.json` instead of a file path. A host other than this machine needs TLS and a certificate authority file.

```json
{"database": "postgresql://app:password@db.internal/app?sslmode=require", "databaseCa": "/srv/books/postgres-ca.pem"}
```

Leave the password out of the address when a container gets it as a file. `privateNetwork` allows a server without TLS on a private address, such as the network of its own containers.

```json
{"database": "postgresql://app@database:5432/shop", "databasePasswordFile": "/run/secrets/DATABASE_PASSWORD", "privateNetwork": true}
```

`kscript make app shop --api --database postgres` [starts PostgreSQL](scaffolding.md#postgresql-on-your-machine) for you. Use a dedicated role with the fewest rights it needs.

## Limits and permissions

- `--service` gives the program the full authority of the configured database role.
- A statement holds up to 256 parameters and 64 KiB of SQL. A request or reply fits 1 MiB.
- A timed-out write may still have happened. Check before you try again.
- One `kscript-services.json` serves the whole application. A model grants no row-level authorisation: check ownership yourself.

Reference: [kscript/orm](https://kscript.orimovo.co.uk/docs/lib/orm/), [kscript/database](https://kscript.orimovo.co.uk/docs/lib/database/), [kscript/sql](https://kscript.orimovo.co.uk/docs/lib/sql/) and [kscript/migration](https://kscript.orimovo.co.uk/docs/lib/migration/).
