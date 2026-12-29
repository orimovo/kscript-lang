# A kept connection is not reset under load

- A new connection of a full address closes a kept one that sends nothing. A next request that had arrived but was not read yet counted as nothing, so the server reset it. It now looks at the socket first.
- Found as `sockets::a_kept_connection_leaves_its_place_to_one_that_waits` failing in CI and, under load, 2 of 144 local runs. The test is unchanged. New: `sockets::tests::heads::a_kept_connection_with_an_unread_request_is_not_idle`.
