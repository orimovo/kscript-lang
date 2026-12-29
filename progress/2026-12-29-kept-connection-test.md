# A test of kept connections that failed now and then

`sockets::a_kept_connection_leaves_its_place_to_one_that_waits` failed on main with `Connection reset by peer` (29 December).

The test opened its third connection at once. A new connection drops a kept one that looks idle, and on a busy runner the start of the next request can still be on its way. The host is right to do that. The test now waits 200 ms first, and checks the same things.

With the next request held back until after the third connection, the test fails at the same line.
