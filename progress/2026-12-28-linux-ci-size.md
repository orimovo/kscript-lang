Main job 161397132279 rejected an oversized developer installer. The three
Linux binaries totalled 30,453,232 bytes before adding the catalogue, editor,
signed registry and setup code. Keep the download and unpacking limits,
installer tests and ThinLTO. Use four codegen units and opt-level z on the
Linux x64 developer CI build only. The build identity includes both flags.
Release and Windows settings are unchanged.
Run python3 -B -m unittest discover -s tools -p test_ci_profile.py. Seven tests
passed locally. Verify the Linux developer archive and the install, upgrade
and rollback checks on the hosted package-install job.

Windows host job 161397133170 failed the positive control for a tool outside
the application. Its extensionless file failed Windows executable validation.
Use the system executable suffix and set Unix executable bits on both inert
fixtures before checking locations. Neither file runs. No production grants
changed. All ten tests passed on macOS with
`cargo test --locked --features ide --test it test_permit::`.

With the same Linux CI profile as job 161404238421, all installer checks passed.
The three binary sizes totalled 25,969,048 bytes in Preflight 161399408427.
The program size changed the instruction mix. Job 161404238470 measured
check.enum at 1.16 (3,628,601, 6,601,608 and 13,250,385 instructions). It
reported FIXED under the existing 1.2 rule. Retire its exemption and retain
the original 60, 120 and 240 member workloads and the ordinary 1.35 gate.
This is a stricter CI check, not evidence of a compiler algorithm change.
