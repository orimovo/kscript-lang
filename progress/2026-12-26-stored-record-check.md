# A library gets the check of a stored value

26 December 2026. First half of the repair for stored records. The second is `kscript/orm`.

| Change | Test |
| --- | --- |
| `FieldType` member `fits?: fn(any): bool`. The compiler fills it for a field whose type says more than its column | `tests/field_fits.rs`, VM and built program |
| With it, `kscript/orm` ends `find`, `rows`, `fromSql` and `pluck` with `Unavailable`, code `schema_mismatch`, where a stored value does not fit | `tests/storage-checked.test.kscript` in kscript-libraries |

Found and not repaired, both as before this change:

| Gap | Result |
| --- | --- |
| A model column of a record with a `hidden` field is written without it | the row cannot be read back |
| A model column `list<list<Rating>>` with a refined `Rating` | `KS_TYPE` "Unknown or private type" at the declaration |
