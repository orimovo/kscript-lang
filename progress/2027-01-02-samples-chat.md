# C# samples: chat

`samples/chat` is converted in its own files, with `routes.kscript` as the one program that takes every socket event. Rooms are kscript/rooms, which needs the service. Its 15 cases are all there; 4 are recorded gaps: the status of an accepted socket, the body of a refused one, a send on a closed socket, and `except:`. Rows C-64 to C-73 in `tests/samples/gaps/c.json`.

A visitor's room is kept as `chat:NAME`, so that no name reaches the room that counts every socket. The sample runner gives kscript/rooms both `service` and `listen`.

Checked: the sample runner and `tools/check.py`, on Linux x64. A socket that joined `/chat/all` was tried once and reached no other socket.

The page was opened in two Chromium windows: join, message and leave. A case failed under load until the seat was kept before the welcome.

## A case that failed now and then

A join failed with `The room is busy`, and the socket closed before its welcome. The cases of a test file share one data folder, and the server of a case is stopped without warning when the case ends. A lock of the shared store that it then held stayed taken for its 5 seconds, and `rooms.join` of the next case waits 2. Without any load: a first case takes `shared.lock` in a socket event and ends while it holds it, and the next case gets no lock.

C# gave each case a new app, so each case needs data of its own. `kscript.json` said so, until it became [the default](2027-01-02-test-data-per-case.md). With all 4 cores kept busy, 7 joins failed in 20 runs of the 15 cases before, and no case failed unexpectedly in 20 runs after. `kscript test` serves the source, so no built program was tried. `docs/testing.md` says what stays of this under `"data": "file"`.

## Leaving during the join

`rooms.keep` gives false for a socket that is closing. The join then says `left` itself, as no close event can: row C-95. A message and a close sent while a 1 second upgrading request still ran showed the refusal. The events themselves ran in their order. No case of the sample reaches this path.

Not checked: Windows and macOS.
