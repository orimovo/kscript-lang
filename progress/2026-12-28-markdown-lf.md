# Markdown checks out with LF

- Windows builds embedded `docs/language.md` with CRLF, which put it over the docs library's 262,144 character chapter limit, so `kscript docs --export` failed there and the Compatibility workflow with it. `.gitattributes` now keeps Markdown LF. `docs_drift::every_document_fits_the_docs_library` guards it.
- Follow-up: the language chapter has about 1,600 characters left. Split it, or raise the library's limit.
