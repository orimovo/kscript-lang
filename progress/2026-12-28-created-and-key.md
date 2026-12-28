# Created time and a key press (05-027, 05-007)

Two host calls: `hostCreated` under the `read` right and `hostAskKey` under the `ask` right, with the digests of kscript/io 0.5.3 and kscript/terminal 0.1.0-rc.7. No package reaches more than with `hostStat` and `hostAsk`. The libraries change needs a release with these.

A key is read only from a terminal. Arrows are not read on Windows.
