# The stylesheet editor test needs `css`

`a_stylesheet_is_checked_while_it_is_typed` runs only in a build with `css`; a
build with `lsp` alone, as the libraries job makes, has no stylesheet check.
