# C# samples: chat

`samples/chat` is converted in its own files, with `routes.kscript` as the one program that takes every socket event. Rooms are kscript/rooms, which needs the service. Its 15 cases are all there; 4 are recorded gaps: the status of an accepted socket, the body of a refused one, a send on a closed socket, and `except:`. Rows C-64 to C-73 in `tests/samples/gaps/c.json`.

A visitor's room is kept as `chat:NAME`, so that no name reaches the room that counts every socket. The sample runner gives kscript/rooms both `service` and `listen`.

Checked: the sample runner and `tools/check.py`, on Linux x64. A socket that joined `/chat/all` was tried once and reached no other socket.

The page was opened in two Chromium windows: join, message and leave. A case failed under load until the seat was kept before the welcome; 30 runs, six at a time, then had no other failure than the 4 gaps.

Not checked: Windows and macOS.
