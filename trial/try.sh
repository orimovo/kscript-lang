# shellcheck shell=sh
# The try before the tag, for one system. before-tag.sh runs it; do not run it by hand.
# Env: SCRIPTS SETUP SETUP_PROD OLD NEW PLATFORM CATALOG_TAG SIGNED T
. "$SCRIPTS/lib.sh"
ROOT_=$T/root
K=$ROOT_/bin/kscript
SERVE_PID=
trap '[ -z "$SERVE_PID" ] || kill "$SERVE_PID" 2>/dev/null' EXIT

old_install() { install_from "v$OLD" "$ROOT_"; }
upgrade() { "$SETUP" --root "$1" --no-modify-path; }
in_dir() { dir=$1; shift; (cd "$dir" && "$@"); }
make_old() {
    cd "$T" && "$K" make app old --fullstack &&
        (cd old && "$K" check --locked) && cp -R old old.pristine
}
# The change list gives no upgrade: a web project of an older version is refused,
# and you make a new project and move your own files over.
refused() {
    said=$(in_dir "$T/old" "$K" check --locked 2>&1) && return 1
    echo "$said"
    printf '%s' "$said" | grep -q 'KS_CALL'
}
remake() { # your own files: all but the library copies, the manifest and the lock
    mv "$T/old" "$T/old.moved" && cd "$T" && "$K" make app new --fullstack || return 1
    mkdir "$T/old" &&
        (cd "$T/old.moved" && tar -cf - --exclude ./libraries --exclude ./kscript.json --exclude ./kscript.lock .) |
        (cd "$T/old" && tar -xf -) &&
        cp -R "$T/new/libraries" "$T/new/kscript.json" "$T/old/" || return 1
    cd "$T/old" && "$K" lock main.kscript && "$K" check --locked && "$K" test
}
make_signin() {
    cd "$T" && "$K" make app shop && cd shop && "$K" make auth --add &&
        echo 'bootstrap { routes("auth.kscript") }' >> main.kscript &&
        "$K" lock main.kscript
}
release_file() { # NAME: fetch it into $T and check it against the release's list
    fetch "$LIB_RELEASES/$CATALOG_TAG/SHA256SUMS" -o "$T/release.sums" &&
        fetch "$LIB_RELEASES/$CATALOG_TAG/$1" -o "$T/$1" || return 1
    want=$(awk -v n="$1" '$2 == n {print $1}' "$T/release.sums")
    if command -v sha256sum >/dev/null 2>&1; then got=$(sha256sum < "$T/$1"); else got=$(shasum -a 256 < "$T/$1"); fi
    [ -n "$want" ] && [ "${got%% *}" = "$want" ] || { echo "checksum of $1"; return 1; }
}
service_program() { # beside kscript
    name=kscript-services-$PLATFORM
    release_file "$name" &&
        cp "$T/$name" "$ROOT_/bin/kscript-services" && chmod 755 "$ROOT_/bin/kscript-services" || return 1
    # A build without the publisher key drops the signed index, which
    # `--service local` needs. A released build keeps it: put it there.
    [ "$SIGNED" = 1 ] || { release_file kscript-registry-v1.json &&
        cp "$T/kscript-registry-v1.json" "$ROOT_/bin/"; }
}
# A program built against a newer C library than this system's does not start.
service_starts() {
    said=$(ldd "$ROOT_/bin/kscript-services" 2>&1)
    printf '%s\n' "$said" | grep 'not found' && return 1
    return 0
}
account_tests() { cd "$T/shop" && "$K" test --service local; }
queued_job() { # the first job of docs/queues.md: stored, then run by a worker
    mkdir -p "$T/queue" && cd "$T/queue" || return 1
    for package in service@rc queue@rc csv convert json@rc job@rc worker@rc; do
        case $package in
            queue@rc | job@rc | worker@rc) "$K" lib add "kscript/$package" --allow service ;;
            *) "$K" lib add "kscript/$package" ;;
        esac || return 1
    done
    cat > jobs.kscript <<'EOF'
