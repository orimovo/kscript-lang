# Databases, models and queries

Keep records in SQLite or PostgreSQL. You describe each table as a typed model with `kscript/orm`, or write bound SQL with `kscript/sql`.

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
```

4. In `kscript.json`, add `"service": true` to the `kscript/sql` and `kscript/orm` records. Without it the check fails with `KS_GRANT`.
5. Save the new selection, lock and run. Name the service by its absolute path.

```sh
kscript lib get
kscript lock main.kscript
kscript run main.kscript --service /srv/books/bin/kscript-services --locked
```

`kscript serve` takes the same `--service` flag. This needs a KScript build with host support.

## A first example

This program creates the table, saves a row and reads it back. It uses raw SQL for the insert so that the database picks the ID.

```kscript service
import "kscript/service" as service
import "kscript/sql" as sql
import "kscript/orm" as orm
import "kscript/migration" as migration

migration createBooks {
    create("books") {
        id()
        string("title")->unique()
        integer("pages")->default(0)
    }
}

orm Book { id: orm.Id, title: string, pages: int }

let plan = migration.plan([createBooks], sql.dialect())
if not sql.migrate(plan).ok => throw ExampleError "Migration failed"

let saved = sql.executeReturning("INSERT INTO books (title, pages) VALUES ($1, $2) RETURNING id", params: ["Dune", 412])
if not saved.ok => throw ExampleError "Unable to save the book"

for book in Book->where(title: "Dune")->rows(20) => echo "{book.id}: {book.title}"
```

## Models

An `orm` block declares the model and a record type with the same name.

| Part | Rule |
| --- | --- |
| Table name | The model name in snake case and plural: `BlogPost` is `blog_posts`. Or write `orm Book(table: "books")` |
| Key | `id`. Name another with `key: "book_id"` |
| Field types | `int`, `float`, `bool`, `string`, `email`, `uuid`, `slug`, and refined types or enums of text |
| `float?` | The column may be null |
| `title: string(unique)` | A duplicate is reported against this field |
| `secret: hidden string` | The value stays out of output and logs until `->reveal()` |

A model only reads and writes its declared fields. The table may have more columns. A model holds at most 64 fields.

## Create, update and delete

```kscript service
import "kscript/service" as service
import "kscript/sql" as sql
import "kscript/orm" as orm

orm Book { id: orm.Id, title: string, pages: int }

let made = Book->create({id: 7, title: "Emma", pages: 448})
if not made.ok => echo "Not saved: {made.code}"

let changed = Book->update(7, {pages: 450})
if changed.ok and changed.affected == 0 => echo "No such book"

let gone = Book->delete(7)
echo gone.affected
```

`create` needs every field, including the ID. To let the database pick the ID, use `sql.executeReturning` as above. `update` takes only the fields that change and cannot change the key.

Each write returns `ok`, `code` and `affected`. Check `ok` first. The codes you are likely to meet:

| Code | Meaning | A route would answer |
| --- | --- | --- |
| `unique` | `field` names a duplicate value | 422 |
| `check` | `field` breaks its value rule | 422 |
| `sql_constraint` | Another constraint, such as a duplicate ID | 409 |
| `invalid_field` | Unknown field or wrong type | 422 |

## Read rows

| Call | Gives |
| --- | --- |
| `Book->find(7)` | A lookup with `ok`, `code` and `row`. `row` is null when there is no such book |
| `Book->findBy(title: "Dune")` | The book or null. Two matches throw `ModelError` |
| `Book->where(pages: 412)` | The model, narrowed. Add more fields or another `where` |
| `Book->rows(20, offset: 40)` | A list of books |
| `Book->page(20, offset: 40)` | The same rows with `ok` and `code` |

`where` compares for equality only. `null` matches a null column. Rows are always ordered by the key. `rows` and `page` return at most 100 rows. `findBy` and `rows` throw `Unavailable` if the read fails.

`where` also narrows `update` and `delete`. Use it to stop one user changing another's row: `Post->where(author: user.id)->update(4, {title: "New"})` changes nothing if post 4 belongs to someone else.

## Relations

```kscript service
import "kscript/service" as service
import "kscript/sql" as sql
import "kscript/orm" as orm

orm Author { id: orm.Id, name: string, books: orm.HasMany<Book> }
orm Book { id: orm.Id, author: Author.Id, title: string }

let author: Author = Author->with([.books])->find(1).row ?? throw NotFound "No author"
for book in author.books->all() => echo book.title
```

`HasMany`, `HasOne` and `ManyToMany` are supported. Only `with` loads them, with one extra query per relation. Reading one you did not name throws `NotLoaded`. A read loads at most 1,000 related rows.

For `ManyToMany` without a link model, `Post->linkSchema(sql.dialect())` returns the table statements for a migration. `Post->link(1, .tags, 7)` and `unlink` add and remove pairs.

## Models in routes

A route handler can take a model, as in `fn show(book: Book): Book`. A missing row answers 404 without running the handler. To return a model from a route, declare it `orm Book(exposed)`. A handler that returns an untyped `map` or `list` fails with `KS_EXPOSE` in a program that imports `kscript/orm`.

## Migrations

Describe each change in a `migration` block. `create` makes a table and `table` alters one. Columns are `id`, `string`, `text`, `integer`, `bigInteger`, `boolean`, `float`, `foreignId` and `timestamps`. Add `->nullable()`, `->unique()`, `->index()` or `->default(value)`.

| Task | Call |
| --- | --- |
| Apply pending migrations | `sql.migrate(plan)` |
| Check the database matches | `sql.verify(plan)` |
| Undo the last one | `sql.rollback(plan)` |

Add new migrations to the end of the list. Never edit or reorder one you have shipped: it reports `stale_schema`. A migration that drops data needs its own `down()` block. Back up before a rollback.

`Book->schema(sql.dialect())` also returns a `CREATE TABLE` statement built from a model, with `CHECK`s for its value rules. Put it in `sql.migration(1, [statement], ["DROP TABLE books"])`.

## Raw SQL and transactions

Use numbered parameters (`$1`, `$2`). Values travel apart from the SQL text. Never build SQL, a table name or a column name from user input.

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

Use raw SQL for ordering, counting, joins and ranges. A transaction is a fixed list of writes. An update that matches no row still succeeds, so check `affected`.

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

Reference: [kscript/orm](https://kscript.orimovo.co.uk/docs/lib/orm/), [kscript/sql](https://kscript.orimovo.co.uk/docs/lib/sql/) and [kscript/migration](https://kscript.orimovo.co.uk/docs/lib/migration/).
