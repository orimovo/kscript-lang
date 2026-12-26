# A10: the job template

`kscript make job NAME` writes a queue and a typed `job` block, not a plain function (row 10-032). Test: `tests/make.rs`.

Run by hand with libraries main plus kscript-libraries#222: the generated file, imported by a main program, queued a job that `kscript worker once` ran.