import "kscript/job" as job
import "kscript/queue" as queue

type Pages with [int] { min: 1 }

export queue Reading(retries: 3, backoff: 30s) {}

export job PlanReading(queues: [Reading]) {
    title: string,
    pages: Pages

    fn handle(item: PlanReading): bool {
        echo "Planning {item.title}"
        return item.pages < 500
    }
}
EOF
    cat > main.kscript <<'EOF'
import "kscript/job" as job
import "./jobs.kscript" as jobs

let id = jobs.PlanReading->dispatch(title: "Dune", pages: 412)
echo "Queued job {id}"
EOF
    "$K" lock main.kscript && "$K" run main.kscript --service local || return 1
    said=$("$K" worker once --service local 2>&1)
    echo "$said"
    printf '%s' "$said" | grep -q 'Planning Dune'
}
one_request() { # DIR PATH [serve options]: serve, ask once, stop
    dir=$1
    path=$2
    shift 2
    log=$T/serve-$$.log
    (cd "$dir" && exec "$K" serve main.kscript --listen 127.0.0.1:0 "$@") > "$log" 2>&1 < /dev/null &
    SERVE_PID=$!
    url=
    for _ in $(seq 1 120); do
        url=$(sed -n 's/^.*Serving \(http[^ ]*\).*$/\1/p' "$log" | head -n 1)
        [ -z "$url" ] || break
        kill -0 "$SERVE_PID" 2>/dev/null || break
        sleep 1
    done
    code=none
    [ -z "$url" ] || code=$(curl -sS -o "$T/body" -w '%{http_code}' --max-time 30 "$url$path")
    kill "$SERVE_PID" 2>/dev/null
    wait "$SERVE_PID" 2>/dev/null
    SERVE_PID=
    echo "status $code of $url$path"
    [ "$code" = 200 ] || { cat "$log"; return 1; }
}

step "install $OLD with the public installer" old_install || exit 1
step "it is $OLD" is_version "$ROOT_" "$OLD"
step "a project made by $OLD checks" make_old
step "upgrade with the built setup" upgrade "$ROOT_" || exit 1
step "it is $NEW" is_version "$ROOT_" "$NEW"
step "the $OLD web project is refused with KS_CALL on $NEW" refused
step "a new project with its own files checks and passes its tests" remake
step "that new project answers one request" one_request "$T/old" ""
if [ "$SIGNED" = 1 ]; then
    check_signed "$ROOT_/bin" "$CATALOG_TAG"
else
    skip "signature checks: built without the publisher key"
fi
if step "a new project with sign-in locks" make_signin; then
    if step "the service program of $CATALOG_TAG" service_program; then
        step "the service program starts on this system" service_starts
        step "sign-in serves, /sign-up answers 200" one_request "$T/shop" sign-up --service local
        step "accounts: the sign-in tests pass with the service" account_tests
        step "queues: a job is stored and a worker runs it" queued_job
    fi
else
    skip "serve sign-in: the project was not made"
fi

