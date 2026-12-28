# The name of the sign-in cookie (08-049, 15-098)

`http.sessionCookie` in `kscript.json` gives the name after `__Host-`. The compiler checks it and reviews the adapter of kscript/http 0.3.0-rc.18, which renames the cookie at the edge, so `kscript/auth`, `kscript/routes` and `kscript/oidc` do not change. See [security](../docs/security.md#serving-http).

`SameSite=None` for a sign-in cookie stays refused.

Size on Linux x64: the production command is unchanged and the host command grows by 1,344 bytes (5,118,376 to 5,119,720).
