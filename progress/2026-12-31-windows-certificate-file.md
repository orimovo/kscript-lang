# A named certificate file counts on Windows

The curl of Windows reads neither `CURL_CA_BUNDLE` nor `SSL_CERT_FILE`, so a
library download did not use them, although the error message and
`docs/packages.md` say that it does. Found by the new Windows fresh install
step, against the stand-in releases.

`src/newest/download.rs` now takes the first of the two that holds a value, as
curl does elsewhere, and gives it to the curl of Windows with `--cacert`. With
neither set the Windows certificate store is used, as before. A named file that
cannot be read is an error that names the variable, on every system.

What is downloaded still passes its signature and SHA-256 checks. The requests
of `src/releases.rs` take neither name, as before.

Regressions: `the_certificate_file_that_is_named_is_taken_or_refused`, and
`tools/fresh_install.py` with a certificate that does not vouch for the server
and with a file that is not there.