# A 0.16.0 script that passes a string to send() still compiles. That string must
# not show up anywhere. The mailer points at a closed port of this machine, so no
# mail can leave. The values are made up.
mail_key() {
    key=test-key-123
    [ -f "$ROOT_/bin/kscript-services" ] || service_program || return 1
    m=$(cd "$T" && pwd -P)/mail
    mkdir -p "$m/provider" "$m/app" && chmod 700 "$m/provider" &&
        cp "$ROOT_/bin/kscript-services" "$m/provider/" || return 1
    cat > "$m/provider/kscript-services.json" <<'EOF'
{"mail": {"default": "shop", "from": {"email": "shop@example.invalid"},
  "mailers": {"shop": {"transport": "smtp", "host": "127.0.0.1", "port": 1,
    "encryption": "none", "user": "trial", "password": "not-a-password"}}}}
EOF
    chmod 600 "$m/provider/kscript-services.json"
    # KScript discards what the provider prints: a wrapper keeps it in a log.
    printf '#!/bin/sh\nexec "%s" "$@" 2>>"%s"\n' "$m/provider/kscript-services" \
        "$m/provider/services.log" > "$m/provider/logged" && chmod 700 "$m/provider/logged" || return 1
    cat > "$m/app/main.kscript" <<EOF
import "kscript/mail" as mail

let note = mail.compose(to: "nobody@example.invalid", subject: "Trial", text: "Trial")
let old = note->send("$key")
echo "old accepted={old.accepted} via={old.via} status={old.status} code={old.code}"
let usual = note->send()
echo "usual accepted={usual.accepted} via={usual.via} status={usual.status} code={usual.code}"
EOF
    (cd "$m/app" && "$K" lib add kscript/mail --allow service && "$K" lock main.kscript) \
        > "$m/setup.log" 2>&1 || { cat "$m/setup.log"; return 1; }
    (cd "$m/app" && "$K" run main.kscript --service "$m/provider/logged" --locked) \
        > "$m/output.log" 2>&1
    cat "$m/output.log" "$m/provider/services.log"
    [ -f "$m/provider/services.log" ] || { echo "the provider did not run through the wrapper"; return 1; }
    # Both sends must have reached the provider, or an empty search proves nothing.
    grep -q 'old accepted=false' "$m/output.log" && grep -q 'usual accepted=false' "$m/output.log" ||
        { echo "the sends did not run as planned"; return 1; }
    # Everything but the source: answer, output, provider log, state and project files.
    seen=$(grep -rlF "$key" "$m" | grep -v '/app/main.kscript$')
    [ -z "$seen" ] || { echo "the key is in: $seen"; return 1; }
}
step "an old send(apiKey) shows the key nowhere" mail_key
rm -f "$ROOT_/bin/kscript-services"
[ "$SIGNED" = 1 ] || rm -f "$ROOT_/bin/kscript-registry-v1.json"

# The documents tell people to keep the service program beside kscript.
with_service() {
    beside=$T/root2/bin/kscript-services
    install_from "v$OLD" "$T/root2" && echo kept > "$beside" &&
        upgrade "$T/root2" && is_version "$T/root2" "$NEW" &&
        [ "$(cat "$beside")" = kept ]
}
step "upgrade works with kscript-services beside kscript" with_service

# Uninstall keeps your file and names it. 0.16.0 installs once it is moved out.
back_with_service() {
    said=$(sh "$SCRIPTS/uninstall.sh" --root "$T/root2" 2>&1) || { echo "$said"; return 1; }
    echo "$said"
    [ -f "$T/root2/bin/kscript-services" ] && printf '%s' "$said" | grep -q 'kscript-services' &&
        mv "$T/root2/bin/kscript-services" "$T/moved-out" &&
        install_from "v$OLD" "$T/root2" && is_version "$T/root2" "$OLD"
}
step "way back: uninstall names your file, $OLD installs after it is moved" back_with_service

# The way back: the older installer first, then uninstall and install.
if said=$(old_install 2>&1); then
    if [ -f "$ROOT_/bin/kscript-registry-v1.json" ]; then
        echo "FAIL  the $OLD installer left a signed catalogue index behind"
        FAILED=$((FAILED + 1))
    else
        note "the $OLD installer alone goes back"
    fi
else
    note "the $OLD installer alone is refused: $(printf '%s\n' "$said" | grep 'install failed' | head -n 1)"
    step "the refusal changed nothing" is_version "$ROOT_" "$NEW"
    step "uninstall" sh "$SCRIPTS/uninstall.sh" --root "$ROOT_"
    step "install $OLD again" old_install
fi
step "it is $OLD again" is_version "$ROOT_" "$OLD"
step "the untouched $OLD project checks again" in_dir "$T/old.pristine" "$K" check --locked

prod() { "$SETUP_PROD" --root "$T/prod" --no-modify-path && is_version "$T/prod" "$NEW"; }
step "production setup installs $NEW" prod
note "'kscript update' cannot be tried before publication: it reads install.sh on main"
echo "failed: $FAILED"
[ "$FAILED" = 0 ]
