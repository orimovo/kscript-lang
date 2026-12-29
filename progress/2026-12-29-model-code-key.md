# A text key has an ID type

A library may export `Code` beside `Id` and `Uuid`: a key that is a text the program gives (parity 09-130). `code: orm.Code` declares `Country.Id`. No database numbers it, so `create` needs it. Library side: orimovo/kscript-libraries#456.

Checked on Linux: `model_filters`, and the library's `storage-code` test on SQLite and PostgreSQL 16. MySQL was not run.
