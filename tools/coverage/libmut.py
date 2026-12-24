"""Temporary: deliberate wrong changes in a checkout of kscript-libraries.

usage: libmut.py DIR [NAME...]. Each old text must occur exactly once.
"""
import pathlib
import sys

M = {
    'view-scheme': ('libraries/kscript-view/src/index.kscript',
        '''        if not (text->slice(0, colon)->lower() in schemes(attribute)) => throw ViewError "A view URL has a scheme that is not allowed"
''', '''        if schemes(attribute).length == 0 => throw ViewError "A view URL has a scheme that is not allowed"
'''),
    'view-path': ('libraries/kscript-view/src/index.kscript',
        'if unreserved()->contains(char) {', 'if unreserved()->contains(char) or char in ["\\"", "/", "?", "#", " ", "<", ">", "="] {'),
    'static-cache': ('libraries/kscript-http/src/index.kscript',
        'let cache = versioned(request.query, sha256) ? "public', 'let cache = request.query != "" or versioned(request.query, sha256) ? "public'),
    'static-headers': ('libraries/kscript-http/src/index.kscript',
        '''ETag: {tag}\\r\\nX-Content-Type-Options: nosniff\\r\\n''', '''ETag: {tag}\\r\\n'''),
    'sqlite-mode': ('services/src/storage/sqlite.rs', 'if meta.mode() & 0o077 != 0 || meta.nlink() != 1 {', 'if meta.nlink() != 1 {'),
    'sqlite-time': ('services/src/storage/sqlite.rs', 'Some(move || start.elapsed() > Duration::from_secs(5)),', 'Some(move || start.elapsed() > Duration::from_secs(50_000)),'),
    'sqlite-keys': ('services/src/storage/sqlite.rs', 'PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF;', 'PRAGMA foreign_keys=OFF; PRAGMA trusted_schema=OFF;'),
    'postgres-lock': ('services/src/storage/pg.rs', "SET lock_timeout = '3s';", "SET lock_timeout = '0';"),
    'login-timing': ('services/src/identity.rs', '''            // Avoid skipping the costly work just because no account matched.
            hash_password(password)?;
''', ''),
    'login-fence': ('services/src/identity.rs', '''        if !current {
            return Err("credentials");''', '''        if !current && id < 0 {
            return Err("credentials");'''),
    'recovery-expiry': ('services/src/identity.rs', 'const RECOVERY_SECONDS: i64 = 900;', 'const RECOVERY_SECONDS: i64 = 90_000_000;'),
    'recovery-timing': ('services/src/identity.rs', 'Duration::from_millis(50).saturating_sub(start.elapsed())', 'Duration::from_millis(0).saturating_sub(start.elapsed())'),
    'oidc-email': ('services/src/oidc.rs', 'if claims.get("email_verified") == Some(&Value::Bool(false)) {', 'if claims.get("email_verified") == Some(&Value::Null) {'),
    'oidc-refetch': ('services/src/oidc.rs', '(known || age < REFETCH_GAP)', '(known || age < REFETCH_GAP * 0)'),
}

root = pathlib.Path(sys.argv[1])
for name in sys.argv[2:] or M:
    path, old, new = M[name]
    text = (root / path).read_bytes().decode()
    assert text.count(old) == 1, (name, text.count(old))
    (root / path).write_bytes(text.replace(old, new).encode())
    print('wrong', name)
