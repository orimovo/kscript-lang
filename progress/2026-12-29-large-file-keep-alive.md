# A large file keeps its connection

An answer with `Connection: Keep-Alive` closed the connection when the thread that reads files sent the last part of a large one itself (`Reply::refill`, [rule](../docs/security.md#connections-that-stay-open)). The connection now goes back to the host like any other.

Check: `sockets::a_large_file_leaves_its_connection_open`, three 3 MiB files on one connection. It fails without the change.
