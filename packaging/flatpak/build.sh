#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Builds the Flatpak for this machine's architecture:
#
#   proton-mail-bridge-jmap-<version>-linux-<arch>.flatpak   (amd64 or arm64)
#
# with a .sha256 beside it, in $PMBJ_DIST (default dist/linux). It is a
# single-file bundle: `flatpak install --user <file>` installs it and fetches
# the Freedesktop runtime from Flathub.
#
# Everything runs in the ci/flatpak container, privileged because bubblewrap
# needs user namespaces. The runtime, flatpak-builder's state, rustup and
# cargo live in $PMBJ_FLATPAK_CACHE (default ~/.cache/pmbj-flatpak), so a
# rebuild only compiles what changed. The bundle is then installed in the
# container and smoke-tested in its sandbox: the CLI runs from a shell, and
# `serve` inside the sandbox answers on 127.0.0.1:8443 outside it.
set -euo pipefail

repo="$(cd "$(dirname "$0")/../.." && pwd)"
cache="${PMBJ_FLATPAK_CACHE:-$HOME/.cache/pmbj-flatpak}"
dist="${PMBJ_DIST:-$repo/dist/linux}"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$repo/Cargo.toml" | head -n 1)"
case "$(uname -m)" in
    x86_64 | amd64) arch=amd64 ;;
    aarch64 | arm64) arch=arm64 ;;
    *)
        echo "no Flatpak for $(uname -m)" >&2
        exit 1
        ;;
esac
bundle="proton-mail-bridge-jmap-$version-linux-$arch.flatpak"

mkdir -p "$cache/home" "$cache/flatpak-cargo" "$dist"
# The container runs as the calling user, who has no entry in its user
# database, and D-Bus (which installing and running a Flatpak need) won't
# start a session without one: a minimal passwd and group.
printf 'root:x:0:0::/root:/bin/sh\npmbj:x:%s:%s::/cache/home:/bin/sh\n' "$(id -u)" "$(id -g)" >"$cache/passwd"
printf 'root:x:0:\npmbj:x:%s:\n' "$(id -g)" >"$cache/group"
docker build --quiet --tag pmbj-flatpak-build "$repo/ci/flatpak" >/dev/null

docker run --rm --privileged \
    --user "$(id -u):$(id -g)" \
    --env HOME=/cache/home \
    --env BUNDLE="$bundle" \
    --env GIT_CONFIG_COUNT=1 \
    --env GIT_CONFIG_KEY_0=safe.directory \
    --env GIT_CONFIG_VALUE_0='*' \
    --volume "$repo:/work" \
    --volume "$cache:/cache" \
    --volume "$dist:/dist" \
    --volume "$cache/passwd:/etc/passwd:ro" \
    --volume "$cache/group:/etc/group:ro" \
    --workdir /work \
    pmbj-flatpak-build \
    bash -euo pipefail -c '
        app=com.squarecows.ProtonMailBridgeJMAP
        appstreamcli validate --no-net "packaging/flatpak/$app.metainfo.xml"
        desktop-file-validate "packaging/flatpak/$app.desktop"

        flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
        # The export repo only exists to make the bundle from; the state dir
        # is what makes rebuilds quick. Start the repo empty so it does not
        # grow a commit per build.
        rm -rf /cache/repo
        # No FUSE in a container, hence --disable-rofiles-fuse.
        flatpak-builder --user --install-deps-from=flathub --disable-rofiles-fuse \
            --state-dir=/cache/state --repo=/cache/repo --force-clean \
            /cache/build "packaging/flatpak/$app.yml"
        flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
            /cache/repo "/dist/$BUNDLE" "$app"

        # Installing asks the system bus about parental controls, and there
        # is no system bus here; pointed at the session bus the service is
        # simply absent, which flatpak takes as "no controls".
        export XDG_RUNTIME_DIR="$(mktemp -d)"
        app="$app" dbus-run-session -- bash -euo pipefail -c "
            export DBUS_SYSTEM_BUS_ADDRESS=\"\$DBUS_SESSION_BUS_ADDRESS\"
            flatpak install --user -y --noninteractive --reinstall \"/dist/\$BUNDLE\" >/dev/null
            run() { flatpak run \"\$app\" \"\$@\"; }
            # The CLI from a shell, in the sandbox data directory.
            run --version
            rm -rf \"\$HOME/.var/app/\$app\"
            run init
            run status
            # Setting the dashboard password needs a terminal, which script
            # provides. Input typed before a prompt is discarded, so wait for
            # each one to appear. exec, because flatpak leaves the process group
            # of a shell without job control and could not read the terminal.
            log=\"\$(mktemp)\"
            prompted() {
                for _ in \$(seq 60); do
                    grep -q \"\$1\" \"\$log\" && { sleep 1; return; }
                    sleep 1
                done
                return 1
            }
            { prompted \"New admin UI password\" && echo smoke-test-password &&
                prompted Repeat && echo smoke-test-password; sleep 2; } |
                timeout 150 script -qefc \"exec flatpak run \$app admin-password\" \"\$log\"
            grep -q \"Admin UI password set\" \"\$log\"
            # The JMAP port, served inside the sandbox, reached from outside.
            run serve & pid=\$!
            for _ in \$(seq 60); do
                code=\$(curl -sk -o /dev/null -w %{http_code} https://127.0.0.1:8443/.well-known/jmap || true)
                [ \"\$code\" != 000 ] && break
                sleep 1
            done
            kill \$pid; wait \$pid || true
            echo \"JMAP session endpoint from outside the sandbox: HTTP \$code\"
            [ \"\$code\" = 401 ]
        "
    '

cd "$dist"
sha256sum "$bundle" >"$bundle.sha256"
echo "Packaged proton-mail-bridge-jmap $version as a Flatpak ($arch) in $dist:"
ls -l "$dist/$bundle"
