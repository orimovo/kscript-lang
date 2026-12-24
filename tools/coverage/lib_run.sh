#!/usr/bin/env bash
# Temporary: every Linux check of a kscript-libraries checkout, each reported.
# usage: lib_run.sh clean|wrong, in the checkout, with toolchain/ built
set -uo pipefail
cli=$PWD/toolchain/target/release/kscript
service=$PWD/target/native/release/kscript-services
failed=0
try() {
    echo "::group::$*"
    if "$@"; then echo "::endgroup::"; echo "RESULT pass $*"; else echo "::endgroup::"; echo "RESULT FAIL $*"; failed=1; fi
}
py() { try python3 -B "$@"; }
pgbin="$(pg_config --bindir)"
export PATH="$pgbin:$PATH"
pgdir="$(mktemp -d)"
initdb --auth-local=trust --auth-host=reject -D "$pgdir/data" >/dev/null
pg_ctl -D "$pgdir/data" -o "-k $pgdir -h ''" -l "$pgdir/log" -w start
trap 'pg_ctl -D "$pgdir/data" -m fast -w stop' EXIT
socket=$(python3 -c 'import sys,urllib.parse; print(urllib.parse.quote(sys.argv[1],safe=""))' "$pgdir")
url() { createdb -h "$pgdir" "$1"; echo "postgresql://$(id -un)@$socket/$1?sslmode=disable"; }

if [ "$1" = clean ]; then
    # Checks that no workflow runs, on the reviewed tree.
    py tests/static_files.py "$cli"
    py tests/view_contexts.py "$cli"
    py tests/destinations.py "$cli"
    KSCRIPT_TEST_POSTGRES=$(url never_run) try cargo +1.91.1 test --locked --release --manifest-path services/Cargo.toml -- \
        --ignored --exact storage::tests::postgres_migrations_binds_and_rollback
    exit $failed
fi

grep '^"$runner" -B' target/run/test_packages.sh | sed 's/^"$runner" -B //; s/ "$cli"/ CLI/' | while read -r line; do echo "$line"; done > target/run/packages.txt
while read -r line; do
    # shellcheck disable=SC2086
    set -- ${line//CLI/$cli}
    py "$@" < /dev/null
done < target/run/packages.txt
try "$cli" test libraries
py tests/provider_dispatch.py "$cli"
py libraries/kscript-run/tests/plans.py "$cli"
py libraries/kscript-convert/tests/check.py "$cli"
for package in server systemd; do py "providers/kscript-$package/tests/check.py" "$cli" --native; done
py providers/kscript-server/tests/stack.py "$cli"
py tests/deploy_steps.py "$cli"
for package in docs-site static-site; do py "providers/kscript-$package/tests/check.py" "$cli"; done
for package in fly kubernetes backups; do py "providers/kscript-$package/tests/plans.py" "$cli"; done
for package in service-plan routes; do py "libraries/kscript-$package/tests/plans.py" "$cli"; done
py tests/adapter_integrity.py "$cli" "$KSCRIPT_CATALOG"
export KSCRIPT_TEST_POSTGRES; KSCRIPT_TEST_POSTGRES=$(url kscript_test)
py tests/storage.py "$cli" "$service"
py tests/service_reads.py "$cli" "$service"
py tests/redis_reads.py "$cli"
for entry in relations many where targets; do py tests/storage.py "$cli" "$service" --entry "storage-$entry.test.kscript"; done
py tests/orm_queries.py "$cli" "$service"
py tests/migration.py "$cli" "$service"
unset KSCRIPT_TEST_POSTGRES
py tests/portable.py "$cli"
for name in identity browser_auth oidc openapi mail ai queue_ops workers shared_state job_blocks; do py "tests/$name.py" "$cli" "$service"; done
for name in view_render view_page component_form; do py "tests/$name.py" "$cli"; done
for name in webstack reactive component_client application fullstack issues_web readme_examples delivery; do py "tests/$name.py" "$cli" "$service"; done
try cargo +1.91.1 test --locked --release --no-fail-fast --manifest-path services/Cargo.toml
RUSTUP_TOOLCHAIN=1.91.1 PLATFORM=linux-x64 try bash tools/companions.sh
exit $failed
