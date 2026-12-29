# A forced stop on Windows ends the started programs (17-008)

`meter` ended a started program only on Unix. On Windows a second Ctrl+C, the five-second limit, Ctrl+Break and a closed console now end it too, through a handle kept for each one. A run that ends normally leaves them as before. `meter` has unsafe code, so this needs an independent review.

The Windows release CLI (x86_64-pc-windows-gnu, default features, built on Linux) grows by 512 bytes, 3483648 to 3484160. MSVC sizes are not measured.

Check: the new cases in meter/src/tests.rs, tests/ctrl_c_windows.rs and tests/log_send.rs run on Windows only. They were type-checked for Windows on Linux, not run.
